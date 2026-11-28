import { describe, expect, test } from "bun:test";

import { fuzzyFilter, fuzzyScore } from "../src/fuzzy";
import { comboFromEvent, comboOf, conflictsOf, KEYBINDINGS, matchKeybinding, setBinding } from "../src/keybindings";

const names = ["Zoom in", "Zoom out", "Select all", "To front", "Snap", "Bring everything forward"];
const search = (q: string) => fuzzyFilter(names, q, (n) => [n]);

describe("fuzzy search", () => {
  test("letters in order, word starts first", () => {
    expect(search("zo")[0]).toBe("Zoom in");
    expect(search("sa")[0]).toBe("Select all");
    expect(search("zmout")).toEqual(["Zoom out"]);
    expect(search("xyz")).toEqual([]);
    expect(search("")).toEqual(names);
    expect(fuzzyScore("tf", "To front")!).toBeGreaterThan(fuzzyScore("tf", "stuff")!);
  });
});

const press = (key: string, over: Record<string, boolean> = {}) => ({ key, ctrlKey: false, metaKey: false, shiftKey: false, altKey: false, ...over });

describe("keyboard shortcuts", () => {
  test("a changed binding replaces the default, and resets", () => {
    expect(matchKeybinding(press("r"))?.id).toBe("tool.rect");
    setBinding("tool.rect", { key: "g", shift: true });
    expect(matchKeybinding(press("r"))).toBeNull();
    expect(matchKeybinding(press("G", { shiftKey: true }))?.id).toBe("tool.rect");
    setBinding("tool.rect", null);
    expect(matchKeybinding(press("G", { shiftKey: true }))).toBeNull();
    setBinding("tool.rect", undefined);
    expect(matchKeybinding(press("r"))?.id).toBe("tool.rect");
  });

  test("clashes are reported, shared actions are not clashes", () => {
    expect(conflictsOf("tool.rect", { key: "l" }).map((e) => e.id)).toEqual(["tool.line"]);
    for (const entry of KEYBINDINGS) expect(conflictsOf(entry.id, comboOf(entry)!)).toEqual([]);
  });

  test("modifiers alone are not a combination", () => {
    expect(comboFromEvent(press("Shift", { shiftKey: true }))).toBeNull();
    expect(comboFromEvent(press("K", { ctrlKey: true }))).toEqual({ key: "k", ctrl: true });
  });
});
