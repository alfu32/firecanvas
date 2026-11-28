# FireCanvas — live project state

**This file is the single source of truth for "where are we right now."**
It must be updated at the end of every work session (see AGENTS.md
"Maintenance discipline"). If this file and reality disagree, fix the file
first, then the code. Architecture & milestone definitions live in
`DESIGN.md`; decision rationale in `DECISIONS.md`; granular tasks in
`TASKS.md`.

## Status snapshot

- **Phase:** M5 complete. M6 **complete** (incl. 6.8 gallery UI + 6.12
  scripted-entity painting from wave 3); leftovers: 6.11 packaging
  (externalBin), 9.8 db/http/fs bridge executor (M8/M9 backend).
  M9 crate done (bridge part of 9.8 next). **M14 (object prototypes &
  hotspots) implemented and integrated** — 14.1–14.8 done; 14.10 (re-dispatch
  dedupe) open.
- **Last updated:** 2025-11-26 (wave 3 integrated: three parallel lanes
  `proto-core`/`proto-ui`/`proto-script`, coordinator reconciled contracts +
  implemented `model.set_hotspot` backend op; commit `af3a2e6`+).

## Verification commands

- Core: `cargo test -p firecanvas-core` (17 tests)
- Backend + e2e (real Bun sidecar): `cargo test -p firecanvas` (75 tests,
  2 of them e2e; self-skip only when bun is absent)
- UI: `cd ui && bunx --bun tsc --noEmit && bun run build`
- Script host: `cd script-runtime && bun test` (94 tests) + `./build.sh`
- Legacy (only if touched): `cd legacy && cargo check`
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

Nothing mid-flight; wave 3 (M14) integrated and verified. Next up, in rough
priority order: **6.11** (externalBin packaging + `tauri build --debug`
smoke), **9.8** (db/http/fs host-call executor in src-tauri — currently
NotImplemented stubs), **M7** (firecanvas.d.ts + Monaco editor intelligence —
must mirror PROTOCOL.md, drift = bug), **14.10** (prototype re-dispatch
dedupe). Interactive UX review of M14 by the user still pending.

## Known issues / risks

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
