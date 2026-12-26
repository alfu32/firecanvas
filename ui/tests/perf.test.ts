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

function text(id: number, x: number, y: number, content: string, rotation = 0): Entity {
  return {
    id, kind: "Text", anchor: { x, y }, size: { width: 10, height: 10 }, rotation_deg: rotation,
    style: { fill: null, stroke: null, stroke_width: 0, opacity: 1, font_size: 20 },
    text: { content }, script: null, data: null,
  } as unknown as Entity;
}

test("text, tables and images are culled too, but text that runs into view is kept", () => {
  const cam = { pan_x: 0, pan_y: 0, zoom: 1 };
  setCullView({ w: 800, h: 600 });
  expect(isCulled(text(1, 100, 100, "hello"), cam)).toBe(false);
  expect(isCulled(text(2, 5000, 100, "hello"), cam)).toBe(true);
  expect(isCulled(text(3, -300, 100, "x".repeat(40)), cam)).toBe(false); // box is off screen, the line is not
  expect(isCulled(text(4, 100, -200, "a\nb\nc\nd\ne\nf\ng\nh\ni\nj\nk\nl"), cam)).toBe(false);
  expect(isCulled(text(5, 5000, 100, "hello", 30), cam)).toBe(false); // rotated text is never culled
  expect(isCulled({ ...rect(6, 5000, 100), kind: "Table" } as Entity, cam)).toBe(true);
  expect(isCulled({ ...rect(7, 5000, 100), kind: "Image" } as Entity, cam)).toBe(true);
  setCullView(null);
});

test("text is drawn at 6 px at least, so at low zoom it reaches further than its font size says", () => {
  const cam = { pan_x: 0, pan_y: 0, zoom: 0.05 };
  setCullView({ w: 800, h: 600 });
  // anchor at -190 screen px, 60 characters drawn at 6 px: about 200 px long, its tail is on screen
  expect(isCulled(text(1, -3800, 100, "x".repeat(60)), cam)).toBe(false);
  expect(isCulled(text(2, 100, -5000, "a\nb"), cam)).toBe(true); // far above: still culled
  setCullView(null);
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
