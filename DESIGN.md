# FireCanvas — design document (v2, Tauri era)

Infinite sketching canvas with **data-connected programmable objects** — a
PowerBI-like direction: visuals bound to live data sources, scriptable in
TypeScript/JavaScript, edited in a first-class code editor.

**2025-11-26 amendment (founding decisions updated, user-confirmed):**
- UI stack: **Tauri** (Rust backend + webview front-end) replaces GPUI.
- Scripting: **Bun sidecar** replaces QuickJS/rquickjs. TypeScript is the
  primary scripting language; JavaScript accepted.
- DB access is an **imperative API for script authors**; refresh scheduling is
  **not bundled with the DB layer** — whoever authors an object schedules its
  own refresh (timers/loops in the script).
- The GPUI app (`src/`, legacy) and `firecanvas-script` (QuickJS) are archived;
  `firecanvas-core` is retained and reused in the Rust backend.

## 1. Product scope

- Infinite canvas: pan/zoom across an unbounded 2D world.
- Entities: rectangle, ellipse, line, freehand ink, text box, image, table,
  scripted object, screenshot embed.
- Every entity modifyable: move / resize / rotate; fill, stroke, font, opacity;
  z-order.
- Screenshots: rectangular / circular / freeform, from desktop, **a user-picked
  window (picker dialog)**, or drag-selection on a source surface.
- Persistence: `*.fcx` (JSON, versioned) — document model + scripts.
  Connection definitions (names/drivers/hosts) are stored in the document;
  **secrets live in the OS keyring / local config, never in `.fcx`**.
- Export: PNG / JPEG / GIF / PDF / HTML. With host-only scripting (Bun),
  HTML export embeds the **last rendered DrawList snapshot** per scripted
  entity, not a live script.
- Programmable objects: a TypeScript/JavaScript script defines an object class
  with `onCreate(args)` / `onUpdate(args)`, plus timer-driven self-refresh.
- **Component UI**: scripted objects may also implement `onUiInit` /
  `onUiChanged` hooks that produce an additional, component-owned UI panel
  (controls, filters, mini-forms) rendered beside the standard one (§5.1).
- Rich script API: `canvas` (draw + graph), `http` (fetch), `fs` (gated file
  IO), `db` (connection registry query API).
- **UI is icon-driven**: one bundled SVG icon sheet; every button references an
  icon by name (§4.1).
- **Command registry**: every button/menu action is a thin dispatch over a
  UI-agnostic command registry — enabling a command panel, MCP tools and
  agentic/headless invocation of the same actions (§8.1).

## 2. Workspace layout (new)

```
crates/firecanvas-core     domain model, geometry, hit-testing, .fcx (kept, no deps on UI)
crates/firecanvas-db       NEW: connection registry + drivers (sqlx, tiberius, oracle, H2-pgwire)
src-tauri/                 Tauri backend: commands, script-host supervision, fs/http gating,
                           window enumeration, rendering data prep, export
ui/                        Webview front-end (TypeScript + Svelte or React)
  ui/src/canvas            canvas viewport renderer (Canvas2D/PixiJS), tools, handles, marquee
  ui/src/inspector         property editor, connection manager, Monaco script editor
script-runtime/           Bun script host (ships as a compiled sidecar binary, see §5)
legacy/                   archived GPUI app (src/) + QuickJS engine (firecanvas-script)
```

Dependency rule unchanged: core depends on nothing UI-related; the backend
depends on core + db; the UI talks to the backend only through Tauri commands
and events; the script host talks to the backend only over its stdio RPC.

## 3. Data model (`firecanvas-core`, largely kept)

As in v1 (EntityId, Entity, Document, camera transform), plus:

```rust
struct ConnectionRef { name: String, driver: DbDriver }  // in Document.connections[]
enum DbDriver { Postgres, Mysql, Mariadb, Sqlite, Mssql, Oracle, H2 }
```

- `ScriptData` gains `language: Ts | Js` (execution identical; TS is transpiled
  by Bun natively — the flag is metadata for the editor).
- `DrawList` stays the serde-friendly currency between script, backend and
  renderer; the graphing API desugars into plain DrawList commands (§6).

## 4. Front-end (Tauri webview)

**Interaction contract (v1 parity — binding):**
- Entity creation tools are **press → drag → release**: the pointer press
  plants the first corner/point, dragging sizes/shapes the entity live,
  release commits it (click without drag creates a default-size entity at
  the press point, not at the origin).
- **Panning is middle-click-drag** (plus space+drag and trackpad gestures);
  zoom on scroll/pinch. The left button is NEVER used for panning.
- **The select tool owns the left button**: press on an entity = drag-move;
  press on empty space = **marquee (window) selection**; click = select /
  clear selection.
- The ribbon and tool panel always offer an explicit **select tool**
  (arrow); it is the default tool.
- Ink strokes record the real pointer path (min-distance filtered), not an
  interpolated straight line between press and release.
- Ribbon and tool-panel buttons show **icon + text label** (icon from the sheet, D-008);
  tooltips optional, labels mandatory for tools.
- Side panels (inspector etc.) are **resizable via a working drag handle**
  (shadcn Resizable or equivalent), persisted per session.
- Selection visuals per §4 selection UX (contrast outline, handles, marquee).
- **Canvas surface is always white** (`#ffffff`), independent of the app
  theme; grid/selection colors are tuned for that fixed background.
- **App theme** (dark / light / system) is a user setting cycled from the
  title row (`ui/src/theme.ts`, localStorage-persisted, `system` follows the
  OS preference live); it affects app chrome only. A fuller settings dialog
  arrives with later milestones.

- **Canvas viewport**: HTML canvas (Canvas2D first; PixiJS/WebGL only if
  profiling demands). Camera transform, grid, entity painting from
  core-generated draw data, hit-testing mirrored from `firecanvas-core`.
- **Selection UX**: selected entities get a high-contrast accent outline
  (dashed, animated), corner + edge resize handles, rotate handle, and a
  z-order badge — visually distinct from any entity fill/stroke (contrast-aware
  color; never style-derived).
- **Window select**: toolbar "screenshot" tool opens a **picker window** fed by
  a backend command enumerating windows (X11 / Wayland portals, matching v1
  plans); list/grid with titles, click to pick, then region selection.
- **Monaco script editor** (for scripted entities):
  - line numbers, TS/JS syntax highlighting, minimap, brackets — built-in;
  - a hand-written `firecanvas.d.ts` declares the full injected API surface
    (`canvas`, `graph`, `http`, `db`, `fs`, hooks, payload types) →
    **intelligent tokens**: suggestions, argument hints, hover signatures +
    doc comments;
  - goto-definition / find-usages via Monaco's TypeScript worker for user
    code; API tokens resolve into `firecanvas.d.ts`;
  - live diagnostics (TS compile in the editor worker) + script runtime errors
    from the sidecar surfaced as editor markers;
  - object-field suggestions from TS types of instance data.
- **Inspector**: properties, per-entity script error badges, connection
  manager (create/test connections, driver pick, keyring-backed secrets).

**Text** is edited on the canvas by double-clicking it (Ctrl+Enter or a click
elsewhere saves, Escape discards). Double-clicking an object that only its
script draws opens the prototype editor, since there is no geometry to edit in
place.

**Object handles.** One selected root object gets resize and rotate handles:
resizing sets its `width`/`height` properties when it declares them, otherwise
scales its placement. Script frames are painted through the placement's canvas
transform.

**Window selection.** A drag on empty canvas draws a selection window. Left to
right (solid border) selects only objects completely inside it; right to left
(dashed border) also selects those partially inside. Lines and ink are judged
by their stroke, shapes by their rotated box, object instances by their bounds.

### 4.1.1 Workspace layout, context menu and built-ins (M17, D-026)

- **Window title bar** (D-072, `WindowBar.tsx`, above everything, Home
  included): title, drag region (double-click maximises), **Buy me a coffee**
  (QR popup, `CoffeeDialog.tsx`; the link opens the system browser through
  `open_coffee_page`), then minimise / maximise-restore / close. The window is
  undecorated on Linux and Windows; macOS keeps its traffic lights over the
  strip (`tauri.macos.conf.json`, which repeats the whole window entry: keep it
  in step with `tauri.conf.json`). Its height is `--titlebar-h`; dialogs and
  overlays stay below it. The window permissions are in
  `capabilities/default.json`.

- **Layout** (ArtCraft style, #111): **title bar** (logo, Home, New, Open,
  Save, Save as, Export | Undo, Redo, document, command panel, theme; only
  Home toggle and the last two on Home) → **ribbon** (Home / Insert / Streams /
  Objects / View, one
  horizontally scrolling strip) → **left tool panel** (search + collapsible
  sections, hideable) | canvas | **inspector** (Properties, Prototypes).
- **One action list** (`ui/src/actions.ts`) feeds the ribbon, the tool panel
  and the canvas context menu.
- **Right click**: picks the object under the pointer (keeping a multi-
  selection it belongs to) and offers duplicate, delete, z-order and object
  actions; empty canvas offers "Insert shape" at that point, tools, view.
