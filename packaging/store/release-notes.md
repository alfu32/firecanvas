# FireCanvas release notes (durable)

Used as the GitHub Release body when a tag is pushed (CI: `gh release create
--notes-file packaging/store/release-notes.md`). Keep it version-agnostic;
per-version highlights go under "In this release" — update before tagging.

---

FireCanvas — an infinite sketching canvas with programmable,
data-connected objects.

## In this release (v0.26.0)

- **Table file can write records:** a new records input and a primary key
  property. A matching key updates the supplied columns, a new key inserts; with
  no key, records are appended. Only UTF-8 **CSV and TSV** are written. Excel,
  OpenDocument and HTML files are refused, because rewriting them would lose
  formatting, formulas and other sheets.
- The same value is not written twice, if the document is saved after the write.
  Closing without saving can write it again (a duplicate when appending).
- Values starting with `=` are written as given; spreadsheet programs treat them
  as formulas.
- New outputs: **JSON** (objects), **rows as lists** (`row[0]`...) and
  **headers**. New **CSV to JSON** box.
- Add a new Table file to get the new ports; boxes in existing documents keep
  their earlier interface. Web apps do not write files.

![Records written by primary key, rows as lists beside](https://raw.githubusercontent.com/alfu32/firecanvas/v0.26.0/docs/screenshots/table-upsert.png)

**Security:** scripts are not sandboxed. The permission prompts cover the
injected `fetch`, `fs`, `table`, `db`, `ai` and `mail` APIs only; a script can
reach the runtime's own file and process APIs, including the files that hold
your AI keys, API keys, mail passwords and mail sign-ins. In a web app every
script can reach the keys, files and sign-ins you give the page. Open only
documents and web apps whose scripts you trust. This applies to `firecanvas run`
and `--mcp` too: an agent connected over MCP can write and run scripts, so it can
run any code as you. Connect only agents you trust with your account.

**Not available yet:** capturing a rectangle, circle or freehand screen area.

## Install

Pick the asset for your platform from below. Every artifact's SHA-256 is in
`SHA256SUMS.txt`.

| Platform | Asset | Notes |
|---|---|---|
| Linux x86_64 | `*.AppImage`, `.deb`, `.rpm`, `firecanvas-*-linux-x86_64.tar.gz` | AppImage: chmod +x and run |
| Linux aarch64 | same set, `aarch64`/`arm64` | |
| macOS (universal) | `*.dmg` | self-signed, not notarized — allow it once under System Settings ▸ Privacy & Security |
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
