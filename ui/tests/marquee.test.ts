import { describe, expect, test } from "bun:test";

import { isCrossingDrag, marqueeSelects, marqueeSelectsBox } from "../src/canvas/hittest";
import type { Entity } from "../src/types";

const shape = (over: Partial<Entity> = {}): Entity =>
  ({
    id: 1,
    kind: "Rect",
    anchor: { x: 10, y: 10 },
    size: { width: 20, height: 20 },
    rotation_deg: 0,
    style: { stroke_width: 1 },
    data: null,
    ...over,
  }) as Entity;

describe("window selection", () => {
  test("direction picks the mode", () => {
    expect(isCrossingDrag({ x: 0, y: 0 }, { x: 5, y: 5 })).toBe(false);
    expect(isCrossingDrag({ x: 5, y: 0 }, { x: 0, y: 5 })).toBe(true);
  });

  test("left to right needs the object completely inside", () => {
    const partial = { x: 0, y: 0, w: 20, h: 40 };
    expect(marqueeSelects(shape(), partial, false)).toBe(false);
    expect(marqueeSelects(shape(), partial, true)).toBe(true);
    expect(marqueeSelects(shape(), { x: 0, y: 0, w: 40, h: 40 }, false)).toBe(true);
    expect(marqueeSelects(shape(), { x: 50, y: 50, w: 5, h: 5 }, true)).toBe(false);
  });

  test("rotation counts", () => {
    const tight = { x: 9, y: 9, w: 22, h: 22 };
    expect(marqueeSelects(shape(), tight, false)).toBe(true);
    expect(marqueeSelects(shape({ rotation_deg: 45 }), tight, false)).toBe(false);
  });

  test("a line is judged by its stroke, not its bounding box", () => {
    const line = shape({ kind: "Line", data: [[10, 10], [30, 30]] });
    const emptyCorner = { x: 24, y: 10, w: 5, h: 5 };
    expect(marqueeSelects(line, emptyCorner, true)).toBe(false);
    expect(marqueeSelects(line, { x: 18, y: 18, w: 4, h: 4 }, true)).toBe(true);
  });

  test("objects use the same rule on their box", () => {
    const box = { x: 10, y: 10, w: 20, h: 20 };
    const partial = { x: 0, y: 0, w: 15, h: 15 };
    expect(marqueeSelectsBox(box, partial, false)).toBe(false);
    expect(marqueeSelectsBox(box, partial, true)).toBe(true);
    expect(marqueeSelectsBox(box, { x: 10, y: 10, w: 20, h: 20 }, false)).toBe(true);
  });
});