- **Selection** on the wire is `SelectionTarget[]`; `ui/src/ipc.ts` derives
  entity ids from it. Instance selection is still held by the UI.
- **Scripted objects** have no static geometry: their bounds (highlight,
  picking, marquee) come from the latest script frame. Explode is refused for
  them.
- **Built-in library** (`src-tauri/src/prototypes/library.rs`): read-only
  definitions copied into the document on first use
  (`prototype.library.list` / `.import`), then ordinary editable scripted
  prototypes with declared instance properties. `.import` reuses only a copy
  with the current script under the built-in's name; otherwise it adds one
  (`Name 2`, ...).
- **Library upgrade** (D-064, `prototypes/upgrade.rs`): `document.open`
  replaces every *untouched* copy of an earlier built-in with the current one.
  Untouched: the script's SHA-256 is in `prototypes/shipped.txt` and nothing
  was added by hand (drawing, children, own properties / handles / slots).
  Kept: prototype id and name, every earlier default (so a changed library
  default does not alter old boxes), instance values, positions, links,
  memory and cached results; permissions belong to the file path and are not
  involved. It is part of reading the file: no undo step, not unsaved; the
  file changes when the user saves. Other copies (a built-in's name or shipped
  script, not current) are listed and updated only by
  `prototype.library.update` (one undo step). The snapshot's `library` field
  (`upgraded`, `left`, `edited`) feeds the bar under the ribbon and the button
  in the instance properties.
  **Changing a built-in:** record the new script with
  `FIRECANVAS_RECORD_SHIPPED=1 cargo test -p firecanvas shipped` and commit
  `shipped.txt` (a test fails otherwise). Never remove lines. A new version
  must also leave old `args.memory` meaning the same (marks of what was sent,
  asked or written), or opening an old document would act again.
  `tools/library-history/` rebuilds the table and the old-document fixtures
  from the release tags.
- **Prototype editor**: script, preview (latest frame of a placement),
  declared-property table, base drawing.
- Property wire shape (`kind: {kind}`, lowercase scope/hotspot mode) is
  normalised only in `ui/src/prototypes/api.ts`.

- **Home screen** (shown at start; Esc returns): New / Open, recent files (kept
  by the webview) and samples built with ordinary commands (`ui/src/samples/`:
  household, office and feature groups; the first two are self-contained object
  scripts whose entries are text properties, tested by
  `script-runtime/tests/samples.test.ts`),
  followed by `history.clear` so an untouched sample is not unsaved work.
- **Icons** are drawn 1.35× their nominal size, tinted by kind
  (`iconTones.ts`, `--tone-*` per theme); View ▸ Icon colours switches to the
  single-colour set.

### 4.3 Undo / redo (D-032)

The backend snapshots the document before every command that changes it (100
steps; opening or creating a document clears them). `history.begin` /
`history.end` make a gesture — drag, click construction, deleting or moving a
selection — one step; a gesture with no net change leaves none. Camera, edit
context and id counters are not undone, ids are never reissued, and a script's
declarations survive while its source is unchanged. Changes made by scripts
(`model.*`) are not steps of their own. After a step every remaining script
re-runs; removed ones stop.

The selection (entities and objects) is owned by the backend; the UI updates its
snapshot at once and sends `selection.set`.

### 4.1 Icon sheet

- One bundled **SVG sprite sheet** (`ui/assets/icons.svg`, `<symbol id=…>`
  per icon, ~24px grid, single source of truth); a tiny `Icon` component
  references entries by name.
- Every toolbar / inspector / palette button declares `icon: "<name>"` — no
  text-only buttons; icons get tooltips + optional labels.
- Command entries in the registry (§8.1) carry the icon name, so button,
  command panel and MCP-derived listings all render the same icon.

## 5. Script host (Bun sidecar)

- Distribution: the host is a small TS program compiled with
  `bun build --compile` into a **standalone binary** shipped as a Tauri
  sidecar — no Bun runtime required on the user's machine.
- Lifecycle: backend spawns **one host process per open document**; host boots
  one Bun `Worker` per script class. `onCreate` at placement, `onUpdate` on
  data change, body/prototype semantics as in v1.
- **Hooks return drawables, they do not paint directly.** `onCreate`/`onUpdate`
  return a drawable value (`Drawable | Drawable[]`, or `{ draw, ui }` when they
  also update the panel); the host ships it as a `DrawListFrame`. Consequences:
  - **content-change detection**: the host diffs the returned drawable against
    the previous frame (structural, not by-reference) → identical output skips
    repaint and marks the entity clean; changes drive dirty flags, `.fcx`
    snapshotting, and export refreshes;
  - the draw surface stays a pure function of instance data — testable
    headless (`firecanvas run` can execute a script and dump its drawable);
  - the imperative `canvas.*` builders remain available as a convenience
    (`canvas.rect(...)` *returns* a `Drawable`; hooks return what they built
    or `canvas.done()`), but nothing renders until a hook returns.
- RPC: JSON lines over stdio, serde-typed both ends:
  `RunScript`, `DrawListFrame`, `UiFrame`, `HostCall` (http/fs/db bridged,
  below), `TimerFire`, `UiEvent`, `Error`, `Shutdown`.
