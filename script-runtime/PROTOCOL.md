# FireCanvas script-host RPC protocol (v1)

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
| 5 | `host_call` | host → backend | capability call (http/db/fs) |
| 6 | `host_call_result` | backend → host | reply to `host_call` (extension, §2.2) |
| 7 | `timer_fire` | backend → host | host-driven timer tick (testing/headless, §6) |
| 8 | `ui_event` | backend → host | control event from the component UI panel |
| 9 | `stop_script` | backend → host | drop one instance (extension, §2.3) |
| 10 | `error` | host → backend | script/timeout/crash/protocol failure |
| 11 | `shutdown` | backend → host | graceful host shutdown |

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
  "scriptId": "entity-42",           // instance id = placed entity
  "classKey": "my-chart-class",      // script class key (worker pooling)
  "source": "…full TS/JS source…",   // required on first dispatch
  "language": "ts",                  // "ts" | "js" (metadata; execution identical)
  "width": 400.0, "height": 300.0,   // draw-surface size, canvas units
  "data":   { "rows": [ … ] },       // args.data  (instance payload)
  "init":   { … },                   // args.init  (placement arguments)
  "self":   { "entityId": "…" }      // args.self  (entity metadata)
}
```

Semantics:

- **First dispatch for a `scriptId`** → the host creates the instance and
  dispatches the **`onCreate`** hook.
- **Repeat dispatch with the same `scriptId`** → data/geometry update; the
  host dispatches **`onUpdate`**. `source` may be omitted on repeats.
- **`source` present and changed** for a class → the host replaces the class
  worker (fresh module evaluation, D-010 prev-frames reset, `onCreate`
  re-dispatched).
- **Workers are pooled per `classKey`** (DESIGN.md §5: "one Worker per script
  class"). Multiple placed entities of the same class share one worker; the
  body/prototype state is shared, instance state lives on `this` (§5 below).
  Per D-017b the pool never holds idle workers: a class whose last instance
  was stopped (`stop_script`) has its worker terminated.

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
  "params": { "url": "https://…", "init": { "method": "GET" } } }

{ "type": "host_call_result", "id": "hc-1-9f3a", "ok": true,
  "result": { "status": 200, "headers": { … }, "body": "…" } }

{ "type": "host_call_result", "id": "hc-1-9f3a", "ok": false,
  "error": "capability denied by user" }
```

- `capability` ∈ `"http" | "db" | "fs"`; `method` is the operation
  (`http.fetch`; `db.query` / `db.exec`; `fs.readFile/writeFile/list/exists`).
- `params` are the typed arguments from `src/bridge.ts` (the Rust side
  validates against the same shapes; schemas land with M8/M9).
- `scriptId` is best-effort attribution for logging/permission prompts (the
  class key when the call originates outside a hook dispatch).
- Calls from one script are concurrent-safe; the backend may answer them in
  any order. Unanswered calls time out worker-side (30 s default) and reject
  the script's promise.
- **The Rust side is the enforcement point** (D-005 consequence): request
  logging, capability gating, path jailing. The host performs no checks.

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
line) | `"host"` (internal). `scriptId` is present when attributable. The
backend maps these to per-entity error badges (M6.9). **The host process
never dies from script failures** (DESIGN.md §5 failure handling).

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
`{ canvas, graph, http, db, fs, refresh, width, height, data, init, self }`
— plus `ui` / `changed` on `onUiChanged`.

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
3. Implement the six backend→host senders and the five host→backend
   receivers against §2; validate `frame`/`ui` payloads against
   `draw_list.rs` / §2.6 respectively.
4. Diff results are advisory (`changed: false` first frames) — trust the
   host's verdict for dirty flags (D-010).
5. Capability routing: `host_call` → capability gate → Rust impl →
   `host_call_result` with the same `id`.
6. On process exit without `shutdown`: respawn once, then mark scripted
   entities failed (M6.1 supervision).
