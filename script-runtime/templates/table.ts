// ============================================================================
// FireCanvas component template: `table`
// ============================================================================
// A data table drawn from `args.data.rows` with draw primitives: header row,
// zebra striping, clip-to-width cells. Scaffold via `component.create("table")`.
// ============================================================================

import { canvas } from "firecanvas";

const SAMPLE = [
  { name: "alpha", qty: 3, price: 12.5 },
  { name: "beta", qty: 7, price: 4.0 },
  { name: "gamma", qty: 1, price: 99.99 },
];

let columns = ["name", "qty", "price"];
const ROW_H = 26;
const PAD = 10;

// ---------------------------------------------------------------------------
// MANDATORY: the draw hook. Replace the body with your visual.
// ---------------------------------------------------------------------------

export function onCreate(args: HookArgs) {
  return drawTable(args);
}

export function onUpdate(args: HookArgs) {
  return drawTable(args);
}

function drawTable(args): DrawCmd[] {
  const rows = args.data?.rows ?? SAMPLE;
  const w = args.width ?? 400;
  const h = args.height ?? 300;
  const cmds = [canvas.rect(0, 0, w, h, { fill: "#1e222aff", radius: 6 })];
  if (rows.length === 0) {
    cmds.push(canvas.text(PAD, 30, "no data", { size: 13, color: "#8a8f98ff" }));
    return cmds;
  }
  const colW = (w - PAD * 2) / columns.length;

  // Header row.
  columns.forEach((c, i) => {
    cmds.push(canvas.text(PAD + i * colW, PAD + 14, c, {
      size: 12, color: "#c9cdd4ff", weight: 600, family: "monospace",
    }));
  });
  cmds.push(canvas.line(PAD, PAD + 22, w - PAD, PAD + 22, { color: "#3a3f4bff", width: 1 }));

  // Body rows (zebra striping).
  rows.forEach((row, r) => {
    const y = PAD + 22 + r * ROW_H;
    if (y + ROW_H > h) return; // clip to the surface
    if (r % 2 === 1) {
      cmds.push(canvas.rect(PAD, y, w - PAD * 2, ROW_H, { fill: "#262b33ff" }));
    }
    columns.forEach((c, i) => {
      const v = row[c];
      cmds.push(canvas.text(PAD + i * colW, y + 17, v === undefined ? "" : String(v), {
        size: 12, color: "#e6e6e6ff", family: "monospace",
      }));
    });
  });
  return cmds;
}

// ---------------------------------------------------------------------------
// STUB: prototype properties (DESIGN.md §5.3, D-019). When this table is
// placed as an INSTANCE of a prototype, args.properties holds the resolved
// property values (instance values over prototype defaults) and a property
// set re-dispatches onUpdate with args.changed = { property: key }. Wire a
// declared `columns` property into the column list by uncommenting:
//
// function drawTable(args): DrawCmd[] {
//   if (Array.isArray(args.properties?.columns)) {
//     columns = args.properties.columns.map(String);
//   }
//   … // existing body
// }
// ---------------------------------------------------------------------------

// ---------------------------------------------------------------------------
// Component UI panel: column picker.
// ---------------------------------------------------------------------------

export function onUiInit(args: HookArgs) {
  return (
    <panel title="Table">
      <select key="columns" label="Columns" options={columns} value={columns[0]} />
      <button key="refresh" label="Refresh data" icon="refresh" />
    </panel>
  );
}

export function onUiChanged(args: HookArgs) {
  if (args.changed.key === "refresh") {
    args.refresh(); // request an onUpdate pass (self-scheduled refresh, D-006)
  }
  return { draw: null, ui: null };
}

export const uiPlacement = "inspector";

import type { DrawCmd, UiNode } from "firecanvas";
