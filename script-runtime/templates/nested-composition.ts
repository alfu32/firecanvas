// ============================================================================
// FireCanvas component template: `nested-composition`
// ============================================================================
// A NESTED-COMPOSITION prototype (DESIGN.md §5.4, D-025, M16): this script
// renders only the scripted part — a decorative frame — while the children
// (separate InstanceNode placements inside the prototype definition) are
// composited by the BACKEND, on top of / around the script drawables. The
// script never draws, enumerates or positions the children; it just frames
// whatever the definition places inside it.
//
// Scaffold via `component.create("nested-composition")`. To use as a
// prototype: create a prototype from this script, add child placements
// (prototype editor → place other prototypes inside it), then instantiate.
// ============================================================================

import { canvas } from "firecanvas";
import type { DrawCmd, UiNode } from "firecanvas";

// ---------------------------------------------------------------------------
// Tunables — declared prototype properties would arrive resolved in
// args.properties (instance values over prototype defaults, §2.12); these
// defaults let the template render standalone.
// ---------------------------------------------------------------------------

let padding = 12;     // frame inset around the children's area
let cornerRadius = 10;
let showLabel = true;

// ---------------------------------------------------------------------------
// MANDATORY: the draw hook.
//
// IMPORTANT — children are NOT in args. Child instances are backend-side
// placements (Prototype.children, shared by all instances of the definition):
// the backend renders each child recursively and composites the results over
// this script's draw frame. There is nothing to iterate: draw the frame only,
// sized to the placement's own draw surface (args.width × args.height).
// ---------------------------------------------------------------------------

export function onCreate(args: HookArgs) {
  return drawFrame(args);
}

export function onUpdate(args: HookArgs) {
  return drawFrame(args);
}

function drawFrame(args): DrawCmd[] {
  // Declared properties override the local defaults (dual-scope resolution):
  // a property set re-dispatches onUpdate with args.changed = { property }.
  const p = Number(args.properties?.padding);
  if (Number.isFinite(p) && p >= 0) padding = p;
  const r = Number(args.properties?.cornerRadius);
  if (Number.isFinite(r) && r >= 0) cornerRadius = r;

  const w = args.width ?? 400;
  const h = args.height ?? 300;
  const x = padding;
  const y = padding;
  const fw = w - 2 * padding;
  const fh = h - 2 * padding;

  const cmds: DrawCmd[] = [
    // Filled backdrop so child instances read clearly on any canvas...
    canvas.rect(x, y, fw, fh, { fill: "#f7f5f0ff", radius: cornerRadius }),
    // ...decorative double border (the scripted part of the composition).
    canvas.rect(x, y, fw, fh, { stroke: "#2b6cb0ff", strokeWidth: 3, radius: cornerRadius }),
    canvas.rect(x + 5, y + 5, fw - 10, fh - 10, {
      stroke: "#a0aec0ff", strokeWidth: 1, radius: Math.max(0, cornerRadius - 5),
    }),
  ];

  // args.id is THIS placement's InstanceId (string, M16/D-025) — useful for
  // labelling or for self-addressing model.* calls. Plain (non-prototype)
  // placements get the entity id here instead, unchanged.
  if (showLabel) {
    const id = String(args.id ?? "");
    const name = args.prototype ? `“${args.prototype.name}”` : "standalone";
    cmds.push(
      canvas.text(x + 10, y + fh - 8, `${name} · ${id}`, {
        size: 11, color: "#4a5568ff", family: "monospace",
      }),
    );
  }
  return cmds;
}

// ---------------------------------------------------------------------------
// Component UI panel: frame knobs. jsx-runtime conventions (M14): hooks
// return a UiNode tree; events come back through onUiChanged as
// `args.changed = { key, value }`.
// ---------------------------------------------------------------------------

export function onUiInit(): UiNode {
  return (
    <panel title="Nested composition frame">
      <slider key="padding" label="Padding" min={0} max={60} value={padding} />
      <slider key="cornerRadius" label="Corner radius" min={0} max={40} value={cornerRadius} />
    </panel>
  );
}

export function onUiChanged(args: HookArgs): { draw: DrawCmd[]; ui: null } {
  if (args.changed.key === "padding") {
    padding = Number(args.changed.value) || 0;
    return { draw: drawFrame(args), ui: null };
  }
  if (args.changed.key === "cornerRadius") {
    cornerRadius = Number(args.changed.value) || 0;
    return { draw: drawFrame(args), ui: null };
  }
  return { draw: null, ui: null };
}

export const uiPlacement = "inspector";
