/**
 * What a report holds, and in which order (D-050). A selection is read from top
 * to bottom. Without one the whole drawing is told along its links: each branch
 * to its end before the next, indented by its depth.
 */

import type { Link } from "../types";

/** Something that can appear in a report. */
export interface Part {
  /** `object` ids and `drawing` ids are separate namespaces. */
  kind: "object" | "drawing";
  id: number;
  /** Top left corner in world coordinates. */
  x: number;
  y: number;
}

export interface Placed extends Part {
  /** How far along a branch it sits; 0 at its start. */
  depth: number;
}

/** Indentation stops growing here. */
export const MAX_DEPTH = 4;

const topDown = (a: Part, b: Part) => a.y - b.y || a.x - b.x || a.id - b.id;

export function reportOrder(parts: Part[], links: Link[], selected: Array<Pick<Part, "kind" | "id">> = []): Placed[] {
  if (selected.length) {
    return parts
      .filter((p) => selected.some((s) => s.kind === p.kind && s.id === p.id))
      .sort(topDown)
      .map((p) => ({ ...p, depth: 0 }));
  }
  const objects = new Map(parts.filter((p) => p.kind === "object").map((p) => [p.id, p]));
  const next = new Map<number, Set<number>>();
  const fed = new Set<number>();
  for (const link of links) {
    const [from, to] = [link.from.instance, link.to.instance];
    if (from === to || !objects.has(from) || !objects.has(to)) continue;
    let targets = next.get(from);
    if (!targets) next.set(from, (targets = new Set()));
    targets.add(to);
    fed.add(to);
  }
  const out: Placed[] = [];
  const seen = new Set<number>();
  const follow = (part: Part, depth: number) => {
    if (seen.has(part.id)) return;
    seen.add(part.id);
    out.push({ ...part, depth: Math.min(depth, MAX_DEPTH) });
    for (const target of [...(next.get(part.id) ?? [])].map((id) => objects.get(id)!).sort(topDown)) {
      follow(target, depth + 1);
    }
  };
  // starts: drawings, and objects nothing leads to
  for (const part of parts.filter((p) => p.kind === "drawing" || !fed.has(p.id)).sort(topDown)) {
    if (part.kind === "drawing") out.push({ ...part, depth: 0 });
    else follow(part, 0);
  }
  // what is left only leads round in circles: start at the top
  for (const part of [...objects.values()].sort(topDown)) follow(part, 0);
  return out;
}
