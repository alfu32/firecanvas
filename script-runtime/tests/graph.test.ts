// graph desugar (DESIGN.md §6): every chart kind produces plain canvas
// primitives — axes, gridlines, labels, marks — and nothing else.

import { describe, expect, test } from "bun:test";
import { graph, ticks, niceStep, fmtTick } from "../src/graph.ts";

const rows = [
  { month: "Jan", revenue: 120, cost: 90 },
  { month: "Feb", revenue: 160, cost: 110 },
  { month: "Mar", revenue: 140, cost: 105 },
];

const count = (cmds: Array<{ type: string }>, t: string) => cmds.filter((c) => c.type === t).length;

describe("tick math", () => {
  test("niceStep lands on 1/2/2.5/5×10^n", () => {
    expect(niceStep(100)).toBe(20); // 100/5=20 → 2×10=20 (4 steps)
    expect(niceStep(10)).toBe(2);
    expect(niceStep(1)).toBe(0.2);
  });
  test("ticks cover the range aligned down", () => {
    const t = ticks(0, 100, 5);
    expect(t[0]).toBe(0);
    expect(t[t.length - 1]).toBeGreaterThanOrEqual(100);
    expect(t.every((v) => Number.isFinite(v))).toBe(true);
  });
  test("fmtTick trims float noise", () => {
    expect(fmtTick(0.30000000000000004)).toBe("0.3");
    expect(fmtTick(5)).toBe("5");
  });
});

describe("graph.line", () => {
  test("desugars to path marks + axes/gridlines/labels", () => {
    const cmds = graph.line(rows, { xKey: "month", yKey: ["revenue", "cost"], width: 400, height: 300, legend: true });
    expect(count(cmds, "path")).toBe(2); // one polyline per y-series
    expect(count(cmds, "circle")).toBe(6); // point marks 2 series × 3 points
    expect(count(cmds, "line")).toBeGreaterThanOrEqual(3); // axis + gridlines
    expect(count(cmds, "text")).toBeGreaterThanOrEqual(5); // tick labels + legend
    for (const c of cmds) {
      expect(c).toHaveProperty("type");
      expect(["line", "rect", "circle", "path", "text"]).toContain(c.type);
    }
  });

  test("everything lands inside the plot area", () => {
    const w = 400;
    const h = 300;
    const cmds = graph.line(rows, { xKey: "month", yKey: "revenue", width: w, height: h });
    for (const c of cmds) {
      const xs = "x1" in c ? [c.x1, c.x2] : "x" in c ? [c.x] : "cx" in c ? [c.cx] : c.points.map((p) => p[0]);
      expect(Math.max(...xs)).toBeLessThanOrEqual(w);
      expect(Math.min(...xs)).toBeGreaterThanOrEqual(0);
    }
  });

  test("single-value series renders (degenerate range padded)", () => {
    const cmds = graph.line([{ m: 1, v: 5 }], { xKey: "m", yKey: "v" });
    expect(cmds.length).toBeGreaterThan(0);
  });

  test("empty series renders axes only, no crash", () => {
    expect(graph.line([], { xKey: "m", yKey: "v" }).length).toBeGreaterThan(0);
  });
});

describe("graph.bar", () => {
  test("grouped bars: one rect per (row, yKey)", () => {
    const cmds = graph.bar(rows, { xKey: "month", yKeys: ["revenue", "cost"], width: 400, height: 300 });
    expect(count(cmds, "rect")).toBe(6);
  });

  test("stacked bars: one rect per (row, yKey), same x band", () => {
    const cmds = graph.bar(rows, { xKey: "month", yKeys: ["revenue", "cost"], stacked: true });
    expect(count(cmds, "rect")).toBe(6);
  });

  test("bars are non-negative height (baseline clamped)", () => {
    const cmds = graph.bar([{ x: "a", v: -5 }, { x: "b", v: 3 }], { xKey: "x", yKeys: ["v"] });
    for (const c of cmds) if (c.type === "rect") expect(c.h).toBeGreaterThanOrEqual(0);
  });
});

describe("graph.pie", () => {
  test("one closed, FILLED path per slice + labels (D-017 Path.fill)", () => {
    const cmds = graph.pie(rows, { labelKey: "month", valueKey: "revenue" });
    expect(count(cmds, "path")).toBe(3);
    expect(count(cmds, "text")).toBe(3);
    for (const c of cmds) {
      if (c.type === "path") {
        expect(c.close).toBe(true);
        expect(c.fill).not.toBeNull(); // filled slices, serde Rgba array
        expect(c.fill).toHaveLength(4);
      }
    }
  });

  test("no data → placeholder circle, no crash", () => {
    const cmds = graph.pie([], { labelKey: "m", valueKey: "v" });
    expect(count(cmds, "circle")).toBe(1);
  });

  test("negative/zero values are skipped", () => {
    const cmds = graph.pie([{ m: "a", v: -1 }, { m: "b", v: 0 }, { m: "c", v: 2 }], { labelKey: "m", valueKey: "v" });
    expect(count(cmds, "path")).toBe(1);
  });
});

describe("graph.scatter", () => {
  test("one circle per point; sizeKey scales radius", () => {
    const plain = graph.scatter(rows, { xKey: "revenue", yKey: "cost" });
    expect(count(plain, "circle")).toBe(3);
    expect(plain.every((c) => c.type !== "circle" || c.r === 3.5)).toBe(true);

    const sized = graph.scatter(
      [{ x: 0, y: 0, s: 1 }, { x: 1, y: 1, s: 10 }],
      { xKey: "x", yKey: "y", sizeKey: "s" },
    );
    const radii = sized.filter((c) => c.type === "circle").map((c) => (c as { r: number }).r);
    expect(radii[0]).toBeLessThan(radii[1]!);
  });
});

describe("desugar purity", () => {
  test("graph output is diff-stable (same input → identical frames)", () => {
    const a = graph.line(rows, { xKey: "month", yKey: "revenue" });
    const b = graph.line(rows, { xKey: "month", yKey: "revenue" });
    expect(JSON.stringify(a)).toBe(JSON.stringify(b));
  });
});
