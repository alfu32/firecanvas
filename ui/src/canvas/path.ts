/**
 * Bézier path geometry (core `path.rs` parity) and the node edits of the
 * canvas. Coordinates are absolute, like the points of lines and ink.
 */

import type { Entity, PathData, PathNode } from "@/types";

export type XY = [number, number];
export type Side = "in" | "out";

const STEPS = 24;

export function pathOf(e: Entity): PathData | null {
  const d = e.data as PathData | null;
  return e.kind === "Path" && Array.isArray(d?.nodes) ? { nodes: d.nodes, closed: !!d.closed } : null;
}

/** The segments as node index pairs (a closed path has one back to the start). */
export function segments(path: PathData): [number, number][] {
  const n = path.nodes.length;
  const count = path.closed && n > 1 ? n : n - 1;
  return Array.from({ length: Math.max(0, count) }, (_, i) => [i, (i + 1) % n]);
}

const isStraight = (a: PathNode, b: PathNode) => !a.out && !b.in;

export function pointOn(a: PathNode, b: PathNode, t: number): XY {
  if (isStraight(a, b)) return [a.p[0] + (b.p[0] - a.p[0]) * t, a.p[1] + (b.p[1] - a.p[1]) * t];
  const [c1, c2] = [a.out ?? a.p, b.in ?? b.p];
  const u = 1 - t;
  const at = (k: 0 | 1) => u * u * u * a.p[k] + 3 * u * u * t * c1[k] + 3 * u * t * t * c2[k] + t * t * t * b.p[k];
  return [at(0), at(1)];
}

/** The path as a polyline. */
export function outline(path: PathData): XY[] {
  if (path.nodes.length === 0) return [];
  const out: XY[] = [path.nodes[0].p];
  for (const [i, j] of segments(path)) {
    const [a, b] = [path.nodes[i], path.nodes[j]];
    const steps = isStraight(a, b) ? 1 : STEPS;
    for (let s = 1; s <= steps; s++) out.push(pointOn(a, b, s / steps));
  }
  return out;
}

export function mapPath(path: PathData, f: (p: XY) => XY): PathData {
  return {
    closed: path.closed,
    nodes: path.nodes.map((n) => ({
      p: f(n.p),
      ...(n.in ? { in: f(n.in) } : {}),
      ...(n.out ? { out: f(n.out) } : {}),
    })),
  };
}

/** Trace the exact curves into a canvas path. */
export function tracePath(ctx: CanvasRenderingContext2D, path: PathData, screen: (p: XY) => XY) {
  if (path.nodes.length === 0) return;
  ctx.moveTo(...screen(path.nodes[0].p));
  for (const [i, j] of segments(path)) {
    const [a, b] = [path.nodes[i], path.nodes[j]];
    if (isStraight(a, b)) ctx.lineTo(...screen(b.p));
    else ctx.bezierCurveTo(...screen(a.out ?? a.p), ...screen(b.in ?? b.p), ...screen(b.p));
  }
  if (path.closed) ctx.closePath();
}

/** The segment closest to `p`, with the curve parameter there. */
export function nearestSegment(path: PathData, p: XY): { segment: number; t: number; distance: number } | null {
  let best: { segment: number; t: number; distance: number } | null = null;
  segments(path).forEach(([i, j], segment) => {
    for (let s = 0; s <= 100; s++) {
      const q = pointOn(path.nodes[i], path.nodes[j], s / 100);
      const distance = Math.hypot(q[0] - p[0], q[1] - p[1]);
      if (!best || distance < best.distance) best = { segment, t: s / 100, distance };
    }
  });
  return best;
}

const mix = (a: XY, b: XY, t: number): XY => [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];

/** Add a node on a segment without changing the shape (de Casteljau). */
export function splitSegment(path: PathData, segment: number, t: number): PathData {
  const [i, j] = segments(path)[segment];
  const nodes = path.nodes.map((n) => ({ ...n }));
  const [a, b] = [nodes[i], nodes[j]];
  let added: PathNode;
  if (isStraight(a, b)) {
    added = { p: mix(a.p, b.p, t) };
  } else {
    const [c1, c2] = [a.out ?? a.p, b.in ?? b.p];
    const [q0, q1, q2] = [mix(a.p, c1, t), mix(c1, c2, t), mix(c2, b.p, t)];
    const [r0, r1] = [mix(q0, q1, t), mix(q1, q2, t)];
    a.out = q0;
    b.in = q2;
    added = { p: mix(r0, r1, t), in: r0, out: r1 };
  }
  nodes.splice(i + 1, 0, added);
  return { closed: path.closed, nodes };
}

