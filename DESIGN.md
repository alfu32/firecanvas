# FireCanvas — design document

Infinite sketching canvas in Rust + GPUI, cross-platform (Linux, macOS, Windows),
with programmable objects driven by an embedded JavaScript engine (QuickJS via `rquickjs`).

## 1. Product scope

- Infinite canvas: pan (drag / space+drag / trackpad), zoom (scroll, pinch), arbitrary
  translation of the camera across an unbounded 2D world.
- Entities: rectangle, ellipse, line, freehand ink (path), text box, image, table,
  scripted object, screenshot embed.
- Every entity is modifyable: move, resize, rotate; style = fill, stroke (color + width),
  font family/size/weight for text; z-order.
- Screenshots: rectangular, circular (clipped), freeform region; sources: full desktop,
  single window (via OS compositor / portal APIs), user selection drag on a source surface.
- Persistence: native format `*.fcx` (JSON, gzip-optional, versioned) — a faithful dump of
  the document model including scripts.
- Export: PNG / JPEG / GIF (rasterize offscreen), PDF (vector), HTML (self-contained viewer).
- Programmable objects: a user script defines a class of objects; instances run
  `onCreate(args)` once and `onUpdate(args)` whenever the underlying data changes.

## 2. Workspace layout

```
crates/firecanvas-core     domain model, geometry, hit-testing, .fcx serialization
crates/firecanvas-script   QuickJS embedding, JS object model, canvas display-list API
src/                       the GPUI application (workspace root crate `firecanvas`)
```

The app depends on core + script. Core does not depend on GPUI; script does not
depend on GPUI. This keeps the model testable headless and the renderer swappable.

## 3. Data model (`firecanvas-core`)

```rust
EntityId = u64

struct Entity {
    id: EntityId,
    kind: EntityKind,        // Rect | Ellipse | Line | Ink | Text | Image | Table | Scripted | Screenshot
    anchor: Point,           // world coords of the object anchor (top-left)
    size: Size,
    rotation: Deg,
    style: Style,            // fill, stroke, stroke_width, opacity, font_*
    text: Option<TextData>,  // content + runs when kind == Text
    script: Option<ScriptData>, // source, init args, instance data
    data: serde_json::Value, // per-kind payload (ink points, table cells, image bytes ref)
}

struct Document {
    version: u32,            // format version
    next_id: EntityId,
    entities: Vec<Entity>,   // paint order == vector order (z-order)
    camera: Camera,          // saved viewport
}
```

`.fcx` file = JSON `{ "magic": "firecanvas", "version": 1, "document": ... }`.

Camera: `{ pan: (f32,f32), zoom: f32 }`; transform screen↔world is
`screen = (world + pan_offset) * zoom` inverted.

## 4. Scripted objects (`firecanvas-script`)

- Engine: `rquickjs` (QuickJS), one `Runtime` per document, sandboxed: no std modules
  exposed beyond what we allow; time budget enforced via interrupt handler.
- A script source defines one object class. Evaluation model:

```
script body            → executed once at class initialisation.
                         May define consts/helpers and attach "traits" onto the
                         object prototype: shared by every instance of the class.
                         Must end by leaving (or returning) a class object with
                         optional hooks.
hook onCreate(args)    → called once, when an instance is placed on the canvas.
hook onUpdate(args)    → called whenever instance data (position, size, style,
                         user payload) changes.
```

- `args` always contains `canvas` — a drawing API whose coordinates are **relative to
  the instance anchor**. Exposed methods (all return a fresh display-list frame):

```
canvas.line(x1,y1,x2,y2, {color,width})
canvas.rect(x,y,w,h, {fill,stroke,strokeWidth,radius})
canvas.circle(cx,cy,r, {fill,stroke,strokeWidth})
canvas.path([[x,y],...], {color,width,close})
canvas.text(x,y,str, {size,color,weight,family,align})
canvas.clear()
```

- The engine turns those calls into a `DrawList` (a serde-friendly vector of commands).
  The GPUI renderer paints `DrawList` translated by the instance anchor and camera.
- Instance state a script can keep in closure locals; `onUpdate` gets fresh data in `args.data`.
- Failure handling: script exceptions surface in the inspector as a per-entity error badge;
  a broken script never takes down the app (interrupt + timeout + exception capture).

## 5. Application (GPUI)

- Single window, three regions: toolbar (tool buttons), canvas viewport, right-side
  inspector (selection properties + script editor for scripted objects).
- Canvas rendering: one `canvas()` element paints entities in world order with the
  camera transform; text entities painted via GPUI text layout pipeline.
- Interaction state machine: idle → (tool-dependent) ephemeral draw/select drag → commit.
- Undo/redo: command stack of inverse `Document` mutations (later milestone).

## 6. Milestones

1. **Shell** — GPUI window, pan/zoom infinite canvas, rect/ellipse/line/ink/text creation,
   selection + move, inspector with editable fill/stroke/font, `.fcx` save/load.  ← current
2. Scripted objects + `onCreate`/`onUpdate` + inspector script editor.
3. Images, tables, screenshots (X11/Wayland portals behind a cross-platform abstraction).
4. Export (PNG/JPEG/PDF/HTML/GIF), undo/redo, copy/paste, grid snapping.

## 7. Dependency notes

- `gpui 0.2.x` — Zed's GPU UI framework (crates.io).
- `rquickjs` — QuickJS engine, sandboxable, no external runtime.
- `serde / serde_json` — `.fcx` native format.
- Screenshot and export backends arrive in milestones 3–4.
