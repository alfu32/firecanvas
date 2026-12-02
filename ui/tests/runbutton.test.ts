// Run buttons on boxes and the push button (#137).

import { describe, expect, test } from "bun:test";

import { ActivityTracker, PRESS_MS } from "../src/canvas/activity";
import { inPushArea, inRect, isPushButton, pressValue, runButtonOf, runButtonRect } from "../src/canvas/runButton";
import type { PrototypeProperty } from "../src/types";

const prop = (key: string, kind: string, label = key): PrototypeProperty => ({ key, label, kind, default: 0, scope: "Instance" });

describe("run button", () => {
  test("a box has one when its prototype declares a button property run", () => {
    expect(runButtonOf([prop("to", "text"), prop("run", "button", "Send now")])).toEqual({ key: "run", label: "Send now" });
    expect(runButtonOf([prop("run", "number")])).toBeNull();
    expect(runButtonOf([prop("press", "button")])).toBeNull();
    expect(runButtonOf(undefined)).toBeNull();
  });

  test("the push button is the body of a box with a press property", () => {
    expect(isPushButton([prop("press", "button")])).toBe(true);
    expect(isPushButton([prop("run", "button")])).toBe(false);
  });

  test("the play button sits above the top-right corner and is hit inside its square only", () => {
    const r = runButtonRect({ x: 100, y: 100, w: 200 });
    expect(r.x + r.w).toBeLessThanOrEqual(300);
    expect(r.y + r.h).toBeLessThan(100);
    expect(inRect(r, r.x + 1, r.y + 1)).toBe(true);
    expect(inRect(r, r.x - 1, r.y)).toBe(false);
    // the box itself is not the button
    expect(inRect(r, 150, 150)).toBe(false);
  });

  test("every press is later than the last, even in the same millisecond", () => {
    expect(pressValue(undefined, 5000)).toBe(5000);
    expect(pressValue(5000, 5000)).toBe(5001);
    expect(pressValue("x", 7)).toBe(7);
  });

  test("the push area is the round button, not the margin", () => {
    const box = { x: 0, y: 0, w: 110, h: 110 };
    expect(inPushArea(box, 55, 47)).toBe(true);
    expect(inPushArea(box, 3, 3)).toBe(false);
  });
});

describe("a pressed box shows activity at once", () => {
  test("busy right away, then a check, then nothing", () => {
    const t = new ActivityTracker();
    t.press("1", 1000);
    expect(t.state("1", 1001)).toBe("busy");
    expect(t.animating(1001)).toBe(true);
    expect(t.state("1", 1000 + PRESS_MS + 10)).toBe("done");
    expect(t.state("1", 1000 + PRESS_MS + 5000)).toBe("quiet");
    expect(t.animating(1000 + PRESS_MS + 5000)).toBe(false);
  });

  test("a call that starts after the press keeps the ring", () => {
    const t = new ActivityTracker();
    t.press("1", 0);
    t.set("1", true, 100);
    expect(t.state("1", PRESS_MS + 50)).toBe("busy");
    t.set("1", false, 3000);
    expect(t.state("1", 3001)).toBe("done");
  });
});
