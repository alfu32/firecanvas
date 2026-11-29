import { describe, expect, test } from "bun:test";

import { toneOf } from "../src/iconTones";
import { age, forget, remember } from "../src/recent";

describe("recent files", () => {
  test("newest first, once each, at most ten", () => {
    let list = remember([], "/a.fcx", 1);
    list = remember(list, "/b.fcx", 2);
    list = remember(list, "/a.fcx", 3);
    expect(list.map((f) => f.path)).toEqual(["/a.fcx", "/b.fcx"]);
    for (let i = 0; i < 20; i++) list = remember(list, `/${i}.fcx`, i);
    expect(list).toHaveLength(10);
    expect(forget(list, "/19.fcx")).toHaveLength(9);
  });

  test("ages", () => {
    expect(age(1000, 1000)).toBe("Just now");
    expect(age(0, 5 * 60_000)).toBe("5 min ago");
    expect(age(0, 3 * 3_600_000)).toBe("3 h ago");
  });
});

test("every drawn icon has a tone", async () => {
  const sprite = await Bun.file(new URL("../src/assets/icons.svg", import.meta.url)).text();
  const names = [...sprite.matchAll(/<symbol id="icon-([a-z0-9-]+)"/g)].map((m) => m[1]);
  expect(names.filter((n) => !toneOf(n))).toEqual([]);
});
