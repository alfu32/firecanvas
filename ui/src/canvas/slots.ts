/**
 * Series of slots (D-065): a slot with `each` stands for as many as the
 * object's count property says. Mirrors `firecanvas-core` (`slots_of`).
 */

import type { InstanceNode, Link, PrototypeSummary, SlotDef } from "../types";

/** A guard so that a mistyped count cannot freeze the page, not a design limit. */
export const MAX_SERIES = 10_000;

export function countOf(value: unknown): number {
  const n = typeof value === "number" ? value : Number.NaN;
  return Number.isFinite(n) ? Math.min(MAX_SERIES, Math.max(1, Math.round(n))) : 1;
}

/** `a`, … `z`, `aa`, … for 1, 2, … */
export function letters(n: number): string {
  let out = "";
  for (; n > 0; n = Math.floor(n / 26)) out = String.fromCharCode(97 + (--n % 26)) + out;
  return out;
}

const letterPrefix = (first: string) => (first === "a" || first.endsWith("_a") ? first.slice(0, -1) : null);

export function seriesKey(first: string, n: number): string {
  const prefix = letterPrefix(first);
  return prefix !== null ? prefix + letters(n) : n === 1 ? first : `${first}${n}`;
}

export function seriesIndex(first: string, key: string): number | null {
  const prefix = letterPrefix(first);
  let n = 0;
  if (prefix !== null) {
    const rest = key.startsWith(prefix) ? key.slice(prefix.length) : "";
    if (!/^[a-z]+$/.test(rest)) return null;
    for (const c of rest) n = n * 26 + c.charCodeAt(0) - 96;
  } else if (key === first) n = 1;
  else {
    const rest = key.startsWith(first) ? key.slice(first.length) : "";
    if (!/^[1-9]\d*$/.test(rest) || rest === "1") return null;
    n = Number(rest);
  }
  return n >= 1 && n <= MAX_SERIES ? n : null;
}

function nth(slot: SlotDef, n: number): SlotDef {
  const label = slot.label.trim();
  const name = letterPrefix(slot.key) !== null
    ? [label, letters(n).toUpperCase()].filter(Boolean).join(" ")
    : n === 1 ? label : `${label} ${n}`;
  return { ...slot, key: seriesKey(slot.key, n), label: name };
}

/** The slots one object has. A linked member beyond the count stays. */
export function slotsFor(proto: PrototypeSummary | undefined, node: InstanceNode | undefined, links: readonly Link[] = []): SlotDef[] {
  return (proto?.slots ?? []).flatMap((slot) => {
    if (!slot.each) return [slot];
    const property = slot.each;
    const value = node?.propertyValues?.[property] ?? proto?.properties?.find((p) => p.key === property)?.default;
    const count = countOf(value);
    const linked = new Set<number>();
    for (const link of links) {
      const end = slot.direction === "output" ? link.from : link.to;
      const n = end.instance === node?.id ? seriesIndex(slot.key, end.slot) : null;
      if (n !== null && n > count) linked.add(n);
    }
    return [...Array.from({ length: count }, (_, i) => i + 1), ...[...linked].sort((a, b) => a - b)].map((n) => nth(slot, n));
  });
}

/** A toggle input's value (the scripts' `switched`): null when it is not fed. */
export function levelOf(value: unknown): boolean | null {
  const packets = (value as { $stream?: unknown; packets?: [number, unknown][] } | null | undefined);
  const v = packets && typeof packets === "object" && "$stream" in packets ? packets.packets?.at(-1)?.[1] : value;
  if (v === "pending" || v === false || v === 0 || v === "false") return false;
  if (v === true || v === 1 || v === "true") return true;
  return null;
}
