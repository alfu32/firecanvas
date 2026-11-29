import { expect, test } from "bun:test";

import { problemOf } from "../src/uirender/problem";

test("a located error becomes an editor problem", () => {
  expect(problemOf({ kind: "script", message: "boom\n  at f (x:1:1)", detail: "at 5:9" })).toEqual({ line: 5, column: 9, message: "boom" });
  expect(problemOf({ kind: "script", message: "boom" })).toBeNull();
  expect(problemOf(null)).toBeNull();
});
