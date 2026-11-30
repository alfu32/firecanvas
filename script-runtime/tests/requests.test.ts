// The samples' request objects (ui/src/samples/requests.ts) put together what
// an AI agent is asked.

import { describe, expect, test } from "bun:test";

import * as requests from "../../ui/src/samples/requests.ts";
import { ScriptHost } from "../src/host.ts";
import type { HostMessage } from "../src/protocol.ts";

async function all(source: string, inputs: Record<string, unknown> = {}, properties: Record<string, unknown> = {}) {
  const host = new ScriptHost({ budgetMs: 5000 });
  const messages: HostMessage[] = [];
  (host as unknown as { send: (m: HostMessage) => void }).send = (m) => messages.push(m);
  host.handleMessage({ type: "run_script", scriptId: "1", classKey: "k", source, width: 400, height: 300, inputs, properties } as never);
  const deadline = Date.now() + 5000;
  while (!messages.some((m) => m.type === "draw_list_frame" || m.type === "error") && Date.now() < deadline) {
    await new Promise((r) => setTimeout(r, 10));
  }
  await host.shutdown();
  expect(messages.filter((m) => m.type === "error")).toEqual([]);
  const sent = messages.filter((m: HostMessage) => m.type === "outputs").pop() as { values?: Record<string, any> } | undefined;
  return sent?.values ?? {};
}

const outputs = async (source: string, inputs: Record<string, unknown> = {}, properties: Record<string, unknown> = {}): Promise<string | null> =>
  (await all(source, inputs, properties)).request ?? null;

const place = { name: "Cluj-Napoca", lat: 46.77, lon: 23.59 };

describe("sample requests", () => {
  test("the family says who eats and in which season", async () => {
    const request = await outputs(requests.familyRequest(), {}, { adults: 1, children: "4, 12", notes: "no nuts" });
    expect(request).toContain("1 adult and 2 children aged 4, 12");
    expect(/Season: (winter|spring|summer|autumn) .*northern/.test(request!)).toBe(true);
    expect(request).toContain("no nuts");
    const south = await outputs(requests.familyRequest(), { location: { ...place, lat: -33 } });
    expect(south).toContain("southern hemisphere");
    expect(await outputs(requests.familyRequest(), {}, { adults: 0, children: "" })).toBeNull();
  });

  test("shopping waits for a menu and a place", async () => {
    expect(await outputs(requests.shoppingRequest(), { menu: "soup" })).toBeNull();
    expect(await outputs(requests.shoppingRequest(), { location: place })).toBeNull();
    const request = await outputs(requests.shoppingRequest(), { menu: { $stream: "a", packets: [[1, "old"], [2, "soup on Monday"]] }, location: place }, { shops: "Market" });
    expect(request).toContain("Cluj-Napoca at 46.7700, 23.5900");
    expect(request).toContain("Preferred shops: Market");
    expect(request).toContain("soup on Monday");
    expect(request).not.toContain("old");
  });

  test("the menu answer becomes two tables", async () => {
    const plan = { needs: [{ person: "Adult 1", kcal: 2200, protein_g: 60, nutrients: "iron" }], menu: [{ day: "Monday", breakfast: "porridge", lunch: "soup", dinner: "trout", snack: "apple" }] };
    const answer = { $stream: "a", packets: [[1, "```json\n" + JSON.stringify(plan) + "\n```"]] };
    const sent = await all(requests.menuTables(), { answer });
    expect(sent.menu).toEqual([{ Day: "Monday", Breakfast: "porridge", Lunch: "soup", Dinner: "trout", Snack: "apple" }]);
    expect(sent.needs).toEqual([{ Person: "Adult 1", "Energy (kcal)": 2200, "Protein (g)": 60, "Vitamins and minerals": "iron" }]);
    expect((await all(requests.menuTables(), { answer: "sorry, no" })).menu).toEqual([]);
  });

  test("the menu becomes calendar events and a text to send", async () => {
    const menu = [{ Day: "Monday", Breakfast: "porridge", Dinner: "trout", Lunch: "" }, { Day: "Tuesday", Lunch: "soup" }];
    const sent = await all(requests.menuCalendar(), { menu }, { start: "2026-12-07", dinner: "7:30" });
    expect(sent.events).toEqual([
      { start: "2026-12-07T08:00", minutes: 30, title: "Breakfast: porridge" },
      { start: "2026-12-07T07:30", minutes: 30, title: "Dinner: trout" },
      { start: "2026-12-08T13:00", minutes: 30, title: "Lunch: soup" },
    ]);
    expect(sent.text).toContain("Monday 2026-12-07\n  Breakfast: porridge\n  Dinner: trout");
  });

  test("the weekend needs a place", async () => {
    expect(await outputs(requests.weekendRequest())).toBeNull();
    const request = await outputs(requests.weekendRequest(), { location: place });
    expect(/Saturday \d{4}-\d\d-\d\d and Sunday/.test(request!)).toBe(true);
    expect(request).toContain("museums");
  });
});
