import { describe, expect, test } from "bun:test";

import { columnPathFor, compose, csv, formatPath, formatPlacements, freeTitle, lookup, map, parseColumns, parsePath, parsePlacements, placeholderFor, rowsAt, wrap } from "../src/jsonpath.ts";

const data = {
  shop: "Corner",
  orders: [
    { id: 1, customer: { name: "Ana" }, lines: [{ sku: "a", qty: 2 }, { sku: "b", qty: 1 }], note: null },
    { id: 2, customer: {}, lines: [{ sku: "c", qty: 5 }] },
  ],
};

describe("paths", () => {
  test("parse and format round trip", () => {
    for (const text of ["a.b", "a[0].c", "a[]", "$.shop", '["odd.name"].x', "a b.c", ".", "$"]) {
      const { segments, root } = parsePath(text);
      expect(formatPath(segments, root)).toBe(text);
    }
    expect(parsePath("a[*]").segments).toEqual(["a", null]);
    for (const bad of ["a..b", "a.", "a[x]", "a]"]) expect(() => parsePath(bad)).toThrow("path");
  });

  test("lookup tells missing from null and ignores inherited names", () => {
    expect(lookup(data, ["orders", 0, "note"])).toEqual({ found: true, value: null });
    expect(lookup(data, ["orders", 1, "note"]).found).toBe(false);
    expect(lookup(data, ["constructor"]).found).toBe(false);
    expect(lookup(data, ["orders", "length"]).found).toBe(false);
    expect(lookup(data, ["orders", null, "id"])).toEqual({ found: true, value: [1, 2] });
  });
});

describe("rows", () => {
  test("a list, nested lists, one object, nothing", () => {
    expect(rowsAt(data, "orders").items).toHaveLength(2);
    expect(rowsAt(data, "orders[].lines").items.map((l: any) => l.sku)).toEqual(["a", "b", "c"]);
    expect(rowsAt(data, "").items).toEqual([data]);
    expect(rowsAt({ list: [] }, "list")).toEqual({ found: true, items: [] });
    expect(rowsAt(data, "nope")).toEqual({ found: false, items: [] });
    expect(rowsAt([[1, 2]], "[]").items).toEqual([[1, 2]]);
  });

  test("columns, missing paths and the top of the document", () => {
    const mapped = map(JSON.stringify(data), "orders", "Order = id\nname = customer.name\nnote\nshop = $.shop\nx = nope");
    expect(mapped.rows).toEqual([
      { Order: 1, name: "Ana", note: null, shop: "Corner", x: null },
      { Order: 2, name: null, note: null, shop: "Corner", x: null },
    ]);
    expect(mapped.columns.map((c) => c.missing)).toEqual([0, 1, 1, 0, 2]);
    expect(map(data, "gone").noRows).toBe(true);
    expect(map([1, { a: 2 }]).rows).toEqual([{ a: null, value: 1 }, { a: 2, value: { a: 2 } }]);
    expect(() => parseColumns("a = x\na = y")).toThrow("two columns");
    expect(freeTitle("a=b", ["a-b"])).toBe("a-b 2");
  });

  test("a clicked value as a column path", () => {
    expect(columnPathFor("orders", data, ["orders", 1, "customer", "name"])).toBe("customer.name");
    expect(columnPathFor("orders", data, ["orders", 0])).toBe(".");
    expect(columnPathFor("orders", data, ["orders", 0, "lines", 1, "qty"])).toBe("lines[1].qty");
    expect(columnPathFor("orders[].lines", data, ["orders", 0, "lines", 1, "qty"])).toBe("qty");
    expect(columnPathFor("orders", data, ["shop"])).toBe("$.shop");
    expect(columnPathFor("orders[].lines", data, ["orders", 0, "id"])).toBe("$.orders[0].id");
    expect(columnPathFor("", data, ["shop"])).toBe("shop");
  });
});

