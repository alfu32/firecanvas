# Canvas frame cost in the real window (#136 step 1, #135 follow-up)

Measured 2026-12-26 on HEAD `030525d` (v0.34.0) against the pre-optimisation
commit `0fc6fe4` (before #135: no wheel coalescing, no culling).

## Environment and method

- Real Tauri window (WebKitGTK, debug profile with `opt-level` as in the
  workspace `dev` profile), on a private Xvfb display (1400x900x24), X11 backend,
  `WEBKIT_DISABLE_DMABUF_RENDERER=1`, window 1360x860 (canvas about 828x628 CSS
  px next to the side panels; `devicePixelRatio` 1). **Software rendering**:
  absolute numbers are not those of a GPU desktop. Read the relative numbers.
- Machine load: 1-minute load average before every run was 0.4 to 1.5 (limit
  was 2; each run waited until below 2; the app and Xvfb themselves account for
  about 1). Load at the end of runs was in the same range. 8 cores.
- Both versions built with a temporary counter injected into the paint effect of
  `CanvasView.tsx` (in git worktrees, nothing committed, nothing left in the
  tree). It records, per paint of the main canvas: total JS time of the effect
  (`performance.now`), the part before the grid (setup), the entity loop
  (everything between the grid and the copy, including the overlay and ports
  passes, which are empty here), the final `screen.drawImage(buffer)` copy,
  the time from `setCamera` to the start of the effect (React render + commit,
  "render"), and `resolveInstances`. Samples were posted once a second to a
  local HTTP sink.
- Documents: N entities on a grid (cells of 160x110 world units), a quarter each
  of Rect, Ellipse, Line and Text (default style). A fourth document kind
  ("no text") has 10 000 entities of Rect/Ellipse/Line only. No instances or
  links (`resolveInstances` therefore costs 0 per paint, it only runs when the
  snapshot changes). Opened through the toolbar menu and the GTK file dialog.
- Zoom 0.4: the canvas shows about 2000x1500 world units, so all 100, about 20 %
  of 1 000 and about 2 % of 10 000 entities are in view. Zoom 4: about 200x150
  world units, 2 to 4 entities in view whatever N is.
- Input by `xdotool`: zoom = wheel clicks 4 up / 4 down alternating (about 100
  events/s, 16 s); pan = middle-button drag in a circle of 120 px (about 120
  mouse moves/s, 5 s). The paint rate is therefore partly **limited by the
  input rate**, not only by the frame cost: with cheap frames (100 entities) the
  rate is what xdotool delivers (pan about 50 paints/s), with expensive frames
  the frame cost is the limit. `ms per paint` is the reliable number.
- Zoom caveat: alternating wheel clicks do not return exactly to the start zoom;
  the old build, which repaints per wheel event, drifted differently from the new
  one (average zoom is in the table). The zoom rows are therefore not the same
  scene; the pan rows are at a fixed zoom and are the clean comparison.
- Idle (nothing moving): 0 main-canvas paints per second on both versions.
  `requestAnimationFrame` ticks 62/s idle, 70 to 150/s under input (not a
  display frame rate).

## Results: pan (fixed zoom, the clean comparison)

`paint ms` = whole JS paint effect (grid + entities + copy); `render` = React
render + commit before the effect (new build: from the rAF callback).

| entities | zoom | build | paints/s | paint ms | of which entities | copy ms | render ms | paint+render |
|---|---|---|---|---|---|---|---|---|
| 100 | 0.4 | old | 38 | 3.2 | 2.2 | 0.4 | 1.5 | 4.7 |
| 100 | 0.4 | new | 50 | 2.8 | 2.0 | 0.4 | 1.8 | 4.6 |
| 100 | 4 | old | 45 | 3.1 | 2.2 | 0.5 | 1.5 | 4.6 |
| 100 | 4 | new | 50 | 2.2 | 1.4 | 0.4 | 1.7 | 3.9 |
| 1 000 | 0.4 | old | 46 | 14.3 | 13.4 | 0.4 | 1.5 | 15.8 |
| 1 000 | 0.4 | new | 48 | 10.9 | 10.2 | 0.4 | 2.0 | 12.9 |
| 1 000 | 4 | old | 47 | 13.6 | 12.6 | 0.4 | 1.4 | 15.0 |
| 1 000 | 4 | new | 43 | 8.6 | 7.6 | 0.4 | 2.3 | 10.9 |
| 10 000 | 0.4 | old | 7.4 | 121.9 | 121.1 | 0.2 | 0.5 | 122.4 |
| 10 000 | 0.4 | new | 10.7 | 76.7 | 76.0 | 0.4 | 3.5 | 80.3 |
| 10 000 | 4 | old | 6.7 | 127.7 | 126.7 | 0.3 | 0.6 | 128.3 |
| 10 000 | 4 | new | 11.4 | 72.6 | 71.6 | 0.4 | 3.0 | 75.6 |
| 10 000, no text | 0.4 | old | 21.6 | 36.4 | 35.5 | 0.3 | 0.6 | 37.0 |
| 10 000, no text | 0.4 | new | 51.2 | 7.2 | 6.3 | 0.4 | 2.1 | 9.4 |
| 10 000, no text | 4 | old | 21.1 | 37.3 | 36.4 | 0.4 | 0.6 | 37.9 |
| 10 000, no text | 4 | new | 51.6 | 5.1 | 4.2 | 0.4 | 2.1 | 7.1 |

## Results: zoom (wheel; scenes not identical, see zoom caveat)

| entities | start zoom | build | paints/s | paint ms | of which entities | render ms | average zoom |
|---|---|---|---|---|---|---|---|
| 100 | 0.4 | old | 98 | 2.7 | 1.9 | 1.0 | 0.31 |
| 100 | 0.4 | new | 91 | 3.1 | 2.0 | 1.8 | 0.53 |
| 100 | 4 | old | 90 | 3.9 | 3.1 | 1.1 | 4.59 |
| 100 | 4 | new | 84 | 2.1 | 1.3 | 1.8 | 5.31 |
| 1 000 | 0.4 | old | 48 | 15.9 | 14.9 | 0.9 | 1.47 |
| 1 000 | 0.4 | new | 63 | 10.6 | 9.7 | 2.2 | 0.53 |
| 1 000 | 4 | old | 52 | 14.5 | 13.6 | 1.0 | 13.6 |
| 1 000 | 4 | new | 74 | 8.1 | 7.3 | 2.8 | 5.32 |
| 10 000 | 0.4 | old | 6.8 | 139.5 | 138.4 | 1.6 | 1.17 |
| 10 000 | 0.4 | new | 11.4 | 81.0 | 80.0 | 2.8 | 0.52 |
| 10 000 | 4 | old | 6.9 | 138.2 | 137.3 | 1.4 | 27.5 |
| 10 000 | 4 | new | 11.9 | 77.5 | 76.5 | 2.4 | 5.30 |
| 10 000, no text | 0.4 | old | 24 | 36.2 | 35.2 | 1.1 | 0.32 |
| 10 000, no text | 0.4 | new | 82 | 6.7 | 5.9 | 3.0 | 0.53 |
| 10 000, no text | 4 | old | 24 | 36.5 | 35.6 | 1.2 | 4.98 |
| 10 000, no text | 4 | new | 87 | 4.9 | 4.1 | 2.4 | 5.32 |

`resolveInstances`: not measurable (0.00 ms per paint) with these documents;
it is memoised and does not run on camera changes. The `copy` (the JS call of
`drawImage(buffer)`) is 0.3 to 0.5 ms everywhere.

## Where the time goes

1. **Entity loop dominates.** At 1 000 entities and up it is 90 to 99 % of the
   JS paint time. The grid costs 0.2 to 0.7 ms, the copy 0.4 ms, React render
   about 1 to 3 ms.
2. **Text is not culled** (`CULLABLE` in `ui/src/canvas/draw.ts` has Rect,
   Ellipse, Path, Line, Ink only), so it is drawn (`save`, font, `fillText`,
   `restore`) on every paint wherever it is. With a quarter of the entities as
   text, the 10 000 document costs 72 to 77 ms per paint (11 paints/s) even at
   zoom 4 with 2 to 4 entities in view; the same document without text costs
   5 to 7 ms (51 paints/s on pan, 82 to 87 on zoom). Text alone is therefore
   about 70 ms per 2 500 text entities, about 28 microseconds each. The 1 000
   document is the same story (250 texts, 7 to 10 ms at zoom 4 with nothing
   in view).
3. **Culling works for what it covers.** Without text, 10 000 entities: old 36 ms
   per paint, new 5 to 7 ms (pan, fixed zoom), 21 -> 51 paints/s (input-limited).
   The residual 4 to 6 ms at 10 000 culled entities is the per-paint pass over
   all entities (the `map(applyPreview).map(paths.preview)` copies plus the
   bounds test), about 0.4 microseconds per entity.
4. **Coalescing**: on wheel, old and new have the same cost per paint; the expected gain
   is fewer paints per burst (not measured here: the burst phase of my script was too short to sample). Where the
   frame cost is already tiny it does not show in paints/s. The numbers above
   mostly reflect culling, not coalescing; with xdotool's rate (about 100
   events/s, about one event per rAF frame) coalescing has little to do.
