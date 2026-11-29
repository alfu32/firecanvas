import { describe, expect, test } from "bun:test";

import { moveHandle, moveNode, nearestSegment, outline, removeNode, splitSegment, toggleSmooth, type XY } from "../src/canvas/path";
import type { PathData } from "../src/types";

const curve: PathData = { closed: false, nodes: [{ p: [0, 0], out: [0, 40] }, { p: [40, 0], in: [40, 40] }] };
const corner: PathData = { closed: true, nodes: [{ p: [0, 0] }, { p: [60, 0] }, { p: [60, 60] }] };

describe("paths", () => {
  test("flatten like the core", () => {
    expect(outline(curve)[12]).toEqual([20, 30]);
    expect(outline(corner)).toEqual([[0, 0], [60, 0], [60, 60], [0, 0]]);
  });

  test("a node added on a curve keeps its shape", () => {
    const split = splitSegment(curve, 0, 0.5);
    expect(split.nodes.map((n) => n.p)).toEqual([[0, 0], [20, 30], [40, 0]]);
    expect(split.nodes[1].in).toEqual([10, 30]);
    expect(split.nodes[1].out).toEqual([30, 30]);
    expect(nearestSegment(corner, [30, 30])).toMatchObject({ segment: 2, t: 0.5 });
  });

  test("moving, smoothing and removing nodes", () => {
    expect(moveNode(curve, 0, [10, 10]).nodes[0]).toEqual({ p: [10, 10], out: [10, 50] });
    const smooth = toggleSmooth(corner, 1);
    expect(smooth.nodes[1]).toEqual({ p: [60, 0], in: [50, -10], out: [70, 10] });
    // the other side stays in line and keeps its length
    const turned = moveHandle(smooth, 1, "out", [60, 20]).nodes[1];
    expect(turned.in![0]).toBeCloseTo(60);
    expect(turned.in![1]).toBeCloseTo(-Math.hypot(10, 10));
    expect(moveHandle(smooth, 1, "out", [60, 20] as XY, true).nodes[1].in).toEqual([50, -10]);
    expect(toggleSmooth(smooth, 1).nodes[1]).toEqual({ p: [60, 0] });
    expect(removeNode(corner, 0).nodes).toHaveLength(2);
    expect(removeNode(curve, 0)).toBe(curve);
  });
});
