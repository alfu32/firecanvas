// ============================================================================
// FireCanvas component template: `kpi-card`
// ============================================================================
// A single big-number card with delta indicator, drawn with draw primitives.
// Scaffold via `component.create("kpi-card")`.
// ============================================================================

import { canvas } from "firecanvas";

const SAMPLE = { label: "Revenue", value: 42198, delta: 12.4 };

let threshold = 0.1; // delta beyond ±10% highlights

// ---------------------------------------------------------------------------
// MANDATORY: the draw hook. Reads `args.data = { label, value, delta? }`.
// ---------------------------------------------------------------------------

export function onCreate(args: HookArgs) {
  return drawKpi(args);
}

export function onUpdate(args: HookArgs) {
  return drawKpi(args);
}

function drawKpi(args): DrawCmd[] {
  const d = args.data ?? SAMPLE;
  const w = args.width ?? 220;
  const h = args.height ?? 120;
  const delta = typeof d.delta === "number" ? d.delta : 0;
  const good = delta >= threshold ? "#59a14fff" : delta <= -threshold ? "#e15759ff" : "#8a8f98ff";
  const arrow = delta > 0 ? "▲" : delta < 0 ? "▼" : "•";
  return [
    canvas.rect(0, 0, w, h, { fill: "#1e222aff", radius: 10 }),
    canvas.text(16, 28, String(d.label ?? ""), { size: 12, color: "#9aa0a6ff", weight: 600 }),
    canvas.text(16, 74, formatNumber(d.value), { size: 34, color: "#ffffffff", weight: 700 }),
    canvas.text(16, h - 16, `${arrow} ${Math.abs(delta).toFixed(1)}%`, {
      size: 13, color: good, family: "monospace",
    }),
  ];
}

function formatNumber(v: unknown): string {
  const n = Number(v);
  if (!Number.isFinite(n)) return "—";
  return n >= 10000 ? `${(n / 1000).toFixed(1)}k` : n.toLocaleString();
}

// ---------------------------------------------------------------------------
// STUB: prototype properties (DESIGN.md §5.3, D-019). When this card is
// placed as an INSTANCE of a prototype, args.properties holds the resolved
// property values (instance values over prototype defaults) and a property
// set re-dispatches onUpdate with args.changed = { property: key }. Wire a
// declared `threshold` number property over the local default by uncommenting:
//
// function drawKpi(args): DrawCmd[] {
//   const prop = Number(args.properties?.threshold);
//   if (Number.isFinite(prop) && prop >= 0) threshold = prop / 100;
//   … // existing body
// }
// ---------------------------------------------------------------------------

// ---------------------------------------------------------------------------
// Component UI panel: highlight threshold.
// ---------------------------------------------------------------------------

export function onUiInit() {
  return (
    <panel title="KPI card">
      <slider key="threshold" label="Highlight threshold (%)" min={0} max={50} value={threshold * 100} />
    </panel>
  );
}

export function onUiChanged(args: HookArgs) {
  if (args.changed.key === "threshold") {
    threshold = Number(args.changed.value) / 100;
    return { draw: drawKpi({ width: 220, height: 120, data: args.data }), ui: null };
  }
  return { draw: null, ui: null };
}

export const uiPlacement = "overlay";

import type { DrawCmd, UiNode } from "firecanvas";
