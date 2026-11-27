// Structural diff (D-010): deep, order-sensitive arrays, key-insensitive
// objects; diffFrame emission rules.

import { describe, expect, test } from "bun:test";
import { framesEqual, diffFrame } from "../src/diff.ts";
import { canvas } from "../src/canvas.ts";

describe("framesEqual", () => {
  test("equal primitives", () => {
    expect(framesEqual(1, 1)).toBe(true);
    expect(framesEqual("a", "a")).toBe(true);
    expect(framesEqual(null, null)).toBe(true);
  });

  test("numbers: NaN equals NaN; 0 and -0 equal (render-identical)", () => {
    expect(framesEqual(NaN, NaN)).toBe(true);
    expect(framesEqual(0, -0)).toBe(true); // Object.is would split them; rendering doesn't
    expect(framesEqual(1, 1.0001)).toBe(false);
  });

  test("arrays order-sensitive", () => {
    expect(framesEqual([1, 2], [1, 2])).toBe(true);
    expect(framesEqual([1, 2], [2, 1])).toBe(false);
    expect(framesEqual([1, 2], [1, 2, 3])).toBe(false);
  });

  test("objects key-order-insensitive", () => {
    expect(framesEqual({ a: 1, b: 2 }, { b: 2, a: 1 })).toBe(true);
    expect(framesEqual({ a: 1 }, { a: 1, b: undefined })).toBe(false);
  });

  test("nested frames", () => {
    const a = [canvas.rect(0, 0, 10, 10, { fill: "#fff" }), canvas.text(0, 0, "x")];
    const b = [canvas.rect(0, 0, 10, 10, { fill: "#fff" }), canvas.text(0, 0, "x")];
    const c = [canvas.rect(0, 0, 10, 10, { fill: "#000" }), canvas.text(0, 0, "x")];
    expect(framesEqual(a, b)).toBe(true);
    expect(framesEqual(a, c)).toBe(false);
  });

  test("null vs absent", () => {
    expect(framesEqual({ a: null }, {})).toBe(false);
  });
});

describe("diffFrame (D-010 emission rules)", () => {
  const frame = () => [canvas.rect(0, 0, 10, 10)];
  const other = () => [canvas.circle(0, 0, 5)];

  test("null next → never emitted", () => {
    expect(diffFrame(frame(), null)).toEqual({ next: null, changed: false, emit: false });
  });

  test("first frame → emitted with changed=false", () => {
    expect(diffFrame(undefined, frame())).toEqual({ next: frame(), changed: false, emit: true });
  });

  test("identical → not emitted (repaint skip, D-010)", () => {
    const prev = frame();
    expect(diffFrame(prev, frame())).toEqual({ next: prev, changed: false, emit: false });
  });

  test("different → emitted with changed=true", () => {
    const v = diffFrame(frame(), other());
    expect(v.changed).toBe(true);
    expect(v.emit).toBe(true);
    expect(v.next).toEqual(other());
  });
});
