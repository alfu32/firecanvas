// Every button has its own icon from the sprite sheet (DESIGN §4.1).

import { describe, expect, test } from "bun:test";

import { buildActionGroups, type ActionContext } from "../src/actions";

const read = (path: string) => Bun.file(new URL(path, import.meta.url)).text();
const sprite = await read("../src/assets/icons.svg");
const drawn = [...sprite.matchAll(/<symbol id="icon-([a-z0-9-]+)"[\s\S]*?<\/symbol>/g)];
const names = new Set(drawn.map((m) => m[1]));

const library = [...(await read("../../src-tauri/src/prototypes/library.rs")).matchAll(
  /Builtin \{\s*key: "([a-z-]+)",\s*name: "([^"]+)"/g,
)]
  .filter((m) => m[1] !== "blank")
  .map((m) => ({ key: m[1], name: m[2], category: "Shapes" }));

const duplicates = (list: string[]) => list.filter((v, i) => list.indexOf(v) !== i);

describe("icon sheet", () => {
  test("ids are unique and no two symbols draw the same glyph", () => {
    expect(duplicates(drawn.map((m) => m[1]))).toEqual([]);
    expect(duplicates(drawn.map((m) => m[0].replace(/id="[^"]+"/, "").replace(/\s+/g, " ")))).toEqual([]);
  });

  test("every declared icon name is drawn", async () => {
    const declared = [...(await read("../src/components/Icon.tsx")).matchAll(/^\s*\| "([a-z0-9-]+)"/gm)];
    expect(declared.map((m) => m[1]).filter((n) => !names.has(n))).toEqual([]);
  });

  test("ribbon, panel and menu actions each have their own icon", () => {
    expect(library.length).toBeGreaterThan(15);
    const ctx = { targets: [], allTargets: [], library, theme: "system", tool: "select" } as unknown as ActionContext;
    const actions = Object.values(buildActionGroups(ctx))
      .flat()
      .flatMap((group) => group.actions);
    const byId = new Map(actions.map((a) => [a.id, a.icon]));
    expect([...byId.values()].filter((icon) => !names.has(icon))).toEqual([]);
    expect(duplicates([...byId.values()])).toEqual([]);
  });

  test("registry commands (command panel) each have their own icon", async () => {
    const registry = await read("../../src-tauri/src/registry.rs");
    const icons = [...registry.matchAll(/^\s*icon: "([a-z0-9-]+)"\.into\(\),/gm)].map((m) => m[1]);
    expect(icons.length).toBeGreaterThan(35);
    expect(icons.filter((i) => !names.has(i))).toEqual([]);
    expect(duplicates(icons)).toEqual([]);
  });
});
