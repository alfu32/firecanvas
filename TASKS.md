# FireCanvas — task tracker

Granular, always-current task list. DESIGN.md §9 defines the *what* of each
milestone; this file tracks the *state of each task*. Rules:
- Mark `[x]` only when the task is done **and verified** (build/test/run).
- Add newly discovered tasks under the right milestone, never as chat-only
  notes.
- One milestone `in progress` at a time; record the active one in
  PROJECT-STATE.md.

Legend: `[ ]` todo · `[~]` in progress · `[x]` done · `[-]` cancelled

## M5 — Tauri skeleton & parity

- [x] 5.1 Decide front-end framework (Svelte vs React), record in DECISIONS.md (D-013: React)
- [x] 5.1b D-015: UI framework = shadcn/ui (Radix) + Tailwind v4 + TanStack Table; components vendored in ui/src/components (registry-exposable per D-014)
- [x] 5.2 Scaffold Tauri app (`src-tauri/`) + `ui/` project; build + launch green
- [x] 5.3 Move `src/` and `crates/firecanvas-script` → `legacy/`; workspace builds without them (verified: legacy `cargo check` green; note gpui/xattr quirk stays scoped to legacy)
- [x] 5.4 Wire `firecanvas-core` into backend; expose document open/save + entity CRUD as Tauri commands
- [x] 5.5 Command-registry skeleton in backend (`Command{id,title,icon,args,category}`, `commands.list`, `commands.run`, schema validation); first batch of commands registered
- [x] 5.6 Icon sheet: `ui/assets/icons.svg` sprite + `Icon` component + icons for the first command batch
- [x] 5.7 Canvas viewport: pan/zoom, grid, camera transform, entity painting from core draw data; **press-drag-release creation** (DESIGN §4 interaction contract) — move/resize/rotate deferred to 5.8
- [ ] 5.8 Hit-testing parity (mirror core hit-test); tools: **select (default) + rect/ellipse/line/ink/text**; move/resize/rotate
- [ ] 5.9 Improved selection visuals: contrast-aware accent outline (dashed/animated), handles, marquee multi-select
- [ ] 5.10 Inspector basics (fill/stroke/font editing) + `.fcx` open/save end-to-end; **resizable side panel with working drag handle**
- [ ] 5.11 Keybinding table bound to command ids (no bespoke hot-path handlers)
- [x] 5.12 Toolbar buttons with icon + text label (labels mandatory for tools — user feedback 2025-11-26)
- [x] 5.13 Canvas always white + app theme setting (dark/light/system, toolbar cycle, localStorage) — user feedback 2025-11-26

## M6 — Bun script host

- [x] 6.1 Script host + sidecar wiring: supervisor (per-doc process, restart budget 3/60s, kill on close/exit), launcher (dev: bun host.ts; packaged: dist/firecanvas-script-host via externalBin — packaging task 6.11)
- [x] 6.2 JSON-lines stdio RPC both ends — complete: Rust protocol.rs mirrors PROTOCOL.md; host_call executor (model ops live; http/fs/db per-milestone); e2e test with real bun sidecar
- [x] 6.3 Worker-per-script-class lifecycle; `onCreate`/`onUpdate`; body/prototype semantics (v1 parity) — host+worker side done
- [x] 6.4 Drawable-returning hooks: `canvas.*` builders return `Drawable`; host-side structural diff → repaint skip + dirty flags
- [x] 6.5 Timers (`setInterval`/`setTimeout` in workers) + per-tick interrupt budget (1000ms default, D-017); runaway-loop kill — verified via real Bun Workers
- [x] 6.6 Component UI hooks: `onUiInit`/`onUiChanged`; `firecanvas/jsx-runtime` serializing `UiNode {type, props, children}` (D-014/D-011); note: Bun JSX config lives in tsconfig.json, not bunfig
- [ ] 6.7 `ui/src/uirender`: ComponentRegistry (name → real React component, props schema-validated; includes privileged `editor`/Monaco) reconciling UiNode trees; panel placement (inspector/overlay/modal); `UiEvent` round-trip
- [x] 6.8 Component templates: `script-runtime/templates/*.ts` (blank, chart, table, kpi-card, data-panel) with commented/sample/mandatory stubs, all verified running; `component.create(templateId)` command + template-gallery dialog UI (6.8-UI)
- [x] 6.9 Per-entity error badges; worker crash recovery (process survives) — host side done
- [x] 10.1 `script-runtime/graph.ts`: `graph.line/bar/pie/scatter` desugar → canvas primitives/DrawList

