import { expect, test } from "bun:test";

import { isCulled, setCullView } from "../src/canvas/draw";
import { resolveInstances } from "../src/canvas/instances";
import type { Entity } from "../src/types";

function rect(id: number, x: number, y: number): Entity {
  return {
    id, kind: "Rect", anchor: { x, y }, size: { width: 40, height: 30 }, rotation_deg: 0,
    style: { fill: [200, 0, 0, 255], stroke: [0, 0, 0, 255], stroke_width: 1, opacity: 1 },
    text: null, script: null, data: null,
  } as unknown as Entity;
}

test("entities outside the viewport are culled, inside ones are not", () => {
  const cam = { pan_x: 0, pan_y: 0, zoom: 1 };
  setCullView({ w: 800, h: 600 });
  expect(isCulled(rect(1, 100, 100), cam)).toBe(false);
  expect(isCulled(rect(2, 5000, 100), cam)).toBe(true);
  // zooming in moves it out, zooming out brings it back
  expect(isCulled(rect(3, 500, 100), { pan_x: 0, pan_y: 0, zoom: 4 })).toBe(true);
  expect(isCulled(rect(4, 5000, 100), { pan_x: 0, pan_y: 0, zoom: 0.1 })).toBe(false);
  setCullView(null);
  expect(isCulled(rect(5, 5000, 100), cam)).toBe(false);
});

test("benchmark: culling test and resolution over 20000 entities", () => {
  const cam = { pan_x: 0, pan_y: 0, zoom: 1 };
  const ents = Array.from({ length: 20000 }, (_, i) => rect(i, (i % 200) * 60, Math.floor(i / 200) * 50));
  setCullView({ w: 1200, h: 800 });
  const t0 = performance.now();
  let visible = 0;
  for (let f = 0; f < 20; f++) for (const e of ents) if (!isCulled(e, cam)) visible++;
  const cullMs = (performance.now() - t0) / 20;
  const t1 = performance.now();
  for (let f = 0; f < 20; f++) resolveInstances({ instances: [], prototypes: [], editContext: null, scriptFrames: new Map() });
  const resMs = (performance.now() - t1) / 20;
  setCullView(null);
  console.log(`cull pass ${cullMs.toFixed(2)} ms/frame, visible ${visible / 20}/20000, empty resolve ${resMs.toFixed(3)} ms`);
  expect(visible / 20).toBeLessThan(1000);
});
