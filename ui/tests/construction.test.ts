import { describe, expect, test } from "bun:test";

import { basePose, latestOnly } from "../src/canvas/construction";

const size = { width: 100, height: 40 };

describe("click construction", () => {
  test("box: two corners in any order", () => {
    const pose = basePose("box", { x: 50, y: 60 }, { x: 10, y: 20 }, size);
    expect(pose.origin).toEqual([10, 20]);
    expect(pose.properties).toEqual({ width: 40, height: 40 });
  });

  test("circle: centre and radius", () => {
    const pose = basePose("circle", { x: 100, y: 100 }, { x: 130, y: 140 }, size);
    expect(pose.origin).toEqual([50, 50]);
    expect(pose.properties).toEqual({ width: 100, height: 100 });
  });

  test("segment: runs through the middle, from the first point to the second", () => {
    const pose = basePose("segment", { x: 0, y: 0 }, { x: 0, y: 80 }, size);
    expect(pose.axisU).toEqual([0, 1]);
    expect(pose.axisV).toEqual([-1, 0]);
    expect(pose.origin).toEqual([20, 0]);
    expect(pose.properties).toEqual({ width: 80, height: 40 });
  });

  test("a single click keeps the default size", () => {
    expect(basePose("box", { x: 1, y: 2 }, null, size).properties).toEqual(size);
    expect(basePose("segment", { x: 0, y: 0 }, { x: 0, y: 0 }, size).properties).toEqual(size);
    expect(basePose("point", { x: 3, y: 4 }, null, size).origin).toEqual([3, 4]);
  });

  test("latestOnly applies the first and the newest value, skipping the backlog", async () => {
    const seen: number[] = [];
    const push = latestOnly(async (n: number) => {
      seen.push(n);
      await Bun.sleep(20);
    });
    const first = push(1);
    await Bun.sleep(5);
    push(2);
    push(3);
    await push(4);
    await first;
    expect(seen).toEqual([1, 4]);
  });
});
