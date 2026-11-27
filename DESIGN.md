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
- Rich script API: `canvas` (draw + graph), `http` (fetch), `fs` (gated file
  IO), `db` (connection registry query API).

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

## 5. Script host (Bun sidecar)

- Distribution: the host is a small TS program compiled with
  `bun build --compile` into a **standalone binary** shipped as a Tauri
  sidecar — no Bun runtime required on the user's machine.
- Lifecycle: backend spawns **one host process per open document**; host boots
  one Bun `Worker` per script class. `onCreate` at placement, `onUpdate` on
  data change, body/prototype semantics as in v1.
- RPC: JSON lines over stdio, serde-typed both ends:
  `RunScript`, `DrawListFrame`, `HostCall` (http/fs/db bridged, below),
  `TimerFire`, `Error`, `Shutdown`.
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
  `graph` (§6). Every frame returns a `DrawList` shipped to the backend, which
  hands it to the front-end for painting anchored to the instance.
- Failure handling: exceptions → per-entity error badge in the UI; worker
  crash → process survives, entity marked failed; script never takes down the
  app.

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

## 9. Milestones (replaces v1 §6)

1. **M5 — Tauri skeleton & parity**: Tauri app + `ui/` scaffold; reuse
   `firecanvas-core`; pan/zoom canvas, entity creation/editing, inspector
   basics, `.fcx` open/save; improved selection visuals; archive GPUI+QuickJS
   into `legacy/`.
2. **M6 — Bun script host**: sidecar compile + supervision, stdio RPC,
   `canvas.*` → DrawList pipeline, `onCreate`/`onUpdate`, timers/interrupts,
   error badges.
3. **M7 — Monaco script editor**: `firecanvas.d.ts` API declarations,
   highlighting/line numbers, suggestions + arg hints, hover docs,
   goto-def/usages, runtime error markers, TS diagnostics.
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

## 10. Legacy notes (v1 appendix)

- v1 (GPUI + rquickjs) is complete through milestone 4 (exports); its code
  moves to `legacy/` and stops building in the workspace root. Git history
  preserves everything; nothing is deleted.
- The gpui 0.2.2 / vendored-xattr build quirk applies only to `legacy/`.
- v1 decisions worth keeping: DrawList as the render currency, interrupt-based
  script timeouts, headless-testable core, per-entity error badges.