- Timers: `setInterval`/`setTimeout` available inside workers → **script
  authors schedule their own refreshes** (polling a DB, hitting an HTTP feed…).
  No scheduler in the host; timeout/interrupt budget per worker tick
  (as in v1's interrupt handler) kills runaway loops.
- Host-bridged capabilities (implemented in Rust, callable from scripts):
  - `http.fetch(url, init)` — Rust-side client so requests are logged and
    capability-gated; workers do not get raw network.
  - `db.query(connection, sql, params)` / `db.exec(...)` — proxied to
    `firecanvas-db` (§7). Connection access is granted per-script at connect
    time (capability prompt), Excel-macro trust model: user-authored scripts,
    user-granted capabilities.
  - `fs.*` — restricted to configured workspace roots; paths jailed.
- `canvas.*` API: same shape as v1 (`line/rect/circle/path/text/clear`), plus
  `graph` (§6) — reframed as **builders that return `Drawable` nodes** (see
  lifecycle above); the backend receives the returned frame and hands it to
  the front-end for painting anchored to the instance.
- **Component templates / stub filling**: `component.create(templateId)`
  (also a registry command, §8.1) scaffolds a scripted entity with a **fully
  stubbed script** — every supported hook present, commented (`// called
  whenever …`), with sample code where it teaches and *marked mandatory code*
  where the script will not work without it. Built-in templates: `blank`,
  `chart`, `table`, `kpi-card`, `data-panel` (db-backed). Templates live in
  `script-runtime/templates/*.ts`, are user-inspectable, and double as
  runnable documentation; user-defined templates can be added to the gallery.
- Failure handling: exceptions → per-entity error badge in the UI; worker
  crash → process survives, entity marked failed; script never takes down the
  app.

### 5.1 Component UI hooks (`onUiInit` / `onUiChanged`)

A scripted object may render **two surfaces**: its standard draw surface (the
`DrawList` anchored to the entity) and an **additional component-owned UI
panel** (PowerBI-visual-style: filter controls, dropdowns, mini-forms…).

- `onUiInit(args)` → fires once when the component's UI panel first mounts;
  returns the initial UI tree.
- `onUiChanged(args)` → fires whenever a control in that panel changes
  (`args.changed = { key, value }`, full `args.ui` state also provided);
  returns a fresh UI tree and/or a drawable update.
- **UI panels are authored in JSX, against the app's own component library**
  (D-014). Bun transpiles JSX natively, so the script host ships a custom JSX
  runtime (`firecanvas/jsx-runtime`, configured via `jsxImportSource` in
  `bunfig.toml`). JSX compiles to a **serialized element tree**
  (`UiNode { type, props, children }`) — scripts never touch the DOM, and the
  host diffs returned trees for change detection like drawables:

```tsx
onUiInit(args) {
  return <panel>
    <select key="region" label="Region" options={args.data.regions} />
    <slider key="threshold" min={0} max={100} value={40} />
    <button key="refresh" label="Refresh" icon="refresh" />
  </panel>;
}
```

- **ComponentRegistry (webview)**: `type` names are resolved by the webview's
  renderer (`ui/src/uirender`) against a registry mapping names → the app's
  **actual React components** — the same ones the application UI uses,
  including privileged ones such as `editor` (the Monaco code editor),
  `chart`, `table`. The built-in `UiTree` kinds (`panel`, `select`,
  `slider`, `button`, …) are simply the first registry entries; adding a
  component to the registry automatically makes it scriptable.
- **Boundary safety**: every registry entry declares a props schema
  (JSON Schema, like command args); serialized props are validated before a
  real component mounts, unknown `type` names are rejected, and only whitelisted
  components are exposed. Events flow back as `UiEvent { key, component, value }`.
- **We provide the renderer**: `ui/src/uirender` reconciles `UiNode` trees to
  real React components (one built-in stylesheet, themable) — this is the
  "canvas renderer for those components"; HTML export uses the same renderer
  for static snapshots.
- The webview renders `UiTree` in a per-component panel (inspector section /
  floating panel per entity); control events travel UI → backend → RPC
  `UiEvent` → worker → `onUiChanged`.
- Panel placement modes: `inspector` (default), `overlay` (anchored to the
  entity on canvas), `modal` — declared by the script.
- The UI panel is part of the component's state and persisted with `.fcx`
  (control values, not the tree — the tree is re-derived from the script).

### 5.2 Model access (`model` — query + punctual mutations)

Scripted objects can read the app model (the open document) and make
**punctual changes** to *other* entities (D-018). Examples: a table component
querying nearby shapes; a dimension-annotation object tracking two endpoints;
an aggregate object recomputing when inputs move.

Script-side API (all async — every call round-trips to the backend over the
RPC bridge):

```ts
model.get(id): Promise<EntityView | null>
model.query({ kind?, within?: Rect, contains?: [x,y], limit? }): Promise<EntityView[]>
model.selection(): Promise<EntityId[]>
model.update(id, patch: Partial<EntityView>): Promise<void>   // geometry/style/data only
model.create(kind, anchor, size?, style?, data?): Promise<EntityId>
model.delete(id): Promise<void>
```

- `EntityView = { id, kind, anchor, size, rotation, style, data }` — the
  projection of a core `Entity`; `update` patches accept the same shape
  partially (`anchor`, `size`, `rotation`, `style`, `data`; never `kind`).
- `model.update/create/delete` may target **any** entity; a script mutating
  itself is unnecessary (it already receives its data in `onUpdate`).
- Wire shape: a `HostCall { type: "model", op, payload }` to the backend;
  results come back as `HostCallResult`. The backend executes against the
  open `Document` through the same ops layer as registry commands, emits
  `document-changed` with a **change origin** tag.
- **Re-entrancy guard (binding):** a mutation caused by worker W during tick
  N does **not** re-dispatch `onUpdate` to W within the same tick; cross-worker
  cascades are allowed but capped at depth 3, after which the host stops the
  cascade and reports it to the entity error badge (prevents script ping-pong).
- Capability model: reads are granted by default; mutations pass through the
  backend ops layer (validated, journalled like any other document change —
  the future undo stack covers them).
- `model.*` is **not** in the command registry: it is a script-bridge
  capability, deliberately separate from UI-agnostic commands (§8.1).

### 5.3 Object prototypes & hotspots (M14, D-019)

> **M16 note (§5.4, D-025):** the flat instance model below is superseded by
> the instance tree / in-place editing / hotspot operators of §5.4. The
> `Prototype` fields, dual-scope property resolution and hotspot
> reference/current semantics described here remain valid.

An **object prototype** is a first-class document citizen bundling a script,
a base drawing, declared properties and hotspot definitions. Instances are
`Scripted` entities referencing a prototype.

```rust
struct Prototype {
    id: PrototypeId, name: String,
    source: String,                       // the script
    drawing: Vec<Entity>,                 // base drawing ("from selection" content),
                                          // rendered beneath the script drawables
    properties: Vec<PrototypeProperty>,   // declared instance-editable parameters
    hotspots: Vec<HotspotDef>,            // prototype-level hotspot definitions
}
struct PrototypeProperty {
    key: String, label: String,
    kind: PropKind,                       // number | text | boolean | color | enum(options)
    default: serde_json::Value,
    scope: PropertyScope,                 // Instance | Prototype
}
struct HotspotDef {
    key: String, label: String,
    reference: [f32; 2],                  // reference point, prototype-local coords
    mode: HotspotMode,                    // Instance (per-instance current point) | Prototype (shared)
}
// Entity (Scripted) gains:
struct PrototypeRef {
    prototype: PrototypeId,
    property_values: HashMap<String, serde_json::Value>,  // Instance-scope values
    hotspot_current: HashMap<String, [f32; 2]>,           // Instance-mode current points
}
```

**Prototype-level property changes** (scope = Prototype) update the
prototype's `default` and propagate to every instance → each instance gets
`onUpdate`. **Instance-level** changes write the instance's
`property_values` and update only that instance.

**Hotspots**: a hotspot has a **reference point** (prototype-local; movable
only in the prototype editor) and a **current point** — memorized per
instance (`mode: Instance`, draggable on canvas when the instance is
selected, persisted in `hotspot_current`) or shared by all instances
(`mode: Prototype`). Scripts receive hotspot positions in `args.hotspots`
(reference + current, instance-resolved) and a hotspot move triggers
`onUpdate` (`args.changed = { hotspot: key }`). Scripts can also move
instance hotspots programmatically (`model.set_hotspot`, D-022): cross-entity
moves re-dispatch the moved-to instance with the `changed` trigger; moving
one's own hotspot does not re-dispatch (the script already knows). Known
wart (TASKS 14.10): prototype-op mutations currently also trip the generic
`document_changed` broadcast, so affected instances run `onUpdate` twice.

**Script surface additions** (in `args`):
`args.prototype` (name/id), `args.properties` (resolved values:
instance values over prototype defaults), `args.hotspots` (resolved
positions), `args.self.entityId` (already shipped).

**UI:**
- **Prototype browser**: list of existing prototypes (remove / rename / edit
  / instantiate) — dockable panel section.
- **"Prototype from selection" button**: selected entities become the new
  prototype's base drawing (moved out of the document into the prototype),
  replaced by a single instance.
- **Prototype editor**: three panels — **code** (Monaco), **preview** (live
  render of an instance with current property values + hotspots), **drawing
  canvas** (edit the base drawing entities and place/move hotspot reference
  points).
- **Properties panel**: with an instance selected, its prototype's declared
  properties appear as editors (Instance scope edits the instance;
  Prototype scope edits the shared default and propagates).

### 5.4 Instance tree, in-place editing & hotspot operators (M16, D-025)

M16 reworks §5.3 to the Meshcraft prototype/instance model (user direction,
2026-11-28; reference `../meshcraft/docs/rewrite/spec/objects.md`). §5.3's
flat instance list (`Scripted` entities carrying `PrototypeRef`) is
**superseded**: instances become a tree of placement nodes, prototypes compose
hierarchically, and hotspots gain operators. §5.3's *resolution rules*
(dual-scope properties — instance values win over live prototype defaults —
and hotspot reference/current semantics) are **kept** (D-025).

```rust
pub type InstanceId = u64;

/// A placement of a prototype in a parent context (root scene, or another
/// prototype's definition). Instances are NOT entities anymore — they have
/// no entry in `Document.entities`; identity is `InstanceId`.
pub struct InstanceNode {
    pub id: InstanceId,
    pub prototype: PrototypeId,
    /// Placement in the PARENT context's coordinates: origin + basis axes
    /// (columns U,V of the 2×2 linear part). Defaults: [0,0], [1,0], [0,1].
    pub origin: [f32; 2],
    pub axis_u: [f32; 2],
    pub axis_v: [f32; 2],
    /// Instance-scope property values (override defaults — kept from §5.3).
    pub property_values: HashMap<String, serde_json::Value>,
    /// Instance-mode hotspot current points, PROTOTYPE-LOCAL coords (same
    /// convention as the v2 `hotspot_current`).
    pub hotspot_values: HashMap<String, [f32; 2]>,
    // No per-instance child layout in M16: nested placements belong to the
    // prototype definition and are shared by all instances (meshcraft's
    // "share child-layout templates" direction). Per-instance child
    // overrides are future work.
}

pub struct Prototype {
    // …§5.3 fields (id, name, source, drawing, properties, hotspots)…
    /// Nested placements owned by the DEFINITION (shared by all instances).
    pub children: Vec<InstanceNode>,
}

pub struct Document {
    // …
    /// Root-scene placements (replaces `PrototypeRef` entities).
    pub instances: Vec<InstanceNode>,
    pub next_instance_id: u64,
    /// In-place definition editing (M16): `Some(prototype)` while the user
    /// edits that prototype's definition in place.
    pub edit_context: Option<PrototypeId>,
}

pub enum HotspotOperation { Move, Scale, Rotate, Stretch }   // core set (user pick)
pub enum HotspotShape { TriangleUp, Square, Circle, Diamond, TriangleDown }
pub struct HotspotDef {
    pub key: String, label: String,
    pub reference: [f32; 2],        // operator anchor, prototype-local
    pub mode: HotspotMode,          // Instance | Prototype (kept from §5.3)
    pub operation: HotspotOperation,// default Move
    pub shape: HotspotShape,        // default Square
    pub color: [u8; 4],             // RGBA handle color
    pub attached: Vec<EntityId>,    // prototype-drawing entities the operator transforms
}
```

**Resolution.** An instance resolves to transformed prototype content in
world coords: `parent_T * (drawing entities + script drawables + resolved
children + hotspot-operator-transformed attached entities)`, recursively.
Cycles (a prototype placing itself, directly or transitively) are detected
during resolution and surface as an instance error badge — never a hang or
crash. Hotspot operators are **derived, never accumulated**: the instance
stores only `hotspot_values[key] = current`; resolution recomputes the affine
operator from the immutable prototype definition + that value each time
(meshcraft: "repeated motion must not accumulate deformation"). Operator
math (documented simplifications, pivot = bbox center of the attached set):
- `Move`: translate attached by `current − reference`.
- `Scale`: uniform scale about the pivot by `|current−pivot| / |reference−pivot|`.
- `Rotate`: rotate about the pivot by `angle(current−pivot) − angle(reference−pivot)`.
- `Stretch`: translate attached vertices on the `+X` side of `reference` by
  `current − reference` (directional stretch; a direction field may come later).

**Editing isolation.** While `edit_context` is set: entity/instance mutations
through the backend are confined to that prototype's drawing + immediate
child instances; outside content renders faded and is not hit-testable;
Escape first cancels an active tool, then (with Select active) exits the
context; the UI shows a breadcrumb + Close-Object button; the inspector
distinguishes selected instance / edited prototype / root scene.

**Explode.** `prototype.explode { instanceId }` replaces the placement with
its resolved, now-ordinary content in the parent context: base drawing
entities (with transforms + hotspot operator transforms) become ordinary
entities, child instances explode recursively; script drawables are baked to
static ink where shape-preserving, otherwise dropped with a warning in the
result. No "exploded" prototype is created; the result is not re-wrappable.

**Delete prototype.** Unchanged binding (delete all instances, D-022) but now
recursive (placements inside other prototypes too), as one backend op; the UI
shows the meshcraft warning ("all its instances will be deleted") before
confirming. "One undoable transaction" is deferred until the undo stack
exists (still `document.undo` NotImplemented); the delete remains a single
atomic op.

**Wire/commands (§8.1 ids, pinned arg shapes):**
- `prototype.list` → items gain `occurrences` (recursive placement count) and `external: false`.
- `prototype.instantiate {prototypeId, x, y}` → places at root (unchanged id; insert-with-placement-feedback is UI-side: preview follows the pointer, click commits, Escape cancels).
- `prototype.tree` → full root instance tree + per-prototype children (instance inspector / canvas overlay).
- `instance.transform {instanceId, origin?, axisU?, axisV?}`, `instance.delete {instanceId}`,
  `instance.add_child {parentInstanceId | prototypeId (edit context), prototypeId, x, y}`.
- `prototype.edit.enter {prototypeId}` / `prototype.edit.exit` (no args).
- `prototype.explode {instanceId}`.
- `prototype.property.set {instanceId|prototypeId, key, value}` — `instanceId` is now an `InstanceId` (was an entity id).
- `prototype.hotspot.set {instanceId, key, current}` — same change; `model.set_hotspot` (script bridge) keeps its shape, `id` now addressing an instance.
- `document.get` / `document.snapshot` payload gains `instances` (tree) and `editContext`.

**Scripts.** `args.prototype / args.properties / args.hotspots` keep their
§2.12 shapes; `args.hotspots[key]` gains `operation`; `args.id` of an
instance dispatch is the `InstanceId` (string). Re-dispatch triggers
(`changed = {property|hotspot}`) unchanged in meaning; affected set computed
over the tree (a definition edit re-dispatches every placement recursively).

### 5.5 Declared object interface: properties, hotspots, slots, timers (D-028)

An object script declares its interface with injected globals, after
Meshcraft's `$…` forms. **Top level = prototype scope** (one shared value, a
static member); **inside `onCreate` = instance scope** (a field).

