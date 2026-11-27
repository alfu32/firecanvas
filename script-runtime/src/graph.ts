//! Graphing API (DESIGN.md §6): `graph.line/bar/pie/scatter` desugar into
//! plain `canvas.*` primitives (axes, ticks, gridlines, labels, marks) so the
//! result is an ordinary DrawList — any future engine renders charts
//! identically. Runs entirely in the worker; no backend involvement.
//!
//! Hooks RETURN what they build (D-010), so each `graph.*` call returns a
//! `DrawCmd[]` the hook returns (directly, or spread into a larger frame).

import { canvas, parseColor, type ColorInput, type Point } from "./canvas.ts";
import type { DrawCmd, Rgba } from "./protocol.ts";

/** Default categorical palette (hex #rrggbbaa; parsed by canvas builders). */
export const DEFAULT_PALETTE = [
  "#4e79a7ff", "#f28e2bff", "#e15759ff", "#76b7b2ff", "#59a14fff",
  "#edc948ff", "#b07aa1ff", "#ff9da7ff", "#9c755fff", "#bab0acff",
] as const;

export interface GraphOpts {
  /** Plot area size in canvas units (pass args.width/args.height). */
  width?: number;
  height?: number;
  /** Padding around the plot area. */
  padding?: number;
  /** Draw axes + gridlines + tick labels (default true). */
  axes?: boolean;
  /** Draw a series legend (default false). */
  legend?: boolean;
  /** Chart title drawn top-left. */
  title?: string;
  /** Gridline color. */
  gridColor?: ColorInput;
  /** Axis/label color. */
  axisColor?: ColorInput;
  /** Label font size. */
  labelSize?: number;
}

export interface LineOpts extends GraphOpts {
  xKey: string;
  /** One or more y-series keys; each gets its own color. */
  yKey: string | string[];
}

export interface BarOpts extends GraphOpts {
  xKey: string;
  /** One or more y keys; stacked = single column per x, else grouped. */
  yKeys: string | string[];
  stacked?: boolean;
}

export interface PieOpts extends Omit<GraphOpts, "axes" | "legend"> {
  labelKey: string;
  valueKey: string;
}

export interface ScatterOpts extends GraphOpts {
  xKey: string;
  yKey: string;
  /** Optional bubble-size key (radius scales with value). */
  sizeKey?: string;
}

type Row = Record<string, unknown>;

// ---------------------------------------------------------------------------
// Small numeric helpers (kept local; no dependencies per project rule).
// ---------------------------------------------------------------------------

function num(v: unknown): number | null {
  if (typeof v === "number") return Number.isFinite(v) ? v : null;
  if (typeof v === "string" && v.trim() !== "") {
    const n = Number(v);
    return Number.isFinite(n) ? n : null;
  }
  return null;
}

/** Column of finite numbers for `key`, with the row indices that have them. */
function column(rows: Row[], key: string): Array<{ row: number; v: number }> {
  const out: Array<{ row: number; v: number }> = [];
  rows.forEach((row, i) => {
    const v = num(row[key]);
    if (v !== null) out.push({ row: i, v });
  });
  return out;
}

function extent(values: number[]): [number, number] {
  if (values.length === 0) return [0, 1];
  let lo = Infinity;
  let hi = -Infinity;
  for (const v of values) {
    if (v < lo) lo = v;
    if (v > hi) hi = v;
  }
  if (lo === hi) {
    // Degenerate range: pad so a single value renders mid-axis.
    const pad = lo === 0 ? 1 : Math.abs(lo) * 0.5;
    return [lo - pad, hi + pad];
  }
  return [lo, hi];
}

/** "Nice" tick step: 1/2/2.5/5 × 10^n covering ~targetTicks steps. */
export function niceStep(span: number, targetTicks = 5): number {
  const rough = span / Math.max(1, targetTicks);
  const mag = Math.pow(10, Math.floor(Math.log10(rough || 1)));
  for (const m of [1, 2, 2.5, 5, 10]) {
    if (mag * m >= rough) return mag * m;
  }
  return mag * 10;
}

/** Inclusive tick values from lo (aligned down) to hi. */
export function ticks(lo: number, hi: number, targetTicks = 5): number[] {
  const step = niceStep(hi - lo, targetTicks);
  const out: number[] = [];
  const start = Math.floor(lo / step) * step;
  for (let t = start; t <= hi + step * 1e-6; t += step) {
    out.push(Math.abs(t) < step * 1e-9 ? 0 : t);
    if (out.length > 100) break; // runaway guard for pathological spans
  }
  return out;
}

