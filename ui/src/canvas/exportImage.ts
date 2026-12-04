/**
 * Export (DESIGN §8.2). Images are painted here with the canvas renderer, so
 * they look like the screen; PDF and HTML are built by the backend from the
 * document.
 */

import { save as saveFileDialog } from "@tauri-apps/plugin-dialog";

import { runCommand } from "@/ipc";
import type { PrototypeSummary, Snapshot } from "@/types";

import { appData, buildPage } from "@/webapp/page";
import { CANVAS_BG, drawEntity, drawPlacedCmds, drawDrawCmds } from "./draw";
import { entitiesBBox, IDENTITY_PLACEMENT, resolveInstances, transformDrawCmds, unionBBox, drawCmdsBBox, type BBox } from "./instances";

/** Empty margin around the content, world units. */
const PAD = 20;
/** Pixels per world unit, lowered when the picture would be too large. */
const SCALE = 2;
const MAX_SIDE = 8192;

const FILTERS = [
  { name: "PNG image", extensions: ["png"] },
  { name: "JPEG image", extensions: ["jpg", "jpeg"] },
  { name: "GIF image", extensions: ["gif"] },
  { name: "PDF (vector)", extensions: ["pdf"] },
  { name: "Web page", extensions: ["html"] },
];

export function needsImage(path: string): boolean {
  return /\.(png|jpe?g|gif)$/i.test(path);
}

/** Paint the whole root scene into a canvas of its own. */
export function renderDocument(snapshot: Snapshot, prototypes: PrototypeSummary[]): HTMLCanvasElement {
  const entities = snapshot.document.entities;
  const frames = snapshot.script_frames ?? [];
  const byEntity = new Map(frames.flatMap((f) => (f.entity_id != null && f.draw ? [[f.entity_id, f.draw] as const] : [])));
  const byInstance = new Map(
    frames.flatMap((f) => (f.entity_id == null && f.draw ? [[Number(f.script_id), f.draw] as const] : [])),
  );
  const { occurrences } = resolveInstances({
    instances: snapshot.document.instances ?? [],
    prototypes,
    scriptFrames: byInstance,
  });

  let box: BBox | null = entitiesBBox(entities);
  for (const e of entities) {
    const own = drawCmdsBBox(byEntity.get(e.id) ?? []);
    if (own) box = unionBBox(box, { ...own, x: own.x + e.anchor.x, y: own.y + e.anchor.y });
  }
  for (const occ of occurrences) box = unionBBox(box, occ.bbox);
  box ??= { x: 0, y: 0, w: 800, h: 600 };

  const width = box.w + PAD * 2;
  const height = box.h + PAD * 2;
  const zoom = Math.min(SCALE, MAX_SIDE / width, MAX_SIDE / height);
  const canvas = document.createElement("canvas");
  canvas.width = Math.ceil(width * zoom);
  canvas.height = Math.ceil(height * zoom);
  const ctx = canvas.getContext("2d");
  if (!ctx) throw new Error("no 2D canvas available");
  ctx.fillStyle = CANVAS_BG;
  ctx.fillRect(0, 0, canvas.width, canvas.height);
  const cam = { pan_x: PAD - box.x, pan_y: PAD - box.y, zoom };

  for (const e of entities) {
    const frame = byEntity.get(e.id);
    if (e.kind === "Scripted" && frame) drawDrawCmds(ctx, frame, e.anchor, cam);
    else drawEntity(ctx, e, cam);
  }
  for (const occ of occurrences) {
    for (const e of occ.entities) drawEntity(ctx, e, cam);
    const frame = occ.standIn ?? byInstance.get(occ.instanceId);
    if (frame) drawPlacedCmds(ctx, transformDrawCmds(frame, occ.hotspotTransforms, IDENTITY_PLACEMENT), occ.world, cam);
  }
  return canvas;
}

/** Ask for a file and write the document there as a working web app. */
export async function exportWebApp(snapshot: Snapshot, prototypes: PrototypeSummary[]): Promise<void> {
  const name = (snapshot.path?.split(/[\\/]/).pop() ?? "drawing").replace(/\.fcx$/i, "");
  const path = await saveFileDialog({ filters: [{ name: "Web app", extensions: ["html"] }], defaultPath: `${name}.app.html` });
  if (!path) return;
  // loaded when wanted: it is as large as a library
  const { default: runtime } = await import("@/webapp/runtime.gen.js?raw");
  const data = appData(snapshot, prototypes, name);
  // the results as they are now, where they may be kept
  const volatile = new Set(prototypes.filter((p) => p.volatile).map((p) => p.id));
  data.instances = data.instances.map((node) => ({
    ...node,
    cache: volatile.has(node.prototype) ? undefined : (snapshot.slot_values?.[String(node.id)]?.outputs ?? (node as { cache?: object }).cache),
  }));
  await runCommand("webapp.export", { path, html: buildPage(data, runtime) });
}

/** Ask for a file and write the document there. */
export async function exportDocument(snapshot: Snapshot, prototypes: PrototypeSummary[]): Promise<void> {
  const name = (snapshot.path?.split(/[\\/]/).pop() ?? "drawing").replace(/\.fcx$/i, "");
  const path = await saveFileDialog({ filters: FILTERS, defaultPath: `${name}.png` });
  if (!path) return;
  const image = needsImage(path)
    ? renderDocument(snapshot, prototypes).toDataURL("image/png").split(",")[1]
    : undefined;
  await runCommand("document.export", { path, ...(image ? { image } : {}) });
}
