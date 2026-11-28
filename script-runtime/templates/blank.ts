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

// ---------------------------------------------------------------------------
// SAMPLE: object prototypes — properties & hotspots (DESIGN.md §5.3, D-019).
// Uncomment to activate. When this object is placed as an INSTANCE of a
// prototype (prototype browser → instantiate), every hook additionally
// receives:
//
//  - args.prototype  → { id, name } of the prototype (null for plain objects);
//  - args.properties → resolved property values: the instance's own values
//    (Instance scope, edited per instance) layered over the prototype's
//    defaults (Prototype scope, shared and propagated);
//  - args.hotspots   → resolved positions, prototype-local coordinates:
//    { [key]: { reference: [x, y], current: [x, y] } } — `reference` is the
//    prototype-level point, `current` is where the hotspot sits now
//    (instance-dragged for mode: Instance; equal to `reference` for
//    mode: Prototype);
//  - args.changed    → on the onUpdate re-dispatch caused by a property set
//    ({ property: key }) or a hotspot move ({ hotspot: key }) — absent on
//    plain data refreshes, so you can react selectively.
// ---------------------------------------------------------------------------

// export function onUpdate(args): DrawCmd[] {
//   const cmds = [
//     canvas.rect(0, 0, args.width, args.height, { fill: "#1e222aff", radius: 8 }),
//   ];
//   if (args.prototype) {
//     cmds.push(canvas.text(16, 32, `instance of “${args.prototype.name}”`, {
//       size: 14, color: "#e6e6e6ff",
//     }));
//   }
//   // Declared property → a live knob (the instance properties panel edits
//   // it; a change re-dispatches onUpdate with args.changed.property === key).
//   const label = String(args.properties?.label ?? "Blank object");
//   cmds.push(canvas.text(16, 56, label, { size: 12, color: "#9aa0a6ff" }));
//   // Hotspot → an anchor handle the user can drag on the canvas (mode:
//   // Instance); draw a marker at its current point:
//   const handle = args.hotspots?.handle;
//   if (handle) {
//     cmds.push(canvas.circle(handle.current[0], handle.current[1], 4, {
//       fill: "#4cc2ffff",
//     }));
//   }
//   // React selectively to WHAT changed (§5.3 change triggers):
//   if (args.changed?.property === "label") {
//     // the label property was just set on this instance (or propagated)
//   }
//   if (args.changed?.hotspot === "handle") {
//     // the hotspot was just moved — recompute whatever depends on it
//   }
//   return cmds;
// }
//
// A script can also MOVE an instance hotspot programmatically (async, through
// the backend ops layer — a *cross-entity* move gives the moved-to instance
// onUpdate with args.changed = { hotspot: key }; moving your own does not
// re-dispatch you):
//   import { model } from "firecanvas";
//   await model.set_hotspot(args.self.entityId, "handle", [20, 30]);
