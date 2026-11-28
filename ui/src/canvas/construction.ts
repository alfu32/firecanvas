/**
 * Click construction (`$CONSTRUCTION`, DESIGN §5.5): turning the clicked
 * points into a placement. The first one or two clicks follow the prototype's
 * base; each further click places one hotspot.
 */

import type { Placement } from "./instances";

export type Point = { x: number; y: number };

export interface Pose extends Placement {
  /** `width` / `height` to apply (the base decides which). */
  properties: Record<string, number>;
}

export interface Size {
  width: number;
  height: number;
}

/** Clicks the base consumes. */
export function baseClicks(base: string): 1 | 2 {
  return base === "point" ? 1 : 2;
}

const round = (v: number) => Math.round(v * 100) / 100;

const pose = (x: number, y: number, properties: Record<string, number> = {}): Pose => ({
  origin: [round(x), round(y)],
  axisU: [1, 0],
  axisV: [0, 1],
  properties,
});

/**
 * Placement from the base clicks. `second` is null while there is only one
 * point (a plain click): the object keeps its default `size`.
 */
export function basePose(base: string, first: Point, second: Point | null, size: Size): Pose {
  const { width, height } = size;
  if (base === "box") {
    if (!second) return pose(first.x, first.y, { width, height });
    return pose(Math.min(first.x, second.x), Math.min(first.y, second.y), {
      width: Math.max(1, round(Math.abs(second.x - first.x))),
      height: Math.max(1, round(Math.abs(second.y - first.y))),
    });
  }
  if (base === "circle") {
    const r = second ? Math.max(1, Math.hypot(second.x - first.x, second.y - first.y)) : width / 2;
    const ry = second ? r : height / 2;
    return pose(first.x - r, first.y - ry, { width: round(2 * r), height: round(2 * ry) });
  }
  if (base === "segment") {
    const dx = second ? second.x - first.x : width;
    const dy = second ? second.y - first.y : 0;
    const length = Math.hypot(dx, dy);
    if (length < 1) return basePose(base, first, null, size);
    const u: [number, number] = [dx / length, dy / length];
    const v: [number, number] = [-u[1], u[0]];
    // the segment runs along the middle of the object's height
    return {
      origin: [round(first.x - (v[0] * height) / 2), round(first.y - (v[1] * height) / 2)],
      axisU: u,
      axisV: v,
      properties: { width: round(length), height },
    };
  }
  return pose(first.x, first.y);
}

/**
 * Run an async update for the newest value only: while one is in flight, later
 * values replace each other, so a fast pointer never queues up a backlog.
 * `push` resolves when the value (or a newer one) has been applied.
 */
export function latestOnly<T>(
  apply: (value: T) => Promise<unknown>,
): ((value: T) => Promise<void>) & { settled: () => Promise<void> } {
  let pending: { value: T } | null = null;
  let running: Promise<void> | null = null;
  const drain = async () => {
    while (pending) {
      const { value } = pending;
      pending = null;
      try {
        await apply(value);
      } catch (err) {
        console.error("update failed:", err);
      }
    }
    running = null;
  };
  const push = (value: T) => {
    pending = { value };
    running ??= Promise.resolve().then(drain);
    return running;
  };
  /** Resolves once everything pushed so far has been applied. */
  push.settled = () => running ?? Promise.resolve();
  return push;
}