| Declaration | Meaning | Read / write in hooks |
|---|---|---|
| `$TEXT/$NUMBER/$CHECKBOX(id, label, default)`, `$COLOR`, `$LIST(id, values, …)` | editable property | `args.properties[id]` |
| `$HOTSPOT([x,y], id, label, shape, color, {operation, anchor})` | draggable graphical input; `anchor` = fraction of `width`/`height` the point is measured from | `args.hotspots[id].current` (object-local) |
| `$INPUT(id, label, default)` | slot fed by a link, else set by hand | `args.inputs[id]` |
| `$OUTPUT(id, label, default)` | slot offered to links | assign `args.outputs[id]` |
| `$REFRESH(ms)` | periodic `onUpdate` | — |
| `$CONSTRUCTION(base, …hotspotIds)` | clicks that place a new instance: `point`, `box`, `segment` or `circle`, then one per hotspot | — |

Flow: the host sends `declarations` after `onCreate` (PROTOCOL §2.13); the
backend merges them into the prototype (`prototypes/interface.rs`). Declared
entries follow the script, except a default the user edited, which is kept
while it still fits. Hand-added entries (editor tables) are kept and are
overridden when the script declares the same id.

**Series of slots** (D-065): `$INPUT`/`$OUTPUT(id, label, default, { each:
"count", level: true })`. With `each`, the declared slot is the first of a
series and every instance has as many as its number property of that name says
(`Document::slots_of`, `series_key` in core; `ui/src/canvas/slots.ts`): `id`,
`id2`, `id3`, …, or letters when `id` is `a` or ends in `_a`. A linked member
beyond the count stays until unlinked, so lowering a count drops no link. A
count below 1 or not a number is 1; above 10 000 it is 10 000 (a guard against a
frozen app). The prototype stores only the first. Properties panels list the
first 64; ports are painted only in view. `level` marks a toggle input (see Run
controls).

**Links** (`Document.links`, saved in `.fcx`) join an output to an input. An
input has one source; a static input has one source for the whole prototype.
Outputs are runtime state. When a reported output changes an input value, the
target re-runs with `args.changed = {slot}`; unchanged values stop the chain,
and a per-instance limit (60 runs/s) cuts off a cycle that never settles.

Commands: `link.create`, `link.delete`, `prototype.slot.set`,
`instance.configure` (transform + properties + hotspots in one update). A
`Prototype`-mode hotspot dragged on any instance moves the shared point
(`HotspotDef.current`).

**UI.** A shape with `$CONSTRUCTION` is built on the canvas by clicks (or
press-drag-release for the base) with the script drawing live; Escape discards
the unfinished object. Handles redraw the object while dragged. Slot ports sit
on an object's left (inputs) and right (outputs) edges: drag between ports to
link, right-click a link to remove it, or pick the source in Properties. Links
are selected like objects (click, shift-click, window and crossing drags) and
Delete removes the whole selection as one undo step; the link half of the
selection is held by the UI, not the backend (D-069). The
prototype editor has tables for properties, slots and hotspots; entries declared
by the script are read-only there.

An object with no script frame, no static drawing and no nested placements is
given a stand-in (D-067): a snapshot's saved drawing, else a box with its name
and size. Its ports and links are therefore there while the script still waits.

### 5.6 Data access and permissions (D-029)

Hooks get `fetch` (= `args.http.fetch`), `args.fs.readFile/writeFile/list/exists`,
`args.db.query/exec`, `xml.parse` and `JSON`. All but the parsers are host
calls executed by the backend (`src-tauri/src/capabilities/`), off the reader
thread.

| Call | Grant needed | Rules |
|---|---|---|
| `http` | `host:port` | http/https only; every redirect hop is checked; credentials headers stay with the first host; 10 MB, 20 s |
| `fs` | folder, read and write separately | judged on the real path (symlinks followed); relative to the document's folder; files ≤ 10 MB; text, or base64 for binary files (`http.fetch` takes `encoding: "base64"` too) |
| `table` | `read`: the folder, as `fs` read; `parse`: none | see 5.6.1; files ≤ 10 MB |
| `db` | connection, as defined now; none for a database kept in the document (7.1) | definitions live in `Document.connections` without secrets (`env:` / `file:` references); editing one asks again |

A refused call fails with `permission required: …` and appears in the
Permissions bar. Grants are stored in the app configuration directory keyed by
document path (never in the `.fcx`); allowing or revoking restarts the script
host. **Limit:** this gates the injected APIs only. The Bun script process is
not sandboxed, so a hostile script can reach Bun's own file and process APIs.

Built-ins: sources **Web data**, **File data**, **Database query** (output
`data`, with a dotted-path selection and a refresh interval) and widgets
**Line**, **Pie**, **Bar chart**, **Gauge**, **Stat card**,
**Value display**, fed through slot links.

#### 5.6.1 Tables (D-040)

A **table** on a link is a list of row objects; keys are the column names, in
order (`serde_json` with `preserve_order`).

- `args.table.read(path, options)` / `parse(data, options)`
  (`capabilities/table.rs`): CSV, TSV, xlsx, xls, ods and HTML tables to
  `{columns, rows, format, sheet, sheets, truncated}`. The format is told from
  the content (and the file extension). `parse` takes text, base64, a `data:`
  URL, `{base64}` or bytes. Options: `format`, `sheet` (name or number),
  `header`, `delimiter` (guessed from the first line). Limits: 10 000 rows, 256
  columns (`truncated`). CSV and HTML cells become numbers, booleans or empty
  (`null`); codes with leading zeros and numbers over 15 digits stay text.
  Spreadsheet dates become `YYYY-MM-DD[ HH:MM:SS]`; formulas give their stored
  result. HTML spans fill one place and leave the others empty.
