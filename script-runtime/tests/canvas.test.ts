// canvas builders — exact shape parity with crates/firecanvas-core/draw_list.rs.

import { describe, expect, test } from "bun:test";
import { canvas, parseColor } from "../src/canvas.ts";
import { DONE } from "../src/protocol.ts";

describe("parseColor", () => {
  test("#rrggbb → alpha 255", () => {
    expect(parseColor("#ff0000")).toEqual([255, 0, 0, 255]);
    expect(parseColor("00ff00")).toEqual([0, 255, 0, 255]);
  });
  test("#rrggbbaa", () => {
    expect(parseColor("#101018cc")).toEqual([0x10, 0x10, 0x18, 0xcc]);
  });
  test("[r,g,b(,a)] arrays", () => {
    expect(parseColor([0, 0, 255, 128])).toEqual([0, 0, 255, 128]);
    expect(parseColor([10, 20, 30])).toEqual([10, 20, 30, 255]);
  });
  test("{r,g,b,a} objects", () => {
    expect(parseColor({ r: 1, g: 2, b: 3, a: 4 })).toEqual([1, 2, 3, 4]);
    expect(parseColor({ r: 1, g: 2, b: 3 })).toEqual([1, 2, 3, 255]);
  });
  test("null/undefined/unparseable → null (v1 parity)", () => {
    expect(parseColor(null)).toBeNull();
    expect(parseColor(undefined)).toBeNull();
    expect(parseColor("#xyz")).toBeNull();
    expect(parseColor("nope")).toBeNull();
  });
});

describe("builders", () => {
  test("line defaults width 2", () => {
    expect(canvas.line(0, 0, 10, 5, { color: "#fff" })).toEqual({
      type: "line", x1: 0, y1: 0, x2: 10, y2: 5, color: [255, 255, 255, 255], width: 2,
    });
  });

  test("rect keeps snake_case wire fields", () => {
    const r = canvas.rect(1, 2, 30, 40, { fill: "#000000ff", stroke: "#fff", strokeWidth: 2, radius: 4 });
    expect(r).toEqual({
      type: "rect", x: 1, y: 2, w: 30, h: 40,
      fill: [0, 0, 0, 255], stroke: [255, 255, 255, 255], stroke_width: 2, radius: 4,
    });
    // serde-ready: JSON.stringify → parse → identical (serde-compatible)
    expect(JSON.parse(JSON.stringify(r))).toEqual(r);
  });

  test("circle", () => {
    expect(canvas.circle(5, 6, 2, { fill: [0, 0, 255, 128] })).toEqual({
      type: "circle", cx: 5, cy: 6, r: 2, fill: [0, 0, 255, 128], stroke: null, stroke_width: 0,
    });
  });

  test("path accepts pair arrays and defaults close=false, width 2, fill null (D-017)", () => {
    expect(canvas.path([[0, 0], [10, 10], [20, 0]], { close: true })).toEqual({
      type: "path", points: [[0, 0], [10, 10], [20, 0]], color: null, width: 2, close: true, fill: null,
    });
    // fill: filled wedge (pie slices etc.), wire shape = Rgba array.
    expect(canvas.path([[0, 0], [1, 1]], { fill: "#59a14fff", close: true })).toMatchObject({
      type: "path", close: true, fill: [89, 161, 79, 255],
    });
  });

  test("text defaults size 14 weight 400 family empty", () => {
    expect(canvas.text(3, 4, "hello", { color: "#fff" })).toEqual({
      type: "text", x: 3, y: 4, content: "hello", size: 14, color: [255, 255, 255, 255], weight: 400, family: "",
    });
  });

  test("clear() returns an empty frame; done() returns the DONE sentinel", () => {
    expect(canvas.clear()).toEqual([]);
    expect(canvas.done()).toBe(DONE);
  });

  test("list() flattens composition", () => {
    const a = canvas.line(0, 0, 1, 1);
    const b = canvas.rect(0, 0, 1, 1);
    expect(canvas.list(a, [b, a])).toEqual([a, b, a]);
  });

  test("builders are pure — repeated calls give equal, independent nodes", () => {
    expect(canvas.rect(0, 0, 1, 1)).toEqual(canvas.rect(0, 0, 1, 1));
    expect(canvas.rect(0, 0, 1, 1)).not.toBe(canvas.rect(0, 0, 1, 1));
  });
});
