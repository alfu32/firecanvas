// Report order and formats (D-050).

import { describe, expect, test } from "bun:test";

import { markdown, pdf, tableOf } from "../src/report/format";
import { reportOrder, type Part } from "../src/report/order";

const object = (id: number, y: number, x = 0): Part => ({ kind: "object", id, x, y });
const link = (id: number, from: number, to: number) => ({ id, from: { instance: from, slot: "o" }, to: { instance: to, slot: "i" } });
const shown = (list: ReturnType<typeof reportOrder>) => list.map((p) => `${p.kind[0]}${p.id}:${p.depth}`);

describe("report order", () => {
  const parts: Part[] = [object(1, 0), object(2, 100), object(3, 50), object(4, 200), object(5, 300), { kind: "drawing", id: 1, x: 0, y: 150 }];
  // 1 → 3 → 4, 1 → 2; 5 and the drawing stand alone
  const links = [link(1, 1, 2), link(2, 1, 3), link(3, 3, 4)];

  test("follows each branch to its end, indented", () => {
    expect(shown(reportOrder(parts, links))).toEqual(["o1:0", "o3:1", "o4:2", "o2:1", "d1:0", "o5:0"]);
  });

  test("reads a selection from top to bottom", () => {
    const selected = [{ kind: "object" as const, id: 4 }, { kind: "drawing" as const, id: 1 }, { kind: "object" as const, id: 3 }];
    expect(shown(reportOrder(parts, links, selected))).toEqual(["o3:0", "d1:0", "o4:0"]);
  });

  test("tells everything once, even in circles, without indenting for ever", () => {
    expect(shown(reportOrder([object(1, 10), object(2, 0)], [link(1, 1, 2), link(2, 2, 1)]))).toEqual(["o2:0", "o1:1"]);
    const chain = Array.from({ length: 9 }, (_, i) => object(i, i));
    const long = chain.slice(1).map((p, i) => link(i, i, p.id));
    expect(Math.max(...reportOrder(chain, long).map((p) => p.depth))).toBe(4);
  });
});

describe("report formats", () => {
  test("markdown quotes branches and writes tables", () => {
    const text = markdown("Menu", "today", [
      { title: "Start", depth: 0, lines: ["a < b", "# not a heading"] },
      { title: "Rows", depth: 1, lines: [], rows: [{ "a|b": 1 }, { "a|b": null }] },
    ]);
    expect(text).toContain("## Start\n\na \\< b  \n\\# not a heading  \n");
    expect(text).toContain("> ### Rows\n>\n> | a\\|b |\n> |---|\n> | 1 |\n> |  |");
    expect(tableOf(["x", [], [{ a: 1 }]])).toEqual([{ a: 1 }]);
    expect(tableOf([[1, 2]])).toBeUndefined();
  });

  test("a PDF has a page per picture and a table that points at its objects", () => {
    const page = { jpeg: new Uint8Array([255, 216, 255, 217]), width: 10, height: 14 };
    const file = new TextDecoder("latin1").decode(pdf([page, page]));
    expect(file.startsWith("%PDF-1.4")).toBe(true);
    expect(file).toContain("/Count 2");
    expect(file.trimEnd().endsWith("%%EOF")).toBe(true);
    const offsets = [...file.matchAll(/^(\d{10}) 00000 n /gm)].map((m) => Number(m[1]));
    expect(offsets).toHaveLength(8);
    offsets.forEach((at, i) => expect(file.slice(at, at + 8).startsWith(`${i + 1} 0 obj`)).toBe(true));
  });
});