- `args.table.rows / columns / select / filter / join`
  (`script-runtime/src/table.ts`), plain functions:
  - select, one per line: `*`, `name`, `name as Title`, `-name`;
  - filter, one condition per line, all or any: `= != < <= > >=`, `contains`,
    `not contains`, `starts with`, `ends with`, `in`, `not in`, `matches`,
    `is empty`, `is not empty`; numbers compare as numbers, text ignores case;
  - join `inner | left | right | full | semi | anti` on `left = right` pairs;
    keys compare exactly (trimmed), empty keys match nothing, clashing right
    columns become `right.name`, at most 100 000 rows.

**Writing (D-060).** `args.table.upsert(path, records, options)`
(`capabilities/table/write.rs`): CSV and TSV in UTF-8 only; xlsx, xls, ods and
HTML are refused (the readers give values only, a rewrite would lose
formatting, formulas and other sheets). Needs read and write grants of the
folder; the file must exist and have its header line. `options.key` names the
primary key columns: a record updates the row with the same key, in the
supplied columns only (`null` empties a cell), else it is added; without a key
it is added. Nothing is written when two rows share a key, a record lacks a key
value or names an unknown column, or nothing differs. Untouched rows keep their
bytes, as do BOM, line ends and delimiter; the result is parsed again before it
replaces the file through a temporary file and rename (permissions kept; hard
links and ownership are not). Numbers and booleans compare by value, text
exactly; rows with an empty key part match nothing. Values are written as
given, so text beginning with `=` is a formula to a spreadsheet program.

**Table file** has an input `records` (an object or a list) and a property
`key` (`$REFERENCE(.., "column")`: names separated by commas, ticked from a
dropdown of the headers). It keeps in the object's memory (in the document) a
fingerprint of what it last wrote for this file: the same value arriving again,
also after reopening, is not written, so a value equal to the previous one is
written once. A value that could not be written is retried (permission: every
3 s, else every refresh) until a newer value replaces it. The memory persists
with the document: if the document is closed without saving after a write,
the value can be written again. Copies of the prototype already in a document
keep their old source and have no input.

**Shapes (D-061).** **Table file** puts out `rows` (row objects, unchanged),
`json` (the same array of objects, keyed by header, numbers and booleans
typed), `lists` (each row an array in column order, empty cells `null`, all of
the same length, no header row) and `headers` (the column names; without a
header row, `column N`). **CSV to JSON** (`csv-json`) turns linked or typed CSV
text into `json`, `lists` and `headers` (properties: header row, delimiter).
JavaScript puts integer-like keys such as `2024` first in an object; `lists`
and `headers` keep the table's order. Each output is kept in the document up to
1 MB (D-051), so a large table is stored more than once. Four outputs and one
input: the four-port limit of #108 belongs to the boxes with a count property,
not to slots in general. Copies of **Table file** already in a document keep
their old interface.

**JSON to table (D-062, #144).** `json-table` turns the JSON on its input (or
typed as `content`) into `rows` (row objects in column order; the shape Table
file's `records` input and the **Table** viewer take), `csv` (text with a
header line) and `headers`. Properties: `rows` (path of the items that become
rows; empty is the top; `orders[].lines` gathers nested lists), `columns` (one
`title = path` per line, empty: every property) and `delimiter`. Paths:
`a.b`, `a[0]`, `a[]`, `["a.b"]`, `.` (the row itself), `$.x` (from the top).
A missing path gives `null` and is named on the box and in the editor; 10,000
rows at most. All of it is in `script-runtime/src/jsonpath.ts`, injected as
`args.json` by the script host and the web app engine, and used by the
editor's preview. **Pick from the JSON…** (Properties, app only;
`ui/src/components/json/`) shows what arrives as a tree: click a value to add
a column, choose the rows list, rename, reorder, edit paths. In an exported
web app the box computes and the two properties are edited as text.

