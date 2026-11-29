# FireCanvas release notes (durable)

Used as the GitHub Release body when a tag is pushed (CI: `gh release create
--notes-file packaging/store/release-notes.md`). Keep it version-agnostic;
per-version highlights go under "In this release" — update before tagging.

---

FireCanvas — an infinite sketching canvas with programmable,
data-connected objects.

## In this release (v0.7.0)

- Home screen at start: new, open, recent files and three samples. File actions
  and undo / redo are on the title bar.
- Icons are larger and coloured by kind; View ▸ Icon colours restores the
  single-colour set.
- Stream operators modelled on ReactiveX, under a new Streams ribbon tab:
  interval, switches, map, filter, scan, take, skip, distinct, pairwise,
  buffer, delay, debounce, throttle, duplicate, log, merge, zip and combine
  latest. At most four ports or switches per box.
- Bézier paths: a pen tool (P) and a node editor (double-click a path).
- Snapshot objects: `$SNAPSHOT()` makes an object run once and keep its result
  in the file until Capture again. Each object now has one script run at a time.
- Fixed: dragging or resizing a line or ink stroke moved only its selection box.
- Fixed: the canvas flickered and kept a processor core busy while idle
  (checked on a virtual display, not yet on real graphics hardware).

**Security:** scripts are not sandboxed. The permission prompts cover the
injected `fetch`, `fs` and `db` APIs only; a script can reach the runtime's own
file and process APIs. Open only documents whose scripts you trust. This applies
to `firecanvas run` and `--mcp` too: an agent connected over MCP can write and
run scripts, so it can run any code as you. Connect only agents you trust with
your account.

**Not available yet:** screen capture.

## Install

Pick the asset for your platform from below. Every artifact's SHA-256 is in
`SHA256SUMS.txt`.

| Platform | Asset | Notes |
|---|---|---|
| Linux x86_64 | `*.AppImage`, `.deb`, `.rpm`, `firecanvas-*-linux-x86_64.tar.gz` | AppImage: chmod +x and run |
| Linux aarch64 | same set, `aarch64`/`arm64` | |
| macOS (universal) | `*.dmg` | unsigned — right-click → Open on first launch |
| Windows x64 | `*.msix`, `*.msi`, `*-setup.exe` | signed with `firecanvas-publisher.cer` (self-signed): import it for the MSIX — see below |

The installers bundle the standalone script host (a compiled Bun runtime);
no Bun installation is required. The host is materialized into your user
cache dir on first run.

### Windows publisher certificate

The MSIX installs only after you trust `firecanvas-publisher.cer` (attached
here). In an administrator PowerShell, and only if you trust this publisher:

```powershell
Import-Certificate -FilePath .\firecanvas-publisher.cer -CertStoreLocation Cert:\LocalMachine\TrustedPeople
```

SHA-256 fingerprint:
`44:76:33:B9:14:49:74:0C:1A:1E:DF:81:1A:D9:91:6E:35:18:22:0A:75:F9:4B:0D:AA:EB:34:E1:88:3A:28:BC`.
Details and removal: [packaging/windows/README.md](https://github.com/alfu32/firecanvas/blob/master/packaging/windows/README.md).
