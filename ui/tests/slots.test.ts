import { describe, expect, test } from "bun:test";

import type { InstanceNode, PrototypeSummary } from "../src/types";
import { countOf, levelOf, seriesIndex, seriesKey, slotsFor } from "../src/canvas/slots";

const proto = {
  id: 1,
  properties: [{ key: "count", default: 1 }],
  slots: [
    { key: "pulse", label: "Pulse", direction: "output", each: "count" },
    { key: "down", label: "Held", direction: "output" },
  ],
} as unknown as PrototypeSummary;
const node = (count: number) => ({ id: 7, propertyValues: { count } }) as unknown as InstanceNode;

describe("series of slots", () => {
  test("keys count up as the backend's do", () => {
    expect([1, 2, 3].map((n) => seriesKey("pulse", n))).toEqual(["pulse", "pulse2", "pulse3"]);
    expect([1, 26, 27].map((n) => seriesKey("set_a", n))).toEqual(["set_a", "set_z", "set_aa"]);
    for (const n of [1, 2, 27, 703, 10_000]) {
      expect(seriesIndex("a", seriesKey("a", n))).toBe(n);
      expect(seriesIndex("pulse", seriesKey("pulse", n))).toBe(n);
    }
    expect(["down", "pulse1", "pulse02"].map((k) => seriesIndex("pulse", k))).toEqual([null, null, null]);
  });
  test("a count is at least one and guarded above", () => {
    expect([0, -4, Number.NaN, "3", 2.4, 1e300].map(countOf)).toEqual([1, 1, 1, 1, 2, 10_000]);
  });
  test("an object has as many as its count, plus linked ones", () => {
    expect(slotsFor(proto, node(500)).length).toBe(501);
    const link = { id: 1, from: { instance: 7, slot: "pulse4" }, to: { instance: 8, slot: "run" } };
    expect(slotsFor(proto, node(1), [link]).map((s) => s.key)).toEqual(["pulse", "pulse4", "down"]);
  });
  test("a level reads true and false, and nothing otherwise", () => {
    expect([true, 1, false, "pending", null, 7, { $stream: "x", packets: [[1, true]] }].map(levelOf))
      .toEqual([true, true, false, false, null, null, true]);
  });
});
