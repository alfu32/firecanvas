import { describe, expect, test } from "bun:test";

import { handleKeybinding, type KeybindingContext } from "../src/keybindings";
import type { Entity } from "../src/types";

const press = async (key: string, over: Partial<KeybindingContext>) => {
  const sent: string[] = [];
  const event = { key, ctrlKey: false, metaKey: false, shiftKey: false, altKey: false, preventDefault() {} };
  handleKeybinding(event as KeyboardEvent, {
    selection: [],
    setTool: () => {},
    runCommand: async (id) => void sent.push(id),
    onChanged: () => {},
    openCommandPanel: () => {},
    inTextField: false,
    ...over,
  });
  await Bun.sleep(5);
  return sent;
};

describe("keyboard delete", () => {
  test("entities and objects go in one undo step", async () => {
    const selection = [{ id: 1 }, { id: 2 }] as Entity[];
    expect(await press("Delete", { selection, instanceSelection: [3] })).toEqual([
      "history.begin",
      "entity.delete",
      "entity.delete",
      "instance.delete",
      "history.end",
    ]);
  });

  test("objects alone too", async () => {
    expect(await press("Delete", { instanceSelection: [3] })).toEqual(["history.begin", "instance.delete", "history.end"]);
  });
});
