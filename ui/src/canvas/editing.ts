/**
 * Editing math (M5.8): resize/rotate/move geometry for the select tool.
 *
 * Entity parametrization matches `firecanvas-core` + the renderer: an entity
 * is stored as (anchor, size, rotation_deg) and drawn by rotating the
 * *unrotated* bounds rect around its center C = anchor + size/2. Equivalently
 * anchor = C − size/2, so we are free to parametrize gestures by the center
 * and convert back to (anchor, size) at the end.
 *
 * Resize keeps the handle's opposite corner/edge fixed **in world space** by
 * working in the entity's local frame (pointer reverse-rotated by −θ), which
 * is correct for rotated entities too. Snapping is applied by the caller to
 * the pointer *before* calling (edges/anchors land on grid lines).
 */

import { lineEnds, type LineEnd } from "./lineEnds";
import { hasPoints, mapGeometry } from "./path";
import type { Entity, Point, Size } from "@/types";
import { MIN_ENTITY_SIZE, entityCenter, type WorldPoint } from "./hittest";

/** Camera semantics (core): screen = (world + pan) * zoom. */
export interface Cam {
  pan_x: number;
  pan_y: number;
  zoom: number;
}

/** Corner (nw/ne/se/sw) + edge (n/e/s/w) resize handles; `rotate` sits above. */
export type HandleId = "nw" | "n" | "ne" | "e" | "se" | "s" | "sw" | "w";
export type AnyHandle = HandleId | "rotate" | LineEnd;

/** Handle grab radius (screen px). */
export const HANDLE_HIT_PX = 9;
/** Distance of the rotate handle above the top edge (screen px). */
export const ROTATE_STEM_PX = 24;
/** Snap-to-15°-increments modifier while rotating. */
export const ROTATE_SNAP_STEP = 15;

/** Sign of each handle on the local x/y axes (0 = axis unchanged). */
const SIGN: Record<HandleId, readonly [number, number]> = {
  nw: [-1, -1],
  n: [0, -1],
  ne: [1, -1],
  e: [1, 0],
  se: [1, 1],
  s: [0, 1],
  sw: [-1, 1],
  w: [-1, 0],
};

// ----------------------------------------------------------- camera helpers

export function worldToScreen(p: WorldPoint, cam: Cam): { x: number; y: number } {
  return { x: (p.x + cam.pan_x) * cam.zoom, y: (p.y + cam.pan_y) * cam.zoom };
}

export function screenToWorld(sx: number, sy: number, cam: Cam): WorldPoint {
  return { x: sx / cam.zoom - cam.pan_x, y: sy / cam.zoom - cam.pan_y };
}

/** Rotate the local offset (lx, ly) around the entity center to world. */
function localToWorldOffset(c: WorldPoint, lx: number, ly: number, rad: number): WorldPoint {
  const cos = Math.cos(rad);
  const sin = Math.sin(rad);
  return { x: c.x + lx * cos - ly * sin, y: c.y + lx * sin + ly * cos };
}

// ------------------------------------------------------------------ handles

/** Local (unrotated, center-relative) position of a resize handle. */
function handleLocal(id: HandleId, w: number, h: number): WorldPoint {
  const [sx, sy] = SIGN[id];
  return { x: (sx * w) / 2, y: (sy * h) / 2 };
}

/**
 * All handle anchor points in **screen px**, rotation-aware (handles ride the
 * rotated outline). Order: 8 resize handles, then the rotate handle.
 */
export function handleScreenPositions(e: Entity, cam: Cam): { id: AnyHandle; x: number; y: number }[] {
  const c = entityCenter(e);
  const rad = (e.rotation_deg * Math.PI) / 180;
  const out: { id: AnyHandle; x: number; y: number }[] = [];
  // a line is held by its ends
  const ends = lineEnds(e);
  if (ends) {
    return ends.map(([x, y], i) => ({ id: i === 0 ? ("p0" as const) : ("p1" as const), ...worldToScreen({ x, y }, cam) }));
  }
  const put = (id: AnyHandle, lx: number, ly: number) => {
    const w = localToWorldOffset(c, lx, ly, rad);
    const s = worldToScreen(w, cam);
    out.push({ id, x: s.x, y: s.y });
  };
  for (const id of Object.keys(SIGN) as HandleId[]) {
    const l = handleLocal(id, e.size.width, e.size.height);
    put(id, l.x, l.y);
  }
  // rotate handle: above the top edge, along the rotated "up" direction
  put("rotate", 0, -e.size.height / 2 - ROTATE_STEM_PX / cam.zoom);
  return out;
}

/** Nearest handle within `HANDLE_HIT_PX`, or null (screen-space). */
export function hitHandle(handles: { id: AnyHandle; x: number; y: number }[], sx: number, sy: number): AnyHandle | null {
  let best: AnyHandle | null = null;
  let bestD = HANDLE_HIT_PX;
  for (const h of handles) {
    const d = Math.hypot(h.x - sx, h.y - sy);
    if (d <= bestD) {
      bestD = d;
      best = h.id;
    }
  }
  return best;
}

