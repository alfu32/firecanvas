// ============================================================================
// FireCanvas component template: `hotspot-operator`
// ============================================================================
// A hotspot-OPERATOR object (DESIGN.md §5.4, D-025, M16): a resizable bar
// driven by a `scale` hotspot. Demonstrates reading
// `args.hotspots[key] = { reference, current, operation }`, computing the
// derived factor in-script (same operator math the backend applies to the
// prototype's attached drawing entities) and drawing accordingly.
// Scaffold via `component.create("hotspot-operator")`. To use as a prototype:
// create a prototype from this script, declare a hotspot `width-handle`
// (operation: Scale, mode: Instance), then instantiate it.
// ============================================================================

import { canvas } from "firecanvas";
import type { DrawCmd, UiNode } from "firecanvas";

// ---------------------------------------------------------------------------
// MANDATORY: geometry constants + declared property defaults. All coords are
// PROTOTYPE-LOCAL (the backend resolves the instance placement).
// ---------------------------------------------------------------------------

const BASE_WIDTH_DEFAULT = 220;   // bar length at scale factor 1
const BAR_HEIGHT = 24;
// Live base width — a UI knob (below) edits it; a declared prototype number
// property could arrive via args.properties and override it in draw().
let baseWidth = BASE_WIDTH_DEFAULT;
// Operator pivot: the bbox center of the attached set is the backend's rule
// (DESIGN §5.4). Here the attached set is the bar itself, so the pivot is the
// bar's center — declare it (or a prototype property) so script and backend
// agree.
const PIVOT: [number, number] = [BASE_WIDTH_DEFAULT / 2, BAR_HEIGHT / 2];

// Resolved per dispatch; recomputed by the scale factor below.
let factor = 1;
let offset: [number, number] = [0, 0]; // move/stretch translation, if any

// ---------------------------------------------------------------------------
// Operator math — the script-side mirror of the backend's derived operator
// (PROTOCOL.md §2.12 operator table). The hotspot's `operation` says how to
// read `current` relative to `reference`; the backend applies the same
// derivation to the attached drawing entities (derived, never accumulated).
// ---------------------------------------------------------------------------

function deriveFromHotspot(handle): void {
  if (!handle) {
    // Standalone (no prototype): identity operator so the template renders.
    factor = 1;
    offset = [0, 0];
    return;
  }
  const op = handle.operation ?? "move"; // absent operation (v2 payload) = move
  const [rx, ry] = handle.reference;
  const [cx, cy] = handle.current;
  const dist = (p, q) => Math.hypot(p[0] - q[0], p[1] - q[1]);
  const angle = (p) => Math.atan2(p[1] - PIVOT[1], p[0] - PIVOT[0]);
  switch (op) {
    case "scale":
      // Uniform scale about the pivot: |current−pivot| / |reference−pivot|.
      factor = dist([rx, ry], PIVOT) > 1e-6 ? dist([cx, cy], PIVOT) / dist([rx, ry], PIVOT) : 1;
      offset = [0, 0];
      break;
    case "rotate":
      factor = 1; // rotation of the attached set is backend-side; a scripted
                  // drawing would apply angle(current−pivot)−angle(reference−pivot)
      offset = [0, 0];
      break;
    case "stretch":
      // Directional stretch: translate vertices on the +X side of reference.
      factor = 1 + (cx - rx) / baseWidth;
      offset = [cx - rx, 0];
      break;
    case "move":
    default:
      // Plain translation: current − reference.
      factor = 1;
      offset = [cx - rx, cy - ry];
      break;
  }
}

// ---------------------------------------------------------------------------
// MANDATORY: the draw hook. Draws ONLY the scripted part (the bar); the
// backend composites it with the prototype's base drawing + child instances.
// ---------------------------------------------------------------------------

export function onCreate(args: HookArgs) {
  return draw(args);
}

export function onUpdate(args: HookArgs) {
  return draw(args);
}

function draw(args): DrawCmd[] {
  // A declared prototype property (e.g. `baseWidth`, Instance scope) would
  // override the local default here — a property set re-dispatches onUpdate
  // with args.changed = { property: "baseWidth" } (§2.12).
  const propWidth = Number(args.properties?.baseWidth);
  if (Number.isFinite(propWidth) && propWidth >= 80) baseWidth = propWidth;
  deriveFromHotspot(args.hotspots?.["width-handle"]);
  const w = args.width ?? 320;
  const h = args.height ?? 120;
  const barW = Math.max(8, Math.min(baseWidth * factor, w - 32));
  const bx = (w - barW) / 2 + offset[0];
  const by = (h - BAR_HEIGHT) / 2 + offset[1];
  return [
    canvas.rect(0, 0, w, h, { fill: "#1e222aff", radius: 8 }),
    canvas.rect(bx, by, barW, BAR_HEIGHT, { fill: "#4cc2ffff", radius: 4 }),
    canvas.text(16, h - 14, `operation: ${args.hotspots?.["width-handle"]?.operation ?? "—"}  factor: ${factor.toFixed(3)}`, {
      size: 12, color: "#9aa0a6ff", family: "monospace",
    }),
  ];
}

// ---------------------------------------------------------------------------
// Component UI panel: live factor readout + manual base width. jsx-runtime
// conventions (M14): hooks return a UiNode tree; events come back through
// onUiChanged as `args.changed = { key, value }`.
// ---------------------------------------------------------------------------

export function onUiInit(args: HookArgs): UiNode {
  return (
    <panel title="Hotspot operator">
      <slider key="baseWidth" label="Base width" min={80} max={400} value={baseWidth} />
      <text-input key="note" label="Placement id (args.id)" value={String(args.id ?? "")} />
    </panel>
  );
}

export function onUiChanged(args: HookArgs): { draw: DrawCmd[]; ui: null } {
  if (args.changed.key === "baseWidth") {
    baseWidth = Number(args.changed.value) || BASE_WIDTH_DEFAULT;
    return { draw: draw(args), ui: null };
  }
  return { draw: null, ui: null };
}

export const uiPlacement = "inspector";
