# FireCanvas release notes (durable)

Used as the GitHub Release body when a tag is pushed (CI: `gh release create
--notes-file packaging/store/release-notes.md`). Keep it version-agnostic;
per-version highlights go under "In this release" — update before tagging.

---

FireCanvas — an infinite sketching canvas with programmable,
data-connected objects.

## In this release (v0.2.0)

- New workspace: ribbon, searchable tool panel, canvas context menu.
- Scripted objects declare their interface (`$TEXT`, `$NUMBER`, `$LIST`,
  `$HOTSPOT`, `$INPUT`, `$OUTPUT`, `$REFRESH`, `$CONSTRUCTION`), shared by all
  instances or per instance; the same can be edited in the prototype editor.
- Built-in object library, drawn by clicking: shapes, arrows, diagram shapes.
- Dashboards: web, file and database sources; table, bar, line, pie, gauge
  and value widgets; slots linked on the canvas; live refresh.
- Scripts ask before using the network, files or a database.
- Window selection: left to right encloses, right to left also crosses.
- Script editor completion and type help for the injected API.
- Fixes: selection highlight and properties, live dragging, context menu,
  scripted objects painting, pasting into the script editor.
- Documents: `.fcx` format v3 (older documents open and are upgraded).

**Security:** scripts are not sandboxed. The permission prompts cover the
injected `fetch`, `fs` and `db` APIs only; a script can reach the runtime's own
file and process APIs. Open only documents whose scripts you trust.

**Not available yet:** undo / redo, screen capture, and exports from the new
interface.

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
