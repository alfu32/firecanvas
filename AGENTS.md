# FireCanvas — project notes for coding agents

Read `REQUIREMENTS.md` (the user's original enounce + founding decisions) and
`DESIGN.md` (architecture) before working.

## Workspace

- `src/` — the GPUI application (root crate `firecanvas`)
- `crates/firecanvas-core` — domain model, geometry, `.fcx` persistence (no GPUI dep)
- `crates/firecanvas-script` — QuickJS embedding, `canvas` drawing API, `DrawList`
- Engine: `gpui 0.2.2` from crates.io; scripting: `rquickjs` 0.9 (QuickJS)
- Toolchain: Rust 1.99 / Cargo 1.99.1, Ubuntu (x11/wayland machine)

## State (updated 2025-11-26, after milestone 1+2 implementation session)

Done:
- DESIGN.md, REQUIREMENTS.md
- `firecanvas-core`: builds + round-trip test passes (`cargo test` green)
- `firecanvas-script`: builds + 4 tests pass (canvas API, exceptions, prototype
  traits, infinite-loop timeout via 250ms interrupt budget)
- `firecanvas` app (src/): builds and launches; textfield.rs (single/multi-line
  editor w/ IME), canvas.rs (pan/zoom drawing surface, grid, tools, scripted
  draw-list painting), state.rs (Editor/Tool/Drag state machine + script engine
  wiring), main.rs (AppView: toolbar, canvas, inspector, statusbar, keybindings)
- Build quirk: gpui 0.2.2 pulls xattr 0.2.3 which fails against libc >=0.2.190
  (ENOATTR gone on Linux). Fix in place: vendored patched xattr at vendor/xattr
  + `[patch.crates-io]` in root Cargo.toml; libc pinned 0.2.190. Don't remove.

Known gaps / next candidates (milestone guidance in DESIGN.md §6):
- Text entities paint but wrapping (`wrap_width`) is ignored (single line only)
- Image / Table / Screenshot kinds paint placeholder outlines only
- Script engine boots per entity; onUpdate fires on move/ink/apply; no periodic
  invalidation (animated scripts need a redraw loop)
- Marquee/rubber-band multi-select not implemented; hit-test is topmost only
- Inspector style editing: fill/stroke hex + stroke width only; font family =
  text content default "sans"; colors validated leniently

Conventions: milestones tracked in DESIGN.md §6; do not add features ahead of
milestone without user confirmation. The user wants the conversation/project
relationship to stay tied to this folder.
