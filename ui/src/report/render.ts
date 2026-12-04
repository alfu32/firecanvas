/**
 * Drawing a report (D-050) with the canvas renderer, in the app and in exported
 * web apps: each element as a picture with its title, laid on A4 pages.
 */

import { drawEntity, drawPlacedCmds } from "../canvas/draw";
import {
  drawCmdsBBox,
  entitiesBBox,
  IDENTITY_PLACEMENT,
  placedBBox,
  resolveInstances,
  transformDrawCmds,
  unionBBox,
  type BBox,
} from "../canvas/instances";
import type { DrawCmd, Entity, InstanceNode, Link, PrototypeSummary } from "../types";
import { markdown, pdf, tableOf, type Page, type Section } from "./format";
import { reportOrder, type Part, type Placed } from "./order";

export interface ReportSource {
  title: string;
  entities: Entity[];
  instances: InstanceNode[];
  prototypes: PrototypeSummary[];
  links: Link[];
  /** Latest drawing of each object, and of each scripted entity. */
  frames: Map<number, DrawCmd[]>;
  entityFrames?: Map<number, DrawCmd[]>;
  /** An object's current inputs and outputs. */
  values(id: number): { inputs?: Record<string, unknown>; outputs?: Record<string, unknown> };
  /** Empty: everything. */
  selected: Array<Pick<Part, "kind" | "id">>;
}

export type Format = "pdf" | "png" | "md";

/** A4 at 150 dots per inch. */
const PAGE = { width: 1240, height: 1754, margin: 80 };
const INDENT = 34;
const TITLE = 40;
const GAP = 28;
/** Pixels per world unit, when there is room. */
const SCALE = 2;
const MAX_PNG_HEIGHT = 30_000;

function surface(width: number, height: number): [HTMLCanvasElement, CanvasRenderingContext2D] {
  const canvas = document.createElement("canvas");
  canvas.width = Math.max(1, Math.ceil(width));
  canvas.height = Math.max(1, Math.ceil(height));
  const ctx = canvas.getContext("2d");
  if (!ctx) throw new Error("no 2D canvas available");
  ctx.fillStyle = "#ffffff";
  ctx.fillRect(0, 0, canvas.width, canvas.height);
  return [canvas, ctx];
}

interface Element extends Placed {
  title: string;
  box: BBox;
  paint(ctx: CanvasRenderingContext2D, cam: { pan_x: number; pan_y: number; zoom: number }): void;
  lines: string[];
  rows?: Array<Record<string, unknown>>;
}

const textsOf = (cmds: DrawCmd[]) =>
  cmds
    .flatMap((c) => (c.type === "text" ? [c as unknown as { x: number; y: number; content: string }] : []))
    .sort((a, b) => a.y - b.y || a.x - b.x)
    .reduce<Array<{ y: number; text: string }>>((lines, c) => {
      const last = lines[lines.length - 1];
      if (last && Math.abs(last.y - c.y) < 3) last.text += `  ${c.content}`;
      else lines.push({ y: c.y, text: c.content });
      return lines;
    }, [])
    .map((l) => l.text);

