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

## Submission steps (MSIX)

1. Create a submission in [Partner Center](https://partner.microsoft.com/dashboard).
2. Upload the release's `FireCanvas_<version>_x64.msix`. Its identity matches
   the table above (`packaging/windows/AppxManifest.xml`); the package version
   is `1.(X*1000+Y).Z.0` for release `X.Y.Z`. The Store re-signs it.
3. Justify the `runFullTrust` capability (desktop application).
4. Fill the listing fields + screenshots; complete the age-rating
   questionnaire (drawing/tool app — expect Everyone/3+).
5. Submit for certification (typical review: 1–3 business days).

## Notes

- Outside the Store, packages are signed with the self-signed publisher
  certificate (D-030, `packaging/windows/README.md`).
- Age rating content declarations: no user-generated content sharing, no
  online services required; scripts run locally.
