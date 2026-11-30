import { describe, expect, test } from "bun:test";

import { handleScreenPositions } from "../src/canvas/editing";
import { lineEnds, moveEnd } from "../src/canvas/lineEnds";
import type { Entity } from "../src/types";

const line = (rotation = 0): Entity =>
  ({ id: 1, kind: "Line", anchor: { x: 10, y: 20 }, size: { width: 100, height: 50 }, rotation_deg: rotation, data: [[10, 20], [110, 70]] }) as unknown as Entity;
const cam = { pan_x: 5, pan_y: 0, zoom: 2 };

describe("line ends", () => {
  test("a line has two handles, on its ends", () => {
    expect(handleScreenPositions(line(), cam)).toEqual([
      { id: "p0", x: 30, y: 40 },
      { id: "p1", x: 230, y: 140 },
    ]);
    const box = { ...line(), kind: "Rect" } as Entity;
    expect(handleScreenPositions(box, cam)).toHaveLength(9);
  });

  test("moving one end leaves the other and reboxes the line", () => {
    const moved = moveEnd(line(), "p1", [0, 0]);
    expect(lineEnds(moved)).toEqual([[10, 20], [0, 0]]);
    expect(moved.anchor).toEqual({ x: 0, y: 0 });
    expect(moved.size).toEqual({ width: 10, height: 20 });
  });

  test("a rotated line keeps the other end where it is seen", () => {
    const [first, last] = lineEnds(line(180))!;
    expect(first[0]).toBeCloseTo(110);
    expect(first[1]).toBeCloseTo(70);
    const moved = moveEnd(line(180), "p0", [0, 0]);
    expect(moved.rotation_deg).toBe(0);
    expect(lineEnds(moved)![1]).toEqual(last);
  });
});
