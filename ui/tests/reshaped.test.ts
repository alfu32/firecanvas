import { expect, test } from "bun:test";

import { reshaped } from "../src/canvas/editing";
import type { Entity } from "../src/types";

const line = { kind: "Line", anchor: { x: 10, y: 20 }, size: { width: 20, height: 10 }, data: [[10, 20], [30, 30]] } as unknown as Entity;

test("a stroke's points follow its box", () => {
  expect(reshaped(line, { x: 110, y: 20 }, line.size).data).toEqual([[110, 20], [130, 30]]);
  expect(reshaped(line, line.anchor, { width: 40, height: 5 }).data).toEqual([[10, 20], [50, 25]]);
});
