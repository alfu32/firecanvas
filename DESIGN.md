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
- The toolbar always contains an explicit **select tool** (arrow); it is the
  default tool.
- Ink strokes record the real pointer path (min-distance filtered), not an
  interpolated straight line between press and release.
- Toolbar buttons show **icon + text label** (icon from the sheet, D-008);
  tooltips optional, labels mandatory for tools.
- Side panels (inspector etc.) are **resizable via a working drag handle**
  (shadcn Resizable or equivalent), persisted per session.
- Selection visuals per §4 selection UX (contrast outline, handles, marquee).
- **Canvas surface is always white** (`#ffffff`), independent of the app
  theme; grid/selection colors are tuned for that fixed background.
- **App theme** (dark / light / system) is a user setting cycled in the
  toolbar (`ui/src/theme.ts`, localStorage-persisted, `system` follows the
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

## 8. Backend command surface (Tauri)

`document.open/save`, `entity.*` CRUD, `selection.set`, `script.run/stop`,
`db.connections.*`, `db.query`, `http.fetch` (script-bridge internal), `fs.*`
(jailed), `windows.list` (screenshot sources), `capture.*`, `export.*`.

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
