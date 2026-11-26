# FireCanvas — project notes for coding agents

Read `REQUIREMENTS.md` (the user's original enounce + founding decisions) and
`DESIGN.md` (architecture) before working.

## Workspace

- `src/` — the GPUI application (root crate `firecanvas`)
- `crates/firecanvas-core` — domain model, geometry, `.fcx` persistence (no GPUI dep)
- `crates/firecanvas-script` — QuickJS embedding, `canvas` drawing API, `DrawList`
- Engine: `gpui 0.2.2` from crates.io; scripting: `rquickjs` 0.9 (QuickJS)
- Toolchain: Rust 1.99 / Cargo 1.99.1, Ubuntu (x11/wayland machine)

## State (as of the founding session, 2025-11-26)

Done:
- DESIGN.md, REQUIREMENTS.md
- Workspace scaffold committed (git repo, initial commit)
- `firecanvas-core`: full model + save/load + round-trip test (written, NOT yet compiled)
- `firecanvas-script`: engine written (NOT yet compiled or tested)

Next (first tasks of a new session, in order):
1. `cargo build` the workspace; fix gpui 0.2.2 / rquickjs 0.9 API drift
   (the sources were authored without a first compile). Linux build of gpui
   may need system dev libs (libxkbcommon, wayland, etc.).
2. `cargo test` — core round-trip test.
3. Write the GPUI app in `src/`: main bootstrap (App::new + window), toolbar,
   pan/zoom canvas view, drawing-state machine (select/rect/ellipse/line/ink/text),
   inspector panel, `.fcx` open/save (see DESIGN.md §5 and milestone 1).
4. Wire scripted entities: entity kind `Scripted` → `firecanvas-script` parses &
   runs class, app renders per-entity `DrawList` translated by anchor; call
   `onUpdate` when entity data changes; surface script errors in inspector.

Conventions: milestones tracked in DESIGN.md §6; do not add features ahead of
milestone without user confirmation. The user wants the conversation/project
relationship to stay tied to this folder.
