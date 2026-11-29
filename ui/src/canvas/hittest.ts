/**
 * Hit-testing (M5.8) — TypeScript mirror of `firecanvas-core`.
 *
 * Source of truth: `crates/firecanvas-core/src/entity.rs` (`Entity::hit_test`,
 * `point_near_polyline`, `segment_distance`) and `geometry.rs` (`Rect`).
 * Semantics kept 1:1 with core:
 *
 * - Rect/Text/Image/Table/Screenshot/Scripted → point inside the bounds rect.
 * - Ellipse → normalized-distance equation `dx² + dy² ≤ 1`.
 * - Line/Ink → distance to the polyline ≤ `max(stroke_width / 2, 4.0)` world
 *   units.
 * - Topmost-first: entities later in the document array win (z-order).
 *
 * Extensions the webview needs that core does not model (documented
 * deviations, both purely additive):
 * - `rotation_deg`: core's `hit_test` ignores rotation; the webview *draws*
 *   rotation, so the pointer is reverse-rotated into the entity's local frame
 *   around the bounds center before the core-equivalent test runs.
 * - `pickTolerance`: a screen-px picking tolerance (converted to world units
 *   by the caller) widens the polyline test and adds a near-boundary test for
 *   unfilled shapes, so thin/hollow shapes remain grabbable.
 */

import { geometryPoints, pathOf } from "./path";
import type { Entity, Point } from "@/types";

/** World point under the pointer (`screen = (world + pan) * zoom` inverse). */
export interface WorldPoint {
  x: number;
  y: number;
}

/** Core Line/Ink tolerance in world units (`entity.rs`: max(stroke/2, 4)). */
export const CORE_POLYLINE_TOLERANCE = 4.0;

/** Min extent clamp so zero-size entities stay pickable/resizable. */
export const MIN_ENTITY_SIZE = 1;

// ------------------------------------------------------------- core mirror

/** Boundary epsilon: inverse-rotation fp noise must not shave off exact corners. */
const EPS = 1e-6;

/** `geometry.rs` `Rect::contains` (with fp boundary epsilon). */
function rectContains(origin: Point, size: { width: number; height: number }, p: WorldPoint): boolean {
  return (
    p.x >= origin.x - EPS &&
    p.y >= origin.y - EPS &&
    p.x <= origin.x + size.width + EPS &&
    p.y <= origin.y + size.height + EPS
  );
}

/** `entity.rs` `segment_distance`. */
export function segmentDistance(px: number, py: number, ax: number, ay: number, bx: number, by: number): number {
  const abx = bx - ax;
  const aby = by - ay;
  const len2 = abx * abx + aby * aby;
  const t =
    len2 === 0
      ? 0
      : Math.min(1, Math.max(0, ((px - ax) * abx + (py - ay) * aby) / len2));
  const cx = ax + t * abx;
  const cy = ay + t * aby;
  return Math.hypot(px - cx, py - cy);
}

/** `entity.rs` `point_near_polyline`. */
export function pointNearPolyline(
  p: WorldPoint,
  points: [number, number][],
  tolerance: number,
): boolean {
  if (points.length === 0) return false;
  if (points.length === 1) {
    return Math.hypot(p.x - points[0][0], p.y - points[0][1]) <= tolerance;
  }
  for (let i = 0; i < points.length - 1; i++) {
    const [ax, ay] = points[i];
    const [bx, by] = points[i + 1];
    if (segmentDistance(p.x, p.y, ax, ay, bx, by) <= tolerance) return true;
  }
  return false;
}

/** Even-odd test (core `path::inside`). */
function insidePolygon(p: WorldPoint, polygon: [number, number][]): boolean {
  let within = false;
  let [px, py] = polygon[polygon.length - 1];
  for (const [x, y] of polygon) {
    if (y > p.y !== py > p.y && p.x < ((px - x) * (p.y - y)) / (py - y) + x) within = !within;
    [px, py] = [x, y];
  }
  return within;
}

/** The polyline of a line, ink stroke or path. */
export const entityPoints = geometryPoints;

