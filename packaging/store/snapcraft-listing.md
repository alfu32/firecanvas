# Snap Store listing + publishing

## Listing fields (source of truth: `description.md` in this directory)

| Field | Value |
|---|---|
| Title | FireCanvas |
| Summary | Infinite sketching canvas with programmable, data-connected objects. |
| Description | Long description from `description.md` |
| Categories | Graphics (primary), Utility (secondary) |
| Screenshots | `screenshots/firecanvas-main-canvas.png` (add 2–4 more; Snap prefers 16:9, ≥ 1280×720) |
| Contact | ioan.alferaru@gmail.com |
| Website | https://github.com/alfu32/firecanvas |

## What the snap itself carries

Title, summary, description, links and icon come from `snapcraft.yaml`. After an
upload, push them to the Store with
`snapcraft upload-metadata <file>.snap --force`.

Screenshots and category are set in the dashboard (license: Proprietary)
(https://snapcraft.io/firecanvas/listing): upload up to five of the
ten images of `msstore/screenshots/`, for example `1-home`, `2-streams`,
`3-dashboard`, `6-tables` and `9-json-composer`.

## Publishing steps

1. `sudo snap install snapcraft --classic` (+ `multipass` or lxd for builds,
   or use the CI snap job's artifact).
2. Register the name once: `snapcraft register firecanvas` (the confirmed
   snap name, matching `name:` in `snapcraft.yaml`).
3. Upload + release:
   ```bash
   snapcraft upload firecanvas_0.32.0_amd64.snap --release=edge
   # after testing: snapcraft release firecanvas <revision> stable
   ```
4. In the Snap Store dashboard, paste the listing fields above and upload the
   screenshots.

## Notes

- The snap is built by the CI `snap` job (`snapcore/action-build`), marked
  `continue-on-error` until the pipeline is proven (TASKS 15.4).
- The snap needs the `gnome` extension for the webkit2gtk runtime; the
  sidecar dist is bundled inside the snap and materialized to
  `$SNAP_USER_CACHE` by the launcher's cache step (D-023).
