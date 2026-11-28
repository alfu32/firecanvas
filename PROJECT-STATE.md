# FireCanvas — live project state

**This file is the single source of truth for "where are we right now."**
It must be updated at the end of every work session (see AGENTS.md
"Maintenance discipline"). If this file and reality disagree, fix the file
first, then the code. Architecture & milestone definitions live in
`DESIGN.md`; decision rationale in `DECISIONS.md`; granular tasks in
`TASKS.md`.

## Status snapshot

- **Phase:** M5 core complete (scaffold, backend commands, registry, icons,
  viewport with interaction contract, uirender/Monaco registry). Remaining
  M5: 5.8 (move/resize/rotate + hit-test), 5.9 (selection visuals), 5.10
  (inspector editing + .fcx end-to-end), 5.11 (keybinding table).
- **M6 script side complete** (`script-runtime/`, 74 tests green); M6
  remaining: Rust-side RPC in src-tauri + sidecar spawn/supervision (6.1,
  6.2-Rust), db bridge (9.8), `component.create` command + gallery (6.8 UI).
- **M9 crate complete** (drivers pg/mysql/mariadb/sqlite/mssql/h2, oracle
  stub); remaining: script bridge + keyring.
- **v1 code:** archived in `legacy/` (detached workspace), `cargo check`
  green there.
- **Last updated:** 2025-11-26 (session 2 close; last commit `5b439bc`).

## Verification commands

- Root: `cargo test` (core + src-tauri backend: 20 tests)
- UI: `cd ui && bun run build`
- Script host: `cd script-runtime && bun test` (74 tests)
- Legacy (only if touched): `cd legacy && cargo check`
- **Run the app — one command, standalone binary** (UI embedded, no dev server):
  ```bash
  cd ui && bun run build && cd .. && cargo build -p firecanvas --features custom-protocol
  ./target/debug/firecanvas
  ```
  (`custom-protocol` embeds `../ui/dist`; `tauri build` uses it too.)
- Development mode (hot reload): `bunx @tauri-apps/cli dev` **from the
  workspace root** (from `ui/` the CLI can't find `../src-tauri`; plain
  `bunx tauri` resolves a stale npm package). A plain `cargo build` binary
  WITHOUT the feature is a dev binary: it loads `http://localhost:5173` and
  shows "Connection refused" unless Vite runs.

## In progress / half-done

Nothing mid-flight; all three orchestration lanes completed and integrated.
Next wave: M5.8–5.11 (selection UX + inspector + keybindings), then M6
Rust-side RPC + sidecar supervision.

## Known issues / risks

- **First interactive UX review pending**: the app launched and ran clean,
  but a human should eyeball the shell (icons, fonts, panel resizing) —
  agent verification covered builds/tests only.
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
- v1 build quirk (gpui/xattr/libc pin) applies only to `legacy/`.
- Bun JSX config lives in `tsconfig.json` (bunfig has no jsx section);
  workers pre-transpile user source — script error stack lines shift by a
  2-line prelude (documented in PROTOCOL.md).

## Session log (newest first)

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
  (crates/firecanvas-db/, 9.1–9.7). Integration pending.
  All three lanes completed and integrated: M9 crate + D-016 (canonical
  DbDriver/ConnectionDef in core), M6 script side + D-017 (Path.fill,
  terminate-on-empty, 1000ms budget), M5 scaffold. User feedback round 1
  fixed: icon+text tool buttons, select tool default, working resizable
  panel, press-drag-release creation (now DESIGN §4 interaction contract).
  Committing user chose git identity `alfu32 <ioan.alferaru@gmail.com>` —
  entire history rewritten (filter-branch via bare clone; repo-local config
  set; identity-only, no crypto signing). One lesson recorded: commit
  `06b6e25` went in without a green check (Camera Default E0119) — fixed in
  `5b439bc`; verification before commit is mandatory.