/** Pointer cursor for a hovered handle. */
export function cursorForHandle(h: AnyHandle): string {
  switch (h) {
    case "nw":
    case "se":
      return "nwse-resize";
    case "ne":
    case "sw":
      return "nesw-resize";
    case "n":
    case "s":
      return "ns-resize";
    case "e":
    case "w":
      return "ew-resize";
    case "rotate":
      return "grab";
    case "p0":
    case "p1":
      return "move";
  }
}

// ------------------------------------------------------------------- resize

/**
 * Resize `e` by dragging `handle` to `pointer` (world coords, already
 * snapped by the caller if desired). Returns the new (anchor, size); rotation
 * is untouched. The opposite corner/edge stays fixed in world space.
 */
export function resizeEntity(e: Entity, handle: HandleId, pointer: WorldPoint): { anchor: Point; size: Size } {
  const c = entityCenter(e);
  const rad = (e.rotation_deg * Math.PI) / 180;
  const cos = Math.cos(-rad);
  const sin = Math.sin(-rad);
  // pointer → center-relative local frame (unrotated): R(−θ) · (p − C)
  const dx = pointer.x - c.x;
  const dy = pointer.y - c.y;
  const g: WorldPoint = { x: dx * cos - dy * sin, y: dx * sin + dy * cos };

  const [sx, sy] = SIGN[handle];
  const w = e.size.width;
  const h = e.size.height;

  // Per axis: changed (pointer-driven, fixed opposite edge) or unchanged.
  // fx/fy = fixed coordinate (center-relative); lo/hi = resulting local span.
  const spanX = sx !== 0 ? orderedSpan(-sx * (w / 2), g.x) : { lo: -w / 2, hi: w / 2 };
  const spanY = sy !== 0 ? orderedSpan(-sy * (h / 2), g.y) : { lo: -h / 2, hi: h / 2 };

  const newW = Math.max(MIN_ENTITY_SIZE, spanX.hi - spanX.lo);
  const newH = Math.max(MIN_ENTITY_SIZE, spanY.hi - spanY.lo);
  // new center in local coords = midpoint of the resulting span
  const mx = (spanX.lo + spanX.hi) / 2;
  const my = (spanY.lo + spanY.hi) / 2;
  // back to world: new center, then anchor = center − size/2
  const c2 = localToWorldOffset(c, mx, my, rad);
  return {
    anchor: { x: c2.x - newW / 2, y: c2.y - newH / 2 },
    size: { width: newW, height: newH },
  };
}

/** The entity moved and resized to a box; a stroke's points follow it. */
export function reshaped(e: Entity, anchor: Point, size: { width: number; height: number }): Entity {
  const next = { ...e, anchor, size };
  if (!hasPoints(e)) return next;
  const scale = (to: number, from: number) => (from > 0 ? to / from : 1);
  const sx = scale(size.width, e.size.width);
  const sy = scale(size.height, e.size.height);
  return mapGeometry(next, ([x, y]) => [anchor.x + (x - e.anchor.x) * sx, anchor.y + (y - e.anchor.y) * sy]);
}

function orderedSpan(fixed: number, free: number): { lo: number; hi: number } {
  return { lo: Math.min(fixed, free), hi: Math.max(fixed, free) };
}

// ------------------------------------------------------------------- rotate

/**
 * New rotation (degrees, normalized to (−180, 180]) after dragging the rotate
 * handle from `startPointer` to `pointer`. `snapStep` (e.g. 15) rounds to
 * increments; pass undefined for free rotation.
 */
export function rotateEntity(
  e: Entity,
  pointer: WorldPoint,
  startPointer: WorldPoint,
  startRotationDeg: number,
  snapStep?: number,
): number {
  const c = entityCenter(e);
  const a0 = Math.atan2(startPointer.y - c.y, startPointer.x - c.x);
  const a1 = Math.atan2(pointer.y - c.y, pointer.x - c.x);
  let deg = startRotationDeg + ((a1 - a0) * 180) / Math.PI;
  if (snapStep) deg = Math.round(deg / snapStep) * snapStep;
  return normalizeDeg(deg);
}

export function normalizeDeg(deg: number): number {
  return (((deg % 360) + 540) % 360) - 180;
}

// --------------------------------------------------------------------- move

/**
 * Move delta snapped so the primary entity's anchor lands on the grid; the
 * same (already snapped) delta is applied to every selected entity, keeping
 * relative offsets intact.
 */
export function snappedMoveDelta(primary: Entity, delta: WorldPoint, grid: number): WorldPoint {
  return {
    x: snapVal(primary.anchor.x + delta.x, grid) - primary.anchor.x,
    y: snapVal(primary.anchor.y + delta.y, grid) - primary.anchor.y,
  };
}

// --------------------------------------------------------------------- snap

/** Snap grid pitch in world units (5.8: toolbar toggle, default on). */
export const SNAP_GRID = 25;

export function snapVal(v: number, grid: number = SNAP_GRID): number {
  return Math.round(v / grid) * grid;
}

export function snapPoint(p: WorldPoint, grid: number = SNAP_GRID): WorldPoint {
  return { x: snapVal(p.x, grid), y: snapVal(p.y, grid) };
}
