# FireCanvas — store & release publishing kit

Everything needed to publish FireCanvas beyond GitHub Releases. The CI
release pipeline (`.github/workflows/release.yml`) produces the artifacts;
this directory holds the human/store-facing material and the manual steps.

```
packaging/
├── env.sh                      shared release env (VERSION/BUILD_DATE/BUILD_SHA — Craft convention)
├── windows/                    MSIX manifest + packaging, signing script, publisher certificate
├── linux/package.sh            portable tar.gz in Craft naming <app>-<version>-linux-<arch>.tar.gz
├── appstream/                  AppStream metainfo (AppGlider / Linux app store visibility)
│   └── io.github.alfu32.firecanvas.metainfo.xml
├── store/
│   ├── README.md               this file — the publishing checklist
│   ├── description.md          canonical store description (title/summary/long text/features)
│   ├── release-notes.md        durable release notes used by the CI release job
│   ├── snapcraft-listing.md    Snap Store listing fields + screenshots requirements
│   ├── msstore-listing.md      Microsoft Store listing fields + submission checklist
│   └── screenshots/            real captures from the running app
└── (snapcraft.yaml lives at the repository root — snapcraft requires it)
```

## Checklist — cutting a release

1. Pick the version by semantic versioning (D-030) and bump it in
   `src-tauri/tauri.conf.json` (CI reads it), the crate and `package.json`
   versions, `snapcraft.yaml` and `Cargo.lock`.
2. Update the `<releases>` entry in
   `packaging/appstream/io.github.alfu32.firecanvas.metainfo.xml`.
3. Update `packaging/store/release-notes.md` if this release needs more than
   the standing text.
4. Commit, tag `vX.Y.Z`, push master + the tag → the release workflow builds
   the matrix and publishes the GitHub Release with `SHA256SUMS.txt`.

## Checklist — Snap Store (manual; name `firecanvas`)

- [ ] Register the snap name (`snapcraft register firecanvas`).
- [ ] `snapcraft upload firecanvas_*.snap --release=stable` (artifact from CI snap job).
- [ ] Fill the listing fields from `packaging/store/snapcraft-listing.md`
      (summary, description, categories, screenshots from `screenshots/`).

## Checklist — Microsoft Store (manual; identity confirmed 2026-11-28)

- [x] Reserve the app name in Partner Center — identity recorded in
      `msstore-listing.md` (`K3D0.firecanvas`, Store ID `9PGFMM75XLSG`).
- [ ] Create a submission → upload the release's `.msix`.
- [ ] Fill the listing from `packaging/store/msstore-listing.md`
      (description, screenshots 1366×768+, categories, age rating).

## Checklist — AppGlider (Craft conventions)

- [ ] AppStream metainfo present + valid (`appstreamcli validate`).
- [ ] AppImage per release + `SHA256SUMS.txt` (CI does both).
- [ ] Predictable asset names (`<app>-<version>-<os>-<arch>` for tarballs,
      Tauri's `<App>_<version>_<arch>` for bundles).

## Screenshots

`screenshots/firecanvas-main-canvas.png` is a real capture of the running
app (1360×860, scripted KPI card + data table + inspector). When M11 window
picking and more demo documents land, add richer captures (prototype editor,
dark theme, script editor with Monaco) and reference them in the metainfo +
store listings.

## Microsoft Store listing (import by folder)

1. `python3 -I packaging/store/msstore_artwork.py` (logos, needs inkscape) and
   `python3 -I packaging/store/msstore_listing.py` (writes
   `msstore/listing.csv` from `msstore-export.csv`; texts for en-us, af, ar,
   fr, de, hu, ro, es live in the script).
2. Partner Center ▸ the submission ▸ Store listings ▸ **Import listings** ▸
   upload the `packaging/store/msstore` folder.
3. Submit the `.msix` of a release that has what the listing and screenshots
   show (v0.28.0 or later: the JSON tools, run buttons).

The translations are machine-written and unreviewed. Screenshots (1600×900)
were taken on Linux from v0.28.0; the list is in `msstore-listing.md`.

## Privacy policy address

Partner Center ▸ Properties asks for one: https://github.com/alfu32/firecanvas/blob/master/PRIVACY.md
