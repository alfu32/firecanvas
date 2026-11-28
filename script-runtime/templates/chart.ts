// ============================================================================
// FireCanvas component template: `chart`
// ============================================================================
// A chart bound to `args.data.rows` (array of records), rendered with the
// graphing API (DESIGN.md §6) which desugars into plain draw commands.
// Scaffold via `component.create("chart")`.
// ============================================================================

import { canvas, graph } from "firecanvas";

// Sample data — replace with your dataset shape. Rows are records; the keys
// referenced in chartOptions below must exist on every row.
const SAMPLE = [
  { month: "Jan", revenue: 120, cost: 90 },
  { month: "Feb", revenue: 160, cost: 110 },
  { month: "Mar", revenue: 140, cost: 105 },
  { month: "Apr", revenue: 210, cost: 150 },
];

/** Chart knobs — a UI panel (below) edits these; defaults render standalone. */
let options = { kind: "line", xKey: "month", yKeys: ["revenue", "cost"] };

// ---------------------------------------------------------------------------
// MANDATORY: the draw hook. `args.data.rows ?? SAMPLE` lets the template run
// before any data is connected. Replace the body with your visual.
// ---------------------------------------------------------------------------

export function onCreate(args: HookArgs) {
  return draw(args);
}

export function onUpdate(args: HookArgs) {
  return draw(args);
}

function draw(args): DrawCmd[] {
  const rows = args.data?.rows ?? SAMPLE;
  const w = args.width ?? 400;
  const h = args.height ?? 300;
  const base = { width: w, height: h, axes: true, legend: true };
  switch (options.kind) {
    case "bar":
      return graph.bar(rows, { xKey: options.xKey, yKeys: options.yKeys, ...base });
    case "pie":
      return graph.pie(rows, { labelKey: options.xKey, valueKey: options.yKeys[0], width: w, height: h });
    case "scatter":
      return graph.scatter(rows, { xKey: options.xKey, yKey: options.yKeys[0], ...base });
    default:
      return graph.line(rows, { xKey: options.xKey, yKey: options.yKeys, ...base });
  }
}

// ---------------------------------------------------------------------------
// STUB: prototype properties (DESIGN.md §5.3, D-019). When this chart is
// placed as an INSTANCE of a prototype, args.properties holds the resolved
// property values (instance values over prototype defaults) and a property
// set re-dispatches onUpdate with args.changed = { property: key }. Wire a
// declared property into the chart options by uncommenting — e.g. a
// `chartKind` enum property overriding the panel select:
//
// function draw(args): DrawCmd[] {
//   if (typeof args.properties?.chartKind === "string") {
//     options = { ...options, kind: args.properties.chartKind };
//   }
//   … // existing body
// }
// ---------------------------------------------------------------------------

// ---------------------------------------------------------------------------
// Component UI panel (DESIGN.md §5.1, D-011/D-014): JSX serializes to
// UiNode {type, props, children} — element names are open and resolved by the
// webview ComponentRegistry. Events come back through onUiChanged.
// ---------------------------------------------------------------------------

export function onUiInit(args: HookArgs) {
  return (
    <panel title="Chart">
      <select key="kind" label="Chart kind" options={["line", "bar", "pie", "scatter"]} value={options.kind} />
      <slider key="height" label="Height" min={150} max={800} value={args.height ?? 300} />
      <button key="reset" label="Reset" icon="refresh" />
    </panel>
  );
}

// `args.changed = { key, value }`; `args.ui` holds the full control state.
export function onUiChanged(args: HookArgs): { draw: DrawCmd[]; ui: UiNode } {
  if (args.changed.key === "kind") options = { ...options, kind: args.changed.value };
  // Keep the panel as-is: returning null for `ui` emits no UiFrame this tick.
  return { draw: draw({ ...args, data: args.data }), ui: null };
}

export const uiPlacement = "inspector"; // or "overlay" | "modal"

import type { DrawCmd, UiNode } from "firecanvas";
