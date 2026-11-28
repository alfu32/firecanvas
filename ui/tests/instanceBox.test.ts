import { describe, expect, test } from "bun:test";

import { resizeEntity, handleScreenPositions } from "../src/canvas/editing";
import { instanceBox, resized, rotated } from "../src/canvas/instanceBox";
import { applyPoint, IDENTITY_PLACEMENT, placedBBox } from "../src/canvas/instances";

const local = { x: 0, y: 0, w: 100, h: 50 };
const at = { ...IDENTITY_PLACEMENT, origin: [10, 20] as [number, number] };
const cam = { pan_x: 0, pan_y: 0, zoom: 1 };

describe("object handles", () => {
  test("a sized object changes width and height, keeping the opposite corner", () => {
    const box = instanceBox(local, at)!;
    const change = resized(box, resizeEntity(box.entity, "se", { x: 210, y: 120 }), true);
    expect(change.properties).toEqual({ width: 200, height: 100 });
    expect(change.origin).toEqual([10, 20]);
    const west = resized(box, resizeEntity(box.entity, "w", { x: -40, y: 0 }), true);
    expect(west).toMatchObject({ origin: [-40, 20], properties: { width: 150, height: 50 } });
  });

  test("another object is scaled instead", () => {
    const box = instanceBox(local, at)!;
    const change = resized(box, resizeEntity(box.entity, "se", { x: 210, y: 70 }), false);
    expect(change).toMatchObject({ origin: [10, 20], axisU: [2, 0], axisV: [0, 1] });
    expect(change.properties).toBeUndefined();
  });

  test("rotating turns about the centre", () => {
    const box = instanceBox(local, at)!;
    const change = rotated(box, 90);
    expect(change.axisU).toEqual([0, 1]);
    expect(applyPoint(change, [50, 25])).toEqual([60, 45]);
  });

  test("a resized rotated object keeps its corner too", () => {
    const turned = rotated(instanceBox(local, at)!, 90);
    const box = instanceBox(local, turned)!;
    const corner = applyPoint(turned, [0, 0]);
    const se = handleScreenPositions(box.entity, cam).find((h) => h.id === "se")!;
    const change = resized(box, resizeEntity(box.entity, "se", { x: se.x, y: se.y + 100 }), true);
    expect(change.properties!.width).toBeCloseTo(200);
    const kept = applyPoint(change, [0, 0]);
    expect(kept[0]).toBeCloseTo(corner[0]);
    expect(kept[1]).toBeCloseTo(corner[1]);
  });

  test("no handles for a sheared or empty object", () => {
    expect(instanceBox(local, { ...at, axisV: [1, 1] })).toBeNull();
    expect(instanceBox(null, at)).toBeNull();
  });
});

describe("placed bounds", () => {
  test("a rotated object's bounds enclose its turned box", () => {
    const turned = rotated(instanceBox(local, at)!, 90);
    expect(placedBBox(local, turned)).toEqual({ x: 35, y: -5, w: 50, h: 100 });
  });
});
