/**
 * TypeScript declarations of one object's interface, so the script editor
 * completes `args.properties.…`, `args.hotspots.…`, `args.inputs.…` and
 * `args.outputs.…` with the declared names.
 */

import type { HotspotDef, PrototypeProperty, SlotDef } from "@/types";

export interface ScriptInterface {
  properties?: PrototypeProperty[];
  hotspots?: HotspotDef[];
  slots?: SlotDef[];
}

function typeOf(p: PrototypeProperty): string {
  switch (p.kind.toLowerCase()) {
    case "number":
    case "button":
      return "number";
    case "boolean":
      return "boolean";
    case "enum":
      return p.options?.length ? p.options.map((o) => JSON.stringify(o)).join(" | ") : "string";
    case "text":
    case "multiline":
    case "color":
      return "string";
    case "location":
      return "{ name?: string; lat: number; lon: number } | null";
    default:
      return "any";
  }
}

const member = (key: string, label: string, type: string) =>
  // a label cannot close the comment early
  `  /** ${label.replace(/\*\//g, "* /")} */\n  ${JSON.stringify(key)}: ${type};`;

export function scriptTypes({ properties = [], hotspots = [], slots = [] }: ScriptInterface): string {
  const block = (name: string, members: string[]) => `interface ${name} {\n${members.join("\n")}\n}`;
  const ofDirection = (direction: string) => slots.filter((s) => s.direction === direction).map((s) => member(s.key, s.label, "any"));
  return [
    block("ScriptProperties", properties.map((p) => member(p.key, p.label, typeOf(p)))),
    block("ScriptHotspots", hotspots.map((h) => member(h.key, h.label, "HotspotValue"))),
    block("ScriptInputs", ofDirection("input")),
    block("ScriptOutputs", ofDirection("output")),
  ].join("\n");
}