/** Compact tick label: trims float noise (0.30000000000000004 → 0.3). */
export function fmtTick(v: number): string {
  if (Number.isInteger(v)) return String(v);
  const s = v.toPrecision(4);
  return s.includes(".") ? s.replace(/0+$/, "").replace(/\.$/, "") : s;
}

// ---------------------------------------------------------------------------
// Shared chart scaffolding
// ---------------------------------------------------------------------------

interface Frame {
  cmds: DrawCmd[];
  push(...nodes: DrawCmd[] | DrawCmd[][]): void;
}

function frame(): Frame {
  const cmds: DrawCmd[] = [];
  return {
    cmds,
    push(...nodes) {
      for (const n of nodes) cmds.push(...(Array.isArray(n) ? n : [n]));
    },
  };
}

interface PlotArea {
  left: number;
  top: number;
  w: number;
  h: number;
  right: number;
  bottom: number;
}

function plotArea(o: GraphOpts, extraLeft: number): PlotArea {
  const pad = o.padding ?? 20;
  const left = pad + extraLeft;
  const right = (o.width ?? 400) - pad;
  const top = pad + (o.title ? 24 : 0);
  const bottom = (o.height ?? 300) - pad;
  return { left, top, w: right - left, h: bottom - top, right, bottom };
}

/**
 * Y axis (gridlines + tick labels + axis line) and X axis line.
 * `yMap` maps a value to canvas y (canvas y grows downward).
 */
function drawAxes(
  f: Frame,
  area: PlotArea,
  yLo: number,
  yHi: number,
  o: GraphOpts,
  xLabels?: Array<{ x: number; label: string }>,
): void {
  const grid = parseColor(o.gridColor ?? "#ffffff22");
  const axisC = o.axisColor ?? "#8a8f98ff";
  const size = o.labelSize ?? 10;
  const yTicks = ticks(yLo, yHi, 5);
  for (const t of yTicks) {
    const y = yMap(t, area, yLo, yHi);
    f.push(canvas.line(area.left, y, area.right, y, { color: grid, width: 1 }));
    f.push(canvas.text(area.left - 6, y + size / 2, fmtTick(t), {
      size, color: axisC, family: "monospace",
    }));
    // right-align approximation: v1 text is baseline-left; shift by width est.
  }
  if (xLabels) {
    for (const { x, label } of xLabels) {
      f.push(canvas.text(x, area.bottom + size + 8, label, { size, color: axisC, family: "monospace" }));
    }
  }
  // Axis lines.
  f.push(canvas.line(area.left, area.top - 2, area.left, area.bottom, { color: axisC, width: 1 }));
  f.push(canvas.line(area.left, area.bottom, area.right, area.bottom, { color: axisC, width: 1 }));
  if (o.title) {
    f.push(canvas.text(area.left, area.top - 10, o.title, { size: 14, color: axisC, weight: 600 }));
  }
}

function yMap(v: number, area: PlotArea, lo: number, hi: number): number {
  return area.bottom - ((v - lo) / (hi - lo)) * area.h;
}

function legend(f: Frame, o: GraphOpts, labels: string[], x: number, y: number): void {
  if (!o.legend) return;
  let cx = x;
  labels.forEach((label, i) => {
    const color = paletteAt(o, i);
    f.push(canvas.rect(cx, y, 10, 10, { fill: color, radius: 2 }));
    f.push(canvas.text(cx + 14, y + 9, label, { size: 11 }));
    cx += 20 + label.length * 6.5;
  });
}

function paletteAt(o: GraphOpts, i: number): string {
  return DEFAULT_PALETTE[i % DEFAULT_PALETTE.length] as string;
}

// ---------------------------------------------------------------------------
// line
// ---------------------------------------------------------------------------

