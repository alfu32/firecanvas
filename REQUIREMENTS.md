# FireCanvas — original requirements (user enounce)

This is the initial statement of the project, given by the user on 2025-11-26,
preserved verbatim as the source of truth for scope. Refinements agreed in the
founding conversation are listed after it.

## Enounce (original, verbatim)

> using rust, gpui we will design a crossplatform UI app that proposes the user
> an infinite canavas where they can sketch their ideas using drawing primitives,
> text boxes, tables, images or directly taking screenshots of display/window/
> desktop selection ( rectangular, circular, freeform ) the enitties the user
> draws are modifyiable ( text editable, font,font size, line, fill,background
> color). the app will save in its own native format ( can very well be json
> with a different extension ), or export as pdf, html, png/jpeg/gif. The canvas
> can also have programable objects, the user will define a javascript script
> that has the following function: script body is executed at object class
> initialisation, it can create scoped (to object prototype) traits that are
> shared by all objects instances, function onCreate(arguments...) that is
> executed once when the object is created and the hook function onUpdate(
> arguments ...) that is called whenever the underlying data of the object
> changes.
>
> one of the arguments received is a canvas object that exposes an api that can
> be used to draw on the canvas, the drawing however will be in coordinates
> relative to the anchor of the object. i would bundle javascript core to support
> the programming functionality.

## Decisions taken in the founding conversation

1. **Scripting engine:** `rquickjs` (QuickJS) instead of Apple JavaScriptCore —
   JSC has no viable cross-platform Rust embedding (rusty-jsc is vestigial,
   Linux/Windows would need WebKitGTK at runtime). QuickJS is the practical
   "bundled JS core".
2. **Location:** project lives at `~/Development/firecanvas`; this folder is the
   single home of the project and its conversation context.
3. **Process:** full speed — architecture doc + core canvas shell first
   (milestone plan in `DESIGN.md` §6).
4. **(2025-11-26, v2 pivot — user-confirmed)** UI stack moves from GPUI to
   **Tauri** (Rust backend + webview front-end with Monaco); scripting moves
   from QuickJS to a **Bun sidecar** (TypeScript primary, JavaScript accepted);
   DB access is an imperative script API with **no bundled refresh scheduling**
   — script authors schedule their own refresh. `firecanvas-core` is retained;
   the GPUI app and QuickJS engine are archived under `legacy/`. See
   `DESIGN.md` v2 and §9 milestones 5–12.

## Milestone 1 scope (agreed)

GPUI window, pan/zoom infinite canvas, rect/ellipse/line/ink/text creation,
selection + move, inspector with editable fill/stroke/font, `.fcx` save/load.
Then: scripted objects, images/tables/screenshots, exports (pdf/html/png/jpeg/gif).
