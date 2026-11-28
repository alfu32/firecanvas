# Microsoft Store listing + submission

## Listing fields (source of truth: `description.md` in this directory)

| Field | Value |
|---|---|
| Display name | FireCanvas |
| Short description | Infinite sketching canvas with programmable, data-connected objects. |
| Description | Long description from `description.md` (≤ 10 000 chars — it fits) |
| Category | Productivity → Graphics & Design; secondary: Developer tools |
| Screenshots | `screenshots/firecanvas-main-canvas.png` (MS Store requires ≥ 1 PNG, 1366×768 or larger, 16:9 preferred — current capture is 1360×860, accepted) |
| Keywords | from `description.md` |
| Copyright/trademark | alfu32 |
| Support contact | ioan.alferaru@gmail.com |
| Website | https://github.com/alfu32/firecanvas |

## Identity (reserved in Partner Center — confirmed 2026-11-28)

- Package Identity Name: `K3D0.firecanvas`
- Publisher (Identity): `CN=7F0CBC95-8035-4AF2-9B17-C38D58351CE5`
- PublisherDisplayName: `K3D0`
- Package Family Name (PFN): `K3D0.firecanvas_tfmtd4yrk952g`
- Package SID: `S-1-15-2-2529144522-3736516710-580112144-1563798243-590539206-4094200596-312702310`
- Store ID: `9PGFMM75XLSG`
- Store deep link / Web Store URL: available after the product is live.

## Submission steps (Win32/MSI route — no repackaging needed)

1. Reserve the app name in [Partner Center](https://partner.microsoft.com/dashboard).
2. Record the identity values above.
3. Create a submission → upload the CI-built `FireCanvas_<version>_x64_en-US.msi`
   (Partner Center accepts Win32 MSI/EXE installers and wraps them).
4. Fill the listing fields + screenshots; complete the age-rating
   questionnaire (drawing/tool app — expect Everyone/3+).
5. Submit for certification (typical review: 1–3 business days).

## Notes

- The MSI is built unsigned in CI; for the Store this is fine (Microsoft
  signs on distribution). For direct distribution outside the Store,
  code-signing with an EV/OV cert is recommended later (TASKS 15.5).
- No MSIX build step exists yet; if a Store route requires MSIX, use the
  MSIX Packaging Tool on the NSIS/MSI installer or add
  `tauri-plugin`-based MSIX in a later task.
- Age rating content declarations: no user-generated content sharing, no
  online services required; scripts run locally.
