import { describe, expect, test } from "bun:test";

import { ics } from "../src/calendar.ts";

const now = new Date(Date.UTC(2026, 10, 30, 9, 0));

describe("calendar files", () => {
  test("events have local times, escaped text and a stable identity", () => {
    const file = ics([{ start: "2026-12-07T08:00", minutes: 30, title: "Breakfast: porridge, apple; nuts", description: "a\nb" }], now);
    expect(file).toContain("BEGIN:VCALENDAR\r\nVERSION:2.0\r\n");
    expect(file).toContain("DTSTART:20261207T080000\r\nDTEND:20261207T083000\r\n");
    expect(file).toContain("SUMMARY:Breakfast: porridge\\, apple\; nuts\r\n");
    expect(file).toContain("DESCRIPTION:a\\nb\r\n");
    expect(file).toContain("DTSTAMP:20261130T090000Z");
    const uid = (text: string) => /UID:(.*)\r/.exec(text)![1];
    expect(uid(ics([{ start: "2026-12-07T08:00", title: "Breakfast: eggs" }], now))).toBe(uid(file)!);
    expect(file.endsWith("END:VCALENDAR\r\n")).toBe(true);
  });

  test("whole days, long lines and mistakes", () => {
    const file = ics([{ start: "2026-12-31", title: "é".repeat(120) }], now);
    expect(file).toContain("DTSTART;VALUE=DATE:20261231\r\nDTEND;VALUE=DATE:20270101\r\n");
    for (const line of file.split("\r\n")) expect(new TextEncoder().encode(line).length <= 75).toBe(true);
    expect(file.replace(/\r\n /g, "")).toContain("é".repeat(120));
    expect(() => ics([{ start: "Monday", title: "x" }])).toThrow("not a date");
  });
});