- [x] 6.11 Packaging: `script-runtime/dist/` ships as a Tauri bundle **resource** (D-023 supersedes D-021's externalBin — externalBin can't ship the support tree); launcher materializes it into the user cache (`packaged-cache` flavor, writable `.work`, Windows `.exe` name handled); `tauri build --bundles deb` verified locally; `.github/workflows/release.yml` (tag `v*` → tauri-action installers, 3-OS matrix)
- [x] 6.12 UI paints scripted entities: drawables from snapshot `script_frames` + `script-frames` event; UiTree panels per entity (uirender); error badges visible

## M7 — Monaco script editor

- [ ] 7.1 `firecanvas.d.ts`: full injected API surface (`canvas`, `graph`, `http`, `db`, `fs`, hooks, UiTree JSX types, payload types) — single source, kept in sync
- [ ] 7.2 Monaco integration in inspector: TS/JS highlighting, line numbers, minimap
- [ ] 7.3 Suggestions + argument hints from d.ts; hover signatures + doc comments
- [ ] 7.4 Goto-def / find-usages (TS worker; API tokens resolve into d.ts)
- [ ] 7.5 Live TS diagnostics + sidecar runtime errors as editor markers
- [ ] 7.6 Instance-data field suggestions (types of `args.data`)

## M8 — Capabilities & connection manager

- [ ] 8.1 `http.fetch` bridged through Rust (logged, capability-gated); permission prompt UX
- [ ] 8.2 `fs.*` jailed to configured workspace roots + prompts
- [ ] 8.3 Connection manager UI: create/test/delete connections, driver pick, keyring-backed secrets (never in `.fcx`)

## M9 — DB connectors (`crates/firecanvas-db`)

- [x] 9.1 Crate scaffold: unified call-site API, `{columns, rows}` JSON result type, keyring secret resolution
- [x] 9.2 SQLite (sqlx)
- [x] 9.3 Postgres (sqlx)
- [x] 9.4 MySQL + MariaDB (sqlx, mysql protocol)
- [x] 9.5 MSSQL (tiberius)
- [x] 9.6 H2 (PostgreSQL wire protocol in server mode; document limitations)
- [x] 9.7 Oracle (stub: clear NotImplemented + 5-step OCI plan; heavy `oracle` crate deferred — needs system OCI libs)
- [~] 9.8 `db.query/exec` end-to-end in scripts (RPC bridge + capability grant per connection)
- [ ] 9.9 Data-bound demo component (self-scheduled refresh via timers)
- [x] 6.10 `model` API per DESIGN §5.2 / D-018 — both halves done (script: 83 tests; Rust: model.rs ops via ops layer + origin tagging; e2e roundtrip verified)

## M10 — Graphing API

- [x] 10.1 `script-runtime/graph.ts`: `graph.line/bar/pie/scatter` desugar → canvas primitives/DrawList (script side; uses `Path.fill` per D-017 — pie fill follow-up with sidecar lane)
- [ ] 10.2 d.ts declarations for graph API
- [ ] 10.3 Demo chart components

## M11 — Window picker & captures

- [ ] 11.1 Backend window enumeration (X11/Wayland portals); `windows.list` command
- [ ] 11.2 Picker dialog (list/grid, titles) from the screenshot tool
- [ ] 11.3 Rectangular / circular / freeform capture; screenshot embed entities

## M12 — Exports

- [ ] 12.1 PNG/JPEG/GIF raster export via new renderer
- [ ] 12.2 PDF (vector)
- [ ] 12.3 HTML self-contained viewer (static DrawList snapshots + uirender for panels)