/** `graph.line(series, { xKey, yKey, axes?, legend? })` → DrawCmd[] */
export function line(rows: Row[], opts: LineOpts): DrawCmd[] {
  const f = frame();
  const yKeys = Array.isArray(opts.yKey) ? opts.yKey : [opts.yKey];
  const area = plotArea(opts, 34);
  const cols = yKeys.map((k) => column(rows, k));
  const allY = cols.flatMap((c) => c.map((p) => p.v));
  const xCol = column(rows, opts.xKey);
  // Numeric x axis when every row carries a number in xKey; otherwise the
  // x key is categorical and rows are evenly banded across the plot.
  const numericX = rows.length > 0 && xCol.length === rows.length;
  const [xLo, xHi] = extent(xCol.map((p) => p.v));
  const xRange = xHi - xLo || 1;
  const [yLo, yHi] = extent(allY);
  const bandW = area.w / (rows.length || 1);

  const xAt = (rowIdx: number): number => {
    if (numericX) {
      const xv = num(rows[rowIdx]?.[opts.xKey])!;
      return area.left + ((xv - xLo) / xRange) * area.w;
    }
    return area.left + bandW * (rowIdx + 0.5);
  };

  if (opts.axes !== false) {
    const xLabels = numericX
      ? ticks(xLo, xHi, 5).map((t) => ({ x: area.left + ((t - xLo) / xRange) * area.w, label: fmtTick(t) }))
      : rows.map((r, i) => ({ x: xAt(i), label: String(r[opts.xKey] ?? "") }));
    drawAxes(f, area, yLo, yHi, opts, xLabels);
  }

  cols.forEach((col, si) => {
    if (col.length === 0) return;
    const pts: Array<[number, number]> = col.map(
      (p) => [xAt(p.row), yMap(p.v, area, yLo, yHi)] as [number, number],
    );
    const color = paletteAt(opts, si);
    f.push(canvas.path(pts, { color, width: 2 }));
    for (const [px, py] of pts) f.push(canvas.circle(px, py, 2.5, { fill: color }));
  });
  legend(f, opts, yKeys, area.left, (opts.height ?? 300) - 4);
  return f.cmds;
}

// ---------------------------------------------------------------------------
// bar
// ---------------------------------------------------------------------------

/** `graph.bar(series, { xKey, yKeys, stacked?, axes? })` → DrawCmd[] */
export function bar(rows: Row[], opts: BarOpts): DrawCmd[] {
  const f = frame();
  const yKeys = Array.isArray(opts.yKeys) ? opts.yKeys : [opts.yKeys];
  const area = plotArea(opts, 34);
  const cols = yKeys.map((k) => column(rows, k));
  const stacked = opts.stacked === true;
  const [yLo, yHi] = extent(
    stacked
      ? rows.map((r) => yKeys.reduce((acc, k) => acc + (num(r[k]) ?? 0), 0))
      : cols.flatMap((c) => c.map((p) => p.v)),
  );
  const n = rows.length || 1;
  const bandW = area.w / n;

  if (opts.axes !== false) {
    const xLabels = rows.map((r, i) => ({
      x: area.left + bandW * (i + 0.5),
      label: String(r[opts.xKey] ?? ""),
    }));
    drawAxes(f, area, yLo, yHi, opts, xLabels);
  }

  const baseline = Math.max(yLo, Math.min(0, yHi));
  rows.forEach((row, i) => {
    const x0 = area.left + bandW * i;
    if (stacked) {
      let acc = baseline;
      yKeys.forEach((k, ki) => {
        const v = num(row[k]);
        if (v === null) return;
        const yTop = yMap(acc + v, area, yLo, yHi);
        const yBase = yMap(acc, area, yLo, yHi);
        f.push(canvas.rect(x0 + bandW * 0.15, yTop, bandW * 0.7, Math.max(0, yBase - yTop), {
          fill: paletteAt(opts, ki),
        }));
        acc += v;
      });
    } else {
      const groupW = bandW * 0.8 / yKeys.length;
      yKeys.forEach((k, ki) => {
        const v = num(row[k]);
        if (v === null) return;
        const yTop = yMap(v, area, yLo, yHi);
        const yBase = yMap(baseline, area, yLo, yHi);
        f.push(canvas.rect(x0 + bandW * 0.1 + groupW * ki, yTop, groupW * 0.9, Math.max(0, yBase - yTop), {
          fill: paletteAt(opts, ki),
        }));
      });
    }
  });
  legend(f, opts, yKeys, area.left, (opts.height ?? 300) - 4);
  return f.cmds;
}

// ---------------------------------------------------------------------------
// pie
// ---------------------------------------------------------------------------