**JSON composer and wrapper (D-063, #146).** Both are **Data** built-ins with
one `json` output, computing in `jsonpath.ts` (`compose`, `wrap`).
**JSON composer** (`json-compose`) has inputs `a` to `h` and a `places`
property, one `target = input[.path]` per line (`customer.name = a`,
`items[] = b`, `. = c` merges into the top); empty: every linked input under its
letter. Lines whose input says nothing are left out and named; two lines for
one place are an error; list positions go to 10,000. Eight ports are fixed
(the four of #108 is a property of its count boxes, not of slots).
**JSON wrapper** (`json-wrap`) has input `in` and a `template`: valid JSON in
which the strings `"{{input}}"` / `"{{input.path}}"` are replaced, at least
one required. A wrong template shows its reason and gives `null`. Their
editors (app only) share the tree of the mapper; the web app computes both and
edits the properties as text.
**Make record** (`make-record`, D-070) pairs inputs `keys` and `values` (lists)
into the output `record`, as far as the shorter one.

Built-ins (ribbon tab **Tables**): **Table file**, **Table from content**,
**CSV to JSON**, **Table** (viewer: column choice, first row), **Select
columns**, **Filter rows**, **Join tables** (without a choice it joins on the
first shared column). Each shows its result; a mistake shows on the box.

### 5.7 Editor language support

`script-runtime/firecanvas.d.ts` is the single declaration of the injected API.
The UI loads it into Monaco's TypeScript worker (bundled, offline), giving
completion (Ctrl+Space / Ctrl+Enter), argument hints, hover help and type
diagnostics. Hooks get completion on their argument when it is typed
`args: HookArgs` (built-ins and templates are). Bun ships no TypeScript language
server, so the editor's own service is used. `ui/tests/dts.test.ts` fails when
an injected name is missing from the declarations.

## 6. Graphing API

Script-side module (runs in the worker, no backend involvement):

```ts
graph.line(series, { xKey, yKey, axes, legend })
graph.bar(series, { xKey, yKeys, stacked, axes })
graph.pie(values, { labelKey, valueKey })
graph.scatter(points, { xKey, yKey, sizeKey? })
```

Each call desugars into `canvas.*` primitives (axes ticks, gridlines, labels,
marks) → plain `DrawList`. Implementation lives in `script-runtime/graph.ts`,
so any future engine renders charts identically.

## 7. Database connectors (`crates/firecanvas-db`)

Driver mapping (Rust, one call-site API regardless of engine):

| Driver | Crate | Note |
|---|---|---|
| Postgres | `sqlx` | |
| MySQL / MariaDB | `sqlx` | mysql protocol covers both |
| SQLite | `sqlx` | local file paths |
| MSSQL | `tiberius` | sqlx dropped MSSQL; tiberius is maintained |
| Oracle | `oracle` crate | requires OCI client libs at build/runtime; heaviest dependency — schedule last |
| H2 | via **PostgreSQL wire protocol** (H2 server mode) | Java DB, no Rust driver; PG-compat mode only; document limitations |

Registry: connections stored by name in the document; credentials resolved
through the OS keyring at query time. API returns columnar JSON
(`{ columns, rows }`).

### 7.1 Databases kept in the document (D-068, #141)

**Format.** `Document.databases: [{name, image}]`; `image` is a standard SQLite
database file in base64, empty until first written. The field is absent when
there are none, so other documents are unchanged; the document version stays 3.
**Older versions** open the file and ignore the field: boxes naming the database
report no such connection, and saving there **removes the databases**.
**Limits:** 4 MiB per database (about 5.4 MiB each in the file), 4 per document.
Names are unique across databases and connections.

**Running.** `db.query` / `db.exec` look for a connection of that name first,
then a document database. `firecanvas-db::embedded` (rusqlite on the bundled
SQLite sqlx uses) loads the image into memory, runs **one** statement
(placeholders `?`) and serializes it; no file is read or written. Calls are
taken one at a time. A failed statement changes nothing. A changed image goes
back into the document unless it was replaced meanwhile.

**Permissions.** No grant is asked or given. Blocked: `ATTACH`, `DETACH`,
`VACUUM`, `load_extension`, transactions left open, and every `PRAGMA` except
those that read the schema (`table_info`, `table_list`, `index_list`, ...). The
image is untrusted input (defensive mode, `trusted_schema` off). A statement
has 10 s, 10 000 result rows and 4 MiB of result. This limits `db`, not the
script process (5.6).

**Saving and undo.** A write marks the document unsaved and reaches the file
only with the next save; closing without saving loses it. Save As and copies of
the file carry the data. Writes are not undo steps and undo keeps the current
data; creating and deleting a database are steps, and undoing a deletion brings
the data back (a history step holds data only for a database removed after it).
Scripts that run again (after undo, on opening, on a timer) repeat their
statements.

**Elsewhere.** The window and the headless / MCP document view get names and
sizes, never images. Exported web apps contain no database and `db` calls
fail there as not available. Image and PDF exports show what objects drew, so
they can show data from a database. Commands: `database.create`,
`database.delete`. UI: Data access, also reached by "Add new…" in the
connection list (D-058), which states that whoever gets the file gets the data.

## 8. Backend command surface (Tauri)

`document.open/save`, `entity.*` CRUD,
`selection.set/duplicate/bring_to_front/send_to_back`,
`prototype.create`, `prototype.library.list/import`, `script.run/stop`,
`db.connections.*`, `db.query`, `http.fetch` (script-bridge internal), `fs.*`
(jailed), `windows.list` (screenshot sources), `capture.*`, `export.*`.

**Command panel and shortcuts (M13).** Ctrl+Shift+P searches the application's
actions (and argument-free registry commands) fuzzily; its second tab rebinds
any entry of the single keybinding table (`ui/src/keybindings.ts`), kept per
user in the webview's storage, refusing a combination already in use.

**Canvas behaviour.** A selected object's hotspots each show their *reference
point* (ring with cross hairs, dashed line to the handle). Pan and zoom belong
to the canvas; the snapshot mirrors them (`ui/src/canvas/camera.ts`), so an
older snapshot never moves the view. The drawing surface is kept in main memory
and rebuilt when the window regains focus. Frames are drawn off screen and
copied in one go, and the canvas repaints only when what it shows changes (a
timer animates selection outlines while there are any).

**Script editor.** Monaco completes from `firecanvas.d.ts` plus declarations
generated from the open object's interface (`ui/src/uirender/scriptTypes.ts`);
F12 peeks API declarations.

**Script errors.** A script is imported as written (a `.tsx` file whose first
line also carries the JSX pragma), so error positions are source positions. A
failing object shows a badge on the canvas; the prototype editor marks the line
while the text is still the saved one.

**Unsaved changes.** The history marks the document as changed (commands, undo,
script writes; not the camera). New and Open ask first, and so does closing the
window or quitting. The title shows `•`. Headless runs do not ask.

**Strokes and paths.** Lines, ink and Bézier paths are drawn from their
geometry; moving or resizing one (`Entity::set_box`) moves it, and loading a
file refits the box to it. A `Path` entity's `data` is
`{nodes: [{p, in?, out?}], closed}` (core `path.rs`, mirrored by
`ui/src/canvas/path.ts`); `entity.create.path` and `entity.update {nodes,
closed}` edit it. The pen tool and node editor are `canvas/usePathTools.ts`.
Exports flatten curves.

**Streams (D-036).** A slot value `{$stream, packets: [[seq, value]]}` is a
stream: `args.emit(output, value)` appends a numbered packet (the last 64 are
kept), `args.receive(input)` returns those not yet seen, in order; reading
`args.inputs` gives the newest value, so ordinary objects work with streams.
The ReactiveX operators are built-ins in the "Stream …" categories (the
ribbon's Streams tab). Operator state lives in the script host and restarts
with it. **Flat map** (`flat-map`) works as
`Array.flatMap` on each packet or value: one list in, one list out, inner lists
spread one level (D-071).

**Snapshot and live objects (D-036).** Scripts are live by default.
`$SNAPSHOT()` makes an object run once: its first drawing and outputs are saved
on the instance (`captured`), shown on open without running it, and replaced
only by `instance.recapture` (or when the script changes). Either way an object
has one run in flight at a time (PROTOCOL).

**AI accounts (D-037).** `args.ai.complete({prompt, system, account, model})`
is a host call (capability `ai`). Accounts (name, provider `anthropic` /
`openai` / `openai-compatible`, address, key) live in
`<config>/firecanvas/ai-accounts.json`, mode 0600, managed by `ai.account.*`
and never sent to the interface, a script or a document. A document needs the
user's grant per account and address; requests do not follow redirects, need
HTTPS except to this computer, and are limited to 30 a minute. Anthropic
requests use the Messages API (default `claude-opus-5-5`, server-side
fallbacks where supported); the others use chat completions and require a model.
The **AI agent** built-in sends each input with its task and emits the reply.
Because scripts are unsandboxed, one can still read the account file directly.

**Mail accounts (D-038).** `args.mail.search(filter)` (capability `mail`) reads
one IMAP folder over TLS through an account kept like the AI ones
(`mail-accounts.json`, `mail.account.*`). Read only: `EXAMINE` and
`BODY.PEEK`; at most 50 messages, 256 KiB fetched and 4000 characters of text
each; filter strings travel as IMAP literals. Plain connections only to a
server on this computer. A document needs the user's grant per account and
server. The **Email** built-in polls and emits the whole set when it changes.
IMAP accounts sign in with a password; Google and Microsoft accounts with OAuth (D-047).

**Multi-line properties.** `$TEXTAREA(id, label, default)` declares a
`multiline` property, edited in a text area (Enter adds a line; leaving it or
Ctrl+Enter saves). The samples take one entry per line (`;` still works).

**Location properties (D-041).** `$LOCATION(id, label, default)` declares a
property whose value is `{name, lat, lon}` or `null`. Its editor shows the place
and a map dialog (`ui/src/components/LocationPicker.tsx`, projection in
`ui/src/map/mercator.ts`): pan, zoom, click, search on Enter. The window
commands `map_tile`, `map_search` and `map_reverse` (`src-tauri/src/map.rs`,
not in the registry, so not offered to the CLI or MCP) call OpenStreetMap under
its usage policies: a User-Agent naming FireCanvas, tiles cached a week with
revalidation and only for the view shown, searches at most one a second, only
on request, with answers remembered. `map.json` in the settings folder
(`{"tiles": "…{z}/{x}/{y}…", "search": "…"}`) switches services without a
release. The **Location** built-in (Inputs) outputs `location`.

**Reference properties (D-058).** A `text` property may carry
`reference: "apikey" | "ai-account" | "mail-account" | "db-connection"`
(`PrototypeProperty.reference`; scripts declare it with
`$REFERENCE(id, target, label, default)`, the prototype editor with the four
extra types). The value is still the entry's name. Its editor
(`ui/src/components/ReferenceProp.tsx`, logic in `reference.ts`) is a
searchable list of names with one non-secret detail (host, provider, address,
driver), `(none)` and **Add new…**, which opens the matching dialog and selects
the entry that appeared. Arrows, Enter, Escape. A stored name with no entry
stays and is marked missing. Library copies saved earlier declare plain text;
the UI recognizes the library's four former key and label pairs and shows the
same list, without changing the document.

**Path properties (D-059).** The same `reference` field with `"file"`,
`"folder"` or `"save-file"`, plus `extensions` for the picker's filter;
declared with `$PATH(id, target, label, extensions, default)` or in the
prototype editor. The editor (`PathProp.tsx`, logic in `paths.ts`) is a text
field, still editable by hand, with **Browse…** (system dialog,
`tauri-plugin-dialog`). The picked path is stored as returned (absolute).
**File data** and **Table file** declare their file; copies saved earlier are
recognized by their former key and label. Data access has Browse for the
SQLite file and for the password file (`file:` + path). Picking grants nothing:
`fs`, `table` and `db` ask exactly as before. In the exported web app a `file`
property also has the browser's file chooser (the chosen file is used under its
name); folders and save paths stay text.

**Buttons, memory, schedules and search (D-042).** `$BUTTON(id, label)` is a
property drawn as a button; its value is when it was last pressed (ms).
`args.memory.load()/save(value)` (capability `memory`,
`capabilities/memory.rs`) keeps up to 1 MB per object in the instance
(`InstanceNode.memory`, saved in the `.fcx`, marks the document unsaved, not
rolled back by undo). The **AI agent** keeps its last answer there (input
fingerprint, time, button press): reopening re-emits it without a request.
`every` days > 0 asks only when there is no answer, the answer is that old, or
**Run now** is pressed; a changed input is reported on the box. With `every` 0
each new input is asked, except the already answered one after reopening. A
failed scheduled request waits an hour; a missing permission or account retries
(nothing was sent). Schedules run only while the document is open.
`ai.complete({search: true})` adds Anthropic's `web_search` server tool (at
most 8 searches; `pause_turn` continued up to 5 times; text after the last
search, followed by the cited pages); other providers refuse it. **Text panel**
(Dashboard) shows long text, wrapped, growing with it.

**Home samples** now include *Healthy family menu* (Location → family request →
weekly agent → panel; menu + location → shopping agent with search → panel) and
*Weekend ideas* (`ui/src/samples/requests.ts`). Request objects output nothing
until they know enough.

**API keys and fuel prices (D-043).** The user stores a key with its host and
header (`capabilities/keys.rs`, `api-keys.json`, 0600; `apikey.*` commands,
refused over MCP; Data ▸ API keys). `fetch(url, {apiKey: name})` has the
backend add the header to requests to that host only (HTTPS, or this
computer), after the usual network grant and a grant for the key; a script's
own header of that name is dropped and the key never reaches the script. The
**Fuel prices** built-in asks Google Places (New) `searchNearby` for up to 20
stations around a linked location (every N hours while open, on **Look now**,
or when the settings change), outputs one-currency rows cheapest first and
shows "Google Maps". It saves nothing in the document, as the provider's terms
require, so there is no price history. The **Table** and **Bar chart** take a
source note; the bar chart also names bars from a field (lying bars) and can
mark the median. Sample: *Fuel prices near you*.

**Line editing.** A selected line has two round handles, on its start and end
points (`ui/src/canvas/lineEnds.ts`); dragging one commits `entity.update
{points, rotation_deg: 0}`. It has no box or rotate handles.

**Compact tables.** The Table viewer's `wrap` property shows whole cells: rows
and the card grow. The family menu sample asks its agent for JSON, which a
*Menu reader* object turns into a menu table (a row per day) and a table of
daily needs per person.

**Sending mail and calendars (D-046).** `args.mail.send({account, to, subject,
text, attachments})` (`capabilities/send.rs`, `lettre` over rustls): the
account's SMTP server (default `smtp.` for an `imap.` host, port 465; other
ports require STARTTLS; unencrypted only to this computer), sender = the
account's address or user. A grant names the account, server and sorted
recipients, so new recipients ask again. At most 10 recipients, 500 KB text,
five attachments of 2 MB, 20 messages an hour. `args.calendar.ics(events)`
(`script-runtime/src/calendar.ts`) writes an iCalendar file with local times and
per-slot identities. The **Send email** built-in sends on **Send now**, or by
itself when its content changed and `auto` is on (off at first), attaching
linked events as `.ics`; what it sent is remembered. The family menu sample
adds a *Menu calendar* object (meal times; the week starts the Monday on or
after the day the menu arrived) and two send boxes.

