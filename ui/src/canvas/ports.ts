/**
 * Slot ports and links (DESIGN §5.5): where an object's inputs and outputs
 * sit on the canvas, and the curves that join them.
 */

import type { InstanceNode, Link, PrototypeSummary } from "@/types";

import type { ResolvedOccurrence } from "./instances";
import { slotsFor } from "./slots";

export interface Port {
  instanceId: number;
  key: string;
  label: string;
  direction: "input" | "output";
  shared: boolean;
  /** World position: inputs on the left edge, outputs on the right. */
  x: number;
  y: number;
}

export function portsOf(
  occ: ResolvedOccurrence,
  proto: PrototypeSummary | undefined,
  node?: InstanceNode,
  links: readonly Link[] = [],
): Port[] {
  const box = occ.bbox;
  if (!box || occ.instanceId < 0) return [];
  const out: Port[] = [];
  const all = slotsFor(proto, node, links);
  for (const direction of ["input", "output"] as const) {
    const slots = all.filter((s) => s.direction === direction);
    slots.forEach((slot, i) => {
      out.push({
        instanceId: occ.instanceId,
        key: slot.key,
        label: slot.label || slot.key,
        direction,
        shared: slot.scope === "Prototype",
        x: direction === "input" ? box.x : box.x + box.w,
        y: box.y + (box.h * (i + 1)) / (slots.length + 1),
      });
    });
  }
  return out;
}

export function hitPort(ports: Port[], p: { x: number; y: number }, radius: number): Port | null {
  return ports.find((port) => Math.hypot(port.x - p.x, port.y - p.y) <= radius) ?? null;
}

/** The output and input of two ports that can be linked, or null. */
export function linkEnds(a: Port, b: Port): { from: Port; to: Port } | null {
  if (a.instanceId === b.instanceId || a.direction === b.direction) return null;
  return a.direction === "output" ? { from: a, to: b } : { from: b, to: a };
}

export type Curve = [[number, number], [number, number], [number, number], [number, number]];

/** Cubic Bézier from an output (leaving rightwards) to an input. */
export function linkCurve(from: { x: number; y: number }, to: { x: number; y: number }): Curve {
  const reach = Math.max(40, Math.abs(to.x - from.x) / 2);
  return [
    [from.x, from.y],
    [from.x + reach, from.y],
    [to.x - reach, to.y],
    [to.x, to.y],
  ];
}

export function curvePoint([a, b, c, d]: Curve, t: number): [number, number] {
  const u = 1 - t;
  const at = (i: 0 | 1) => u * u * u * a[i] + 3 * u * u * t * b[i] + 3 * u * t * t * c[i] + t * t * t * d[i];
  return [at(0), at(1)];
}

/** Whether `p` lies within `tolerance` of the curve (sampled). */
export function nearCurve(curve: Curve, p: { x: number; y: number }, tolerance: number): boolean {
  let [px, py] = curve[0];
  for (let i = 1; i <= 40; i++) {
    const [x, y] = curvePoint(curve, i / 40);
    const dx = x - px;
    const dy = y - py;
    const t = Math.max(0, Math.min(1, ((p.x - px) * dx + (p.y - py) * dy) / (dx * dx + dy * dy || 1)));
    if (Math.hypot(p.x - px - t * dx, p.y - py - t * dy) <= tolerance) return true;
    [px, py] = [x, y];
  }
  return false;
}

/** A slot's value as shown: a stream reads as its newest packet. */
export function latestValue(slot: unknown): unknown {
  const packets = (slot as { $stream?: string; packets?: [number, unknown][] } | null | undefined)?.packets;
  return Array.isArray(packets) && typeof (slot as { $stream?: string }).$stream === "string" ? packets.at(-1)?.[1] : slot;
}