describe("csv", () => {
  test("quotes what needs it, keeps the order of columns", () => {
    const rows = [{ a: 'say "hi"', b: "x,y", "2024": 1 }, { a: " pad", b: null, "2024": { n: 1 } }];
    expect(csv(rows, ["a", "b", "2024"])).toBe('a,b,2024\n"say ""hi""","x,y",1\n" pad",,"{""n"":1}"\n');
    expect(csv([{ a: 1, b: 2 }], ["b", "a"], "tab")).toBe("b\ta\n2\t1\n");
    expect(csv([{ a: null }], ["a"])).toBe('a\n""\n');
    expect(csv([], [])).toBe("");
    expect(() => csv([], ["a"], ";;")).toThrow("delimiter");
  });
});

describe("compose", () => {
  const ports = ["a", "b"];
  test("names, nested paths, list items and parts of an input", () => {
    const made = compose("customer.name = a.name\nitems[] = b[1]\nitems[] = b[0]\nall = a\nlist[2] = a.name", { a: '{"name":"Ana"}', b: [1, 2] }, ports);
    expect(made.value).toEqual({ customer: { name: "Ana" }, items: [2, 1], all: { name: "Ana" }, list: [null, null, "Ana"] });
    expect(compose(". = a\nextra = b", { a: { x: 1 }, b: "plain text" }).value).toEqual({ x: 1, extra: "plain text" });
    expect(compose("[] = a\n[] = b", { a: 1, b: 2 }).value).toEqual([1, 2]);
  });

  test("missing inputs are left out and named, nothing is written over", () => {
    const made = compose("x = a.no\ny = b\nz = a", { a: { k: 1 }, b: null }, ports);
    expect(made.value).toEqual({ z: { k: 1 } });
    expect(made.missing.map((m) => m.target)).toEqual(["x", "y"]);
    expect(() => compose("x = a\nx = a", { a: 1 })).toThrow("already taken");
    expect(() => compose("x = a\nx.y = a", { a: 1 })).toThrow("already taken");
    expect(() => compose("x[20000] = a", { a: 1 })).toThrow("positions");
    expect(() => compose("x = q", { a: 1 }, ports)).toThrow("no input 'q'");
    expect(() => compose("just text", {}, ports)).toThrow("target = input");
  });

  test("a name like __proto__ is an ordinary name", () => {
    const made = compose("__proto__.polluted = a", { a: 1 });
    expect(({} as any).polluted).toBeUndefined();
    expect(JSON.stringify(made.value)).toBe('{"__proto__":{"polluted":1}}');
  });

  test("lines round trip", () => {
    const text = 'a.b = a\n["x=y"] = b[0].c';
    expect(formatPlacements(parsePlacements(text, ports))).toBe(text);
  });
});

describe("wrap", () => {
  test("replaces placeholders, keeping types", () => {
    const made = wrap('{"v":1,"all":"{{input}}","list":["{{ input.n }}","{{input[\\"a.b\\"]}}","{{input.gone}}"]}', '{"n":2,"a.b":true}');
    expect(made.value).toEqual({ v: 1, all: { n: 2, "a.b": true }, list: [2, true, null] });
    expect(made.missing).toEqual(["gone"]);
    expect(wrap('"{{input}}"', 5).value).toBe(5);
    expect(wrap('{"d":"{{input}}"}', null)).toEqual({ value: null, missing: [] });
    expect(wrap(placeholderFor([0, "a"]), [{ a: 3 }]).value).toBe(3);
    expect(placeholderFor([])).toBe('"{{input}}"');
  });

  test("a wrong template says why", () => {
    expect(() => wrap('{"d": {{input}}}', 1)).toThrow("not JSON");
    expect(() => wrap('{"d": 1}', 1)).toThrow("no placeholder");
    expect(() => wrap('{"d": "Hi {{input}}"}', 1)).toThrow("whole string");
    expect(() => wrap('{"{{input}}": "{{input}}"}', 1)).toThrow("cannot be a name");
    expect(() => wrap('"{{input..a}}"', 1)).toThrow("path");
  });
});
