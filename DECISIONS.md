# FireCanvas — decision log

Every architectural or behavioral decision that shapes the project gets an
entry here: date, context, decision, consequences. **No decision may live only
in a conversation.** Superseded decisions are kept, not deleted (marked
SUPERSEDED, pointing to their successor). Newest first.

| ID | Date | Decision | Status |
|----|------|----------|--------|
| D-068 | 2026-12-04 | **Databases kept inside the document** (#141, maintainer: SQLite file and in-memory only, no TCP / H2, stored in the `.fcx`, restored from the last saved snapshot, web export later). Built as one kind, a SQLite file image in `Document.databases`, run in memory: once the data lives in the `.fcx` and persists on save, a "file" and an "in-memory" database behave the same, so the user is offered no choice between them (**maintainer to confirm**). No permission grant, because statements can reach nothing else; data is not undone, creating and deleting are. Older versions open such files, ignore the databases and **drop them when saving** (not rejected by a format version bump: **maintainer to confirm**). Details DESIGN §7.1 | Accepted, open points |
| D-069 | 2026-12-04 | **Links are selectable** (#153). Same gestures as objects; a link under the pointer is picked before the object it is drawn over; Delete removes links first, then objects, in one undo step. Selected links are UI state, not `SelectionTarget`s: only deletion applies to them, so the backend selection is unchanged. Dragging a link end to re-wire was not built | Accepted |
| D-070 | 2026-12-04 | **Make record** (#154, maintainer: pair two lists into a record; leave the stream Zip alone). Named so as not to collide with the **Map** operator. Inputs `keys`, `values`; one output `record`. Shorter list wins, leftovers shown; last value wins for a repeated key; non-text keys become text. Rows-to-many-records and a pairs output, floated earlier, were not built | Accepted |
| D-071 | 2026-12-04 | **Flat map is the list operation, not the stream one** (#155, maintainer: "elements of the list that are lists themselves are exploded"). v0.33.0 sent each element as its own packet; it now sends one list per incoming value, as `Array.flatMap` (expression per element, one level). A non-list counts as a one-element list | Accepted |
| D-072 | 2026-12-19 | **Custom title bar** (#156, maintainer: "Buy me a coffee" visible all the time, in the title bar, right before the window buttons). A native title bar cannot hold a button, so Linux and Windows run undecorated (`decorations: false`) and the webview draws the bar (`WindowBar.tsx`): title, drag region, double-click maximise, coffee button, minimise / maximise-restore / close. Close calls `close()`, so the same close request and unsaved-changes question apply (`unsaved.rs`); edge resizing is Tauri's own for undecorated windows. macOS keeps native traffic lights (`tauri.macos.conf.json`, `titleBarStyle: Overlay`) over the same strip. Dialogs start below the bar and a press on it does not dismiss them. The link opens through `open_coffee_page`, a command with no argument (instead of adding the opener plugin), using the same `open` crate as provider sign-in (`xdg-open`, so it goes through the portal in the snap). The window buttons are window chrome, not registry commands. Rejected: a button in the existing toolbar row (not the title bar). Given up: the desktop's own title bar theme and, on Windows, the snap-layout flyout on the maximise button. | accepted |
| D-073 | 2026-12-26 | **No raylib offscreen renderer for now** (#136, maintainer idea, analysis first). Measured in the real window: the cost is the per-entity JavaScript draw loop for kinds that were not culled (Text above all), not the 2D canvas, the `drawImage` copy or `resolveInstances`; WebKit presenting adds a roughly constant 5-6 ms and a raylib frame would pass through it too. Text, tables and images are now culled like shapes (v0.34.1). Open: a real GPU/Wayland/HiDPI session was not measured | Accepted |
| D-065 | 2026-12-04 | **Momentary button for one-shot actions, latching toggle for running modes; multiplied buttons and switches** (#138, maintainer): toggle inputs are read by level, run inputs by pulse; the Push button and Switches boxes take any count. Choices made while building, **for the maintainer to confirm**: the existing Switches box became the "new Switch box" (no second one beside it); slot series are per instance; guard of 10 000; a linked, still silent toggle input holds off; a linked port past the count stays. The four-port limit of Duplicate and Zip is unchanged | accepted |
| D-067 | 2026-12-04 | **An object with nothing to show gets a stand-in** (#151): no script frame, no static drawing and no nested placements = a snapshot's saved drawing, else a box with the prototype name and its `width` × `height` (160 × 80 without them). Computed in `resolveInstances`, so canvas, web app, image export and report agree, and ports, links, ring and hit-testing work at once. Also covers a script that failed or draws nothing. Rejected: saving every script's last drawing in `.fcx` (larger files, stale pictures) | Accepted |
| D-064 | 2026-12-03 | **Old library copies take the current boxes on opening** (#149, maintainer: they "will and can take the new form"): untouched = script hash in `prototypes/shipped.txt` and nothing added by hand; replaced keeping every earlier default, values, links, positions, memory, results. **Not marked unsaved and no undo step**: the upgrade is a repeatable function of the file, so closing without saving loses nothing and nobody is asked about a change they did not make. Changed copies are left, listed, and updated only on request (undoable; undo cannot recall what the new script then did). Insert reuses only a current copy. Send email also accepts its pre-v0.20 mark of what was sent (without attachments); without this an upgraded box with Send by itself would send again. Changed copies are recognised by name, so a renamed *and* edited copy is not listed. Copies made by untagged development builds are not in the table and count as changed. Rejected: marking unsaved; comparing names only (would overwrite user edits); a new field in `.fcx` naming the origin (old files lack it) | Accepted |
| D-024 | 2026-11-28 | **Distribution: mirror the ArtCraft Crafting-Apps release shape in-repo** (user-directed; `uses:` of storytold/craft-common-actions rejected — cross-org dependency + a Tauri/Bun app does not fit their cargo/packaging conventions). Tag `v*` push → matrix: Linux x86_64+aarch64 (AppImage/deb/rpm + Craft-named portable tar.gz), macOS universal DMG (unsigned, user-accepted), Windows x64 MSI/NSIS (unsigned); release job assembles `SHA256SUMS.txt` and publishes the GitHub Release. AppGlider visibility via Craft conventions (AppStream metainfo + predictable asset names + checksums). Snap + MS Store listings prepared (`packaging/store/`); MS identity confirmed (`K3D0.firecanvas`, Store `9PGFMM75XLSG`, Win32/MSI submission route); snap name pending; project license undecided (`LicenseRef-Proprietary` meanwhile) | Accepted |
| D-063 | 2026-12-03 | **Composer has eight fixed inputs; wrapper placeholders are quoted strings** (#146): the four-port limit of #108 belongs to the boxes with a `count` property (fixed ports a to d), not to slots; **JSON composer** declares a to h (objects cannot re-declare slots when a property changes), unused ones stay visible, and more inputs mean chaining composers or adding `$INPUT` lines to the script. #108's boxes are unchanged. Places are lines `target = input.path`; a line never writes over another; a missing input is left out and named. A template stays valid JSON: a placeholder is a whole string `"{{input}}"` / `"{{input.path}}"`, replaced with its type kept; a missing path is `null`. The editor passes only right templates to the object. Rejected: dynamic ports (needs re-declaring slots); unquoted placeholders (template no longer JSON); interpolation inside longer strings (typed values would become text) | Accepted |
| D-062 | 2026-12-03 | **JSON paths are text, one module computes everything** (#144): `script-runtime/src/jsonpath.ts` (`args.json`) is run by the script host, the web app and the editor preview. Mapping is two plain properties (`rows` path, `columns` lines `title = path`; `$.` from the top), editable by hand. The tree editor is offered by an optional fourth argument of `$TEXTAREA` (`"json-columns"`), not a new property kind. Cells keep nested values in `rows`; CSV writes them as JSON; CSV is not escaped against spreadsheet formulas (it would change the data). Rejected: JSONPath or JMESPath libraries (more syntax than picking needs); a mapping stored as a JSON object (hard to edit by hand) | Accepted |
| D-061 | 2026-12-03 | **Table shapes are extra outputs** (#145): Table file gains `json`, `lists` (arrays of values, `null` for empty) and `headers`; `rows` is unchanged, and `json` carries the same value under the name asked for. A separate CSV to JSON box for text. Rejected: a shape property switching what one port gives (links would change meaning) | Accepted |
| D-060 | 2026-12-03 | **File tables write CSV / TSV only, by primary key** (#143): `table.upsert`; xlsx, xls, ods and HTML are refused because the readers give values only (a rewrite would lose formatting, formulas, other sheets). Untouched rows keep their bytes; atomic replace. Same value as last written (kept in the object's memory) is not written again; a missing file is not created. Rejected: writing workbooks with a new writer (silent loss); creating files (a mistyped path would make one) | Accepted |
| D-059 | 2026-12-03 | **Path fields are text with Browse, and picking grants nothing** (#142): `reference: "file" / "folder" / "save-file"` with `extensions` (`$PATH`), same mechanism as D-058. A value typed, picked or carried in a document looks the same to the backend, so the read / write permission prompts stay the only way to access (`permissions.rs` unchanged). Paths are stored as the dialog returns them (absolute), not rewritten relative to the document. Rejected: an implicit grant for a picked file (it would be keyed by folder and cover its neighbours); treating the mail "Folder" and "Calendar file name" fields as paths (they are not) | Accepted |
| D-058 | 2026-12-03 | **Fields that name stored entries say so in the declaration** (#140): an optional `reference` beside `kind: "text"`, declared with `$REFERENCE`; only the name is stored. Not a new `PropKind` variant, so that older versions still open the document (they show plain text; their script host does not know `$REFERENCE`, so such a box fails to run there). Library copies already in documents (import reuses them) get the list through an exact match of the four key and label pairs the library used to declare, in the UI only. Rejected: guessing from property names; rewriting stored scripts; free text in the list (a name is picked or added) | Accepted |
| D-057 | 2026-12-02 | **Title-bar Play and Stop, abort by discarding** (#139): one Play button (selected runnable boxes, else all) and one Stop button (enabled only while something is busy) in the top icon row, dispatching `instance.run_selected` / `instance.run_all` and `instance.stop` / `instance.stop_all`; Run selected / Run all leave the Objects ribbon group (kept in left and command panel). Abort bumps per-script / global counters; a call that finishes after an abort gets the error `aborted` instead of its result and does not touch the busy count, which the abort zeroed. In-flight work is not cancelled (no capability has a cancel flag; a sent mail cannot be undone): only its result is dropped. `ScriptFrameState.aborted` counts aborts so the canvas (and any client) drops the ring without a check mark. Rejected: killing the sidecar to abort (loses every other box's state); a stop that only hides the ring | Accepted |
| D-056 | 2026-12-02 | **Run controls for one-shot boxes** (#137): a play button on every box with a `run` button property, registry commands `instance.run_selected` / `instance.run_all`, a `run` input slot on the four such prototypes (any value change after the first is one press), and a Push button box (`pulse` counter, `down` while held) pressed on its round button so the margin still moves it. A press is `run` = time in ms (always above the last), the same as the Properties button, and shows the activity ring for at least 600 ms. Rejected: a separate press command per prototype; counting the first input value as a press (reopening would fire); making the whole Push button box a press target (it could not be moved) | Accepted |
| D-055 | 2026-12-02 | **Zooming and panning paint once per animation frame** (#135): camera changes from wheel/pointer events are coalesced into one state update per `requestAnimationFrame`, and simple entities (rect, ellipse, path, line, ink) wholly outside the viewport are not drawn (world bounds cached per entity object, `draw.ts` `isCulled`; exports are never culled). Rejected: dropping `willReadFrequently` or the off-screen buffer (#104, #109) | Accepted |
| D-053 | 2026-11-30 | **Web app sign-in:** Google Identity Services token model (Google discourages the plain redirect and its web clients need a secret for code exchange); Microsoft code flow with PKCE; the visitor's own client registrations; tokens in memory only. Own xlsx/ods reader instead of a spreadsheet library; xls left out | Accepted |
| D-052 | 2026-11-30 | **Report objects have the window draw the report**, so they match manual reports in every language; they hand out a file value any script can attach or post. No reports from the CLI or MCP | Accepted |
| D-051 | 2026-11-30 | **Object outputs are saved in the `.fcx`** and given back on opening (user, urgent), except results that may not be stored (`$NOCACHE`, Google's fuel prices) | Accepted |
| D-054 | 2026-12-02 | **Boxes waiting on a long-running asynchronous operation show an activity indicator** (spinning ring after 200 ms, green check for 1.4 s on finish, then nothing), in the app and the exported web app. The app counts in-flight capability calls per object (`ScriptFrameState.busy`); the web app uses the engine's running flag. One shared module, `ui/src/canvas/activity.ts` | Accepted |
| D-050 | 2026-11-30 | **Reports** follow the user's order rules: selection by y coordinate, else the link graph depth first with light indentation. One renderer for app and web app; PDF pages are pictures | Accepted |
| D-049 | 2026-11-30 | **The web export is its own small engine in the page**, reusing the renderer and the pure runtime modules, not a copy of the Rust backend in WebAssembly; delivered in stages (sign-in, mail and spreadsheets later) | Accepted |
| D-048 | 2026-11-30 | **Window capture is our own on Linux** (X11 via `x11rb`; the system portal on Wayland) and `xcap` on Windows and macOS only, to avoid Linux system dependencies in the builds. Capture is available to the user's window only, never to scripts, CLI or MCP | Accepted |
| D-047 | 2026-11-30 | **Gmail and Microsoft are mail account types**, not separate boxes: the Email and Send email boxes work with them. Their web interfaces are used (narrower permissions than IMAP/SMTP sign-in), with the user's own registration (D-045). Maps stays on an API key | Accepted |
| D-046 | 2026-11-30 | **Mail is sent by SMTP with the user's account password**, asked about per set of recipients, rate-limited, and never automatically unless the box is set to. The menu goes as one `.ics` file. This extends D-038 (reading stays read-only) | Accepted |
| D-045 | 2026-11-30 | **Provider sign-in uses each user's own app registration** (Google, Microsoft); no shared K3D0 client. The Gmail and Exchange boxes read and send. **The single-file web export** works double-clicked with typed keys and offers sign-in only when served from https or localhost (user) | Accepted |
| D-044 | 2026-11-30 | **Lines are edited by two end point handles**, not a box (user). **The macOS app is signed with the self-signed publisher certificate** used for Windows (user; no Apple developer certificate): not notarized, so Gatekeeper still asks | Accepted |
| D-043 | 2026-11-30 | **Web service keys are held by the backend, bound to one host** and added to requests it makes. **Fuel prices come from Google Places** with the user's key, shown with attribution and **not stored** (Google's terms), so tracking over time needs another source with terms that allow it | Accepted |
| D-042 | 2026-11-30 | **Objects may keep up to 1 MB in the document (`args.memory`)**, so a paid or scheduled result survives reopening and is not asked for again; schedules live in the box (days between runs, plus a `$BUTTON` Run now) and act only while the document is open. **Web search is the provider's own tool** (Claude only), off unless chosen; it costs extra | Accepted |
| D-041 | 2026-11-30 | **The location picker uses OpenStreetMap tiles and Nominatim through the backend**, under their usage policies, with the services switchable in `map.json`; no map library dependency. A place is a property kind (`$LOCATION`) with a **Location** box. These public services may refuse heavy use: a commercial or own server would be needed then | Accepted |
| D-040 | 2026-11-30 | **Tables are lists of row objects.** The backend parses files and content (calamine, csv, scraper; capability `table`, file reads under the `fs` read grant); select, filter and join are plain functions in the script runtime, usable from any script; their built-ins have a **Tables** ribbon tab and the Table viewer moved there from Dashboard | Accepted |
| D-039 | 2026-11-29 | **Proprietary: © 2026 alfu32 / K3D0, all rights reserved; not MIT; no right to repackage or redistribute** (user). `LICENSE` at the root; crates and packages declare it; third-party components keep theirs | Accepted |
| D-038 | 2026-11-29 | **Mail is read-only IMAP with passwords held by the backend**, own minimal client over rustls + `mail-parser`; no OAuth yet, so providers that require it (e.g. Microsoft 365) do not work | Accepted |
| D-037 | 2026-11-29 | **AI keys are held by the backend per user, never in documents or scripts**; documents need a grant per account; no third-party subscription login (a key entered once). The box makes one model request per input, without tools. Key file 0600 until a keyring (#35) | Accepted |
| D-036 | 2026-11-29 | **Stream operators follow ReactiveX over numbered packets carried in slot values** (no change to links or the backend); `zip` queues and pairs in order. Snapshot objects will store their result in the file (user). Undeclared scripts stay live (assumed, unanswered) | Accepted |
| D-035 | 2026-11-28 | **Headless CLI and MCP share the UI's command path**; agents may not grant permissions or define/test database connections | Accepted |
| D-034 | 2026-11-28 | **Export**: raster images from the UI renderer; vector PDF and SVG/HTML from a flat scene in core. The v1 software rasteriser (and fontdue) is removed | Accepted |
| D-033 | 2026-11-28 | **The script host is cached per build** (`<cache>/firecanvas/host/<build>/`), put in place by rename; unused builds are removed after 30 days. Supersedes the single overwritten `dist/` of D-023, which failed when two copies of the app ran | Accepted |
| D-032 | 2026-11-28 | **Undo / redo by document snapshots** with explicit gesture groups from the UI (not an inverse-operation journal: every command is covered without per-command inverses; documents are small). Script-initiated changes are not undo steps. DESIGN §4.3 | Accepted |
| D-031 | 2026-11-28 | **Open decisions** (user): script sandboxing left as is, to be clarified later; no project license decision yet; Snap Store name `firecanvas`; Microsoft Store identity as in `packaging/store/msstore-listing.md` | Accepted |
| D-030 | 2026-11-28 | **Semantic versioning; Windows signing** (user): releases are `vMAJOR.MINOR.PATCH`; a self-signed code-signing certificate (subject = Store publisher id, not a CA) lives in the repository secrets, its public `.cer` ships with each release; CI builds signed MSI, NSIS and MSIX. MSIX package version is `1.(MAJOR*1000+MINOR).PATCH.0` because the Store rejects a leading 0. The Bun script host is not signed individually (a signature breaks its appended payload) | Accepted |
| D-029 | 2026-11-28 | **Script data access is permission-gated per document**: per host, per folder (read/write apart), per connection definition; grants kept outside the `.fcx`; connections saved in the document with secret references only. Stated limit: the gates cover the injected APIs, the Bun process is not sandboxed. DESIGN §5.6 | Accepted |
| D-028 | 2026-11-28 | **Object interface is declared by the script, Meshcraft-style** (user request: property API "just like we do in meshcraft"; hotspots and slots declared "both programmatically and graphically", prototype-level or instance-level): `$TEXT/$NUMBER/$CHECKBOX/$COLOR/$LIST/$HOTSPOT/$INPUT/$OUTPUT/$REFRESH/$CONSTRUCTION`; top level = shared, `onCreate` = per instance; editor tables add hand-made entries beside declared ones. Dragging a shared hotspot moves it for every instance (reverses the D-025 UI behaviour that locked such handles). Hotspots may be anchored to a fraction of width/height. DESIGN §5.5 | Accepted |
| D-027 | 2026-11-28 | **Tasks are tracked as GitHub issues** (user request), one per task; `TASKS.md` is a pointer. Only issues/comments by the repository owner are acted on (public repo). Rules: AGENTS.md | Accepted |
| D-026 | 2026-11-28 | **M17 workspace overhaul** (user-directed): ribbon + searchable left tool panel + canvas context menu from one action list; **built-ins are a read-only library copied into the document** as editable scripted prototypes (rejected: seeding every new document); "Component UI" demo tab removed; shapes are script-drawn (`canvas.path`) rather than new core entity kinds; undo/redo stays hidden until the backend implements it | Accepted |
| D-025 | 2026-11-28 | **M16: object prototypes reworked to the Meshcraft prototype/instance model** (user: "prototypes should be like ../meshcraft with the added ui hooks"; spec `../meshcraft/docs/rewrite/spec/objects.md`). Instances become an `InstanceNode` tree (root `Document.instances` + shared `Prototype.children`), not entities; hotspots gain the **core operator set** Move/Scale/Rotate/Stretch + shapes/colors/attached geometry (MULTIPLY_* rejected — 3D ops degenerate on 2D); **in-place definition editing** (`edit_context`, confined selection, faded outside, Escape/Close semantics); **explode** in scope; **xrefs deferred**; **dual-scope property resolution kept** (creation-copy rejected — D-019/D-022 propagation is built, tested and strictly more expressive). Details: §5.4 | Accepted |
| D-023 | 2026-11-28 | **Script-host packaging (TASKS 6.11)**: `script-runtime/dist/` (compiled sidecar + `src/` + `node_modules/` shim + tsconfig) ships as a Tauri bundle **resource** (`bundle.resources` map → `dist/`); NOT `externalBin` (cannot ship the support tree). The launcher materializes the bundled dist into `<cacheDir>/firecanvas/host/dist` and spawns it from there (`packaged-cache` flavor) — install locations are read-only (AppImage squashfs, `/usr/lib`, Program Files) and the host writes its hot-load `.work` beside its own executable. Cache refreshes when the bundled binary is newer. Test hooks: `FC_BUNDLED_DIST_DIR` (synthetic bundled dist). Windows sidecar name is `firecanvas-script-host.exe` (`host_bin_name()`) | Accepted |
| D-022 | 2025-11-26 | M14 integration bindings (prototype lanes, wave 3): (a) `prototype.delete` **deletes its instances** (detach would orphan Scripted entities; flip-later if user disagrees); (b) **Prototype-scope property set clears every instance's override** of that key (otherwise instance values would win resolution and silently swallow propagation); (c) `create_from_selection` **re-anchors** drawing entities to prototype-local coords (bounding-box origin) and renumbers them 0..n (drawing entities are prototype-internal); (d) `model.set_hotspot` (script-initiated) re-dispatches the moved-to instance with `changed={hotspot:key}` only on **cross-entity** moves — self-moves get no re-dispatch (script already knows; same-tick self-echo suppressed anyway). Known wart: affected instances currently also receive the generic `document_changed` plain re-dispatch → `onUpdate` runs twice per prototype-op mutation (TASKS 14.10) | Accepted |
| D-021 | 2025-11-26 | Script-host lifecycle clarifications (host-bridge Q1–Q3): `selection.set` is NOT a document mutation → no `document_changed`; `document.new/open` do NOT emit synthetic external changes (host restart + full re-dispatch is the contract); the compiled script host ships as a **Tauri `externalBin` resource** (TASKS 6.11), not path-relative resolution | Accepted |
| D-019 | 2025-11-26 | **Object prototypes** are first-class document citizens (script + base drawing + declared properties + hotspot definitions; DESIGN §5.3). Base drawing = entity list (editable in the editor canvas), not a DrawList snapshot. Properties are dual-scope (Instance | Prototype — prototype edits propagate to all instances). Hotspots dual-mode (reference point prototype-local; current point memorized per instance or shared). Hotspot moves fire `onUpdate` | Accepted |
| D-018 | 2025-11-26 | Scripts get **model access** (`model.get/query/selection/update/create/delete`, async over the HostCall bridge; exact contract DESIGN §5.2). Reads granted by default; mutations through the backend ops layer; re-entrancy guard (same-tick self-suppression + cascade depth 3). Not in the command registry — script-bridge capability | Accepted |
| D-017 | 2025-11-26 | Script-host runtime policies: (a) `DrawCmd::Path` gains `fill: Option<Rgba>` (serde-default; pie/area charts; SVG export renders `<polygon>`, PDF fills then strokes); (b) `stop_script` = **terminate-on-empty** (worker re-boot on re-placement is cheap, no idle memory); (c) per-tick budget default **1000 ms** (`FC_BUDGET_MS` env override) — worker threads never block the webview | Accepted |
| D-016 | 2025-11-26 | Canonical `DbDriver` + `ConnectionDef` live in **`firecanvas-core::connections`** (serde-derived for `.fcx`); `firecanvas-db` re-exports them and owns drivers/secrets runtime. Rationale: documents serialize connection *definitions* (DESIGN §3), and core must stay the base crate (no core→db dep) | Accepted |
| D-015 | 2025-11-26 | UI component framework: **shadcn/ui (Radix) + Tailwind v4 + TanStack Table** — copy-owned components in `ui/src/components` (best D-014 fit: registry exposes our own source), cmdk for the command palette, dark-first CSS-variable theming shared with component panels + HTML export; Mantine/MUI rejected (foreign components, weaker D-014 / look) | Accepted |
| D-014 | 2025-11-26 | Component JSX hooks get **the app's own component library**: script JSX serializes to `UiNode {type, props, children}`; webview `ComponentRegistry` maps names → the app's real React components (incl. privileged ones like the Monaco editor), props schema-validated at the boundary; built-in UiTree kinds are just the first registry entries | Accepted |
| D-013 | 2025-11-26 | Front-end framework: **React + TypeScript + Vite** — most mature Monaco integrations, largest ecosystem/hiring pool, safest for agent handover; Svelte rejected (smaller Monaco story) | Accepted |
| D-012 | 2025-11-26 | Component templates: `component.create(templateId)` scaffolds fully stubbed scripts (commented hooks, sample + marked-mandatory code); templates in `script-runtime/templates/*.ts` (blank, chart, table, kpi-card, data-panel), user-extensible gallery | Accepted |
| D-011 | 2025-11-26 | UI panels authored in **JSX** via custom Bun jsx-runtime (`firecanvas/jsx-runtime`) compiling to the serializable `UiTree`; renderer provided by us (`ui/src/uirender`, also used by HTML export) | Accepted |
| D-010 | 2025-11-26 | Hooks **return** drawables/trees instead of painting directly (`onCreate`/`onUpdate` → `Drawable[]`/`{draw, ui}`); host diffs returned frames for content-change detection (repaint skip, dirty flags, export snapshots); `canvas.*` kept as builders that return nodes | Accepted |
| D-009 | 2025-11-26 | **UI-agnostic command registry** in the Rust backend (`Command{id,title,icon,args-schema,category}`); buttons/keybindings/palette/MCP/CLI all dispatch the same commands; MCP server via `--mcp`; headless `firecanvas run <id>` | Accepted |
| D-008 | 2025-11-26 | Icon-driven UI: one bundled SVG sprite sheet, buttons reference icons by name, registry entries carry icon names | Accepted |
| D-007 | 2025-11-26 | Component UI hooks `onUiInit`/`onUiChanged` produce a declarative `UiTree` rendered as a component-owned panel (inspector / overlay / modal); control values persist in `.fcx`, tree re-derived from script | Accepted |
| D-006 | 2025-11-26 | DB access is an **imperative script API** (`db.query`); refresh scheduling is NOT bundled — script authors self-schedule via timers | Accepted |
| D-005 | 2025-11-26 | Script runtime: **Bun sidecar only** (TS primary, JS accepted); compiled standalone via `bun build --compile`; one host process per document, one Worker per script class; JSON-lines RPC over stdio | Accepted |
| D-004 | 2025-11-26 | UI stack: **Tauri** replaces GPUI (webview front-end with Monaco); `firecanvas-core` retained; GPUI app + QuickJS engine archived to `legacy/` | Accepted |
| D-003 | 2025-11-26 | Process: full speed — architecture doc + core canvas shell first (v1 milestone plan in DESIGN.md §6, now §9) | Accepted |
| D-002 | 2025-11-26 | Project lives at `~/Development/firecanvas`; this folder is the single home of project + conversation context | Accepted |
| D-001 | 2025-11-26 | v1 scripting engine: rquickjs (QuickJS) instead of Apple JSC — SUPERSEDED by D-005 (Bun sidecar) | Superseded |

## Decision record format

For any *new* decision, append a detailed entry below (and a row above):

```
### D-0XX — <title> (<date>)
- **Context:** why this came up
- **Decision:** what we chose
- **Alternatives rejected:** what else was considered and why not
- **Consequences:** what this commits us to / what it forbids
```

### D-004 — Tauri pivot (2025-11-26)
- **Context:** v2 feature list (Monaco-grade editor, TS scripting, DB
  connectors, PowerBI direction). No editor widget exists in the GPUI
  ecosystem; QuickJS cannot run TS natively.
- **Decision:** rewrite UI on Tauri; reuse `firecanvas-core` in the Rust
  backend; archive `src/` (GPUI) and `firecanvas-script` (QuickJS) to
  `legacy/` without deleting (git history keeps everything).
- **Alternatives rejected:** stay-GPUI (hand-rolled editor = months, lowest
  payoff); GPUI + embedded wry hybrid (split-brain, two UI toolkits).
- **Consequences:** amends the founding "rust, gpui" enounce (user-approved);
  HTML export becomes static DrawList snapshots (scripts are host-only).

### D-005 — Bun sidecar (2025-11-26)
- **Context:** TS scripting, rich built-in APIs, JSX authoring.
- **Decision:** one compiled Bun sidecar binary per app; per-document host
  process; per-script-class Worker; JSON-lines stdio RPC; per-tick interrupt
  budget (v1's timeout idea, kept).
- **Alternatives rejected:** QuickJS-only (no TS/JSX, bridge everything);
  both-engines-behind-one-API (more work; revisit only if headless script
  execution in HTML export ever becomes a requirement).
- **Consequences:** scripts are host-only (see D-004 consequence); capability
  gating must be enforced in the Rust bridge, not the engine.

### D-006..D-012 — v2 feature decisions (2025-11-26)
Recorded in summary above; full rationale in the conversation of 2025-11-26
and in DESIGN.md §5/§5.1/§8.1. Key shared consequence: **the script API
surface (`canvas`, `graph`, `http`, `db`, `fs`, JSX/UiTree) must be specified
once in `firecanvas.d.ts` (M7) and kept in sync with the sidecar runtime —
d.ts drift is a bug.**

### D-022 — M14 prototype integration bindings (2025-11-26)
- **Context:** three parallel lanes (core/backend, UI, script host) landed
  object prototypes & hotspots; several §5.3 points were left to integration.
- **Decision:** (a) `prototype.delete` deletes its instances — a detached
  `Scripted` entity would have no script anywhere; (b) a Prototype-scope
  property set writes the default **and clears every instance's override** of
  that key, so propagation is real (instance values would otherwise win the
  resolution rule and silently swallow it); (c) `create_from_selection`
  re-anchors the selected entities into the prototype's drawing (prototype-
  local coords via the bounding-box origin) and renumbers them 0..n — drawing
  entities are prototype-internal; (d) `model.set_hotspot` re-dispatches the
  moved-to instance with `changed = { hotspot: key }` only on cross-entity
  moves; a script moving its own hotspot gets no re-dispatch (same-tick
  self-echo is suppressed host-side regardless).
- **Alternatives rejected:** detach-on-delete (orphans); keep-overrides
  propagation (silent no-op for instances that touched the key); frozen
  DrawList base drawing (makes the editor's drawing-canvas panel impossible);
  re-dispatch on self-moves (infinite-loop risk for scripts that set their
  own hotspot in `onUpdate`).
- **Consequences:** `.fcx` version bumps to 2 (v1 loads unchanged, re-saves
  as v2); prototype ops re-dispatch affected instances explicitly **and**
  emit `document_changed` — the host's generic broadcast then duplicates the
  affected instances' `onUpdate` (runs twice per mutation; TASKS 14.10
  tracks the dedupe). Prototype editor preview is a local render; a
  `prototype.preview` backend op (live script execution in preview) is an
  open enhancement, not yet specced.

### D-023/D-024 — Packaging & release/distribution (2026-11-28)
- **Context:** user wants a real binary/installer story: standalone app
  (everything built in), tag-triggered releases mirroring the ArtCraft
  Crafting-Apps shape, AppGlider visibility (Craft conventions), Snap + MS
  Store publishing texts + screenshots.
- **Decision:** see table rows. Key mechanics: `bundle.resources` ships
  `script-runtime/dist/`; the launcher materializes it into the user cache
  (`packaged-cache` flavor) so read-only install locations work and the
  hot-load `.work` dir stays writable; release CI is tag-triggered, builds
  the full matrix, and a final job publishes the GitHub Release with
  `SHA256SUMS.txt`.
- **Alternatives rejected:** Tauri `externalBin` (single-file only — cannot
  ship the dist support tree the compiled host needs beside itself);
  reusing `storytold/craft-common-actions` release.yml (cross-org
  dependency, cargo/packaging conventions mismatch).
- **Consequences:** first tag push is the live CI verification (15.2 marked
  done on local-deb + tarball evidence, CI run pending); snapcraft.yaml is
  experimental (15.4 unverified, CI job `continue-on-error`); MS Store
  submission is manual via Partner Center using the built MSI (Win32 route,
  identity `K3D0.firecanvas`); macOS/Windows remain unsigned until certs
  exist.

### D-025 — M16: Meshcraft-style prototype/instance model (2026-11-28)
- **Context:** user direction — FireCanvas object prototypes should follow the
  Meshcraft prototype/instance workflow (`../meshcraft/docs/rewrite/spec/objects.md`)
  while keeping the M14 UI hooks (`onUiInit`/`onUiChanged`, JSX panels). A
  4-question scope questionnaire settled: core hotspot operator set; full
  nesting + in-place editing; explode now / xrefs later; keep dual-scope
  property resolution.
- **Decision (contract pinned in DESIGN §5.4):**
  1. **Instance tree.** Instances stop being `Scripted` entities with
     `PrototypeRef`; they become `InstanceNode { id, prototype, origin,
     axis_u, axis_v, property_values, hotspot_values }` in a tree:
     `Document.instances` (root scene) + `Prototype.children` (nested
     placements owned by the definition, shared by all its instances —
     per-instance child overrides are future work, matching Meshcraft's
     "share child-layout templates" proposal). `.fcx` bumps to **v3**; v2
     docs migrate (PrototypeRef entities → root InstanceNodes, entity
     position/size → origin/scale, property/hotspot maps carried over).
  2. **Hotspot operators.** `HotspotDef` gains `operation`
     (Move|Scale|Rotate|Stretch — MULTIPLY_* rejected, 3D ops degenerate on a
     2D canvas), `shape` (TriangleUp|Square|Circle|Diamond|TriangleDown),
     `color: [u8;4]`, `attached: Vec<EntityId>`. Operators are **derived at
     resolution from the immutable definition + the instance's stored
     `current`** — never accumulated (Meshcraft invariant). Pivot = bbox
     center of the attached set (documented simplification); Stretch is +X
     directional for now.
  3. **In-place definition editing.** `Document.edit_context: Option<PrototypeId>`;
     enter/exit commands; backend confines mutations to the active context;
     UI fades outside content, shows breadcrumb + Close-Object, Escape first
     cancels the active tool then exits the context (Meshcraft user
     correction 2026-11-04).
  4. **Explode.** Resolved content baked into the parent context as ordinary
     entities (drawing + recursively exploded children; script drawables →
     static ink where shape-preserving, else dropped with warning). No
     auto-created "exploded" prototype.
  5. **Kept from M14:** dual-scope property resolution (instance over live
     default), hotspot reference/current split, `model.set_hotspot`
     re-dispatch with `changed` (D-022 bindings, now instance-id-addressed),
     UI hooks. Delete-prototype keeps delete-all-instances binding, now
     recursive, with the Meshcraft warning dialog; "one undoable transaction"
     deferred until the undo stack exists.
- **Consequences:** breaking wire changes (`prototype.property.set` /
  `prototype.hotspot.set` now address `instanceId`s; `args.id` of instance
  dispatch = InstanceId string); selection state must address both entities
  and instances; hit-testing/rendering work over the resolved tree; TASKS
  14.10/14.11 carry over. Lanes: m16-core → (m16-backend ∥ m16-protocol ∥
  m16-ui) with the §5.4 shapes as the cross-lane contract.
