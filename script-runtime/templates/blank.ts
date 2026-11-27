// ============================================================================
// FireCanvas component template: `blank`
// ============================================================================
// Minimal scripted object: a draw surface with no component UI panel.
// Scaffold via `component.create("blank")`. Delete what you don't need.
//
// Semantics (DESIGN.md §5):
//  - Hooks RETURN drawables — they never paint directly (D-010). Whatever a
//    hook returns becomes the object's draw frame; the host diffs it against
//    the previous frame, so returning identical output is free (no repaint).
//  - Coordinates are relative to the object's anchor (0,0 = top-left).
//  - Timers are available; call `refresh()` inside one to request an
//    `onUpdate` pass (script authors schedule their own refreshes, D-006).
// ============================================================================

import { canvas, type DrawCmd } from "firecanvas";

// ---------------------------------------------------------------------------
// MANDATORY: at least one of onCreate / onUpdate must exist, or the object
// has nothing to draw. Below is working sample code — replace it.
// ---------------------------------------------------------------------------

export function onCreate(args): DrawCmd[] {
  const { width, height } = args;
  return [
    canvas.rect(0, 0, width, height, { fill: "#1e222aff", radius: 8 }),
    canvas.text(16, 32, "Blank object", { size: 16, color: "#e6e6e6ff" }),
  ];
}

// Called whenever the instance data changes (or refresh() is requested).
// Returning `canvas.done()` keeps the previous frame untouched (D-010).
export function onUpdate(args): DrawCmd[] {
  return [
    canvas.rect(0, 0, args.width, args.height, { fill: "#1e222aff", radius: 8 }),
    canvas.text(16, 32, JSON.stringify(args.data ?? {}), { size: 12, color: "#9aa0a6ff", family: "monospace" }),
  ];
}