5. **Outside the JS paint** (per-process CPU time during a 5.3 s pan, new
   build, threads of `WebKitWebProcess`): the web process main thread was busy
   53 % at 100 entities (JS paint + render = 23 % of it; the other 30 %, about
   6 ms per frame, is WebKit painting the canvas/page and event handling), 91 %
   at 1 000 entities (JS 62 %, other about 6 ms per frame), 105 % at 10 000
   (JS-bound, a saturated thread). The UI process (GTK) used about 20 % of one
   core at 100 to 1 000 entities, Xvfb about 8 %, the JIT worker about 5 %. So
   canvas-to-screen compositing in WebKitGTK costs a roughly constant 5 to 6 ms
   per frame on this software setup, independent of the number of entities; it is
   not a profile of the GPU path. It was not separable further with the tools at
   hand (no WebKit inspector timeline in the headless session).

## Conclusion

- The 2D canvas path is **not** the bottleneck for ordinary documents: 100
  entities cost 4 to 5 ms per frame of which about 6 ms more is WebKit's own
  presenting, in total below a 16 ms frame; the `drawImage` copy is cheap in JS.
- It becomes the bottleneck through the **entity loop** when entities are
  expensive and not culled. In this software setup a 1 000-entity document with
  text is 11 to 13 ms of JS plus about 6 ms presenting (just inside 60 fps, not
  with headroom on a slower machine) and 10 000 with text is 11 paints/s.
