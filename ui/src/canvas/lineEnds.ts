/**
 * A line is edited by its two end points, not by a box. The points are given
 * and taken where they are seen: with the line's rotation applied, so a moved
 * end leaves an unrotated line.
 */

import type { Entity } from "@/types";
import { entityCenter } from "./hittest";
import type { XY } from "./path";

export type LineEnd = "p0" | "p1";

export function isLineEnd(handle: string): handle is LineEnd {
  return handle === "p0" || handle === "p1";
}

/** The two ends in world coordinates; `null` for anything but a line. */
export function lineEnds(e: Entity): [XY, XY] | null {
  const data = e.data as unknown;
  if (e.kind !== "Line" || !Array.isArray(data) || data.length < 2) return null;
  const c = entityCenter(e);
  const rad = (e.rotation_deg * Math.PI) / 180;
  const seen = (p: XY): XY => {
    const dx = p[0] - c.x, dy = p[1] - c.y;
    return [c.x + dx * Math.cos(rad) - dy * Math.sin(rad), c.y + dx * Math.sin(rad) + dy * Math.cos(rad)];
  };
  return [seen(data[0] as XY), seen(data[data.length - 1] as XY)];
}

/** The line from one point to another, boxed as the backend boxes it. */
export function withEnds(e: Entity, ends: [XY, XY]): Entity {
  const [[ax, ay], [bx, by]] = ends;
  return {
    ...e,
    anchor: { x: Math.min(ax, bx), y: Math.min(ay, by) },
    size: { width: Math.max(1, Math.abs(bx - ax)), height: Math.max(1, Math.abs(by - ay)) },
    rotation_deg: 0,
    data: ends as unknown as Entity["data"],
  };
}

/** The line with one end taken to `to`. */
export function moveEnd(e: Entity, end: LineEnd, to: XY): Entity {
  const ends = lineEnds(e);
  if (!ends) return e;
  return withEnds(e, end === "p0" ? [to, ends[1]] : [ends[0], to]);
}