/** The elements of a report, in its order. */
function elements(source: ReportSource): Element[] {
  const { occurrences } = resolveInstances({ instances: source.instances, prototypes: source.prototypes, scriptFrames: source.frames });
  const found = new Map<string, Omit<Element, keyof Placed>>();
  const parts: Part[] = [];
  for (const root of source.instances) {
    // the object with everything placed inside it
    const mine = occurrences.filter((o) => o.instanceId === root.id || root.children?.some((c) => c.id === o.instanceId));
    const box = mine.reduce<BBox | null>((all, o) => {
      const frame = source.frames.get(o.instanceId);
      const drawn = frame ? placedBBox(drawCmdsBBox(transformDrawCmds(frame, o.hotspotTransforms, IDENTITY_PLACEMENT)), o.world) : null;
      return unionBBox(unionBBox(all, o.bbox), drawn);
    }, null);
    if (!box) continue;
    const proto = source.prototypes.find((p) => p.id === root.prototype);
    const values = source.values(root.id);
    const frame = source.frames.get(root.id) ?? [];
    const named = frame.length ? textsOf(frame) : [];
    const own = root.propertyValues?.title;
    parts.push({ kind: "object", id: root.id, x: box.x, y: box.y });
    found.set(`object:${root.id}`, {
      title: typeof own === "string" && own ? own : (proto?.name ?? "Object"),
      box,
      lines: named,
      rows: tableOf([...Object.values(values.outputs ?? {}), ...Object.values(values.inputs ?? {})]),
      paint: (ctx, cam) => {
        for (const o of mine) {
          for (const e of o.entities) drawEntity(ctx, e, cam);
          const drawn = o.standIn ?? source.frames.get(o.instanceId);
          if (drawn) drawPlacedCmds(ctx, transformDrawCmds(drawn, o.hotspotTransforms, IDENTITY_PLACEMENT), o.world, cam);
        }
      },
    });
  }
  for (const entity of source.entities) {
    const frame = source.entityFrames?.get(entity.id);
    let box = entitiesBBox([entity]);
    const drawn = frame ? drawCmdsBBox(frame) : null;
    if (drawn) box = unionBBox(box, { ...drawn, x: drawn.x + entity.anchor.x, y: drawn.y + entity.anchor.y });
    if (!box) continue;
    const name = (entity.data as { name?: unknown } | null)?.name;
    parts.push({ kind: "drawing", id: entity.id, x: box.x, y: box.y });
    found.set(`drawing:${entity.id}`, {
      title: typeof name === "string" && name ? name : entity.kind,
      box,
      lines: entity.text?.content ? entity.text.content.split("\n") : [],
      paint: (ctx, cam) => {
        if (frame) drawPlacedCmds(ctx, frame, { origin: [entity.anchor.x, entity.anchor.y], axisU: [1, 0], axisV: [0, 1] }, cam);
        else drawEntity(ctx, entity, cam);
      },
    });
  }
  return reportOrder(parts, source.links, source.selected).map((p) => ({ ...p, ...found.get(`${p.kind}:${p.id}`)! }));
}

/** One element drawn alone, at most `room` pixels wide. */
function pictureOf(element: Element, room: number): HTMLCanvasElement {
  const pad = 6;
  const { box } = element;
  const zoom = Math.min(SCALE, room / (box.w + pad * 2), 16_000 / (box.h + pad * 2));
  const [canvas, ctx] = surface((box.w + pad * 2) * zoom, (box.h + pad * 2) * zoom);
  element.paint(ctx, { pan_x: pad - box.x, pan_y: pad - box.y, zoom });
  return canvas;
}

function heading(ctx: CanvasRenderingContext2D, text: string, x: number, y: number, size: number, width: number) {
  ctx.fillStyle = "#0f172a";
  ctx.font = `bold ${size}px sans-serif`;
  ctx.textBaseline = "top";
  ctx.fillText(text, x, y, width);
}

/** A line that shows which branch an indented element belongs to. */
function branch(ctx: CanvasRenderingContext2D, left: number, depth: number, y: number, height: number) {
  ctx.fillStyle = "#cbd5e1";
  for (let level = 1; level <= depth; level++) ctx.fillRect(left + (level - 1) * INDENT + 6, y, 3, height);
}

/** Lay the elements on pages; one too tall for a page goes on over the next. */
function layout(source: ReportSource, list: Element[], date: string): HTMLCanvasElement[] {
  const { width, height, margin } = PAGE;
  const pages: HTMLCanvasElement[] = [];
  let ctx!: CanvasRenderingContext2D;
  let y = 0;
  const turn = () => {
    const [page, context] = surface(width, height);
    pages.push(page);
    ctx = context;
    y = margin;
  };
  turn();
  heading(ctx, source.title, margin, y, 34, width - margin * 2);
  ctx.fillStyle = "#64748b";
  ctx.font = "18px sans-serif";
  ctx.fillText(date, margin, y + 48);
  y += 96;
  for (const element of list) {
    const x = margin + element.depth * INDENT;
    const room = width - margin - x;
    const picture = pictureOf(element, room);
    const whole = TITLE + picture.height;
    // start a new page rather than split what fits on one
    if (y + Math.min(whole, TITLE + 120) > height - margin || (y + whole > height - margin && whole <= height - margin * 2)) turn();
    branch(ctx, margin, element.depth, y, TITLE);
    heading(ctx, element.title, x, y + 6, 24, room);
    y += TITLE;
    for (let from = 0; from < picture.height; ) {
      if (y >= height - margin) turn();
      const slice = Math.min(picture.height - from, height - margin - y);
      branch(ctx, margin, element.depth, y, slice);
      ctx.drawImage(picture, 0, from, picture.width, slice, x, y, picture.width, slice);
      from += slice;
      y += slice;
    }
    y += GAP;
  }
  return pages;
}

