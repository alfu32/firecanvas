# FireCanvas — live project state

**This file is the single source of truth for "where are we right now."**
It must be updated at the end of every work session (see AGENTS.md
"Maintenance discipline"). If this file and reality disagree, fix the file
first, then the code. Architecture & milestone definitions live in
`DESIGN.md`; decision rationale in `DECISIONS.md`; granular tasks in
`TASKS.md`.

## Status snapshot

- **Tasks:** GitHub issues (D-027). Done: M18, M12 (exports), M13 (command
  panel, shortcuts, CLI, MCP), undo/redo, object handles, text editing.
- **Releases:** semver (D-030). v0.2.0 to v0.34.1 tagged on (v0.30.0 built nothing and has no release)
  2026-11-28 to 30; the release workflow builds Linux, macOS and signed Windows
  (MSI, NSIS, MSIX) packages. The signing key is in the repository secrets,
  with a backup outside the repository on the maintainer's machine; the public
  certificate is `packaging/windows/firecanvas-publisher.cer`.
- **Last updated:** 2026-12-04.

## Verification commands

- Core: `cargo test -p firecanvas-core` (54)
- Backend + e2e with the real Bun sidecar: `cargo test -p firecanvas` (187; use
  `-- --test-threads=4` if the all-built-ins test times out under load)
- DB crate: `cargo test -p firecanvas-db` (network engines are `ignored`)
- UI: `cd ui && bunx --bun tsc -b && bun test && bun run build` (116 tests)
- Script host: `cd script-runtime && bun test` (168)
- A running copy of the app keeps `target/debug/dist` busy; build elsewhere
  with `CARGO_TARGET_DIR=target/agent CARGO_INCREMENTAL=0
  CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0` (a full debug build
  directory reached 33 GB and filled the disk).
- Visual checks: build into `target/agent` and run on a virtual X display
  (Xvfb, xdotool, `import`) with `XDG_CONFIG_HOME`, `XDG_DATA_HOME` and
  `XDG_CACHE_HOME` pointing at a temporary folder, so a running copy of the app
  and the user's settings are left alone. `cargo build` also rebuilds `script-runtime/dist` when stale.
- Monaco in WebKitGTK: paste needs `pasteAs.enabled = false` and the default
  paste keybinding removed (`ui/src/uirender/UiEditor.tsx`).
- **Run the app — one command** (plain build embeds the UI automatically;
  build.rs runs `bun run build` in ui/ when dist is missing/stale and
  re-embeds on UI source changes):
  ```bash
  cargo build -p firecanvas   # or plain `cargo build` at the root
  ./target/debug/firecanvas
  ```
- Development mode (hot reload): `bunx @tauri-apps/cli dev` **from the
  workspace root**, or `cd ui && bun run dev` + `cargo run -p firecanvas
  --no-default-features`. A binary built WITHOUT `custom-protocol` (the
  default feature) is a dev binary: it loads `http://localhost:5173` and
  shows "Connection refused" unless Vite runs.

## In progress / half-done

- #141 databases inside the document (D-068, DESIGN §7.1): built, committed,
  not released; the issue stays open. Checked: tests (below), a headless MCP
  session with the real sidecar (create, three Database query boxes, save, the
  stored image read back with another SQLite), and the real window on a virtual
  X display (open, rows through a link, list entry, Add new…, create, unsaved
  mark; `docs/screenshots/document-database.png`). **Not tried:** deleting,
  undo and save by hand in the window, the web export in a browser, large
  databases in the window, a real desktop, Windows, macOS. **For the
  maintainer:** one kind instead of "file" and "in-memory"; older versions
  drop the databases on save; the 4 MiB / 4 databases limits. No table
  browser or import: data is made with SQL from boxes.

