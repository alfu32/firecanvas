import { describe, expect, test } from "bun:test";

import { anchorOffset, occurrenceHotspots, resolveInstances, IDENTITY_PLACEMENT, type ResolvedOccurrence } from "../src/canvas/instances";
import { hitPort, linkCurve, linkEnds, nearCurve, portsOf } from "../src/canvas/ports";
import type { DrawCmd, PrototypeSummary } from "../src/types";

const occ = (instanceId: number): ResolvedOccurrence => ({
  instanceId,
  prototypeId: 1,
  prototypeName: "p",
  depth: 0,
  world: IDENTITY_PLACEMENT,
  entities: [],
  bbox: { x: 0, y: 0, w: 100, h: 60 },
  hotspotTransforms: [],
  inside: true,
  broken: false,
});

const proto = {
  id: 1,
  name: "p",
  source: "",
  drawing: [],
  properties: [
    { key: "width", label: "W", kind: "number", default: 100, scope: "Instance" },
    { key: "height", label: "H", kind: "number", default: 60, scope: "Instance" },
  ],
  hotspots: [{ key: "tip", label: "Tip", reference: [-10, 0], mode: "Instance", anchor: [1, 0.5] }],
  slots: [
    { key: "a", label: "A", direction: "input", scope: "Instance", default: null },
    { key: "b", label: "B", direction: "input", scope: "Prototype", default: null },
    { key: "out", label: "Out", direction: "output", scope: "Instance", default: null },
  ],
} as unknown as PrototypeSummary;

describe("ports and links", () => {
  const ports = portsOf(occ(1), proto);

  test("inputs on the left, outputs on the right, evenly spaced", () => {
    expect(ports.map((p) => [p.key, p.x, p.y])).toEqual([
      ["a", 0, 20],
      ["b", 0, 40],
      ["out", 100, 30],
    ]);
    expect(hitPort(ports, { x: 101, y: 31 }, 4)?.key).toBe("out");
  });

  test("a link needs an output and an input of different objects", () => {
    const other = portsOf(occ(2), proto);
    expect(linkEnds(other[0], ports[2])?.from.instanceId).toBe(1);
    expect(linkEnds(ports[0], ports[2])).toBeNull();
    expect(linkEnds(ports[0], other[1])).toBeNull();
  });

  test("curves are pickable", () => {
    const curve = linkCurve({ x: 0, y: 0 }, { x: 200, y: 100 });
    expect(nearCurve(curve, { x: 100, y: 50 }, 2)).toBe(true);
    expect(nearCurve(curve, { x: 100, y: 0 }, 2)).toBe(false);
  });
});

describe("anchored hotspots", () => {
  test("handles follow the instance's size and report object-local points", () => {
    const node = { id: 1, prototype: 1, propertyValues: { width: 200 } };
    expect(anchorOffset(proto.hotspots[0], proto, node)).toEqual([200, 30]);
    expect(occurrenceHotspots(occ(1), proto, node)[0].local).toEqual([190, 30]);
    const moved = { ...node, hotspotValues: { tip: [-50, 4] as [number, number] } };
    expect(occurrenceHotspots(occ(1), proto, moved)[0].local).toEqual([150, 34]);
  });
});

describe("hotspot operators", () => {
  test("a hotspot without attached geometry does not move the script's drawing", () => {
    const node = { id: 1, prototype: 1, origin: [0, 0] as [number, number], hotspotValues: { tip: [-50, 4] as [number, number] } };
    const frame: DrawCmd[] = [{ type: "rect", x: 0, y: 0, w: 10, h: 10, fill: null, stroke: null, stroke_width: 1, radius: 0 }];
    const { occurrences } = resolveInstances({
      instances: [node],
      prototypes: [proto],
      scriptFrames: new Map([[1, frame]]),
    });
    expect(occurrences[0].hotspotTransforms).toEqual([]);
    expect(occurrences[0].bbox).toMatchObject({ x: 0, y: 0 });
  });
});
