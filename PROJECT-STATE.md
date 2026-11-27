# FireCanvas — live project state

**This file is the single source of truth for "where are we right now."**
It must be updated at the end of every work session (see AGENTS.md
"Maintenance discipline"). If this file and reality disagree, fix the file
first, then the code. Architecture & milestone definitions live in
`DESIGN.md`; decision rationale in `DECISIONS.md`; granular tasks in
`TASKS.md`.

## Status snapshot

- **Phase:** design v2 complete, **no v2 code written yet**.
- **Current milestone:** none in progress — next is **M5.1** (Tauri scaffold +
  legacy archive + registry/icon-sheet skeleton).
- **v1 code (GPUI + QuickJS):** complete through milestone 4, builds green
  (`cargo test`), kept functional until M5.1 archives it to `legacy/`.
- **Last updated:** 2025-11-26 (design v2 + v2 additions committed:
  `b2442e1`, `70f5fc0`, `bf82e38`).

## In progress / half-done

Nothing. Clean tree at commit `bf82e38`. No WIP branches.

## Next up (resume point)

M5.1: `cargo tauri init` scaffold, `ui/` front-end project (TS + Svelte or
React — **undecided, decide at M5 start**, record in DECISIONS.md), move
`src/` + `crates/firecanvas-script` → `legacy/`, wire `firecanvas-core`,
define command-registry skeleton + first icon sheet.

## Known issues / risks

- Oracle connector needs OCI client libs (heaviest dependency, scheduled
  last in M9). H2 only via its PostgreSQL-wire server mode — no Rust driver.
- `firecanvas.d.ts` (M7) must stay in sync with the sidecar runtime — drift
  is a bug (see DECISIONS.md D-006..D-012 note).
- Distribution weight: Bun sidecar binary (~100MB compiled) — acceptable,
  revisit if it blocks packaging.
- v1 build quirk (GPUI/xattr/libc pin) applies only to `legacy/` after M5.1.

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
