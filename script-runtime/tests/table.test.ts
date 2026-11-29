import { describe, expect, test } from "bun:test";

import { columns, filter, join, rows, select } from "../src/table.ts";

const orders = [
  { id: 1, customer: "c1", item: "Desk", price: 129.5, note: "" },
  { id: 2, customer: "c2", item: "chair", price: 40, note: "gift" },
  { id: 3, customer: "c9", item: "Lamp", price: null, note: null },
];
const customers = [
  { customer: "c1", item: "n/a", name: "Ana" },
  { customer: "c2", item: "n/a", name: "Ben" },
  { customer: "c3", item: "n/a", name: "Chloe" },
];

describe("rows", () => {
  test("takes lists, query results and plain values", () => {
    expect(rows({ columns: ["a", "b"], rows: [[1, 2]] })).toEqual([{ a: 1, b: 2 }]);
    expect(rows({ rows: [{ a: 1 }] })).toEqual([{ a: 1 }]);
    expect(rows([5])).toEqual([{ value: 5 }]);
    expect(rows(undefined)).toEqual([]);
    expect(() => rows("a,b")).toThrow("not a table");
    expect(columns([{ b: 1 }, { a: 2 }])).toEqual(["b", "a"]);
  });
});

describe("select", () => {
  test("chooses, orders, renames and excludes", () => {
    expect(select(orders, "Item, price as Cost")[0]).toEqual({ item: "Desk", Cost: 129.5 });
    expect(Object.keys(select(orders, "price\nid")[0])).toEqual(["price", "id"]);
    expect(Object.keys(select(orders, "-note\n-customer")[0])).toEqual(["id", "item", "price"]);
    expect(Object.keys(select(orders, "price\n*\n-note")[0])).toEqual(["price", "id", "customer", "item"]);
    expect(Object.keys(select(orders, "*\nitem as product")[0])).toEqual(["id", "customer", "product", "price", "note"]);
    expect(select(orders, "")).toEqual(orders);
  });
  test("reports unknown and doubled columns", () => {
    expect(() => select(orders, "nope")).toThrow("no column 'nope'");
    expect(() => select(orders, "id\nitem as id")).toThrow("two columns");
  });
});

describe("filter", () => {
  const ids = (spec: string, match?: "all" | "any") => filter(orders, spec, match).map((r) => r.id);
  test("compares numbers and text", () => {
    expect(ids("price > 40")).toEqual([1]);
    expect(ids("price<=129.5")).toEqual([1, 2]);
    expect(ids("price < 1000")).toEqual([1, 2]);
    expect(ids("item = CHAIR")).toEqual([2]);
    expect(ids('item != "Desk"')).toEqual([2, 3]);
    expect(ids("item contains a")).toEqual([2, 3]);
    expect(ids("item not contains a")).toEqual([1]);
    expect(ids("item starts with la")).toEqual([3]);
    expect(ids("item ends with k")).toEqual([1]);
    expect(ids("id in 1, 3")).toEqual([1, 3]);
    expect(ids("id not in (1, 3)")).toEqual([2]);
    expect(ids("item matches ^[dl]")).toEqual([1, 3]);
    expect(ids("note is empty")).toEqual([1, 3]);
    expect(ids("note is not empty")).toEqual([2]);
  });
  test("combines conditions", () => {
    expect(ids("price > 10\nitem contains desk")).toEqual([1]);
    expect(ids("price > 100\nnote = gift", "any")).toEqual([1, 2]);
    expect(ids("")).toEqual([1, 2, 3]);
  });
  test("takes quoted column names and explains mistakes", () => {
    expect(filter([{ "days in stock": 3 }], '"days in stock" > 2')).toHaveLength(1);
    expect(() => filter(orders, "price")).toThrow("column, operator and value");
    expect(() => filter(orders, "note is empty x")).toThrow("takes no value");
    expect(() => filter(orders, "item matches (")).toThrow("condition");
  });
});

describe("join", () => {
  const names = (type: Parameters<typeof join>[3]) => join(orders, customers, "customer", type).map((r) => `${r.id}:${r.name}`);
  test("each type keeps its rows", () => {
    expect(names("inner")).toEqual(["1:Ana", "2:Ben"]);
    expect(names("left")).toEqual(["1:Ana", "2:Ben", "3:null"]);
    expect(names("right")).toEqual(["1:Ana", "2:Ben", "null:Chloe"]);
    expect(names("full")).toEqual(["1:Ana", "2:Ben", "3:null", "null:Chloe"]);
    expect(join(orders, customers, "customer", "semi").map((r) => r.id)).toEqual([1, 2]);
    expect(join(orders, customers, "customer", "anti")).toEqual([orders[2]]);
  });
  test("keeps one shared key and marks colliding columns", () => {
    const right = join(orders, customers, "customer", "right")[2];
    expect(right.customer).toBe("c3");
    expect(Object.keys(right)).toEqual(["id", "customer", "item", "price", "note", "right.item", "name"]);
  });
  test("joins differently named keys, several rows each, never empty keys", () => {
    const left = [{ a: 1 }, { a: null }];
    const other = [{ b: "1", v: "x" }, { b: 1, v: "y" }, { b: null, v: "z" }];
    expect(join(left, other, "a = b")).toEqual([{ a: 1, b: "1", v: "x" }, { a: 1, b: 1, v: "y" }]);
  });
  test("handles empty sides and mistakes", () => {
    expect(join(orders, [], "customer", "left")).toEqual(orders);
    expect(join(orders, [], "customer")).toEqual([]);
    expect(() => join(orders, customers, "")).toThrow("columns to join on");
    expect(() => join(orders, customers, "nope")).toThrow("no column");
  });
});
