/** Example documents of the Home screen, built with the ordinary commands. */

import type { IconName } from "@/components/Icon";
import { runCommand } from "@/ipc";
import { familyRequest, menuCalendar, menuTables, shoppingRequest, weekendRequest } from "./requests";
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

const MENU_TASK = `You plan healthy meals for a family. Work out each person's recommended daily energy, protein and key vitamins and minerals for their age, as public health bodies such as the WHO and EFSA give them. Plan the meals of 7 days using food in season, with portions for this family, respecting every allergy and diet. Reply with only a JSON object, without other text and without a code fence, in this shape:
{"needs":[{"person":"Adult 1","kcal":2200,"protein_g":60,"nutrients":"iron, calcium, vitamin C"}],"menu":[{"day":"Monday","breakfast":"...","lunch":"...","dinner":"...","snack":"..."}]}
Describe each meal in at most eight words and each person's nutrients in at most ten. Write the values in the language of the family's notes, and keep the keys in English.`;

const SHOPPING_TASK = `Make the shopping list for the menu: items with quantities, grouped by kind of food. Then search the web for up to three food retailers or markets that serve the location, including delivery that reaches it, and say what to buy at which, with prices only where you found them and the page you found them on. Never invent a shop, a price or opening hours; say what you could not verify. Answer in plain text with headings and short bullet lists, without tables.`;

const WEEKEND_TASK = `Suggest six things to do on this weekend near the location, mixing indoor and outdoor, free and paid, and fitting the people and their wishes. Search the web for the weather forecast and for events on those dates. For each give where it is, why it suits them, the rough cost and how long it takes. Never invent events, places or hours; say what you could not verify. Answer in plain text with headings and short bullet lists, without tables.`;

/** A scripted object placed and ready to be linked. */
async function placeScripted(name: string, source: string, slots: string[], x: number, y: number): Promise<number> {
  const made = await scripted(name, source, x, y);
  for (const slot of slots) await declared(made.prototype, slot);
  return made.instance;
}

export const SAMPLES: Sample[] = [
  {
    group: "Household",
    id: "family-menu",
    name: "Healthy family menu",
    description: "A weekly menu and shopping list near you, ready to email with a calendar file (uses your AI and mail accounts)",
    icon: "shape-ai-agent",
    build: async () => {
      // left to right: who and where, the menu, then the shopping
      const home = await place("location", 20, 60);
      const family = await placeScripted("Our family", familyRequest(), ["location", "request"], 330, 30);
      const menu = await place("ai-agent", 700, 30, { task: MENU_TASK, every: 7 });
      const reader = await placeScripted("Menu reader", menuTables(), ["answer", "menu", "needs"], 330, 240);
      const week = await place("table", 700, 240, { title: "This week's menu", wrap: true, width: 780, height: 120 });
      const needs = await place("table", 700, 650, {
        title: "Daily needs per person",
        wrap: true,
        note: "General guidance, not medical advice",
        width: 780,
        height: 120,
      });
      const asking = await placeScripted("Shopping request", shoppingRequest(), ["menu", "location", "request"], 1110, 30);
      const shop = await place("ai-agent", 1520, 30, { task: SHOPPING_TASK, search: true });
      const list = await place("text-panel", 1520, 240, { title: "Shopping list", width: 420, height: 300 });
      const calendar = await placeScripted("Menu calendar", menuCalendar(), ["menu", "events", "text"], 330, 380);
      const sendMenu = await place("send-email", 330, 540, { subject: "This week's menu", file: "menu.ics" });
      const sendList = await place("send-email", 1960, 30, { subject: "Shopping list" });
      await link(reader, "menu", calendar, "menu");
      await link(calendar, "events", sendMenu, "events");
      await link(calendar, "text", sendMenu, "text");
      await link(shop, "out", sendList, "text");
      await link(home, "location", family, "location");
      await link(home, "location", asking, "location");
      await link(family, "request", menu, "in");
      await link(menu, "out", reader, "answer");
      await link(reader, "menu", week, "rows");
      await link(reader, "needs", needs, "rows");
      await link(menu, "out", asking, "menu");
      await link(asking, "request", shop, "in");
      await link(shop, "out", list, "text");
    },
  },
  {
    group: "Household",
    id: "fuel",
    name: "Fuel prices near you",
    description: "Stations around a place, in a table and a chart with the median (needs your Google Places API key)",
    icon: "shape-fuel-prices",
    build: async () => {
      const home = await place("location", 20, 60);
      const prices = await place("fuel-prices", 330, 30);
      const sheet = await place("table", 20, 230, {
        title: "Cheapest first",
        columns: "station\nprice\ncurrency\nkm\nupdated",
        note: "Google Maps",
        width: 630,
        height: 430,
      });
      const chart = await place("bar-chart", 690, 30, { field: "price", name: "station", median: true, note: "Google Maps", width: 500, height: 420 });
      await link(home, "location", prices, "location");
      await link(prices, "rows", sheet, "rows");
      await link(prices, "rows", chart, "values");
    },
  },
  {
    group: "Household",
    id: "weekend",
    name: "Weekend ideas",
    description: "Things to do near you this weekend, refreshed weekly (uses your AI account)",
    icon: "shape-location",
    build: async () => {
      const home = await place("location", 20, 60);
      const plan = await placeScripted("Our weekend", weekendRequest(), ["location", "request"], 330, 30);
      const agent = await place("ai-agent", 700, 30, { task: WEEKEND_TASK, every: 7, search: true });
      const ideas = await place("text-panel", 700, 240, { title: "This weekend", width: 480, height: 300 });
      await link(home, "location", plan, "location");
      await link(plan, "request", agent, "in");
      await link(agent, "out", ideas, "text");
    },
  },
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