**Signed-in mail accounts (D-047).** A mail account is `imap`, `google` or
`microsoft`. The last two keep the user's own client registration;
`mail.account.signin` returns the provider's address (opened by the window
command `open_sign_in`, which opens only those two hosts) and waits up to five
minutes on a loopback port (`127.0.0.1` for Google, `localhost` for
Microsoft) for a code with the right `state`; the code is exchanged with PKCE
(`capabilities/oauth.rs`). The refresh token is kept in `mail-accounts.json`,
access tokens in memory. `capabilities/cloud_mail.rs` serves `mail.search` and
`mail.send` through the Gmail API (`gmail.readonly`, `gmail.send`) or Microsoft
Graph (`Mail.Read`, `Mail.Send`); no redirects are followed. With text filters
Graph searches, and unread/age are applied to the first 50 results. The same
Email and Send email boxes use every kind of account, with the same grants.
Google Maps keeps its API key (OAuth there needs a far broader permission).

**Window pictures (D-048, M11 in part).** Window commands
`capture_windows`, `capture_thumbnail`, `capture_window`, `capture_system`
(`src-tauri/src/capture/`), not in the registry, so closed to the CLI, MCP and
scripts. X11: `_NET_CLIENT_LIST`, contents taken through the composite
extension (covered windows included), else the screen area. Wayland: only
X11 windows are listed; the xdg-desktop-portal screenshot dialog does the
rest. Windows and macOS: `xcap`. The own window is left out. The registry
command `capture.insert {name, b64, x, y}` puts a PNG (at most 18 MB) on the
canvas as a `Screenshot` entity, at most 800 wide, keeping all pixels. Area
capture (rectangle, circle, freeform) is not built (#50).

**Exported web apps (D-049).** *Web app* writes one HTML file:
the drawing, root and nested objects, prototypes and links as JSON (no
database connections; saved results and property values included), and an
engine bundled from `ui/src/webapp/` (`bun run webapp`, TypeScript
transpiled in the browser by sucrase) that reuses the canvas renderer and the
runtime's declaration, stream, canvas, graph, calendar and table code. The page
runs objects, follows links, edits properties and inputs, drags handles, keeps
changes and memory in browser storage, and reads CSV/HTML tables. Web requests
obey the browser's rules; AI and service keys are typed by the visitor (kept
for the tab, or the browser if chosen), sent only to their host after a
confirmation. Not available: file writing and folder listing, databases,
password mail accounts, scripted entities and component UI. Scripts run in
the page itself without isolation. `webapp.export` writes only `.html` pages
and is closed to MCP.

*Files:* a path a script reads (`fs.readFile`, `fs.exists`, `table.read`) is
listed under *Files* for the visitor to choose a file (10 MB, memory only);
choosing restarts the objects. `sheets.ts` reads xlsx and ods (own zip and XML
reader, `DecompressionStream`, 50 MB unpacked) with the desktop reader's rules;
xls is refused.

*Mail (D-053):* only from `https` or `localhost`. `mail.ts`: Google through
Google Identity Services' token model (script loaded on request, no refresh);
Microsoft through code + PKCE in a popup whose return is passed back over a
`BroadcastChannel`, with refresh. Tokens in memory. `args.mail.search`/`send`
use Gmail and Graph with the desktop limits (10 recipients, 20 an hour, five
attachments; Graph 3 MB, also on the desktop). A confirmation precedes reading
an account and each new recipient set. The object's account name picks the
provider when it names one, else the first signed in.

**Reports (D-050).** `ui/src/report/` builds a report in the window and in
exported web apps. Order: a selection, top to bottom (by y, then x); else
drawings and objects nothing links into, top to bottom, each object followed
depth first along its links (every element once; cycles start at the top),
indented up to four levels. PDF and print: A4 pages (150 dpi) with each
element's title and picture, tall ones continued; PDF wraps the pages as JPEG
(text is not selectable). PNG: the pages in one picture. Markdown: nested
quotes for depth, tables for elements with rows, else their text and an
embedded picture. The window saves through `report.export` (`.pdf`, `.png`,
`.md` whose content matches; closed to MCP); print uses the system dialog.

**Kept results (D-051).** Saving writes each object's latest outputs into
`InstanceNode.cache` (instance outputs up to 1 MB each; not for `$NOCACHE`
objects such as Fuel prices); opening, and restarting after a permission
change, start from them, so downstream objects show data before or without its
source working. An empty result does not replace a kept one until the object has
produced something since opening, or the user changed what it works from
(appearance properties excluded). Undo does not roll results back. Web apps
carry the results and follow the same rule.

**Report objects (D-052).** `args.report.make({format, title, upstream})`
(capability `report`, `capabilities/report.rs`) finds the objects linked into
the caller (with `upstream`, what feeds them) and asks the window
(`report-request` event, `report_answer` command, 60 s) to draw the same report
as the manual one; none linked means the whole drawing but the caller. Without a
window (CLI, MCP) it fails. In web apps the page draws it. The result is a file
value `{name, type, base64}`. The **Report** built-in (Data; four inputs)
remakes it when the linked values settle, or on **Make report**, and outputs
`file`. **Send email** takes files on `files`; attachments may be `base64`
(five, 10 MB together).

### 8.3 Headless: command line and MCP (M13)

`firecanvas commands`, `firecanvas run <id> [--doc f.fcx] [--arg k=v]…
[--save] [--output]` and `firecanvas --mcp [--doc f.fcx]` (JSON-RPC on stdio:
`list_commands`, `run_command`, `get_document`, `get_script_output`) go through
`commands::run_command`, the UI's own path, with scripts running in the usual
host and the user's stored permissions. MCP clients cannot call `permission.*`
or `connection.*` — which is not a security boundary while scripts are
unsandboxed: a client that writes a script can run any code as the user. Raster export needs the window (`pdf` and `html` work
headless). Release builds on Windows have no console: use pipes.

### 8.2 Export (M12)

`document.export {path, image?}`; the extension picks the format. PNG, JPEG and
GIF are painted by the webview's canvas renderer (so they match the screen) and
re-encoded by `firecanvas-core`. PDF (vector, standard Helvetica; characters
outside WinAnsi print as `?`) and HTML (inline SVG with zoom and pan) are built
from the flattened scene in `firecanvas-core/src/export.rs`: entities, object
drawings and the latest script frames with their transforms. Script component
panels are not exported.

### 8.1 Command registry (UI-agnostic actions)

Every action the app can perform is a **registered command**, not a button
handler. The registry lives in the Rust backend (single source of truth):

```rust
struct Command {
    id: String,            // "entity.delete", "export.png", "selection.selectAll"
    title: String,         // human label
    icon: String,          // icon-sheet name (§4.1)
    args: JsonSchema,      // argument schema (serde-schemars)
    category: String,      // grouping in the command panel
}
```

- **Buttons are thin dispatch**: toolbar/menu/inspector buttons declare
  `command: "<id>"` and dispatch `commands.run(id, args)` — no bespoke
  handlers.
- **Command panel** (⌘/Ctrl+Shift+P palette): lists `commands.list` with
  fuzzy search, icons, keybinding hints.
- **Keybindings** are bindings *to command ids* — one table, no parallel
  hot-path logic.
- **MCP**: the app exposes an MCP server (launched with `--mcp`, stdio
  transport) whose tools are derived from the registry: `list_commands`,
  `run_command(id, args)`, plus a small set of rich typed tools (document
  get/patch, selection, screenshot) built on the same commands.
