import { expect, test } from "bun:test";
import { ActivityTracker, DONE_MS, SHOW_AFTER_MS } from "../src/canvas/activity";

test("a short operation stays quiet", () => {
  const a = new ActivityTracker();
  a.set("1", true, 0);
  expect(a.state("1", 50)).toBe("quiet");
  a.set("1", false, 100);
  expect(a.state("1", 110)).toBe("quiet");
  expect(a.animating(110)).toBe(false);
});

test("a long operation waits, finishes, then goes quiet", () => {
  const a = new ActivityTracker();
  a.set("1", true, 0);
  expect(a.state("1", SHOW_AFTER_MS + 1)).toBe("busy");
  expect(a.animating(SHOW_AFTER_MS + 1)).toBe(true);
  a.set("1", false, 1000);
  expect(a.state("1", 1100)).toBe("done");
  expect(a.state("1", 1000 + DONE_MS + 1)).toBe("quiet");
  expect(a.animating(1000 + DONE_MS + 1)).toBe(false);
});