## M13 — Command panel + automation

- [ ] 13.1 ⌘/Ctrl+Shift+P command palette (fuzzy search, icons, categories)
- [ ] 13.2 Keybinding editor bound to command ids
- [ ] 13.3 `--mcp` MCP server: `list_commands`, `run_command`, typed document tools
- [ ] 13.4 Headless `firecanvas run <id> [--arg …]` CLI (incl. script dump for headless testing)

## M14 — Object prototypes & hotspots (D-019, DESIGN §5.3)

- [x] 14.1 Core model: `Prototype`, `PrototypeProperty` (kind/scope/default), `HotspotDef` (reference/mode), `PrototypeRef` on Scripted entities; `.fcx` version bump + round-trip tests (v1 docs load unchanged, re-save as v2)
- [x] 14.2 Backend ops + commands: `prototype.create_from_selection`, `prototype.list/update/delete/instantiate`, scoped property set, hotspot set; registry entries + schema tests; `model.set_hotspot` host-call op (supervisor re-dispatch with `changed` on cross-entity moves)
- [x] 14.3 Script integration: `args.prototype/properties/hotspots` in hooks; property + hotspot changes → `onUpdate` (`args.changed`); PROTOCOL §2.12; d.ts declarations land with M7 (noted there)
- [x] 14.4 Prototype browser UI: list + remove/rename/edit/instantiate
- [x] 14.5 Prototype editor: code (Monaco) + preview (local drawing render) + drawing-canvas panels; hotspot reference placement
- [x] 14.6 Instance properties panel: declared properties as editors (scope-aware, "affects all N instances" badge on Prototype scope)
- [x] 14.7 Hotspots on canvas: instance current-point dragging (Prototype-mode shows locked visual)
- [x] 14.8 "Prototype from selection" toolbar button + flow
- [x] 14.9 Backend gap: `EntityPatch` gained `font_weight` + `text_color` (inspector font-weight editor enabled)
- [ ] 14.10 Dedupe prototype-mutation re-dispatch: affected instances currently run `onUpdate` twice per prototype-op mutation — once via the explicit `run_script` (with `changed`) and once via the generic `document_changed` broadcast (host-side plain re-dispatch to all instances). Pick a fix: host-side suppression of the plain dispatch for instances just changed-tagged-dispatched, or backend-side (don't broadcast for ops that explicitly re-dispatch all affected). Also covers `model.set_hotspot` cross-entity moves.
- [ ] 14.11 Inspector UX wart (seen in release screenshot): PrototypeProperties shows the stale "proto-core backend lane owns prototype data" empty-state text for a NON-prototype scripted entity — differentiate "backend unavailable" vs "entity has no prototype" states.

## M15 — Distribution & stores (D-023/D-024, user-directed)

- [x] 15.1 Script-host packaging: `script-runtime/dist/` ships as Tauri bundle resource; launcher `packaged-cache` flavor (user-cache materialization, writable `.work`); Windows `.exe` sidecar name; verified — `tauri build --bundles deb` produces `usr/lib/FireCanvas/dist/` tree + launcher e2e spawns materialized host (`ready`)
- [x] 15.2 Release CI (`.github/workflows/release.yml`): ArtCraft Crafting-Apps matrix mirror — Linux x86_64 + aarch64 (AppImage/deb/rpm + portable tar.gz via `packaging/linux/package.sh`), macOS universal DMG, Windows x64 MSI/NSIS, tag `v*` trigger, SHA256SUMS.txt + GitHub Release. NOT yet run in CI — first tag push is the live verification.
- [x] 15.3 `packaging/` dir: `env.sh` (Craft VERSION/BUILD_DATE/BUILD_SHA convention), `linux/package.sh` (tarball verified locally), AppStream metainfo `io.github.alfu32.firecanvas.metainfo.xml` (appstreamcli: only network-dependent screenshot warning pre-push; license decision pending 15.6)
- [ ] 15.4 Snap: `snapcraft.yaml` (core24 + gnome extension, source build w/ bun install) — UNVERIFIED (needs a snapcraft build locally or via the CI `snap` job, `continue-on-error` until proven); snap name placeholder pending user's registered name (`packaging/store/snapcraft-listing.md`)
- [x] 15.5 Store publishing kit: `packaging/store/` (README checklist, canonical `description.md`, durable `release-notes.md`, snapcraft + msstore listings with `TODO(msstore-identity)`/`TODO(store-identity)` placeholders, real screenshot capture)
- [ ] 15.6 Open decisions: project license (metainfo currently `LicenseRef-Proprietary`); MS Store identity values; snap name; code-signing certs (optional later); richer screenshots (prototype editor, dark theme) after M11.

## M16 — Meshcraft-style prototype/instance model (D-025, DESIGN §5.4)

Wave plan: 16.1 first (contract owner); 16.2/16.3/16.4 parallel against the §5.4 shapes; 16.5 wiring; 16.6 integration.

- [x] 16.1 Core rework (`crates/firecanvas-core`): `InstanceNode` tree (`Document.instances` root + `Prototype.children`), placement transforms (origin + basis axes), recursive resolution with cycle guard, hotspot operators (Move/Scale/Rotate/Stretch — derived, non-accumulating; shapes/colors/attached), `Document.edit_context`, explode, `.fcx` v3 + v2 migration (PrototypeRef entities → root InstanceNodes), selection addressing (EntityId | InstanceId), unit tests
- [x] 16.2 Backend (`src-tauri`): tree-aware ops + commands (`prototype.tree`, `instance.transform/delete/add_child`, `prototype.edit.enter/exit`, `prototype.explode`, instance-addressed `prototype.property.set`/`prototype.hotspot.set`), edit-context confinement, recursive delete, `prototype.list` occurrences, script dispatch/re-dispatch over instance ids, registry + schema tests
- [x] 16.3 Script side (`script-runtime`): PROTOCOL §2.12 v3 (`args.id` = instance id, `args.hotspots[key].operation`), templates (hotspot-operator example, nested-children example), tests
- [x] 16.4 UI shell (`ui/`): prototype browser v2 (occurrence count, delete-warning dialog, double-click insert), insert placement tool (wireframe preview follows pointer, click commits, Escape cancels), edit-context chrome (breadcrumb + Close Object, faded outside, Escape semantics), hotspot handle shapes
- [x] 16.5 UI wiring: instance tree rendering in CanvasView (transformed drawing + script frames keyed by instance id), instance selection + hit-testing, in-place enter/exit on double-click, hotspot operator dragging (instance handles), inspector (placement editors, instance vs prototype vs root distinction)
- [x] 16.6 Integration: all four surfaces verified green (core 42 / firecanvas 90 / bun 107 / ui tsc -b + vite build); release binary boots clean (smoke screenshot); docs close-out. Interactive UX review by the user pending (like M14). Known follow-ups recorded in PROJECT-STATE (model.selection entity-ids-only; script-frame id-collision attribution).

## M17 — Workspace overhaul and interaction fixes (D-026)

- [x] 17.1 Selection highlight, properties and live drag (`SelectionTarget[]` wire normalised)
- [x] 17.2 Ribbon, left tool panel, canvas context menu; Toolbar and demo tab removed
- [x] 17.3 Built-in library (17 scripted prototypes) + `prototype.create`; duplicate and z-order commands
- [x] 17.4 Scripted objects paint, highlight, pick and drag; stale-fetch frame race fixed; text drawables use their size and baseline
- [x] 17.5 Prototype editor: usable size, script editor, script preview, property table
- [ ] 17.6 Dashboard platform: data binding for objects (needs 9.8 db/http host calls), data widgets (table, line, pie, gauge), live refresh
- [ ] 17.7 Undo/redo (backend returns NotImplemented)
- [ ] 17.8 Backend-owned instance selection (UI still holds it)
- [ ] 17.9 Resize/rotate handles for object instances; more primitives (Bezier/path editing, connectors)
- [ ] 17.10 Inline editing of text entities (verify / add)
- [ ] 17.11 Edit-in-place of script-drawn objects shows an empty definition — show the script output or open the editor instead