/** Arc polyline approximation (canvas path has no arc primitive). */
function arcPoints(cx: number, cy: number, r: number, a0: number, a1: number): Point[] {
  const steps = Math.max(2, Math.ceil(Math.abs(a1 - a0) / (Math.PI / 24)));
  const pts: Point[] = [];
  for (let i = 0; i <= steps; i++) {
    const a = a0 + ((a1 - a0) * i) / steps;
    pts.push([cx + Math.cos(a) * r, cy + Math.sin(a) * r]);
  }
  return pts;
}

/** `graph.pie(values, { labelKey, valueKey })` → DrawCmd[] */
export function pie(rows: Row[], opts: PieOpts): DrawCmd[] {
  const f = frame();
  const w = opts.width ?? 400;
  const h = opts.height ?? 300;
  const cx = w / 2;
  const cy = h / 2;
  const r = Math.min(w, h) / 2 - (opts.padding ?? 20) - 14;

  const slices = rows
    .map((row) => ({
      label: String(row[opts.labelKey] ?? ""),
      v: num(row[opts.valueKey]) ?? 0,
    }))
    .filter((s) => s.v > 0);
  const total = slices.reduce((acc, s) => acc + s.v, 0);
  if (total <= 0 || slices.length === 0) {
    f.push(canvas.circle(cx, cy, r, { fill: "#3a3f4bff" }));
    f.push(canvas.text(cx - 24, cy, "no data", { size: 12, color: "#8a8f98ff" }));
    return f.cmds;
  }

  let a = -Math.PI / 2; // 12 o'clock, clockwise
  for (let i = 0; i < slices.length; i++) {
    const s = slices[i]!;
    const sweep = (s.v / total) * Math.PI * 2;
    const a1 = a + sweep;
    const pts: Point[] = [[cx, cy], ...arcPoints(cx, cy, r, a, a1)];
    // Filled wedge (D-017: DrawCmd::Path.fill); same-color outline keeps the
    // slice boundary visible against adjacent slices.
    f.push(canvas.path(pts, { color: paletteAt(opts, i), fill: paletteAt(opts, i), width: 1, close: true }));
    // Label at slice centroid, outside the rim for small slices.
    const mid = a + sweep / 2;
    const lr = r * 0.65;
    f.push(canvas.text(
      cx + Math.cos(mid) * lr,
      cy + Math.sin(mid) * lr,
      s.label,
      { size: 11, color: "#ffffffff" },
    ));
    a = a1;
  }
  return f.cmds;
}

// ---------------------------------------------------------------------------
// scatter
// ---------------------------------------------------------------------------

/** `graph.scatter(points, { xKey, yKey, sizeKey?, axes? })` → DrawCmd[] */
export function scatter(rows: Row[], opts: ScatterOpts): DrawCmd[] {
  const f = frame();
  const area = plotArea(opts, 34);
  const xs = column(rows, opts.xKey);
  const ys = column(rows, opts.yKey);
  const [xLo, xHi] = extent(xs.map((p) => p.v));
  const [yLo, yHi] = extent(ys.map((p) => p.v));
  const xRange = xHi - xLo || 1;

  if (opts.axes !== false) drawAxes(f, area, yLo, yHi, opts);

  const sizes = opts.sizeKey ? column(rows, opts.sizeKey) : [];
  const sizeRange = opts.sizeKey
    ? extent(sizes.map((p) => p.v))
    : ([0, 1] as [number, number]);
  const sizeOf = (rowIdx: number): number => {
    if (!opts.sizeKey) return 3.5;
    const s = num(rows[rowIdx]?.[opts.sizeKey]);
    if (s === null) return 3.5;
    const t = (s - sizeRange[0]) / (sizeRange[1] - sizeRange[0] || 1);
    return 3 + t * 9;
  };

  xs.forEach((p, i) => {
    const y = num(rows[p.row]?.[opts.yKey]);
    if (y === null) return;
    f.push(canvas.circle(
      area.left + ((p.v - xLo) / xRange) * area.w,
      yMap(y, area, yLo, yHi),
      sizeOf(p.row),
      { fill: paletteAt(opts, 0) },
    ));
  });
  return f.cmds;
}

/** The injected `graph` global: one desugar entry per chart kind. */
export const graph = { line, bar, pie, scatter } as const;

export type GraphApi = typeof graph;