/** Turn a curved node into a corner, or a corner into a smooth node. */
export function toggleSmooth(path: PathData, index: number): PathData {
  const nodes = path.nodes.map((n) => ({ ...n }));
  const node = nodes[index];
  if (node.in || node.out) {
    nodes[index] = { p: node.p };
  } else {
    const n = nodes.length;
    const neighbour = (k: number) => (path.closed ? nodes[(k + n) % n] : nodes[Math.min(n - 1, Math.max(0, k))]).p;
    const [prev, next] = [neighbour(index - 1), neighbour(index + 1)];
    const d: XY = [(next[0] - prev[0]) / 6, (next[1] - prev[1]) / 6];
    node.in = [node.p[0] - d[0], node.p[1] - d[1]];
    node.out = [node.p[0] + d[0], node.p[1] + d[1]];
  }
  return { closed: path.closed, nodes };
}

/** Move a node together with its control points. */
export function moveNode(path: PathData, index: number, to: XY): PathData {
  const from = path.nodes[index].p;
  const shift = (q: XY): XY => [q[0] + to[0] - from[0], q[1] + to[1] - from[1]];
  const nodes = path.nodes.map((n, i) => (i === index ? mapPath({ nodes: [n], closed: false }, shift).nodes[0] : n));
  return { closed: path.closed, nodes };
}

/**
 * Move one control point. The opposite one of a smooth node keeps its length
 * and stays in line, unless `independent`.
 */
export function moveHandle(path: PathData, index: number, side: Side, to: XY, independent = false): PathData {
  const node = path.nodes[index];
  const other: Side = side === "in" ? "out" : "in";
  const next: PathNode = { ...node, [side]: to };
  const [h, o] = [node[side], node[other]];
  if (!independent && h && o) {
    const [ax, ay] = [h[0] - node.p[0], h[1] - node.p[1]];
    const [bx, by] = [o[0] - node.p[0], o[1] - node.p[1]];
    const smooth = Math.abs(ax * by - ay * bx) <= 0.05 * Math.hypot(ax, ay) * Math.hypot(bx, by) && ax * bx + ay * by <= 0;
    const length = Math.hypot(to[0] - node.p[0], to[1] - node.p[1]);
    if (smooth && length > 0) {
      const k = Math.hypot(bx, by) / length;
      next[other] = [node.p[0] - (to[0] - node.p[0]) * k, node.p[1] - (to[1] - node.p[1]) * k];
    }
  }
  return { closed: path.closed, nodes: path.nodes.map((n, i) => (i === index ? next : n)) };
}

/** Remove a node; a path keeps at least two. */
export function removeNode(path: PathData, index: number): PathData {
  if (path.nodes.length <= 2) return path;
  return { closed: path.closed, nodes: path.nodes.filter((_, i) => i !== index) };
}

/** Lines, ink and paths: their geometry is their points. */
export const hasPoints = (e: Entity) => e.kind === "Line" || e.kind === "Ink" || e.kind === "Path";

/** The polyline of such an entity (empty for box shapes). */
export function geometryPoints(e: Entity): XY[] {
  const path = pathOf(e);
  if (path) return outline(path);
  if (!hasPoints(e) || !Array.isArray(e.data)) return [];
  return (e.data as unknown[]).filter(
    (v): v is XY => Array.isArray(v) && typeof v[0] === "number" && typeof v[1] === "number",
  );
}

/** The entity with every point and control point mapped (rotation untouched). */
export function mapGeometry(e: Entity, f: (p: XY) => XY): Entity {
  const path = pathOf(e);
  if (path) return { ...e, data: mapPath(path, f) };
  return { ...e, data: geometryPoints(e).map(f) };
}
