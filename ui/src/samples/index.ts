/** Example documents of the Home screen, built with the ordinary commands. */

import type { IconName } from "@/components/Icon";
import { runCommand } from "@/ipc";
import { agenda, budget, chores, dueDates, invoice, kanban, mealPlan, timeline } from "./scripts";

export const SAMPLE_GROUPS = ["Household", "Office", "Features"] as const;

export interface Sample {
  group: (typeof SAMPLE_GROUPS)[number];
  id: string;
  name: string;
  description: string;
  icon: IconName;
  build: () => Promise<void>;
}

/** Place a built-in object; resolves with its instance id. */
async function place(key: string, x: number, y: number, properties: Record<string, unknown> = {}): Promise<number> {
  const { prototypeId } = (await runCommand("prototype.library.import", { key })) as { prototypeId: number };
  const { id } = (await runCommand("prototype.instantiate", { id: prototypeId, x, y })) as { id: number };
  for (const [name, value] of Object.entries(properties)) {
    await runCommand("prototype.property.set", { instanceId: id, key: name, value });
  }
  return id;
}

const link = (from: number, out: string, to: number, input: string) =>
  runCommand("link.create", { from: { instance: from, slot: out }, to: { instance: to, slot: input } });

/** Place an object with its own script; resolves with its ids. */
async function scripted(name: string, source: string, x: number, y: number): Promise<{ instance: number; prototype: number }> {
  const { prototypeId } = (await runCommand("prototype.create", { name })) as { prototypeId: number };
  await runCommand("prototype.update", { id: prototypeId, source, drawing: [] });
  const { id } = (await runCommand("prototype.instantiate", { id: prototypeId, x, y })) as { id: number };
  return { instance: id, prototype: prototypeId };
}

/** A script declares its slots when it first runs: wait for that. */
async function declared(prototype: number, slot: string): Promise<void> {
  for (let attempt = 0; attempt < 100; attempt++) {
    const list = (await runCommand("prototype.list")) as { id: number; slots?: { key: string }[] }[];
    if (list.find((p) => p.id === prototype)?.slots?.some((s) => s.key === slot)) return;
    await new Promise((r) => setTimeout(r, 50));
  }
}

/** A sample that is one scripted object. */
const single = (
  group: Sample["group"],
  id: string,
  name: string,
  description: string,
  icon: IconName,
  source: (today: Date) => string,
): Sample => ({
  group,
  id,
  name,
  description,
  icon,
  build: async () => {
    await scripted(name, source(new Date()), 30, 40);
  },
});

export const SAMPLES: Sample[] = [
  {
    group: "Household",
    id: "budget",
    name: "Monthly budget",
    description: "Income, expenses and what is left, with a chart",
    icon: "shape-pie-chart",
    build: async () => {
      const sheet = await scripted("Monthly budget", budget(), 20, 30);
      await declared(sheet.prototype, "expenses");
      const pie = await place("pie-chart", 380, 30, { title: "Where it goes", field: "amount", name: "item", width: 280, height: 200 });
      await link(sheet.instance, "expenses", pie, "values");
    },
  },
  single("Household", "chores", "Chore rota", "Who does what, rotating every week", "refresh", chores),
  single("Household", "due", "Bills and due dates", "What is late, due soon or later", "shape-clock", dueDates),
  single("Household", "meals", "Meal plan", "A week of dinners and the shopping list", "shape-table", mealPlan),
  single("Office", "kanban", "Team board", "To do, in progress and done", "components", kanban),
  single("Office", "timeline", "Project timeline", "Tasks by week with today marked", "shape-bar-chart", timeline),
  single("Office", "agenda", "Meeting agenda", "Times worked out from each topic's minutes", "shape-readout", agenda),
  single("Office", "invoice", "Invoice", "Items, tax and total, ready to export as PDF", "export", invoice),
  {
    group: "Features",
    id: "streams",
    name: "Stream pipeline",
    description: "A ticker squared, paired with itself and logged",
    icon: "shape-zip",
    build: async () => {
      const tick = await place("interval", 40, 80);
      const copy = await place("duplicate", 240, 80);
      const square = await place("map", 240, 260, { expression: "value * value" });
      const zip = await place("zip", 440, 170);
      const log = await place("log", 440, 340);
      await link(copy, "a", zip, "a");
      await link(copy, "b", square, "in");
      await link(square, "out", zip, "b");
      await link(zip, "out", log, "in");
      await link(tick, "out", copy, "in");
    },
  },
  {
    group: "Features",
    id: "dashboard",
    name: "Dashboard",
    description: "A clock, a figure, charts and a slider driving a gauge",
    icon: "shape-bar-chart",
    build: async () => {
      await place("stat-card", 40, 40);
      await place("clock", 340, 40);
      await place("bar-chart", 40, 200);
      await place("pie-chart", 340, 200);
      const slider = await place("slider", 40, 450);
      const gauge = await place("gauge", 340, 420);
      await link(slider, "value", gauge, "value");
    },
  },
  {
    group: "Features",
    id: "diagram",
    name: "Diagram",
    description: "Flowchart shapes with adjustable handles",
    icon: "shape-callout",
    build: async () => {
      await place("rounded-rect", 40, 90);
      await place("diamond", 260, 80);
      await place("cylinder", 480, 70);
      await place("arrow", 80, 280);
      await place("callout", 360, 280);
    },
  },
];