/** Center of the entity bounds (rotation pivot, matches the renderer). */
export function entityCenter(e: Entity): WorldPoint {
  return { x: e.anchor.x + e.size.width / 2, y: e.anchor.y + e.size.height / 2 };
}

/**
 * Reverse-transform a world point into the entity's local (unrotated) frame:
 * rotate by `-rotation_deg` around the bounds center. The renderer applies
 * the forward transform, so hit-testing must invert it.
 */
export function worldToLocal(e: Entity, p: WorldPoint): WorldPoint {
  const rad = (e.rotation_deg * Math.PI) / 180;
  if (rad === 0) return { x: p.x, y: p.y };
  const c = entityCenter(e);
  const cos = Math.cos(-rad);
  const sin = Math.sin(-rad);
  const dx = p.x - c.x;
  const dy = p.y - c.y;
  return { x: c.x + dx * cos - dy * sin, y: c.y + dx * sin + dy * cos };
}

/** Rotate a world point by `deg` around `center` (forward transform). */
export function rotateAround(p: WorldPoint, center: WorldPoint, deg: number): WorldPoint {
  const rad = (deg * Math.PI) / 180;
  if (rad === 0) return { x: p.x, y: p.y };
  const cos = Math.cos(rad);
  const sin = Math.sin(rad);
  const dx = p.x - center.x;
  const dy = p.y - center.y;
  return { x: center.x + dx * cos - dy * sin, y: center.y + dx * sin + dy * cos };
}

/**
 * Core-equivalent `Entity::hit_test` on the *local* (unrotated) point.
 * `tolerance` widens only the polyline test (core tolerance is
 * `max(stroke_width/2, 4)`; passing a larger value is the picking extension).
 */
export function entityHitTestCore(e: Entity, local: WorldPoint, polylineTol: number): boolean {
  switch (e.kind) {
    case "Rect":
    case "Text":
    case "Image":
    case "Table":
    case "Screenshot":
    case "Scripted":
      return rectContains(e.anchor, e.size, local);
    case "Ellipse": {
      if (e.size.width <= 0 || e.size.height <= 0) return false;
      const cx = e.anchor.x + e.size.width / 2;
      const cy = e.anchor.y + e.size.height / 2;
      const dx = (local.x - cx) / (e.size.width / 2);
      const dy = (local.y - cy) / (e.size.height / 2);
      return dx * dx + dy * dy <= 1 + EPS;
    }
    case "Line":
    case "Ink":
    case "Path": {
      const pts = entityPoints(e);
      if (pts.length === 0) return false;
      if (pointNearPolyline(local, pts, polylineTol)) return true;
      // a closed, filled path is also grabbed inside
      return !!pathOf(e)?.closed && e.style.fill != null && insidePolygon(local, pts);
    }
    default:
      return false;
  }
}

/**
 * Full picking test: core hit-test in the entity's local frame, plus the
 * screen-px tolerance extension (polyline widening; near-boundary for
 * unfilled rect-ish shapes so their stroke remains grabbable).
 */
export function entityHitTest(e: Entity, world: WorldPoint, pickTolWorld = 0): boolean {
  const local = worldToLocal(e, world);
  const coreTol = Math.max(e.style.stroke_width / 2, CORE_POLYLINE_TOLERANCE);
  if (entityHitTestCore(e, local, Math.max(coreTol, pickTolWorld))) return true;

  // Extension: unfilled rect-ish shapes → near the boundary ring only.
  if (pickTolWorld > 0 && !hasFill(e)) {
    switch (e.kind) {
      case "Rect":
      case "Text":
      case "Image":
      case "Table":
      case "Screenshot":
      case "Scripted":
        return nearRectRing(e, local, pickTolWorld);
    }
  }
  return false;
}

function hasFill(e: Entity): boolean {
  return e.style.fill != null;
}

