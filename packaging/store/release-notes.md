# FireCanvas release notes (durable)

Used as the GitHub Release body when a tag is pushed (CI: `gh release create
--notes-file packaging/store/release-notes.md`). Keep it version-agnostic;
per-version highlights go under "In this release" — update before tagging.

---

FireCanvas — an infinite sketching canvas with programmable,
data-connected objects.

## In this release (v0.9.0)

- **Email box** (Data): reads one mail folder over IMAP with filters (sender,
  subject, text, unread, age) and emits the matching messages as a set. Set up
  the account under Objects ▸ Mail accounts. Nothing in the mailbox is changed.
  Password or app password only (no OAuth, so Microsoft 365 does not work).
  Tested against a stand-in server, not yet a real one.
- The Snap package carries its Store description and links.

**Security:** scripts are not sandboxed. The permission prompts cover the
injected `fetch`, `fs`, `db`, `ai` and `mail` APIs only; a script can reach the
runtime's own file and process APIs, including the files that hold your AI keys
and mail passwords. Open only documents whose scripts you trust. This applies to
`firecanvas run` and `--mcp` too: an agent connected over MCP can write and run
scripts, so it can run any code as you. Connect only agents you trust with your
account.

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
