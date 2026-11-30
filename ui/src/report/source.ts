/** What a report is made from, out of the window's picture of the document. */

import type { PrototypeSummary, SelectionTarget, Snapshot } from "../types";
import type { ReportSource } from "./render";

export function reportSource(snapshot: Snapshot, prototypes: PrototypeSummary[], selection: SelectionTarget[]): ReportSource {
  const frames = snapshot.script_frames ?? [];
  return {
    title: (snapshot.path?.split(/[\\/]/).pop() ?? "drawing").replace(/\.fcx$/i, ""),
    entities: snapshot.document.entities,
    instances: snapshot.document.instances ?? [],
    prototypes,
    links: snapshot.document.links ?? [],
    frames: new Map(frames.flatMap((f) => (f.entity_id == null && f.draw ? [[Number(f.script_id), f.draw] as const] : []))),
    entityFrames: new Map(frames.flatMap((f) => (f.entity_id != null && f.draw ? [[f.entity_id, f.draw] as const] : []))),
    values: (id) => snapshot.slot_values?.[String(id)] ?? {},
    selected: selection.map((t) => ({ kind: t.type === "instance" ? ("object" as const) : ("drawing" as const), id: t.id })),
  };
}