- The #135 optimisations are confirmed with numbers where they apply: culling
  takes 10 000 shapes from 36 ms to 5 to 7 ms per paint (5 to 7x), at zoom 0.4
  and at zoom 4 alike. Text and other uncullable kinds (Table, Image, Scripted,
  Report) are not covered and erase most of the gain on a typical document.
- These numbers do not by themselves justify a raylib offscreen renderer: the
  expensive part is per-entity JS draw calls that cheap fixes remove, and a
  raylib frame would still cross the same WebKit compositing step (5 to 6 ms
  here) plus a transport cost.

## Cheap improvements the numbers justify (not done here)

1. Cull Text (and Table/Image/Scripted/Report boxes, which all have a size)
   with the same bounds test; expected: 10 000 with text from about 75 ms to
   about 7 ms per paint.
2. Do not copy the entity arrays per paint (`activeEntities.map(applyPreview)
   .map(paths.preview)`): apply the preview only to the entities that have one;
   expected: the residual 4 ms at 10 000 culled entities.
3. Spatial index (grid or R-tree) over world bounds for the cull pass, only if
   100 000 entity documents matter; at 10 000 the linear pass is 4 to 6 ms.
4. Optional: cache the text layout (font string, measured width) per entity, and
   draw text as a plain rectangle below a minimum on-screen size.
5. Consider whether the main canvas still needs `willReadFrequently: true` and
   the intermediate buffer copy: the copy is 0.4 ms in JS, but a software canvas
   must be rasterised by WebKit on its main thread (the 5 to 6 ms of non-JS web
   process time); that is a separate experiment (GPU canvas is excluded by #104).

## Not measured / limits

- The user's GPU session and Wayland/HiDPI (device pixel ratio 2) were not
  reachable; HiDPI quadruples the canvas pixels and was not tested.
- True presented frame rate and frame latency (no display): only paints per
  second of the effect and rAF ticks. The paint rate is limited by xdotool's
  event rate when frames are cheap.
- Linked boxes / instances (`resolveInstances` under load) and images, tables,
  scripted drawings, selection overlays: not included in the test documents.
- The zoom scenes of old and new builds are not identical (zoom drift), so use
  the pan table for the old/new comparison.
- Single run per scenario (6 to 12 one-second samples each); variation between
  seconds was about 5 to 10 %.

## After culling text, tables and images (v0.34.1)

Same method, 10,000 entities (a quarter of them texts), pan at fixed zoom, ms
per paint (JS paint effect), software rendering on Xvfb:

| zoom | before | after |
|---|---|---|
| 0.4 | 77.7 | 9.7 |
| 4 | 70.9 | 5.6 |

The text bounds use the font as drawn (never below 6 px), found by comparing 24
screenshot pairs of the old and new build; after that fix all pairs are
identical.
