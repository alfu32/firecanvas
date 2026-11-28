# FireCanvas release notes (durable)

Used as the GitHub Release body when a tag is pushed (CI: `gh release create
--notes-file packaging/store/release-notes.md`). Keep it version-agnostic;
per-version highlights go under "In this release" — update before tagging.

---

FireCanvas — an infinite sketching canvas with programmable,
data-connected objects.

## In this release (v0.1.0)

- Tauri desktop shell: infinite canvas, ink/shapes/text/tables/images,
  press-drag-release creation, marquee selection, middle-drag panning,
  light/dark/system theme (canvas always white).
- Scripted components: TypeScript/JavaScript in an embedded Bun runtime —
  hooks return drawables and JSX panels; component UI panels render real app
  components (Monaco included) and report control changes back to the script.
- Object prototypes & hotspots: declared properties (instance- or
  prototype-scoped), draggable hotspots, prototype browser + three-panel
  editor, "prototype from selection", component template gallery.
- Model access from scripts with re-entrancy and cascade guards.
- Export to PNG, JPEG, GIF, PDF and self-contained HTML.
- Documents: open `.fcx` format (v2, with prototype data).

## Install

Pick the asset for your platform from below. Every artifact's SHA-256 is in
`SHA256SUMS.txt`.

| Platform | Asset | Notes |
|---|---|---|
| Linux x86_64 | `*.AppImage`, `.deb`, `.rpm`, `firecanvas-*-linux-x86_64.tar.gz` | AppImage: chmod +x and run |
| Linux aarch64 | same set, `aarch64`/`arm64` | |
| macOS (universal) | `*.dmg` | unsigned — right-click → Open on first launch |
| Windows x64 | `*.msi`, `*-setup.exe` | unsigned — SmartScreen may warn |

The installers bundle the standalone script host (a compiled Bun runtime);
no Bun installation is required. The host is materialized into your user
cache dir on first run.