/** True when `p` lies within `tol` of the bounds rectangle's edge ring. */
function nearRectRing(e: Entity, p: WorldPoint, tol: number): boolean {
  const x0 = e.anchor.x;
  const y0 = e.anchor.y;
  const x1 = e.anchor.x + e.size.width;
  const y1 = e.anchor.y + e.size.height;
  const inGrownRect = p.x >= x0 - tol && p.x <= x1 + tol && p.y >= y0 - tol && p.y <= y1 + tol;
  if (!inGrownRect) return false;
  // Near at least one edge (distance to the nearest vertical or horizontal edge ≤ tol).
  const nearX = Math.min(Math.abs(p.x - x0), Math.abs(p.x - x1)) <= tol;
  const nearY = Math.min(Math.abs(p.y - y0), Math.abs(p.y - y1)) <= tol;
  return nearX || nearY;
}

// ------------------------------------------------------------ scene picking

/**
 * Topmost entity under a world point (mirrors core z-order: later wins).
 * `pickTolWorld` converts the caller's screen-px tolerance to world units.
 */
export function pickEntity(entities: Entity[], p: WorldPoint, pickTolWorld = 0): Entity | null {
  for (let i = entities.length - 1; i >= 0; i--) {
    if (entityHitTest(entities[i], p, pickTolWorld)) return entities[i];
  }
  return null;
}

// ------------------------------------------------------------ window selection

export interface Box {
  x: number;
  y: number;
  w: number;
  h: number;
}

/**
 * Window selection, CAD style: dragged **left to right** the window selects
 * only what is completely inside it; dragged **right to left** ("crossing") it
 * also selects what is partially inside.
 */
export function isCrossingDrag(start: WorldPoint, current: WorldPoint): boolean {
  return current.x < start.x;
}

const inside = ([x, y]: [number, number], m: Box) => x >= m.x && x <= m.x + m.w && y >= m.y && y <= m.y + m.h;

/** Whether a segment touches the box (Liang–Barsky clipping). */
function segmentTouches([ax, ay]: [number, number], [bx, by]: [number, number], m: Box): boolean {
  let enter = 0;
  let leave = 1;
  const dx = bx - ax;
  const dy = by - ay;
  for (const [p, q] of [
    [-dx, ax - m.x],
    [dx, m.x + m.w - ax],
    [-dy, ay - m.y],
    [dy, m.y + m.h - ay],
  ] as const) {
    if (p === 0) {
      if (q < 0) return false;
      continue;
    }
    const t = q / p;
    if (p < 0) enter = Math.max(enter, t);
    else leave = Math.min(leave, t);
    if (enter > leave) return false;
  }
  return true;
}

/** Window test for an axis-aligned box (object instances). */
export function marqueeSelectsBox(box: Box, m: Box, crossing: boolean): boolean {
  if (crossing) {
    return box.x <= m.x + m.w && m.x <= box.x + box.w && box.y <= m.y + m.h && m.y <= box.y + box.h;
  }
  return inside([box.x, box.y], m) && inside([box.x + box.w, box.y + box.h], m);
}

/** Window test for an entity: its stroke for polylines, its (rotated) box otherwise. */
export function marqueeSelects(e: Entity, m: Box, crossing: boolean): boolean {
  const polyline = entityPoints(e);
  const open = polyline.length >= 2;
  const center = entityCenter(e);
  const { x, y } = e.anchor;
  const { width, height } = e.size;
  const corners: [number, number][] = [
    [x, y],
    [x + width, y],
    [x + width, y + height],
    [x, y + height],
  ];
  const outline = (open ? polyline : corners).map(([px, py]): [number, number] => {
    const p = rotateAround({ x: px, y: py }, center, e.rotation_deg);
    return [p.x, p.y];
  });
  if (!crossing) return outline.every((p) => inside(p, m));
  const segments = open ? outline.length - 1 : outline.length;
  for (let i = 0; i < segments; i++) {
    if (segmentTouches(outline[i], outline[(i + 1) % outline.length], m)) return true;
  }
  // a window lying wholly within a closed shape is partially "inside" it too
  return !open && entityHitTestCore(e, worldToLocal(e, { x: m.x + m.w / 2, y: m.y + m.h / 2 }), 0);
}
