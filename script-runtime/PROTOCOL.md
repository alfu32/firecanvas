# FireCanvas script-host RPC protocol (v1)

> **Doc revision 3 — 2026-11-28 (M16, D-025).** The wire version (`ready`,
> §2.1) stays `1` — only §2.12's hook-arg reality changes. Rev 3 reworks
> §2.12 to the M16 instance tree: instances are `InstanceNode` placements
> (not `Scripted` entities), `scriptId`/`args.id` address an **instance**,
> `args.hotspots[key]` gains `operation`, and change re-dispatch is computed
> over the tree. Rev 2 (2026-11, M14, D-019) added §2.12.

The Bun sidecar host (`script-runtime/src/host.ts`) and the Tauri Rust
backend (`src-tauri/`) talk **JSON lines over stdio**: one JSON object per
`\n`-terminated line, UTF-8, on the sidecar's stdin (backend → host) and
stdout (host → backend). Messages are serde-typed on the Rust side and typed
in `src/protocol.ts` — **this document is the contract; both sides implement
against it.** Keep it in sync with `protocol.ts` (same rule as the
`firecanvas.d.ts` sync note in DECISIONS.md, D-006..D-012).

All messages are JSON objects with a `"type"` discriminator (Rust:
`#[serde(tag = "type", rename_all = "snake_case")]`). Names mirror
`crates/firecanvas-core/src/draw_list.rs` exactly (fields are snake_case;
`Rgba = [u8; 4]` serializes as a JSON array of four numbers).

---

## 1. Messages at a glance

| # | Message | Direction | Purpose |
|---|---------|-----------|---------|
| 1 | `ready` | host → backend | boot greeting (extension, §2.1) |
| 2 | `run_script` | backend → host | load/re-address a script instance |
| 3 | `draw_list_frame` | host → backend | draw-surface update (diffed, D-010) |
| 4 | `ui_frame` | host → backend | component-UI panel update (diffed, D-010/D-014) |
| 5 | `host_call` | host → backend | capability call (http/db/fs/model) |
| 6 | `host_call_result` | backend → host | reply to `host_call` (extension, §2.2) |
| 7 | `timer_fire` | backend → host | host-driven timer tick (testing/headless, §6) |
| 8 | `ui_event` | backend → host | control event from the component UI panel |
| 9 | `stop_script` | backend → host | drop one instance (extension, §2.3) |
| 10 | `error` | host → backend | script/timeout/crash/protocol failure |
| 11 | `shutdown` | backend → host | graceful host shutdown |
| 12 | `document_changed` | backend → host | document mutation notice with change origin (extension, §2.11 — model re-entrancy guard, D-018) |

The eight messages from DESIGN.md §5 (`RunScript`, `DrawListFrame`, `UiFrame`,
`HostCall`, `TimerFire`, `UiEvent`, `Error`, `Shutdown`) are all present;
`ready`, `host_call_result` and `stop_script` are documented extensions the
host needs to be usable (a request needs a reply; the backend needs to
verify boot; entity deletion needs per-instance teardown).

---

## 2. Message shapes

### 2.1 `ready` — host → backend, once at boot

```json
{ "type": "ready", "version": 1 }
```

The backend should treat everything written to the sidecar's stdout before
`ready` as a fatal boot failure and mark the document's scripted entities
failed (process supervision, TASKS 6.1).

### 2.2 `run_script` — backend → host

```json
{
  "type": "run_script",
  "scriptId": "inst-42",              // dispatch id: the InstanceId (string) for a
                                      // prototype INSTANCE (M16, §2.12); the
                                      // entity id for plain scripted entities
  "classKey": "my-chart-class",      // script class key (worker pooling)
  "source": "…full TS/JS source…",   // required on first dispatch
  "language": "ts",                  // "ts" | "js" (metadata; execution identical)
  "width": 400.0, "height": 300.0,   // draw-surface size, canvas units
  "data":   { "rows": [ … ] },       // args.data  (instance payload)
  "init":   { … },                   // args.init  (placement arguments)
  "self":   { "entityId": "…" },     // args.self  (entity metadata)
  "prototype": { "id": "proto-1", "name": "Dimension" },                  // §2.12 (optional)
  "properties": { "precision": 2 },                                       // §2.12 (optional)
  "hotspots": { "handle": { "reference": [10.0, 5.0], "current": [12.0, 8.0],
                            "operation": "scale" } },                      // §2.12 (optional)
  "changed": null                   // §2.12: { "property" | "hotspot": key } on a
                                    // property/hotspot re-dispatch, else absent/null
}
```

