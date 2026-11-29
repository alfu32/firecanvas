import { describe, expect, test } from "bun:test";

import { BUFFER, emit, latest, receive, type Cursor } from "../src/stream.ts";

describe("streams", () => {
  test("every packet arrives once, in order, equal ones too", () => {
    const cursor: Cursor = {};
    let slot = emit(null, "a", 1);
    slot = emit(slot, "a", 1);
    expect(receive(cursor, slot)).toEqual([1, 1]);
    expect(receive(cursor, slot)).toEqual([]);
    slot = emit(slot, "a", 2);
    expect(receive(cursor, slot)).toEqual([2]);
    expect(latest(slot)).toBe(2);
    // a restarted emitter numbers from the start again
    expect(receive(cursor, emit(slot, "b", 7))).toEqual([7]);
  });

  test("only the newest packets are kept", () => {
    let slot = emit(null, "a", 0);
    for (let i = 1; i < BUFFER + 5; i++) slot = emit(slot, "a", i);
    expect(slot.packets).toHaveLength(BUFFER);
    expect(receive({}, slot)[0]).toBe(5);
  });

  test("a plain value is a packet when it changes", () => {
    const cursor: Cursor = {};
    expect(receive(cursor, null)).toEqual([]);
    expect(receive(cursor, 3)).toEqual([3]);
    expect(receive(cursor, 3)).toEqual([]);
    expect(receive(cursor, 4)).toEqual([4]);
  });
});
