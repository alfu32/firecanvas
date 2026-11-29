// The Home screen's samples (ui/src/samples/scripts.ts) run and draw.

import { describe, expect, test } from "bun:test";

import * as scripts from "../../ui/src/samples/scripts.ts";
import { ScriptHost } from "../src/host.ts";
import type { HostMessage } from "../src/protocol.ts";

const today = new Date(2026, 10, 29);
const all = Object.entries(scripts).filter(([name]) => name !== "isoDay") as [string, (d: Date) => string][];

async function run(source: string) {
  const host = new ScriptHost({ budgetMs: 5000 });
  const messages: HostMessage[] = [];
  (host as unknown as { send: (m: HostMessage) => void }).send = (m) => messages.push(m);
  host.handleMessage({ type: "run_script", scriptId: "1", classKey: "k", source, width: 400, height: 300 } as never);
  const deadline = Date.now() + 5000;
  while (!messages.some((m) => m.type === "draw_list_frame" || m.type === "error") && Date.now() < deadline) {
    await new Promise((r) => setTimeout(r, 10));
  }
  await host.shutdown();
  return messages;
}

describe("sample scripts", () => {
  for (const [name, source] of all) {
    test(name, async () => {
      const messages = await run(source(today));
      expect(messages.filter((m) => m.type === "error")).toEqual([]);
      const frame = messages.find((m) => m.type === "draw_list_frame") as { frame: unknown[] };
      expect(frame.frame.length).toBeGreaterThan(8);
    });
  }

  test("the figures add up", async () => {
    const texts = async (source: string) =>
      ((await run(source)).find((m) => m.type === "draw_list_frame") as { frame: { content?: string }[] }).frame
        .map((c) => c.content)
        .filter(Boolean);
    expect(await texts(scripts.budget())).toContain("Left over 650 €");
    // 12×75 + 600 + 240×0.45 + 3×49 = 1755; with 19 % tax 2088.45
    const invoice = await texts(scripts.invoice(today));
    for (const amount of ["1,755.00 €", "333.45 €", "2,088.45 €"]) expect(invoice).toContain(amount);
    expect(await texts(scripts.agenda())).toContain("Ends 10:30 · 90 minutes");
    const due = await texts(scripts.dueDates(new Date()));
    expect(due).toContain("2 days late");
    expect(due).toContain("in 3 days");
  });
});
