// The steps of the JSON editors (#144).

import { describe, expect, test } from "bun:test";

import { addColumn, addPlacement, columnLines, columnText, insertAt, moveItem, rowsPathFor } from "../src/components/json/edit";

const data = { orders: [{ id: 1, customer: { name: "Ana" } }] };

describe("column picking", () => {
  test("a list clicked becomes the rows, a value a column", () => {
    expect(rowsPathFor(["orders", 0, "lines"])).toBe("orders[].lines");
    expect(rowsPathFor([])).toBe(".");
    let columns = addColumn([], "orders", data, ["orders", 0, "id"]);
    columns = addColumn(columns, "orders", data, ["orders", 0, "customer", "name"]);
    expect(columnText(columns)).toBe("id = id\nname = customer.name");
    expect(addColumn(columns, "orders", data, ["orders", 0, "id"])).toBe(columns);
  });

  test("reorder, and lines typed by hand survive", () => {
    const columns = columnLines("a = x\ny.z");
    expect(columns).toEqual([{ title: "a", path: "x" }, { title: "", path: "y.z" }]);
    expect(moveItem(columns, 0, 1)[1].title).toBe("a");
    expect(moveItem(columns, 0, -1)).toBe(columns);
  });
});

describe("placing and wrapping", () => {
  test("a clicked part is placed under its name", () => {
    let places = addPlacement([], "a", ["customer", "name"]);
    places = addPlacement(places, "b", ["name"]);
    places = addPlacement(places, "b", []);
    expect(places).toEqual([
      { target: "name", port: "a", path: "customer.name" },
      { target: "name 2", port: "b", path: "name" },
      { target: "b", port: "b", path: "." },
    ]);
    expect(addPlacement(places, "b", [])).toBe(places);
    expect(insertAt("[1]", 1, 2, "x")).toBe("[x]");
  });
});
