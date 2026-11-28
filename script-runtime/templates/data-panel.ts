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

export function onCreate(args: HookArgs) {
  startPolling();
  return drawPanel(args);
}

export function onUpdate(args: HookArgs) {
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
//   export async function onUpdate(args: HookArgs) {
//     const summary = await siblingSummary(args);
//     return drawPanel(args); // drawPanel could render `summary`
//   }
//
// A component can also WATCH the document: the host re-dispatches onUpdate
// when the document changes elsewhere (user drags a shape, another script
// mutates it) — pair model.query with that to live-track sibling geometry.

// ---------------------------------------------------------------------------
// SAMPLE: object prototypes — properties & hotspots (DESIGN.md §5.3, D-019).
// Uncomment to activate. When this panel is placed as an INSTANCE of a
// prototype, hooks additionally receive:
//
//  - args.prototype  → { id, name } (null for plain instances);
//  - args.properties → resolved property values (instance values over the
//    prototype's declared defaults);
//  - args.hotspots   → { [key]: { reference: [x, y], current: [x, y] } } in
//    prototype-local coordinates (reference = prototype editor point,
//    current = instance-dragged point for mode: Instance, or the shared
//    reference for mode: Prototype);
//  - args.changed    → { property: key } / { hotspot: key } on the onUpdate
//    re-dispatch caused by a property set or hotspot move (absent on plain
//    data refreshes).
// ---------------------------------------------------------------------------

// Property-driven configuration: let users tune the panel per instance
// without editing code. Declare e.g. `maxRows` (number) on the prototype;
// the instance properties panel edits it, and each change re-dispatches
// onUpdate with args.changed = { property: "maxRows" }.
//
// function maxRows(args): number {
//   const n = Number(args.properties?.maxRows);
//   return Number.isFinite(n) && n > 0 ? n : 8; // fallback when not a prototype
// }
// …then replace the slice in drawPanel with:
//   latest.slice(0, Math.min(maxRows(args), Math.floor((h - 60) / 22)))
//
// Hotspot-driven focus: declare a hotspot `focus` (mode: Instance) and let
// the user drag where the panel "zooms" its data — e.g. re-run the query
// filtered around the dragged point:
//
// export async function onUpdate(args: HookArgs) {
//   const focus = args.hotspots?.focus?.current;
//   if (focus && args.changed?.hotspot === "focus") {
//     // the user just dragged the hotspot — re-query around the new point
//     CONFIG.sql =
//       `SELECT region, SUM(amount) AS total FROM orders ` +
//       `WHERE ST_Covers(region_area, ST_MakePoint(${focus[0]}, ${focus[1]})) ` +
//       `GROUP BY region`;
//     await poll().then(() => refresh());
//   }
//   return drawPanel(args);
// }
//
// A script can also MOVE an instance hotspot programmatically (async, backend
// ops layer; a *cross-entity* move gives the moved-to instance onUpdate with
// args.changed = { hotspot: key }): await model.set_hotspot(otherId, "focus", [x, y]);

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

export function onUiChanged(args: HookArgs) {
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