const bytesOf = (url: string) => Uint8Array.from(atob(url.split(",")[1]), (c) => c.charCodeAt(0));

export interface Report {
  extension: Format;
  type: string;
  data: Uint8Array;
}

export function buildReport(source: ReportSource, format: Format, now = new Date()): Report {
  const list = elements(source);
  if (!list.length) throw new Error("there is nothing to report");
  const date = now.toLocaleString();
  if (format === "md") {
    const sections: Section[] = list.map((e) => ({
      title: e.title,
      depth: e.depth,
      lines: e.lines,
      rows: e.rows,
      picture: e.rows ? undefined : pictureOf(e, 900).toDataURL("image/png"),
    }));
    return { extension: "md", type: "text/markdown", data: new TextEncoder().encode(markdown(source.title, date, sections)) };
  }
  const pages = layout(source, list, date);
  if (format === "pdf") {
    const made: Page[] = pages.map((p) => ({ jpeg: bytesOf(p.toDataURL("image/jpeg", 0.92)), width: p.width, height: p.height }));
    return { extension: "pdf", type: "application/pdf", data: pdf(made) };
  }
  // one tall picture of all the pages
  const scale = Math.min(1, MAX_PNG_HEIGHT / (pages.length * PAGE.height));
  const [tall, ctx] = surface(PAGE.width * scale, pages.length * PAGE.height * scale);
  pages.forEach((p, i) => ctx.drawImage(p, 0, i * PAGE.height * scale, PAGE.width * scale, PAGE.height * scale));
  return { extension: "png", type: "image/png", data: bytesOf(tall.toDataURL("image/png")) };
}

/** Open the system's print dialog with the report's pages. */
export async function printReport(source: ReportSource, now = new Date()): Promise<void> {
  const list = elements(source);
  if (!list.length) throw new Error("there is nothing to report");
  document.getElementById("fc-print")?.remove();
  const area = document.createElement("div");
  area.id = "fc-print";
  const style = document.createElement("style");
  // only the report is printed, one page each
  style.textContent = `#fc-print{display:none}
@media print{
  html,body{height:auto!important;overflow:visible!important;background:#fff!important}
  body>*:not(#fc-print){display:none!important}
  #fc-print{display:block!important}
  #fc-print{width:210mm}
  /* a hair under the page: a picture that just overflows leaves blank pages */
  #fc-print img{display:block;width:210mm;height:296mm;object-fit:contain;break-after:page}
  #fc-print img:last-child{break-after:auto}
  @page{size:A4;margin:0}
}`;
  area.append(style);
  const pictures = layout(source, list, now.toLocaleString()).map((page) => {
    const image = new Image();
    image.src = page.toDataURL("image/png");
    area.append(image);
    return image;
  });
  document.body.append(area);
  await Promise.all(pictures.map((i) => i.decode().catch(() => undefined)));
  window.print();
}

/**
 * The part of a drawing a report object asks for: the objects linked into it
 * (`objects`), or everything but itself. Told along the links, indented.
 */
export function askedFor(source: ReportSource, objects: number[], asker: number, title: string): ReportSource {
  const wanted = (n: InstanceNode) => (objects.length ? objects.includes(n.id) : n.id !== asker);
  return {
    ...source,
    title: title || source.title,
    entities: objects.length ? [] : source.entities,
    instances: source.instances.filter(wanted),
    selected: [],
  };
}

/** The file as scripts pass it on. */
export function asFile(source: ReportSource, report: Report) {
  let text = "";
  for (let i = 0; i < report.data.length; i += 0x8000) text += String.fromCharCode(...report.data.subarray(i, i + 0x8000));
  const name = source.title.replace(/[\\/:*?"<>|\r\n]+/g, " ").trim().slice(0, 80) || "report";
  return { name: `${name}.${report.extension}`, type: report.type, base64: btoa(text) };
}
