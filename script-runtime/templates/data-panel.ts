// ============================================================================
// FireCanvas component template: `data-panel`
// ============================================================================
// DB-backed panel: polls a connection on a script-owned timer (refresh
// scheduling is NOT bundled with the DB layer — you schedule it, D-006) and
// draws the latest rows as a compact stat list.
// Scaffold via `component.create("data-panel")`.
// ============================================================================

import { canvas, db } from "firecanvas";

// ---------------------------------------------------------------------------
// MANDATORY: connection + query configuration. `connection` must be a
// connection defined in the document (connection manager); access is granted
// per-script at connect time (capability prompt).
// ---------------------------------------------------------------------------
const CONFIG = {
  connection: "sales",           // ← replace with your connection name
  sql: "SELECT region, SUM(amount) AS total FROM orders GROUP BY region",
  intervalMs: 30_000,            // self-scheduled refresh cadence
};

let latest: Array<Record<string, unknown>> = [];
let timer: ReturnType<typeof setInterval> | null = null;
let error: string | null = null;

// ---------------------------------------------------------------------------
// MANDATORY: lifecycle. onCreate starts the refresh loop; timers keep running
// for the lifetime of the object. Poll → db.query → refresh() → onUpdate.
// ---------------------------------------------------------------------------

export function onCreate(args) {
  startPolling();
  return drawPanel(args);
}

export function onUpdate(args) {
  return drawPanel(args);
}

function startPolling(): void {
  if (timer) return;
  timer = setInterval(() => {
    void poll().then(() => refresh());
  }, CONFIG.intervalMs);
  void poll(); // first load immediately
}

async function poll(): Promise<void> {
  try {
    const res = await db.query(CONFIG.connection, CONFIG.sql);
    latest = res.rows;
    error = null;
  } catch (e) {
    error = e instanceof Error ? e.message : String(e);
  }
}

function drawPanel(args): DrawCmd[] {
  const w = args.width ?? 320;
  const h = args.height ?? 240;
  const cmds = [canvas.rect(0, 0, w, h, { fill: "#171a20ff", radius: 8 })];
  cmds.push(canvas.text(14, 26, CONFIG.connection, { size: 12, color: "#9aa0a6ff", weight: 600 }));
  if (error) {
    cmds.push(canvas.text(14, 52, `⚠ ${error.slice(0, 60)}`, { size: 11, color: "#e15759ff" }));
    return cmds;
  }
  latest.slice(0, Math.floor((h - 60) / 22)).forEach((row, i) => {
    const y = 50 + i * 22;
    cmds.push(canvas.text(14, y, String(row[0] ?? Object.values(row)[0] ?? ""), {
      size: 13, color: "#e6e6e6ff",
    }));
    const vals = Object.values(row);
    cmds.push(canvas.text(w - 14, y, String(vals[vals.length - 1] ?? ""), {
      size: 13, color: "#9fc7ffff", family: "monospace",
    }));
  });
  if (latest.length === 0) {
    cmds.push(canvas.text(14, 52, "waiting for data…", { size: 12, color: "#8a8f98ff" }));
  }
  return cmds;
}

// ---------------------------------------------------------------------------
// SAMPLE: model access (DESIGN.md §5.2, D-018) — read SIBLING entities from
// the open document. Uncomment to activate. Reads are granted by default;
// every call is async and round-trips to the backend over the HostCall
// bridge, so call it from inside a hook (`onUpdate` may be `async`).
// Mutations (`model.update/create/delete`) go through the backend ops layer
// (validated + journalled, covered by the undo stack) and target OTHER
// entities — a script never needs to mutate itself. A model mutation made
// during one tick does not re-enter that same tick; cascades into other
// scripts are capped at depth 3 by the host (ping-pong guard).
// ---------------------------------------------------------------------------

// import { model } from "firecanvas";
//
// async function siblingSummary(args): Promise<string> {
//   // Own placement first: `args.self` is entity metadata {entityId}; the
//   // geometry lives in the document, read via model.get.
//   const me = await model.get(args.self?.entityId);
//   const origin = me?.anchor ?? { x: 0, y: 0 };
//   // Entities whose bounds fall inside this panel's canvas area (core Rect
//   // serde: { origin: {x, y}, size: {width, height} }); `kind` filters by
//   // EntityKind variant name ("Rect", "Ellipse", "Text", …).
//   const anchors = await model.query({
//     kind: "Rect",
//     within: { origin, size: { width: args.width ?? 320, height: args.height ?? 240 } },
//     limit: 20,
//   });
//   // Each EntityView: { id, kind, anchor, size, rotation, style, data }.
//   return anchors.length === 0
//     ? "no siblings"
//     : `${anchors.length} sibling(s), e.g. #${anchors[0].id} @ ${anchors[0].anchor.x},${anchors[0].anchor.y}`;
// }
//
// Hooks may be async — fold the summary into the panel caption:
//   export async function onUpdate(args) {
//     const summary = await siblingSummary(args);
//     return drawPanel(args); // drawPanel could render `summary`
//   }
//
// A component can also WATCH the document: the host re-dispatches onUpdate
// when the document changes elsewhere (user drags a shape, another script
// mutates it) — pair model.query with that to live-track sibling geometry.

// ---------------------------------------------------------------------------
// Component UI panel: cadence control.
// ---------------------------------------------------------------------------

export function onUiInit() {
  return (
    <panel title="Data panel">
      <slider key="intervalMs" label="Poll interval (s)" min={1} max={300} value={CONFIG.intervalMs / 1000} />
      <button key="poll" label="Poll now" icon="refresh" />
    </panel>
  );
}

export function onUiChanged(args) {
  if (args.changed.key === "intervalMs") {
    CONFIG.intervalMs = Number(args.changed.value) * 1000;
    if (timer) clearInterval(timer);
    timer = null;
    startPolling();
  }
  if (args.changed.key === "poll") {
    void poll().then(() => refresh());
  }
  return { draw: null, ui: null };
}

export const uiPlacement = "inspector";

import type { DrawCmd, UiNode } from "firecanvas";
