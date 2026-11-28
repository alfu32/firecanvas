/**
 * Resize and rotate handles of a selected object. The object's local box,
 * placed in the world, is treated like a rotated entity, so the entity handle
 * math (editing.ts) applies; the result is turned back into a placement.
 */

import type { Entity } from "@/types";

import type { Placement, BBox } from "./instances";
import { applyPoint, placementSimilarity } from "./instances";

export interface InstanceBox {
  /** The placed box as an entity (what the handles are drawn and hit on). */
  entity: Entity;
  /** The object-local box. */
  local: BBox;
  /** The placement it was derived from. */
  world: Placement;
}

/** What `instance.configure` has to change. */
export interface BoxChange {
  origin: [number, number];
  axisU: [number, number];
  axisV: [number, number];
  properties?: Record<string, number>;
}

/** `null` for an empty or sheared object (no handles). */
export function instanceBox(local: BBox | null, world: Placement): InstanceBox | null {
  const similar = placementSimilarity(world);
  if (!similar || !local || local.w <= 0 || local.h <= 0) return null;
  const [cx, cy] = applyPoint(world, [local.x + local.w / 2, local.y + local.h / 2]);
  const width = local.w * similar.scale;
  const height = local.h * similar.scale;
  const entity = {
    id: -1,
    kind: "Rect",
    anchor: { x: cx - width / 2, y: cy - height / 2 },
    size: { width, height },
    rotation_deg: similar.rotationDeg,
  } as Entity;
  return { entity, local, world };
}

const round = (v: number) => Math.round(v * 1000) / 1000;

/** The placement that puts local point `p` at world point `at`. */
function placedAt(p: [number, number], at: [number, number], axisU: [number, number], axisV: [number, number]): BoxChange {
  return {
    origin: [
      round(at[0] - axisU[0] * p[0] - axisV[0] * p[1]),
      round(at[1] - axisU[1] * p[0] - axisV[1] * p[1]),
    ],
    axisU: [round(axisU[0]), round(axisU[1])],
    axisV: [round(axisV[0]), round(axisV[1])],
  };
}

/**
 * The box was resized to `anchor` / `size`. An object with `width` and
 * `height` properties (`sized`) changes those; any other is scaled.
 */
export function resized(
  box: InstanceBox,
  next: { anchor: { x: number; y: number }; size: { width: number; height: number } },
  sized: boolean,
): BoxChange {
  const { local, world, entity } = box;
  const fx = next.size.width / entity.size.width;
  const fy = next.size.height / entity.size.height;
  const center: [number, number] = [next.anchor.x + next.size.width / 2, next.anchor.y + next.size.height / 2];
  const middle: [number, number] = [local.x + local.w / 2, local.y + local.h / 2];
  if (sized) {
    const change = placedAt([middle[0] * fx, middle[1] * fy], center, world.axisU, world.axisV);
    return { ...change, properties: { width: round(local.w * fx), height: round(local.h * fy) } };
  }
  return placedAt(
    middle,
    center,
    [world.axisU[0] * fx, world.axisU[1] * fx],
    [world.axisV[0] * fy, world.axisV[1] * fy],
  );
}

/** The box was turned to `degrees` about its centre. */
export function rotated(box: InstanceBox, degrees: number): BoxChange {
  const { local, world, entity } = box;
  const turn = ((degrees - entity.rotation_deg) * Math.PI) / 180;
  const cos = Math.cos(turn);
  const sin = Math.sin(turn);
  const spin = ([x, y]: [number, number]): [number, number] => [x * cos - y * sin, x * sin + y * cos];
  const center: [number, number] = [
    entity.anchor.x + entity.size.width / 2,
    entity.anchor.y + entity.size.height / 2,
  ];
  return placedAt([local.x + local.w / 2, local.y + local.h / 2], center, spin(world.axisU), spin(world.axisV));
}