- **Agentic/headless API**: `firecanvas run <id> [--arg value …]` against an
  open document (or `--headless` load-execute-save) uses the same registry —
  so agents driving via MCP and scripts driving via CLI get identical
  semantics and validation (args validated against the command's schema).
- Command handlers live in the backend; document-mutating commands delegate to
  `firecanvas-core` operations, keeping core the headless testable layer.

## 9. Milestones (replaces v1 §6)

1. **M5 — Tauri skeleton & parity**: Tauri app + `ui/` scaffold; reuse
   `firecanvas-core`; pan/zoom canvas, entity creation/editing, inspector
   basics, `.fcx` open/save; improved selection visuals; archive GPUI+QuickJS
   into `legacy/`; icon sheet + command registry wired from day one (all
   buttons dispatch registry commands).
2. **M6 — Bun script host**: sidecar compile + supervision, stdio RPC,
   drawable-returning hooks (`onCreate`/`onUpdate` return drawables; host-side
   diff/change detection), `canvas.*` builders, timers/interrupts, error
   badges; **component UI hooks** — `onUiInit`/`onUiChanged`, JSX runtime
   (`firecanvas/jsx-runtime`) + `UiTree` + webview renderer, `UiEvent`
   round-trip; component templates with commented/mandatory stubs.
3. **M7 — Monaco script editor**: `firecanvas.d.ts` API declarations
   (including `graph`, `db`, UI hooks), highlighting/line numbers, suggestions
   + arg hints, hover docs, goto-def/usages, runtime error markers, TS
   diagnostics.
4. **M8 — capabilities**: `http.fetch` and `fs.*` bridged + permission prompts;
   connection manager UI.
5. **M9 — DB connectors**: sqlite/postgres/mysql/mariadb first (sqlx), then
   mssql (tiberius), then H2 (PG-wire), then Oracle (OCI). `db.query` end-to-end
   in scripts; data-bound demo object (self-scheduled refresh via timers).
6. **M10 — graphing API**: `graph.*` desugar module + demo chart objects.
7. **M11 — window picker & captures**: backend window enumeration + picker
   dialog; rectangular/circular/freeform capture; screenshot embeds.
8. **M12 — exports**: port PNG/JPEG/GIF/PDF/HTML to the new renderer (HTML =
   static DrawList snapshots).
9. **M13 — command panel + automation**: ⌘/Ctrl+Shift+P palette over the
   registry; keybinding table bound to command ids; `--mcp` MCP server
   (`list_commands` / `run_command` / typed document tools); headless
   `firecanvas run <id>` agentic CLI.
10. **M14 — object prototypes & hotspots** (§5.3, D-019): core model
    (Prototype/properties/hotspots + `.fcx` v2), backend commands
    (create-from-selection, browser CRUD, instantiate, scoped property set,
    hotspot set), script `args.properties`/`args.hotspots` + change hooks,
    prototype browser UI, three-panel prototype editor (code/preview/drawing
    canvas), instance properties panel integration, hotspot canvas dragging.
11. **M15 — distribution & stores** (D-023/D-024): script-host packaging
    (bundle resource + user-cache materialization), tag-triggered release
    CI mirroring the ArtCraft Crafting-Apps matrix (Linux x64+arm64
    AppImage/deb/rpm/tar.gz, macOS universal DMG, Windows x64 MSI/NSIS,
    SHA256SUMS), AppStream metainfo (AppGlider visibility), snapcraft.yaml,
    store listing kit (`packaging/store/`).
12. **M16 — Meshcraft-style prototype/instance model** (§5.4, D-025):
    instance tree (`InstanceNode`, root + nested `Prototype.children`,
    `.fcx` v3 + v2 migration), hotspot operators (Move/Scale/Rotate/Stretch,
    shapes, colors, attached geometry, derived non-accumulating transforms),
    in-place definition editing (edit context, selection confinement, faded
    outside, breadcrumb/Escape semantics), explode, prototype browser v2
    (occurrence count, insert-with-placement-feedback, delete warning),
    tree-aware backend commands + script re-dispatch.

## 10. Legacy notes (v1 appendix)

- v1 (GPUI + rquickjs) is complete through milestone 4 (exports); its code
  moves to `legacy/` and stops building in the workspace root. Git history
  preserves everything; nothing is deleted.
- The gpui 0.2.2 / vendored-xattr build quirk applies only to `legacy/`.
- v1 decisions worth keeping: DrawList as the render currency, interrupt-based
  script timeouts, headless-testable core, per-entity error badges.
- v2 additions (2025-11-26, user-confirmed): `onUiInit`/`onUiChanged`
  component-UI hooks, authored in **JSX** via a custom Bun jsx-runtime and
  rendered by our own webview `UiTree` renderer (§5.1); hooks **return**
  drawables/trees (never paint directly) so the host can diff content changes
  (§5); component templates fill in commented/sample/mandatory stubs
  (§5); icon sheet for all buttons (§4.1); UI-agnostic command registry
  serving buttons, command panel, MCP and headless invocation (§8.1).

### Activity indicators

An object that waits on a long-running asynchronous operation shows a small
badge at its top-right corner: a spinning ring once it has waited 200 ms, a
green check for 1.4 s after it finishes, nothing otherwise
(`ui/src/canvas/activity.ts`, shared by the app and the web export). In the app
the backend counts capability calls in flight per script id
(`ScriptFrameState.busy`, sent with `script-frames`); in the web export the
engine's running flag is used.

### Run controls (D-056, D-065)

Two kinds of control sit on boxes: a **momentary push button** for an action
that runs once, and a **latching toggle switch** for an automatic or running
mode. Both are decided and drawn in `ui/src/canvas/runButton.ts`, shared by the
app canvas and the web export.

- **Push button mark**: above the top-right corner of every root box whose
  prototype has a button property `run` (AI agent, Send email, Report, Fuel
  prices). A press sets the property to the time of the press in ms, always above
  the last one (`pressValue`, `prototypes::press_run`); the ring shows at once
  and stays at least 600 ms.
- **Toggle**: beside it, for a boolean property `running` (Interval), `enabled`
  (AI agent) or `auto` (Send email, Report). A click flips the property. Both
  kinds are hidden below 30 % zoom; a click neither selects nor drags.
- **Toggle inputs**: those four boxes have an input of the same name, read by
  level: `true`/`1`/`"true"` on, `false`/`0`/`"false"` off, anything else or
  nothing: the property rules. While fed the toggle is dimmed and a click does
  nothing. A linked level input whose source has said nothing reads `"pending"`
  (off), so that opening a document cannot act before the switch is known.
- **Run input**: the four run boxes have an input `run`. Any change of its value
  (`runSignal` in `library.rs`) is one press; the first value only sets the
  starting point. Merged with the property by `max`.
- **Push button box** (`count` buttons, default 1): outputs `pulse`, `pulse2`,
  … `pulseN` (pushes counted per button) and `down` (true while one is held).
  Properties `press` (time), `which` (button pressed), `down`. The canvas writes
  `which`, then `press`, then `down`. One button is the round one; more are rows.
- **Switches box** (`count`, default 2): outputs `a`, `b`, … `z`, `aa`, …,
  inputs `set_a`, … (level; a fed switch is locked, and says nothing while
  pending). The first four are the properties `a` to `d`; further ones are
  listed in `more`.

### Title-bar Play and Stop, abort (D-057)

Two buttons in the top icon row after undo / redo, thin dispatch to the registry
(`ui/src/canvas/runControl.ts` decides, `ui/src/actions.ts` `run.play` / `run.stop`).
- **Play** runs the selected objects that have a run action (`instance.run_selected`),
  else all (`instance.run_all`); disabled when no object has one; the tooltip says
  which and how many.
- **Stop** is enabled only while some object is busy (the #134 `busy` counts):
  `instance.stop` when a selected object is busy, else `instance.stop_all`.
  Calls already finished and side effects already done (a sent mail) cannot be
  undone; the tooltip says so.
- **Abort** (`Supervisor::abort(ids | None)` in `script/supervisor.rs`): a global and
  a per-script abort counter; a non-model host call remembers them when it starts.
  When its thread finishes and a counter moved, the result is dropped, the script
  gets the error `aborted` (so its `await` settles) and the busy count is not
  decremented again. `abort` zeroes `busy`, bumps `ScriptFrameState.aborted` and
  emits `script-frames`. The calls themselves are not interrupted (no capability
  has a cancel flag), only their result is discarded. A script error `aborted`
  leaves no error badge (`store_error`).
- **Registry**: `instance.stop` (refused with nothing selected) and
  `instance.stop_all`, returning `{ stopped: [ids] }`, also for CLI and MCP.
- **Canvas**: `ActivityTracker.feed` treats a grown `aborted` count as an abort: the
  ring ends, no green check, and a grey square mark fades out in 1.4 s.
- **Run controls left the Objects ribbon group**; "Run selected" / "Run all" stay
  in the left panel (group `run`) and the command panel.

### Zoom and pan painting (D-055)

`syncCamera` keeps the newest camera in a ref and commits it to React state once
per animation frame, so a burst of wheel events costs one render and one paint.
While painting, `setCullView` gives `drawEntity` the viewport; rect, ellipse,
path, line and ink entities outside it (plus a margin for strokes and arrow
heads) are skipped. The export paints with no viewport set, so nothing is cut.
