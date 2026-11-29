import { describe, expect, test } from "bun:test";

import { locate } from "../src/worker.ts";

describe("locate", () => {
  test("reads the script's own frame from a stack", () => {
    const stack = "Error: x\n    at f (/w/a-1.tsx:8:13)\n    at /w/other.ts:2:1";
    expect(locate({ stack }, "/w/a-1.tsx")).toEqual({ line: 8, column: 13 });
    expect(locate({ stack }, "/w/b-2.tsx")).toBeUndefined();
  });
  test("takes a syntax error's position", () => {
    expect(locate({ errors: [{ position: { line: 2, column: 5 } }] }, "")).toEqual({ line: 2, column: 5 });
  });
});