- #138 push button marks and toggle switches, multiplied Push button and
  Switches (D-065): built, committed, not released. Seen in the real window on a
  virtual X display (`docs/screenshots/switches.png`) and clicked in a web page
  in headless Chrome (page built by a script, not the window's export button).
  1 000 buttons/switches tried in the window, 10 000 headless only. Known:
  resize handles of a tall multi-row box follow its height property, not what is
  drawn; the Interval card cuts "stopped" short (older). **Not tried:** a real
  desktop, Windows, macOS, real mail / AI accounts, the maintainer's own
  documents. Open for the maintainer, with the choices listed in D-065.
- #147 headless runs and tests no longer write the permissions store (D-066):
  **uncommitted and never compiled** in the worktree of branch
  `worktree-agent-a3507b96390eabe85` (`headless.rs`, `permissions.rs`,
  DECISIONS.md, DESIGN.md §8.3). To resume: `cargo test -p firecanvas` with an
  isolated `XDG_CONFIG_HOME`, then commit.

- #151 boxes and links missing while a loaded document waits (D-067): cause was
  that a scripted object's bounds came only from its script's drawing, so
  without one it had no box, no ports and no links. Fixed in
  `ui/src/canvas/instances.ts` (`standIn`). Checked: `bunx --bun tsc -b` and
  `bun test` in ui/ (108, three new), `bun run build`. The cause was found by
  reading the code; it was **not** reproduced with the real sidecar. **Not
  run:** any `cargo test` (the agent session's permission check refused it),
  the window, the web export in a browser; `docs/screenshots/load-waiting.png`
  was not made. A real-sidecar test,
  `e2e_a_loaded_box_waiting_for_a_reply_has_no_drawing_yet`, is written but
  never compiled and left **uncommitted** in the agent worktree
  (`src-tauri/src/script/supervisor.rs`). To resume: compile and run it
  (`cargo test -p firecanvas a_loaded_box`), then open a document with a slow
  linked box in the window and in a web export.

- #150 Microsoft Store listing package: ten new 1600x900 screenshots from
  v0.28.0 (virtual X display, demo data only), texts, captions and four more
  features in all eight languages, `msstore/listing.csv` regenerated and checked
  against the ten files. **Left for the maintainer:** review the pictures and
  the machine-written translations, import `msstore/` in Partner Center.

- #149 library upgrade on open (D-064): built; unit tests on documents saved
  by v0.7.0, v0.15.0 and v0.22.0 (made by `tools/library-history/dump.sh`), an
  e2e test with the real sidecar that nothing is sent, asked, made or written,
  and a one-off check that all 1327 library copies of all tags end up current.
  Seen in the real window on a virtual X display (bar, Update to latest,
  unsaved mark after it) and in a web page built from an upgraded file in
  headless Chrome. **Not tried:** the maintainer's own documents, Undo and the
  Properties button by hand in the window, the window's web export button, real
  mail / AI accounts, a real desktop, Windows, macOS. Open for the maintainer.

- #146 JSON composer and wrapper (D-063): built; unit tests, a web-engine test
  and an e2e test with the real sidecar (six linked inputs into the composer,
  wrapped, bad template). Both editors tried in the real window on a virtual X
  display with typed and linked inputs (`docs/screenshots/json-composer.png`).
  All three JSON boxes checked in an exported web app in headless Chrome (page
  built from a headless session; the window's export button was not used).
  **Not tried:** more than three inputs in the window, a real desktop, Windows,
  macOS. Known: the wrapper editor makes one undo step per right template while
  typing. Open for the maintainer.

- #144 JSON to table (D-062): built; unit tests, a web-engine test and an e2e
  test with the real sidecar (rows into a CSV file and a Table viewer, CSV
  text). Editor tried in the real window on a virtual X display
  (`docs/screenshots/json-mapper.png`: pick, rename, reorder, missing path).
  **Not tried:** with a linked source in the window, a real desktop, Windows,
  macOS. Open for the maintainer.

- #143 table file input with primary key (D-060): built; unit tests and an e2e
  test with the real sidecar (insert, update, repeat, reopen). tried in the real
  window on a virtual X display with isolated settings (write, column dropdown;
  `docs/screenshots/table-upsert.png`). **Not tried:** the web app (writing is
  refused there), a real desktop, Windows, macOS, CSV files saved by Excel.
  Open for the maintainer.

- #145 table shapes (D-061): `json`, `lists`, `headers` outputs and the CSV to
  JSON box; e2e test with the real sidecar; the Table file outputs seen in the
  real window. **Not tried:** the CSV to JSON box in the window or in a web
  export. Open for the maintainer.

- #142 path fields (D-059): built and tested; Table file's Browse tried in the
  real window on a virtual X display (filter, pick, permission prompt still
  shown; `docs/screenshots/path-picker.png`). **Not tried:** folder and save
  dialogs, Data access's Browse buttons, the web app's chooser in a browser,
  the prototype editor's new types, a real desktop (portal), Windows, macOS.
  Open for the maintainer.

- #140 reference fields (D-058): built, tested, tried in the real window on a
  virtual X display with API keys (filter, arrows, Enter, Add new, missing
  mark; `docs/screenshots/key-picker.png`). **Not tried:** the AI, mail and
  database lists and their Add dialogs in the window, the prototype editor's
  new types, Escape inside the prototype editor, a real desktop, Windows, macOS.
  Open for the maintainer.

- #139 title-bar Play / Stop (D-057): built and tested as in the session log; the
  issue stays open for the maintainer to try (Stop during a real slow call).

- #137 run controls (D-056): stage A (box play button, Run selected / Run all) and
  stage B (`run` input on four prototypes, Push button) are built and checked with
  tests and in the real window on a virtual X display (screenshots
  `docs/screenshots/run-button.png`, `run-pushbutton.png`). **Not tried:** the web
  export in a browser (type-checked and built only), a real desktop, Windows,
  macOS. The issue stays open for the maintainer to close after the release.

- v0.22.0: loaders on boxes (#134, closed) and zoom/pan painting (#135, **open**:
  measured no frame-rate gain in the real window, paint cost ~13 ms per frame
  for 2000 shapes; next is #136, measuring and analysing a raylib offscreen
  renderer). The maintainer's `weekly-menu.fcx` showed red error badges and
  missing boxes: cause not investigated (needs the error text).

- v0.21.0: web app stage two (#128): spreadsheet and other files, Google and
  Microsoft mail. Checked with unit tests and headless Chrome against stand-in
  providers. **Not tried with real Google or Microsoft** (needs the
  maintainer's client registrations): #128 is `awaiting-maintainer`.
- v0.20.0: Report object and file attachments (#133).
- v0.19.0: reports (#131) and kept results (#132). Next: #128 stage two
  (sign-in and mail in web apps, spreadsheets).
- v0.18.0: web app export, first stage (#128 stays open: browser sign-in and
  mail, spreadsheet files). Checked in headless Chrome; the AI path and other
  browsers untried. Next: reports (print/PDF/PNG/Markdown, app and web app).
- v0.17.0: window picker (#49, with the window list of #48). Tried on the
  virtual X display only: Wayland portal, Windows, macOS and a real desktop are
  untried. Next: #128 single-file web export.
- #108 closed at the maintainer's request (2026-11-30); the four-port limit
  and switches toggled in Properties remain. Open: #128, #35, #48-#50, #89.
- v0.16.0: Gmail (#129) and Microsoft (#130) sign-in. **Closed at the
  maintainer's request without a real-account test** (stand-in providers only);
  expect fixes when they sign in. Next: #128 single-file web export.
- v0.15.0: line end handles (#9), compact menu tables (#126), macOS signing
  (#74), listing (#112). #127 (mail sending, .ics) is built, tried only against a
  stand-in SMTP server. Next: #129 Gmail and #130 Exchange sign-in (D-045), then #128 web export.
- 2026-11-30: line end handles (#9) and macOS signing (#74) committed; signing
  is being verified by a workflow test run. Next: refresh the store listing
  with the newest features (#112), then release v0.14.1.
- Issue triage 2026-11-30 (since then #9, #74, #112 closed; #129, #130 closed
  untested at the maintainer's request): closed #10 and #47; `upcoming` #9 (line resize does
  not work) and #108; `planned` #35, #48-#50, #89; `awaiting-maintainer` #72,
  #74, #104, #109, #112. Nothing is in progress.
- Maintainer's samples request: v0.12.0 location picker (#123, D-041); v0.13.0
  family menu and weekend ideas (#124, D-042), tried only against a stand-in
  AI server, so neither the prompts nor web search have met the real API; v0.14.0
  fuel prices (#125, D-043), tried only against a stand-in: Google's real
  answers and its price coverage in the maintainer's area are unverified.
- Snap Store (2026-12-26): `edge` has v0.34.1 (revision 31); `stable`, `candidate` and `beta` have v0.34.0 (revision 30); v0.33.1 was 29, v0.33.0 was 28, v0.32.0 was 27, v0.31.0 was 26, v0.30.1 was 25, v0.29.0 was 24, v0.28.0 was 23, v0.27.0 was 22, v0.26.0 was 21, v0.25.0 was 20, v0.24.0 was 19; v0.23.0 was 18, v0.22.0 was 17, v0.21.0 was 16; every release
  since v0.10.0 was uploaded; `stable` was at v0.18.0 (the maintainer
  promotes).
- v0.11.0: tables (#120, D-040, DESIGN §5.6.1). Fixtures in
  `src-tauri/src/capabilities/table/fixtures` were written by LibreOffice; no
  file saved by Microsoft Excel has been tried.
- v0.10.0: multi-line properties (#119), README (#121), new icon (#122).
- v0.9.1: license (proprietary, `LICENSE`) and `PRIVACY.md` added. The stores
  need the privacy address and screenshots entered by the maintainer.
- #115 Email box (v0.9.0): tested against a stand-in IMAP server only; the TLS
  path has never connected to a real server. No OAuth.
- #114 AI agent box (v0.8.0): tested against a stand-in server only, never
  against a real provider.
- Standing instruction: after each finished task commit, tag, push, release,
  wait, upload the snap to `edge`.
- Released in v0.8.0: eight household and office samples on Home (#113).
- #112: Store listing folder `packaging/store/msstore` is generated; awaiting
  the maintainer's import. Needs a v0.7.0 package to match.
- Stream operators (#110, #108) are built (released in v0.7.0). #108 limits: at most 4
  ports or switches; switches are toggled in Properties.
- #109 is done (flicker, one run at a time, snapshot objects), released in v0.7.0.
  Undeclared scripts stay live (assumed; question 2 unanswered).
- #111 (home screen, title bar, coloured larger icons) is done, released in v0.7.0.
- #109: the flicker is fixed (released in v0.7.0). The application model it asks about
  (static vs live objects, asynchronous runs, packets) is proposed in the
  issue and awaits the maintainer's answers; #108 (data boxes) depends on it.

- v0.5.0 is released. Its snap is revision 1 on the `edge` channel of the
  private `firecanvas` snap (#72); it has never been installed or run. After
  testing, release it to `stable`. It has no menu entry or icon: `snap/gui/`
  adds them from the next build (unverified).
- #104 (canvas black after refocus; maintainer's machine: X11, Intel,
  WebKitGTK 2.52.6): the fix in v0.5.0 was never reproduced here — waiting for
  confirmation. If it persists, try `WEBKIT_DISABLE_DMABUF_RENDERER=1`; if that
  cures it, set it in `main.rs` on Linux.
- Released in v0.6.0: script error markers (#31), go-to-definition (#30), per-object completion (#32), font weight editing (#11), unsaved-changes prompts (#106). Released in v0.7.0: lines and ink move and resize (#107), Bézier paths with a pen tool and node
editor (#89, connectors still missing; not checked: editing a rotated path, a
path inside a prototype drawing, exporting one).

## Known issues / risks

- **Scripts are not sandboxed.** Permission gates (D-029) cover the injected
  `fetch`/`fs`/`db`; a script can still reach Bun's own APIs. v0.1.0 has no
  gates at all.
- Grants are keyed by document path: a different file saved at the same path
  inherits them.
- **M14 double re-dispatch (TASKS 14.10)**: prototype-op mutations make
  affected instances run `onUpdate` twice (explicit changed-tagged re-dispatch
  + generic `document_changed` broadcast). Harmless for pure-draw scripts,
  visible for counter/animation scripts — fix before M10 demos.
- **First interactive UX review of M14 pending**: prototype browser/editor,
  properties panel, hotspot dragging, scripted-entity painting all verified
  by tests/builds only — a human should eyeball them (`cargo build -p
  firecanvas && ./target/debug/firecanvas`).
- Oracle connector needs OCI client libs (heaviest dependency; stub +
  5-step plan in `crates/firecanvas-db/src/drivers/oracle.rs`). H2 only via
  its PostgreSQL-wire server mode — no Rust driver.
- `firecanvas.d.ts` (M7) must stay in sync with the sidecar runtime — drift
  is a bug (DECISIONS.md D-006..D-012 note).
- Distribution weight: Bun sidecar (compiled, plus `dist/` sources beside
  the binary — Bun can't spawn Workers from `$bunfs`; see
  `script-runtime/PROTOCOL.md` for the packaging contract).
- shadcn 4.x CLI quirks: vendored a classic `react-resizable-panels` v2
  `resizable.tsx` (v4 API broke with it); revisit at next shadcn sync.
- v1 build quirk (gpui/xattr/libc pin) applies only to `legacy/`; the
  `patch was not used` cargo note at the root is the same known quirk
  (harmless for v2 crates).
- Bun JSX config lives in `tsconfig.json` (bunfig has no jsx section);
  workers pre-transpile user source — script error stack lines shift by a
  2-line prelude (documented in PROTOCOL.md).

## Session log (newest first)

- 2026-12-26: v0.34.1: culling extended to Text, Table, Image and Screenshot
  (#135, #136). Measured in the real window (software rendering): 10k entities
  with text, 71-78 ms to 6-10 ms per paint. Text bounds use the 6 px minimum
  drawn font (a bug found at zoom 0.05). Report: docs/perf/canvas-frame-cost.md.
  The analysis (#136) says the 2D canvas is not the bottleneck and does not
  justify raylib (D-073).

- 2026-12-26: #157 fixed (test only, no release): the mail sign-in test used
  messages dated 2026-11-30 and the email box's default "last 7 days" hid them
  from 2026-12-07 on; the test now sets `days` to 0. Full suite 189 passed, 1
  ignored. Build tip for a machine without the GTK/WebKit -dev packages: besides
  `LIBRARY_PATH`, point `PKG_CONFIG` at a small script that answers "exists" to
  every package and prints `-l<name>` for `--libs`.

- 2026-12-19: v0.34.0: "Buy me a coffee" button and popup, own title bar on
  Linux/Windows (#156, D-072). Tried natively on Linux (Xvfb); macOS, Windows,
  GNOME/Wayland and the link from inside the snap are untried. One mail
  sign-in test fails, also without this change.

- 2026-12-04: v0.33.1: Flat map corrected to return one flattened list (#155,
  D-071).

- 2026-12-04: v0.33.0: **Flat map** stream operator (#155). Real-script-host test and
  native-window run; the full suite had one failure, the load-flaky draw test
  (#152), which then passed 3/3 alone.

- 2026-12-04: v0.32.0: **Make record** box (#154, D-070). All 188 + new Rust tests,
  UI tests and a native-window run on Xvfb, which also confirmed link select,
  Delete and undo (#153). Without GTK/WebKit -dev packages, link by pointing
  `LIBRARY_PATH` at a folder of `lib*.so` symlinks to the runtime libraries.

- 2026-12-04: v0.30.1 uploaded (edge, revision 25). v0.31.0: links can be selected
  and deleted (#153, D-069); checked by driving the built UI in headless Chrome
  against a stand-in backend, not in the native window (this machine currently
  lacks the GTK/WebKit -dev packages, so the app does not link here). Zip to
  object box proposed (#154), awaiting the maintainer.

- **2026-12-04:** #141 databases kept in the document (D-068). `cargo test`:
  firecanvas-core 54, firecanvas-db 17 unit + 4 SQLite + 1 doc (4 network
  ignored), firecanvas 187 (1 ignored, `--test-threads=4`); UI tsc, 116 tests,
  build; script-runtime 168.
- **2026-12-04:** #138 run controls and multiplication (D-065); the session was
  interrupted by a hard reboot and resumed. Checked: core tests (54), `cargo
  test -p firecanvas -- --test-threads=4` (186 pass, 1 ignored; at full
  parallelism `e2e_every_builtin_prototype_draws` hit its 1 s budget twice
  after the reboot and passed alone), UI tsc/build and tests (113),
  script-runtime tests (168), upgrade from a v0.28.0 document, real window and
  headless Chrome as above. `cargo test -p firecanvas-db` not run (untouched).

- 2026-12-04: #151 fixed (`3106753`, D-067), UI checks only; #147 written but
  uncompiled and uncommitted. In both, `cargo test` was refused by the agent
  session's permission check. script-runtime tests: 168 pass on the second run;
  on the first, right after a reboot, `worker crash recovery` failed once.
- 2026-12-03: #150 Store listing package refreshed (screenshots and texts);
  documentation and packaging only, no tests run. Commit `docs(store): ...`.
- **2026-12-03:** old documents take the current library boxes (#149, D-064).
  Checked: `cargo test -p firecanvas` (184 pass, 1 ignored),
  `-p firecanvas-core` (52), `-p firecanvas-db`, UI tsc/build and tests (105),
  script-runtime tests (168).

- **2026-12-03:** JSON to table (#144, D-062) and JSON composer / wrapper
  (#146, D-063), one commit each. Checked: `cargo test -p firecanvas` (176
  pass, 1 ignored), `-p firecanvas-core`, UI tsc/build and tests (105),
  script-runtime tests (168), real window and web export as above.

- **2026-12-03:** table shapes (#145, D-061). Checked: `cargo test -p
  firecanvas` (174 pass, 1 ignored), UI tsc/build and tests (101),
  script-runtime tests (155), real window as above. Found on the way: #147
  (headless sessions use the user's permissions store) and #148 (script host
  left running after SIGTERM).

- **2026-12-03:** table file writes records (#143, D-060): `table.upsert`,
  `records` input, `key` property with a header dropdown. Checked: `cargo test
  -p firecanvas` (173 pass, 1 ignored; `e2e_every_builtin_prototype_draws`
  timed out once under load and passed twice alone), UI tsc/build and tests
  (101), script-runtime tests (155).

- **2026-12-03:** path fields (#142, D-059): `$PATH`, Browse, extensions.
  Checked: core tests (52), `cargo test -p firecanvas` (166, 1 ignored), UI
  tsc/build and tests (99), script-runtime tests (155), real window as above.

- **2026-12-03:** reference fields (#140, D-058): `$REFERENCE`,
  `PrototypeProperty.reference`, searchable list with Add new. Checked: core
  tests (52), `cargo test -p firecanvas` (165, 1 ignored), UI tsc/build and
  tests (97), script-runtime tests (154), real window as above.

- **2026-12-02:** title-bar Play and Stop (#139, D-057): `instance.stop` /
  `instance.stop_all`, `Supervisor::abort`, `ScriptFrameState.aborted`, tracker
  abort path, Run selected / Run all moved out of the Objects ribbon. Checked:
  ui tsc/tests (92)/build, `cargo test -p firecanvas` (164, including a real
  Bun sidecar test where a slow fetch is aborted and its late reply ignored),
  script-runtime tests (153), screenshot `docs/screenshots/titlebar-run.png`
  (virtual X display; Play enabled with a Report box, Stop dimmed). **Not
  checked:** Stop enabled in the real window during a slow call (not
  photographed), the web export, a real desktop, Windows, macOS. #139 stays open.

- **2026-12-02:** run controls (#137, D-056): play button on boxes with a `run`
  button property (app and web export), `instance.run_selected` / `instance.run_all`
  commands (ribbon, panel, command panel, CLI, MCP), `run` input slot on AI agent,
  Send email, Report and Fuel prices, and a Push button box (`pulse`, `down`). A
  press shows the activity ring at once. Two commits: stage A, stage B.
- **2026-12-02:** canvas zoom/pan FPS (#135, D-055): wheel events coalesced to one
  render per animation frame; off-screen simple entities culled. Added
  `ui/tests/perf.test.ts` (UI tests now 79). Not measured in the real window.
- **2026-12-02:** activity indicators on boxes (D-054): spinner while an object
  has a capability call (request, file, query, mail, AI) in flight, green
  check on finish, quiet otherwise; same in the web export. Uncommitted at
  this entry; checked with `bun test` (77) and a UI build; **not yet seen on
  screen** in the app or an exported page.

- **2026-11-29 (later):** new icon (#105), v0.5.0 released, snap uploaded to
  edge; script errors reach their object and mark the source line (#31);
  go-to-definition (#30, #28 verified).

- **2026-11-29:** hotspot reference points (#102); zoom flash on selection
  fixed (#103, reproduced and verified with a delayed `selection.set`);
  attempted fix for the black canvas (#104).

- **2026-11-28 (session 10 — releases):** v0.2.0, v0.3.0, v0.4.0. Windows
  signing and MSIX (D-030), undo/redo (D-032), per-build script-host cache
  (D-033), exports (D-034), headless CLI and MCP (D-035), backend-owned
  selection, object handles, text editing, command panel.

- **2026-11-28 (session 9 — M18):** tasks moved to GitHub issues; M18
  18.1–18.9 implemented and closed, plus 8.1, 8.2, 9.8, 9.9, 10.2, 7.1, 7.3,
  17.6. Fixed on the way: editor paste pasted nothing, handle drags shifted
  drawings, `prototype.update` dropped slots, `cargo build` bundled a stale
  script host, Escape discarded editor changes. All suites green; features
  checked on a virtual display.

- **2026-11-28 (session 8 — M17):** user reported the UI as superficially
  working. Fixed and rebuilt per D-026 (see TASKS M17), checking behaviour on
  a virtual display. Verified: cargo test (firecanvas 99, core 42, db 18+),
  bun test 107, tsc -b + vite build.

- **2026-11-28 (session 7 — finish M16 selection fix):** picked up an
  unfinished uncommitted change: `selection.set` moved to
  `{targets:[{type,id}]}` (M16) but the UI still sent `{ids}`. UI now sends
  targets (CanvasView, via `selectionTarget`); backend accepts both shapes
  (`SelectionSetArgsCompat`; JSON schema now has `ids` + anyOf — note the
  minimal validator ignores anyOf, the typed parse rejects `{}`). Added
  tests (compat parse, schema). Verified: cargo test -p firecanvas (91),
  core (42), bun test (107), tsc -b + vite build green.

- **2026-11-28 (session 6 — M16 + v0.1.0 release):** (a) **v0.1.0 released** —
  release CI fixed across 3 rounds (run evidence: 46094668176 → missing ui
  `bun install` before tauri's beforeBuildCommand; 46095539934 → bundles land
  in workspace-root `target/`, tar step YAML folding, snap missing
  `source: .` + rustup; 46100465451 → all-green) — assets published
  (AppImage x64, debs, rpms, tar.gz, DMG, MSI, NSIS, SHA256SUMS); arm64
  AppImage dropped (linuxdeploy upstream limitation). (b) **M16 implemented
  in 4 lanes + integration** (D-025, DESIGN §5.4): `m16-core` — InstanceNode
  tree (root + Prototype.children), placement transforms, derived
  non-accumulating hotspot operators (Move/Scale/Rotate/Stretch, shapes,
  colors, attached), edit_context, explode, `.fcx` v3 + v2 migration
  (42 core tests); `m16-backend` — tree-aware ops, 7 new registry commands,
  edit-context confinement, recursive delete, occurrences, script dispatch
  over InstanceIds (90 tests); `m16-protocol` — PROTOCOL §2.12 v3
  (args.id = instance id, args.hotspots[key].operation), 2 new templates
  (107 bun tests); `m16-ui-shell`+`m16-ui-wire` — browser v2 (occurrences,
  delete warning, double-click insert), placement tool with ghost preview,
  edit-context chrome + faded outside + Escape semantics, instance
  rendering/selection/marquee/drag, hotspot operator dragging, instance
  inspector, api.ts wrappers (tsc -b + vite build green). Integration: all
  4 surfaces verified green; release binary boots (screenshot smoke);
  interactive UX review pending. Known follow-ups: model.selection returns
  entity ids only; script-frame attribution entity-wins on id collision;
  14.10/14.11 still open.
- **2026-11-28 (session 5 — release/distribution):** remote created
  (`origin = github.com/alfu32/firecanvas`). D-023: script-host packaging —
  `script-runtime/dist` ships as a Tauri bundle resource; launcher gains
  `packaged-cache` flavor (user-cache materialization for writable `.work`;
  verified: deb contains the tree, launcher e2e spawns the materialized
  host); Windows `.exe` sidecar name handled; `tauri build --bundles deb`
  green (also fixed: before* commands run at repo root → `bun run --cwd ui`,
  bundle identifier `io.github.alfu32.firecanvas`). D-024: release CI
  (`.github/workflows/release.yml`) mirroring the ArtCraft Crafting-Apps
  matrix (linux x64+arm64 AppImage/deb/rpm/tar.gz, mac universal DMG, win
  x64 MSI/NSIS, SHA256SUMS, tag-triggered); `packaging/` (env.sh, linux
  package.sh — tarball verified locally, AppStream metainfo, store kit with
  real screenshot from the running release binary; MS Store identity
  `K3D0.firecanvas` confirmed by user; snapcraft.yaml experimental/unverified).
  Session-log dates corrected to 2026 (prior entries were mislabeled 2025).
- **2025-11-26 (session 4, orchestration — wave 3):** M14 object prototypes &
  hotspots implemented by three parallel lanes and integrated. `proto-core`:
  core model (`Prototype`/`PrototypeProperty`/`HotspotDef`/`PrototypeRef`,
  `.fcx` v2 with v1 migration), backend ops + 7 registry commands + e2e
  (17/75 tests). `proto-ui`: scripted-entity canvas painting + error badges
  (6.12), template gallery (6.8), prototype browser (14.4), three-panel
  prototype editor (14.5), scope-aware properties panel (14.6), hotspot
  dragging (14.7), toolbar button (14.8). `proto-script`: `args.prototype/
  properties/hotspots` + `changed` triggers, PROTOCOL §2.12 (94 bun tests).
  Coordinator reconciled the lanes: fixed 5 UI arg-shape/command-id
  mismatches (UI would have shown "backend unavailable"), implemented the
  `model.set_hotspot` host-call op + supervisor changed-re-dispatch (3 new
  tests), synced PROTOCOL.md/templates/model.ts stub notes to
  "implemented". D-022 records the binding choices; TASKS 14.10 records the
  double-re-dispatch wart. Also: export.rs dead code removed (rustc warnings
  clean, `af3a2e6`).
- **2025-11-26 (session 3, orchestration — wave 2 + user feedback):** M6
  made functionally complete: script supervision in src-tauri (supervisor,
  RPC mirror of PROTOCOL.md, script_frames in snapshot, script.run/stop,
  component.create/templates), script-runtime model API + cascade guard
  (D-018), 83 bun tests, e2e with real sidecar. User feedback rounds fixed:
  canvas hard-white + in-app theme (localStorage), object scripts get model
  access (D-018/DESIGN §5.2), ink records real pointer path, left-button =
  select/create / middle-button-drag = pan (DESIGN §4), window-select
  marquee, contrast selection visuals. Commits `0216817`…`475c17f`.
- **2025-11-26 (session 1):** v1 milestones 1–4 implemented (see git log
  `fb85ac0..4f11a4a`). Later same day: v2 analysis, decision D-004..D-012,
  DESIGN.md rewritten to v2, REQUIREMENTS.md addendum, TASKS.md created.
- **2025-11-26 (session 2, orchestration):** M5.3 executed (v1 → `legacy/`,
  detached self-contained workspace, verified `cargo check` green); v2 virtual
  workspace; D-013 (React), D-015 (shadcn/ui + Tailwind v4 + TanStack Table),
  D-014 refined (ComponentRegistry). Git identity rewritten for ALL history →
  `alfu32 <ioan.alferaru@gmail.com>` (repo-local config; identity-only, no
  crypto signing per user choice). Three parallel lanes spawned:
  `scaffold` (src-tauri/ + ui/, tasks 5.2/5.4/5.5/5.6 + uirender/Monaco),
  `sidecar` (script-runtime/, M6 script side + 10.1), `db`
  (crates/firecanvas-db/, 9.1–9.7). All lanes completed and integrated:
  M9 crate + D-016 (canonical DbDriver/ConnectionDef in core), M6 script
  side + D-017 (Path.fill, terminate-on-empty, 1000ms budget), M5 scaffold.
  User feedback round 1 fixed: icon+text tool buttons, select tool default,
  working resizable panel, press-drag-release creation (now DESIGN §4
  interaction contract). One lesson recorded: commit `06b6e25` went in
  without a green check (Camera Default E0119) — fixed in `5b439bc`;
  verification before commit is mandatory.