Semantics:

- **Instance addressing (M16, D-025):** `scriptId` is the dispatch identity —
  the `InstanceId` (serialized as a string) when the script runs for a
  prototype **instance**, or the entity id for plain scripted entities
  (§2.12). It is surfaced to hooks as `args.id` and echoed verbatim on every
  outbound message (`draw_list_frame`/`ui_frame`/`host_call`) for that
  dispatch; the rest of the protocol is unchanged.
- **First dispatch for a `scriptId`** → the host creates the instance and
  dispatches the **`onCreate`** hook.
- **Repeat dispatch with the same `scriptId`** → data/geometry update; the
  host dispatches **`onUpdate`**. `source` may be omitted on repeats.
  When `changed` is set (§2.12), it is forwarded as `args.changed` so
  `onUpdate` can react selectively to the property/hotspot that triggered it.
- **One run at a time per instance:** an update arriving while a run is still
  waiting is held; several become one further run with the latest values
  (`args.changed` is that of the newest).
- **`source` present and changed** for a class → the host replaces the class
  worker (fresh module evaluation, D-010 prev-frames reset, `onCreate`
  re-dispatched).
- **Workers are pooled per `classKey`** (DESIGN.md §5: "one Worker per script
  class"). Multiple placed entities of the same class share one worker; the
  body/prototype state is shared, instance state lives on `this` (§5 below).
  Per D-017b the pool never holds idle workers: a class whose last instance
  was stopped (`stop_script`) has its worker terminated.
- **Prototype fields** (`prototype` / `properties` / `hotspots`, §2.12) are
  optional for backward compatibility with non-prototype scripted entities:
  absent or `null` → `args.prototype = null`, and `args.properties` /
  `args.hotspots` are empty objects (§2.13). On repeat dispatches the host keeps the previous
  values when a field is omitted (the backend SHOULD still send them on
  every dispatch — they are small).

### 2.3 `stop_script` — backend → host (extension)

```json
{ "type": "stop_script", "scriptId": "entity-42" }
```

Drops the instance (its timers stop with the worker's instance teardown).
**Terminate-on-empty (D-017b):** when this was the class's last instance, the
worker is terminated immediately — no idle workers are kept; re-placement
re-boots the worker from the host's source cache (cheap, fresh `onCreate`).
Script-owned timers of remaining sibling instances (if any) keep running.

### 2.4 `shutdown` — backend → host

```json
{ "type": "shutdown" }
```

Host terminates all workers, flushes pending replies, exits 0. `SIGTERM` is
treated identically (supervision may just kill the process).

### 2.5 `draw_list_frame` — host → backend

```json
{
  "type": "draw_list_frame",
  "scriptId": "entity-42",
  "revision": 3,                      // monotonic per instance, changed frames only
  "frame": [ { "type": "rect", "x": 0, "y": 0, "w": 400, "h": 300,
               "fill": [30,34,42,255], "stroke": null,
               "stroke_width": 0, "radius": 8 } ],
  "changed": true
}
```

`recovered: true` (omitted otherwise) marks the first result after a failed
run — sent even when the drawing is unchanged — and ends that script's error.

`frame` is a `DrawList` body: exactly the `DrawCmd` enum from
`crates/firecanvas-core/src/draw_list.rs`. The backend hands it to the
front-end for painting anchored to the instance and, when `changed`, marks
the entity dirty for `.fcx` snapshotting and export refreshes.

### 2.6 `ui_frame` — host → backend

```json
{
  "type": "ui_frame",
  "scriptId": "entity-42",
  "revision": 1,
  "ui": {
    "type": "panel",
    "props": { "title": "Chart", "key": "root" },
    "children": [
      { "type": "select", "props": { "key": "kind", "label": "Chart kind",
        "options": ["line", "bar"] }, "children": [] }
    ]
  },
  "placement": "inspector",           // "inspector" | "overlay" | "modal"
  "changed": true
}
```

`ui` is a `UiNode` tree (D-014): **open element names**. The webview's
`ComponentRegistry` (`ui/src/uirender`, M6.7) resolves `type` → the app's
real React component and validates serialized props against a per-entry JSON
Schema at that boundary; unknown names are rejected there. The host does not
restrict element kinds. The component-UiNode boundary rule:

- `type` is any non-empty string chosen by the script author;
- `props` is a JSON object (functions are rejected host-side — events never
  travel script → UI, only `UiEvent`s travel the other way);
- `children` is a flat array of `UiNode | string | number`;
- **name collisions**: the five primitive draw tags (`line`, `rect`,
  `circle`, `path`, `text`) are reserved — a hook's return object is read as
  a draw command when its `type` is one of those, otherwise as a UiNode.
  Registry component names must avoid them.
- `placement` comes from the script (`export const uiPlacement = …` or the
  class static), default `"inspector"`.

Control values (form state) are persisted in `.fcx` by the backend; the tree
itself is always re-derived from the script (DESIGN.md §5.1).

### 2.7 `host_call` — host → backend, and `host_call_result` — backend → host

```json
{ "type": "host_call", "id": "hc-1-9f3a", "scriptId": "entity-42",
  "capability": "http", "method": "fetch",
  "params": { "url": "https://…", "init": { "method": "GET" } },
  "tick": 17 }

{ "type": "host_call_result", "id": "hc-1-9f3a", "ok": true,
  "result": { "status": 200, "headers": { … }, "body": "…" } }

{ "type": "host_call_result", "id": "hc-1-9f3a", "ok": false,
  "error": "capability denied by user" }
```

- `capability` ∈ `"http" | "db" | "fs" | "table" | "memory" | "ai" |
  "mail" | "model"`; `method` is the operation
  (`http.fetch`; `db.query` / `db.exec`; `fs.readFile/writeFile/list/exists`;
  `table.read/parse`; `memory.load/save` (no grant); `ai.complete`; `mail.search`;
  `model.get/query/selection/update/create/delete`).
- `params` are the typed arguments from `src/bridge.ts` (the Rust side
  validates against the same shapes; schemas land with M8/M9).
- `scriptId` is best-effort attribution for logging/permission prompts (the
  class key when the call originates outside a hook dispatch).
- **`tick`** (model re-entrancy support, §2.11): the host's dispatch
  sequence number of the hook dispatch during which the call was made, so
  the backend can tag `document_changed` origins exactly. `0` when the call
  did not originate inside a hook dispatch. The backend echoes it verbatim
  on `document_changed.origin.tick` for mutations caused by this call.
- Calls from one script are concurrent-safe; the backend may answer them in
  any order. Unanswered calls time out worker-side (30 s default) and reject
  the script's promise.
- **The Rust side is the enforcement point** (D-005 consequence): request
  logging, capability gating, path jailing. The host performs no checks.

#### 2.7.2 `model` capability ops (DESIGN.md §5.2, D-018)

Document model access: reads are granted by default; mutations pass through
the backend ops layer (validated, journalled — covered by the future undo
stack). `model.*` is a script-bridge capability, deliberately NOT in the
command registry (§8.1). The typed script surface is `src/model.ts`
(`import { model } from "firecanvas"` or `args.model`).

`EntityView` is the projection of a core `Entity` (DESIGN §5.2). Field
shapes match the core serde representation exactly — `anchor = Point {x, y}`,
`size = Size {width, height}`, `style` per the `Style` struct (`fill`,
`stroke`, `stroke_width`, `opacity`, `font_family`, `font_size`,
`font_weight`, `text_color`; `Rgba = [u8; 4]` as a JSON array), `kind` is the
`EntityKind` variant name (`"Rect" | "Ellipse" | "Line" | "Ink" | "Text" |
"Image" | "Table" | "Screenshot" | "Scripted"`), `id` is the core `EntityId`
(`u64` → JSON number), `data` is the per-kind JSON payload. **One rename**:
core's `rotation_deg` is projected as **`rotation`**.

| Op | `params` | Result (`ok: true`) |
|---|---|---|
| `model.get` | `{ id }` | `EntityView \| null` |
| `model.query` | `{ kind?, within?, contains?, limit? }` — `within` is a core `Rect` serde `{ origin: {x,y}, size: {width,height} }`, `contains` is `[x, y]` | `EntityView[]` |
| `model.selection` | `{}` | `EntityId[]` |
| `model.update` | `{ id, patch }` — `patch` is `Partial<EntityView>` with geometry/style/data keys only (`anchor`, `size`, `rotation`, `style`, `data`); **never `kind`/`id`** | `null` |
| `model.create` | `{ kind, anchor, size?, style?, data? }` | `EntityId` (the new entity) |
| `model.delete` | `{ id }` | `null` |
| `model.set_hotspot` | `{ id, key, current: [x, y] }` — move an instance-mode hotspot's current point (DESIGN §5.4); `key` must be a hotspot declared by the target's prototype with `mode: Instance`; **`id` addresses the target placement's `InstanceId` (string, M16/D-025 — was an entity id under the flat model)** | `null` |

Example:

```json
{ "type": "host_call", "id": "hc-2-01ab", "scriptId": "entity-42",
  "capability": "model", "method": "query", "tick": 17,
  "params": { "kind": "Rect",
              "within": { "origin": { "x": 0, "y": 0 },
                          "size": { "width": 400, "height": 300 } },
              "limit": 20 } }

{ "type": "host_call_result", "id": "hc-2-01ab", "ok": true,
  "result": [ { "id": 7, "kind": "Rect",
                "anchor": { "x": 10, "y": 20 },
                "size": { "width": 120, "height": 80 },
                "rotation": 0,
                "style": { "fill": [30,34,42,255], "stroke": null,
                           "stroke_width": 2.0, "opacity": 1.0,
                           "font_family": "Zed Plex Sans", "font_size": 16.0,
                           "font_weight": 400, "text_color": null },
                "data": null } ] }
```

Rules:

- `model.update/create/delete` may target **any** entity; a script mutating
  itself is unnecessary (it already receives its data in `onUpdate`).
- `model.create` must not create `Scripted` entities with source (script
  classes are placed through `run_script` by the backend, not by scripts).
- Every `model.*` **mutation** (`update`/`create`/`delete`) applied by the
  backend emits a `document_changed` event (§2.11) with the change origin
  `{ worker: <scriptId of the calling instance>, tick: <host_call.tick> }`.
  Reads never emit events.

`skip` (optional) lists instances the backend already re-ran for this change;
the host leaves them out, so an edit runs each `onUpdate` once.

### 2.12 Prototype, instance & hotspot hook args (DESIGN.md §5.4, D-025)

> **M16 (D-025) supersedes the §5.3 flat instance model:** placed instances
> are no longer `Scripted` entities carrying a `PrototypeRef` — they are
> `InstanceNode` placements in a tree (root `Document.instances`, nested
> placements inside `Prototype.children`). Everything below describes the v3
> reality; the §5.3 resolution rules (dual-scope properties, hotspot
> reference/current) are kept.

An **object prototype** bundles a script, a base drawing, declared properties
and hotspot definitions. The backend resolves per-instance state (walking the
tree: the placement's `property_values` / `hotspot_values` over the
prototype's declared defaults / reference points) and ships it to the host
**on every `run_script`** (§2.2) as four optional fields; the host forwards
them to every hook verbatim:

| `run_script` field | `args.` surface | Shape (serde) |
|---|---|---|
| `scriptId` | `args.id` | The dispatch identity, serialized as a string: the **`InstanceId`** when the script runs for a prototype instance (M16 — was the entity id under the flat model), the **entity id** for plain scripted entities. This is the id scripts use for self-addressing; `model.set_hotspot` takes it verbatim. |
| `prototype` | `args.prototype` | `{ "id": string, "name": string }` — core `PrototypeId` serialized as a string + the prototype name. Absent/`null` → `args.prototype = null` (plain non-prototype instance). |
| `properties` | `args.properties` | `{ [key: string]: value }` — **resolved** values: the placement's `property_values` (Instance scope) layered over the prototype's declared `default`s. Plain JSON values; property metadata (label/kind) stays backend/UI-side. Unchanged from v2. |
| `hotspots` | `args.hotspots` | `{ [key: string]: { "reference": [x, y], "current": [x, y], "operation": "move" \| "scale" \| "rotate" \| "stretch" } }` — resolved positions, **prototype-local coordinates**: `reference` = the prototype-level reference point; `current` = the placement's `hotspot_values[key]` when present, else the reference point (`mode: Instance`), or always `reference` (`mode: Prototype` — shared by all placements). **New in v3:** `operation` — the hotspot's declared operator (core `HotspotOperation`, default `move`); scripts use it to interpret the `current` point (see below). |
| `changed` | `args.changed` | `{ "property": key }` or `{ "hotspot": key }` — set ONLY on re-dispatches caused by a property set or a hotspot move (see triggers below). Absent/null otherwise: plain data/geometry refreshes and `document_changed` re-dispatches carry no `changed`. Unchanged from v2. |

Coordinates note: DESIGN §5.4 types `HotspotDef.reference` and
`hotspot_values` as `[f32; 2]` in **prototype-local** coordinates; that
serialization (a two-number tuple, NOT core's `Point {x, y}` struct) is what
the backend sends here and scripts receive. The host does not transform them.

**Hotspot operators (`operation`, new in v3).** A hotspot is now an
**operator** (DESIGN §5.4): the backend derives the operator transform from
the immutable prototype definition + the instance's `current` point at
resolution time (never accumulated). Backend-side, `operation` decides which
attached drawing entities the operator transforms. Script-side, `operation`
tells the script **how to read `current` relative to `reference`** — the
derived factor is computed in-script from the same math, so a scripted
drawing stays consistent with what the operator does to the base drawing:

| `operation` | Derived quantity from (`reference`, `current`) |
|---|---|
| `"move"` | translation `current − reference` |
| `"scale"` | uniform scale factor `|current−pivot| / |reference−pivot|` (pivot = bbox center of the attached set — the backend's rule) |
| `"rotate"` | rotation `angle(current−pivot) − angle(reference−pivot)` |
| `"stretch"` | directional offset `current − reference` (stretch along that direction) |

**Change triggers — what the backend sends when prototype state changes**
(each is a normal `run_script` re-dispatch for the affected instance(s), with
the updated `properties`/`hotspots` and `changed` set; `source` may be
omitted). **Tree semantics, new in v3:** the affected set is computed over
the instance tree — prototype-level changes re-dispatch **every placement
recursively** (root placements AND placements nested inside other
prototypes' definitions); placement-level changes touch only that instance.

| Backend event | Re-dispatch to | `changed` |
|---|---|---|
| Instance-scope property set (instance properties panel) | that placement only | `{ "property": key }` |
| Prototype-scope property set (default updated, propagates) | **every placement** of the prototype, recursively (root + nested) | `{ "property": key }` |
| Instance-mode hotspot move (canvas drag, `model.set_hotspot`) | that placement only | `{ "hotspot": key }` |
| Prototype-mode hotspot reference move (prototype editor) | **every placement** of the prototype, recursively | `{ "hotspot": key }` |
| Definition edit (prototype drawing edited in place) | **every placement** of the prototype, recursively | per the trigger rules — set only when the edit was a property/hotspot change, absent for plain drawing edits |

A hotspot move also fires `onUpdate` exactly once per affected placement with
`args.changed = { hotspot: key }` (DESIGN §5.4) — there is no separate
message; re-dispatch bookkeeping (watchdog, cascade depth) is identical to a
plain update.

**`model.set_hotspot` — implemented backend-side** (ops-layer
`prototype.hotspot.set`, instance path): the target must be a prototype
instance whose prototype declares `key` with `mode: Instance`; **`id` is the
target's `InstanceId` (string) since M16** — it was an entity id under the
flat model, and `args.id` now carries exactly this value for instance
dispatches. On success the backend writes `hotspot_values[key] = current` and
emits `document_changed` (§2.11). Re-dispatch of the moved-to instance: for a
**cross-instance** move the supervisor sends an explicit `run_script` with
`changed = { hotspot: key }` (trigger table above) after the host_call reply;
a script moving **its own** hotspot gets no re-dispatch (same-tick self-echo
is suppressed host-side, and the script already knows what it did).

### 2.13 Declarations, slots and periodic refresh (DESIGN §5.5, D-028)

Scripts declare their interface with injected globals: `$TEXT`, `$NUMBER`,
`$CHECKBOX`, `$COLOR`, `$LIST`, `$HOTSPOT`, `$INPUT`, `$OUTPUT`, `$REFRESH`,
`$CONSTRUCTION` (`src/declare.ts`). Top-level calls are **prototype** scope,
calls inside `onCreate` are **instance** scope; anywhere else they throw.

`$REFERENCE(id, target, label, default)` declares a `text` property that names a
stored entry: its declaration carries `"reference": "apikey" | "ai-account" |
"mail-account" | "db-connection"` beside `"kind": "text"`. The value stays the
entry's name.

`$PATH(id, target, label, extensions, default)` is the same for paths:
`"reference": "file" | "folder" | "save-file"` and, when given,
`"extensions": ["csv", …]`.

`run_script` carries two more optional fields: `inputs` (`{key: value}`, the
linked value or the object's own) and `outputs` (last known values). Hooks see
`args.properties`, `args.hotspots`, `args.inputs`, `args.outputs` as objects
that always exist; declared defaults fill whatever the backend did not send.
A hook publishes by assigning `args.outputs[key]`.

**Host → backend `declarations`** — after `onCreate`, before that hook's
frames, when the interface differs from the last one sent:

```json
{"type":"declarations","scriptId":"3","refreshMs":1000,
 "construction":{"base":"box","steps":["radius"]},
 "declarations":[
  {"type":"property","key":"title","label":"Title","scope":"prototype","kind":"text","default":"Revenue"},
  {"type":"hotspot","key":"radius","label":"Radius","scope":"instance","position":[16,0],"shape":"circle","color":[255,140,0,255],"operation":"move","anchor":[0,0]},
  {"type":"slot","direction":"input","key":"value","label":"Value","scope":"instance","default":0}]}
```

`anchor` is the fraction of the `width`/`height` properties a hotspot's
points are measured from; `run_script.hotspots` (and `model.set_hotspot`,
`prototype.hotspot.set`) use object-local coordinates, anchor included.

**Host → backend `outputs`** — `{"type":"outputs","scriptId":"3","values":{…}}`
whenever the output values change.

**Timers.** `refreshMs` (≥ 50) makes the host call `onUpdate` periodically; a
tick is skipped while the previous one is still running. Native
`setTimeout`/`setInterval` belong to the instance that created them
(`refresh()` addresses it) and are cleared on `stop_script`.

**`http`, `fs`, `db`.** Implemented backend-side with per-document grants
(DESIGN §5.6); a refusal is an `ok: false` result starting
`permission required:` or `permission denied:`.

**Host calls and the budget.** The per-tick watchdog is suspended while a
`host_call` awaits its result. `fetch` in a worker is the bridged
`http.fetch`.

### 2.8 `timer_fire` — backend → host

```json
{ "type": "timer_fire", "scriptId": "entity-42", "timerId": "poll" }
```

Host-driven timer tick, kept for parity with v1's centralized scheduling and
for headless/testing determinism: the worker dispatches `onTimer` when the
script defines one, else `onUpdate`. **Normal script timers do not use this
message** (§6).

### 2.9 `ui_event` — backend → host

```json
{ "type": "ui_event", "scriptId": "entity-42", "key": "region",
  "component": "select", "value": "EMEA",
  "ui": { "region": "EMEA", "threshold": 40 } }
```

`ui` (optional) is the full control state known to the backend (persisted in
`.fcx`); the worker provides it as `args.ui`, with `args.changed =
{ key, value }`. The host dispatches the **`onUiChanged`** hook; its return
value normalizes exactly like other hooks (fresh UI tree and/or drawable
update, D-010).

### 2.10 `error` — host → backend

```json
{ "type": "error", "scriptId": "entity-42", "kind": "script",
  "message": "boom\n    at onCreate (…)", "detail": "…" }
```

`kind` ∈ `"script"` (hook threw / class failed to load) | `"timeout"` (per-tick
budget exceeded) | `"worker_crash"` (worker died) | `"protocol"` (malformed
line) | `"host"` (internal). `scriptId` is present when attributable (a failing
hook, or a module that does not load). `detail` is `at <line>:<column>` when the
error was located in the script's source. The
backend maps these to per-entity error badges (M6.9). **The host process
never dies from script failures** (DESIGN.md §5 failure handling).

### 2.11 `document_changed` — backend → host (extension, D-018)

```json
{ "type": "document_changed",
  "origin": { "worker": "entity-42", "tick": 17 } }
```

The open document changed. The host uses this to re-dispatch `onUpdate` to
live script instances — this is how an aggregate object recomputes when an
input shape moves, or a table tracks nearby entities (`model.query`,
§2.7.2).

**Change origin** (DESIGN.md §5.2):

- `origin.worker` — the `scriptId` of the script instance whose `model.*`
  mutation caused the change, or a backend-chosen token for non-script
  changes (`"external"` is the reserved generic; `"ui"`, `"mcp"`, … are
  allowed when the backend can attribute the source).
- `origin.tick` — verbatim echo of the originating `host_call.tick` (the
  host's dispatch sequence number), or `0` when the change is not
  attributable to a script tick (user edits, external loads, …).

**Re-entrancy guard (binding, DESIGN.md §5.2) — host-side in `src/host.ts`:**

1. **Same-tick self-suppression.** A mutation caused by worker/instance W
   during tick N does **not** re-dispatch `onUpdate` to W. The host tracks
   the current dispatch tick per instance and suppresses the echo when
   `origin.worker` names that instance **and** `origin.tick` matches its
   current tick. Outside the same tick (e.g. the change event arrives after
   a later dispatch started) the update IS re-dispatched.
2. **Cascade depth cap.** A re-dispatch caused by `document_changed` runs at
   `depth(origin.tick) + 1` (the host remembers the depth of each tick it
   dispatched; external changes are depth 0). Cross-worker cascades are
   allowed up to **depth 3**; past that the host stops the cascade — no
   dispatch — and emits `error {kind: "script", scriptId: <suppressed
   instance>}` with `message` starting `"model cascade depth exceeded"` so
   the entity error badge shows the ping-pong (DESIGN §5 failure handling).

Consequences for the backend:

- Every `model.*` **mutation** must emit exactly one `document_changed` per
  applied change (reads never emit); batching several mutations into one
  event is allowed (one origin per event — the first/primary mutation's
  origin).
- Non-script document changes (canvas edits, undo/redo, file load) SHOULD
  also emit `document_changed` with `tick: 0` and a non-script `worker`
  token — that is what lets watching components track user-driven moves.
- The event carries no payload beyond the origin: scripts observe the change
  through the model API (`model.query`/`model.get`) in their `onUpdate`.

---

## 3. Lifecycle

```
backend                          host process (= one document)
   │  spawn sidecar                  │
   │ ◄────────────────────────────── │ {ready}
   │ {run_script entity A} ────────► │ spawn worker(class K), eval body once
   │                                 │ instantiate A → onCreate → diff
   │ ◄────────────────────────────── │ {draw_list_frame A} (first frame)
   │ {run_script entity B, class K}► │ same worker, instance B → onCreate
   │ {ui_event A} ─────────────────► │ onUiChanged → diff
   │ ◄────────────────────────────── │ {ui_frame A} (+/− draw_list_frame)
   │ {run_script A (new data)} ────► │ onUpdate → diff (equal ⇒ no message)
   │ {stop_script B} ──────────────► │ instance dropped
   │ {shutdown} ───────────────────► │ workers terminated, exit 0
```

Failure paths: worker crash/timeout → `error` message, worker removed **and
its instances dropped** (they lived in that worker); the host remembers the
class's last source, so the backend's next `run_script` for the class —
with or without `source` — respawns the worker and remounts instances with a
fresh `onCreate`. Until then the affected entities surface as failed (error
badges, M6.9). A malformed stdin line → `error {kind:"protocol"}`, the stream
continues.

---

## 4. Hook return values (D-010)

Hooks are `onCreate`, `onUpdate`, `onUiInit`, `onUiChanged` (+ optional
`onTimer`). Each receives one `args` object (v1 parity):
`{ canvas, graph, http, db, fs, model, refresh, width, height, data, init,
self, id, prototype, properties, hotspots }` — plus `ui` / `changed` on
`onUiChanged`, and `changed` (`{ property | hotspot: key }`, §2.12) on
property/hotspot re-dispatches of `onUpdate`. (`model` is the document
model API of §2.7.2, D-018; `id` is the dispatch identity — the
`InstanceId` (string) for prototype instances, the entity id for plain
scripted entities — §2.12; `prototype`/`properties`/`hotspots` are the
DESIGN §5.4 additions, `null` for non-prototype instances.)

A hook **returns** its output; nothing renders until it returns:

| Return | Meaning |
|---|---|
| `DrawCmd` / `DrawCmd[]` | draw frame (replaces the previous surface) |
| `UiNode` | UI panel update |
| `{ draw?, ui? }` | both surfaces (either may be `null`/omitted) |
| `canvas.done()` | explicit "no draw update this tick" — previous frame kept |
| `undefined` / `null` | no update on either surface |
| throws | `error {kind:"script"}`; previous frames are kept (entity fails) |

The host then **structurally diffs** the returned frame against the previous
one (`diff.ts`): deep, array-order-sensitive, object-key-order-insensitive.
Identical → no message, entity clean. Different → message with `changed:
true`. The first frame for an instance is always emitted (`changed: false`).

`onUiInit` is dispatched exactly once by the host, immediately after the
first successful `onCreate` of an instance (the component panel mounts with
the entity); the backend mounts the panel when the first `ui_frame` for that
script arrives (M6.7 may add an explicit mount command — record it here when
it does).

## 5. Script shape (body/prototype semantics, v1 parity)

The script body is evaluated **once per class** (module top level = class
prototype state, shared by all instances of the class in that worker). Hooks
come either from a class (default export, an export named `Component`, or the
last exported class whose prototype defines hooks — instance state on `this`)
or from top-level function declarations (state in module scope; single
instance per worker). Scripts are full ES modules: TypeScript and JSX both
work, `import … from "firecanvas"` resolves to this package.

**JSX mechanics (D-011):** the worker pre-transpiles user source with
`Bun.Transpiler` (loader `tsx`) and rewrites the emitted dev-runtime calls to
the package runtime (`firecanvas/jsx-runtime`) via an explicit import —
deliberately NOT relying on tsconfig discovery, which Bun keys to the process
entry point (a compiled sidecar or arbitrary spawn CWD would otherwise fall
back to `react` and crash). Net semantics are identical to the automatic
runtime: elements serialize to `UiNode {type, props, children}`, the JSX
`key` argument is moved back into `props.key` (it is a *control* key used for
UiEvent routing), and `Fragment` collapses into its children at
normalization. Consequence for tooling: error stack line numbers in script
exceptions are shifted by the two-line wrapper prelude.

## 8. Distribution (sidecar compile)

`./build.sh` produces a self-contained `dist/`:

```
dist/
  firecanvas-script-host   # bun build --compile standalone binary
  src/                     # runtime sources — REQUIRED next to the binary:
  templates/               #   compiled binaries cannot spawn Workers from
  node_modules/firecanvas/ #   Bun's virtual FS ($bunfs), so the worker
  tsconfig.json            #   bootstrap and the `firecanvas` import shim
  package.json, bunfig.toml, PROTOCOL.md
```

At boot in compiled mode the host resolves `src/worker.ts` and `.work/`
(hot-loaded script modules) relative to the executable's directory
(`import.meta.url` inside a compiled binary is a `$bunfs` path and cannot
serve either). The Tauri packaging step (TASKS 6.1) should therefore ship
the whole `dist/` directory and spawn `dist/firecanvas-script-host` with
`working_dir` set to (or resources placed beside) it. Hot-loaded user
scripts land in `<exeDir>/.work` at runtime; that directory is disposable
cache and must be writable.

## 6. Timers and the interrupt budget

- `setTimeout` / `setInterval` (and their clears) are available in the worker
  — **script authors schedule their own refreshes** (D-006); there is no
  scheduler in the host. A timer callback that wants a redraw calls
  `refresh()` (available as a bare global and as `args.refresh`), which asks
  the host to re-dispatch `onUpdate` with the latest args (the redraw must
  flow through a hook return to stay diffable, D-010).
- **Per-tick interrupt budget** (v1's interrupt-handler idea): every hook
  dispatch is bounded by a wall-clock watchdog (`FC_BUDGET_MS` env or host
  option, default 1000 ms). When it fires the host calls
  `worker.terminate()` — host-side, so even a synchronous `while (true) {}`
  in user code is killed — emits `error {kind:"timeout"}` and drops the
  worker (entities of that class are marked failed until re-`run_script`).
  Async work (a pending `host_call`) extends naturally: the budget bounds
  dispatch → result, and the backend answers `host_call`s promptly.
- `timer_fire` (§2.8) is the backend-driven tick for headless/testing use;
  native timers remain the production mechanism.

## 7. Rust implementation checklist (src-tauri)

1. Spawn sidecar per open document; wait for `ready` (§2.1).
2. Write one JSON line per message to stdin; read stdout line-wise; ignore
   stderr (logs) or surface to a debug pane.
3. Implement the seven backend→host senders (incl. `document_changed`,
   §2.11) and the five host→backend
   receivers against §2; validate `frame`/`ui` payloads against
   `draw_list.rs` / §2.6 respectively.
4. Diff results are advisory (`changed: false` first frames) — trust the
   host's verdict for dirty flags (D-010).
5. Capability routing: `host_call` → capability gate → Rust impl →
   `host_call_result` with the same `id`.
6. Model capability (§2.7.2, D-018): route `capability: "model"` to the ops
   layer over the open `Document`; tag `origin: { worker, tick }` on every
   `document_changed` emitted because of a script mutation (echo the
   `host_call.tick`; non-script changes use `tick: 0` + a non-script
   `worker` token). The same-tick self-suppression and the cascade depth
   cap are **host-side** (§2.11) — the backend always emits the event.
7. On process exit without `shutdown`: respawn once, then mark scripted
   entities failed (M6.1 supervision).
8. Prototype/instance/hotspot support (§2.12, M16/D-025): on every
   `run_script`, send `prototype` / `properties` / `hotspots` (resolved
   per-placement state per the §2.12 table, walked over the instance tree;
   omit or `null` for non-prototype instances), set `changed` on
   property/hotspot re-dispatches per the trigger table (affected set
   computed over the tree — prototype-level changes hit every placement
   recursively), and use the **InstanceId (string)** as `scriptId` for
   instance dispatches (`args.id` mirrors it). `model.set_hotspot` is
   implemented backend-side; its `id` addresses an instance (see
   §2.7.2 / §2.12).
