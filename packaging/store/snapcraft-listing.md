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

## Publishing steps

1. `sudo snap install snapcraft --classic` (+ `multipass` or lxd for builds,
   or use the CI snap job's artifact).
2. Register the name once: `snapcraft register firecanvas`
   <!-- TODO(store-identity): user provides the registered snap name; if
        different from `firecanvas`, update `name:` in ./../../snapcraft.yaml
        and the metainfo launchable. -->
3. Upload + release:
   ```bash
   snapcraft upload firecanvas_0.1.0_amd64.snap --release=stable
   ```
4. In the Snap Store dashboard, paste the listing fields above and upload the
   screenshots.

## Notes

- The snap is built by the CI `snap` job (`snapcore/action-build`), marked
  `continue-on-error` until the pipeline is proven (TASKS 15.4).
- The snap needs the `gnome` extension for the webkit2gtk runtime; the
  sidecar dist is bundled inside the snap and materialized to
  `$SNAP_USER_CACHE` by the launcher's cache step (D-023).
