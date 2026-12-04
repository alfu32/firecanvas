import { describe, expect, test } from "bun:test";

import type { InstanceNode, PrototypeSummary } from "../src/types";
import { bodyControlAt, switchEdit, toggleOf, toggleState } from "../src/canvas/runButton";

const push = {
  properties: [{ key: "press", kind: "button" }, { key: "count", default: 1 }],
  slots: [{ key: "pulse", direction: "output", each: "count" }],
} as unknown as PrototypeSummary;
const switches = {
  properties: [{ key: "count", default: 2 }, { key: "more", kind: "text", default: "" }],
  slots: [{ key: "set_a", direction: "input", each: "count", level: true }],
} as unknown as PrototypeSummary;
const node = (propertyValues: Record<string, unknown>) => ({ id: 1, propertyValues }) as unknown as InstanceNode;
const box = (h: number) => ({ x: 0, y: 0, w: 150, h });

describe("controls on a box", () => {
  test("only a boolean running, enabled or auto gets a toggle", () => {
    const of = (key: string, kind: string) => toggleOf([{ key, kind, label: key }] as never)?.key ?? null;
    expect([of("running", "boolean"), of("auto", "boolean"), of("auto", "text"), of("search", "boolean")])
      .toEqual(["running", "auto", null, null]);
  });
  test("a fed input rules the toggle", () => {
    expect(toggleState(true, undefined)).toEqual({ on: true, locked: false });
    expect(toggleState(true, false)).toEqual({ on: false, locked: true });
    expect(toggleState(false, "pending")).toEqual({ on: false, locked: true });
  });
  test("one button is the round one, many are rows", () => {
    expect(bodyControlAt(push, node({}), box(110), 55, 47)).toEqual({ kind: "push", index: 0 });
    // 3 buttons and the held output: rows at h/5, 2h/5, 3h/5
    expect(bodyControlAt(push, node({ count: 3 }), box(140), 22, 84)).toEqual({ kind: "push", index: 2 });
    expect(bodyControlAt(push, node({ count: 3 }), box(140), 22, 112)).toBeNull();
    expect(bodyControlAt(push, node({ count: 3 }), box(140), 90, 84)).toBeNull();
    const h = 10_001 * 28;
    expect(bodyControlAt(push, node({ count: 9999 }), box(h), 22, 28 * 5000)).toEqual({ kind: "push", index: 4999 });
  });
  test("switches flip their own property, further ones the list", () => {
    expect(bodyControlAt(switches, node({ count: 6 }), box(196), 20, 28 * 5)).toEqual({ kind: "switch", index: 4 });
    expect(switchEdit(node({}), switches, 1, {})).toEqual({ key: "b", value: true });
    expect(switchEdit(node({ more: "f" }), switches, 4, {})).toEqual({ key: "more", value: "f,e" });
    expect(switchEdit(node({ more: "f,e" }), switches, 4, {})).toEqual({ key: "more", value: "f" });
    expect(switchEdit(node({}), switches, 0, { set_a: false })).toBeNull();
  });
});
