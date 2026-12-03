import { describe, expect, test } from "bun:test";

import { columnPathFor, csv, formatPath, freeTitle, lookup, map, parseColumns, parsePath, rowsAt } from "../src/jsonpath.ts";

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
