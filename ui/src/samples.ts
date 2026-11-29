/** Example documents of the Home screen, built with the ordinary commands. */

import type { IconName } from "@/components/Icon";
import { runCommand } from "@/ipc";

export interface Sample {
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

export const SAMPLES: Sample[] = [
  {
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
