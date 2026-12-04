/**
 * The page of an exported web app (D-049): the canvas with pan and zoom, the
 * properties of the object clicked, and the visitor's keys.
 */

import { ActivityTracker, drawActivityBadge } from "../canvas/activity";
import { RUN_MIN_ZOOM, bodyControlAt, drawRunButton, drawToggle, inRect, pressValue, runButtonOf, runButtonRect, switchEdit, toggleOf, toggleRect, toggleState, type ScreenRect } from "../canvas/runButton";
import { slotsFor } from "../canvas/slots";
import { CANVAS_BG, drawEntity, drawLink, drawPlacedCmds } from "../canvas/draw";
import {
  anchorOffset,
  applyPoint,
  drawCmdsBBox,
  entitiesBBox,
  IDENTITY_PLACEMENT,
  invertPlacement,
  occurrenceHotspots,
  resolveInstances,
  transformDrawCmds,
  unionBBox,
  type BBox,
  type ResolvedOccurrence, propertyOf } from "../canvas/instances";
import { askedFor, asFile, buildReport, printReport, type Format, type ReportSource } from "../report/render";
import type { DrawCmd, PrototypeProperty } from "../types";
import { Engine, type AppData } from "./engine";
import * as mail from "./mail";
import { pathOf } from "../components/paths";
import { Files, MAX_FILE, NO_CREDENTIALS, services, type Credentials } from "./services";

const data = JSON.parse(document.getElementById("fc-data")!.textContent!) as AppData;

// ---------------------------------------------------------------- keys

const KEPT = `firecanvas:keys:${data.id}`;
function readKept(): { credentials: Credentials; remember: boolean } {
  for (const [store, remember] of [[() => localStorage, true], [() => sessionStorage, false]] as const) {
    try {
      const text = store().getItem(KEPT);
      if (text) return { credentials: { ...NO_CREDENTIALS, ...JSON.parse(text) }, remember };
    } catch {
      /* storage refused */
    }
  }
  return { credentials: structuredClone(NO_CREDENTIALS), remember: false };
}
let { credentials, remember } = readKept();
function keepKeys() {
  try {
    localStorage.removeItem(KEPT);
    (remember ? localStorage : sessionStorage).setItem(KEPT, JSON.stringify(credentials));
  } catch {
    /* kept while the page is open */
  }
}

const allowed = new Map<string, boolean>();
/** Asked once per visit before a key is used. */
function allow(what: string): boolean {
  let answer = allowed.get(what);
  if (answer === undefined) {
    answer = window.confirm(`This app wants to ${what}.\n\nAllow it?`);
    allowed.set(what, answer);
  }
  return answer;
}

// ---------------------------------------------------------------- page

function el<K extends keyof HTMLElementTagNameMap>(tag: K, props: object = {}, ...children: Array<Node | string>): HTMLElementTagNameMap[K] {
  const node = document.createElement(tag);
  Object.assign(node, props);
  node.append(...children);
  return node;
}

document.title = data.name;
const view = el("canvas", { id: "view" });
const panel = el("aside", { id: "panel", hidden: true });
const keysButton = el("button", { type: "button", textContent: "Keys" });
const fitButton = el("button", { type: "button", textContent: "Fit" });
const reportButton = el("button", { type: "button", textContent: "Report" });
const filesButton = el("button", { type: "button", textContent: "Files" });
const accountsButton = el("button", { type: "button", textContent: "Accounts" });
document.body.append(el("header", {}, el("strong", { textContent: data.name }), el("span", {}, "FireCanvas web app"), fitButton, reportButton, filesButton, accountsButton, keysButton), view, panel);

const camera = { pan_x: 0, pan_y: 0, zoom: 1 };
let selected: number | null = null;
/** What a report is limited to: shift+click adds and removes. */
const picked = new Map<string, { kind: "object" | "drawing"; id: number; box: BBox }>();
let queued = false;
const activity = new ActivityTracker();
/** The play buttons drawn on the boxes, in screen pixels (#137). */
let runButtons = new Map<number, { rect: ScreenRect; label: string; key: string }>();
/** The toggle switches above the boxes (#138). */
let toggles = new Map<number, { rect: ScreenRect; label: string; key: string; on: boolean; locked: boolean }>();
const pressRun = (id: number, key: string) => {
  activity.press(String(id));
  engine.edit(id, "propertyValues", key, pressValue(engine.node(id)?.propertyValues?.[key]));
  redraw();
};
const protoOf = (occ: ResolvedOccurrence) => data.prototypes.find((p) => p.id === occ.prototypeId);
const redraw = () => {
  if (queued) return;
  queued = true;
  requestAnimationFrame(() => {
    queued = false;
    paint();
  });
};

const files = new Files();
const sessions: mail.Session[] = [];
const sent: number[] = [];

const world_ = () => ({
  ...services(data.id, { credentials: () => credentials, allow, files, sessions: () => sessions, sent }),
  report: async (asker: number, objects: number[], request: Record<string, unknown>) => {
    const source = askedFor(reportSource(), objects, asker, String(request.title ?? ""));
    return asFile(source, buildReport(source, (request.format as Format) || "pdf"));
  },
});
let engine: Engine = new Engine(data, world_(), () => {
  redraw();
  showState();
});

function frames(): Map<number, DrawCmd[]> {
  return new Map([...engine.shown].map(([id, s]) => [id, s.draw]));
}

function occurrences(): ResolvedOccurrence[] {
  return resolveInstances({ instances: data.instances, prototypes: data.prototypes, scriptFrames: frames() }).occurrences;
}

function paint() {
  const ratio = window.devicePixelRatio || 1;
  const { clientWidth: width, clientHeight: height } = view;
  if (!width || !height) return;
  if (view.width !== Math.round(width * ratio)) view.width = Math.round(width * ratio);
  if (view.height !== Math.round(height * ratio)) view.height = Math.round(height * ratio);
  const ctx = view.getContext("2d")!;
  ctx.setTransform(ratio, 0, 0, ratio, 0, 0);
  ctx.fillStyle = CANVAS_BG;
  ctx.fillRect(0, 0, width, height);
  for (const e of data.entities) drawEntity(ctx, e, camera);
  const drawn = frames();
  const placed = occurrences();
  for (const occ of placed) {
    for (const e of occ.entities) drawEntity(ctx, e, camera);
    const frame = occ.standIn ?? drawn.get(occ.instanceId);
    if (frame) drawPlacedCmds(ctx, transformDrawCmds(frame, occ.hotspotTransforms, IDENTITY_PLACEMENT), occ.world, camera);
  }
  ctx.strokeStyle = "#ea580c";
  ctx.lineWidth = 2;
  for (const { box } of picked.values()) {
    ctx.strokeRect((box.x + camera.pan_x) * camera.zoom - 3, (box.y + camera.pan_y) * camera.zoom - 3, box.w * camera.zoom + 6, box.h * camera.zoom + 6);
  }
  // links run from the right side of one object to the left side of the next
  for (const link of data.links) {
    const a = placed.find((o) => o.instanceId === link.from.instance)?.bbox;
    const b = placed.find((o) => o.instanceId === link.to.instance)?.bbox;
    if (!a || !b) continue;
    const from = { x: a.x + a.w, y: a.y + a.h / 2 }, to = { x: b.x, y: b.y + b.h / 2 };
    const bend = Math.max(40, Math.abs(to.x - from.x) / 2);
    drawLink(ctx, [[from.x, from.y], [from.x + bend, from.y], [to.x - bend, to.y], [to.x, to.y]], camera);
  }
  const now = performance.now();
  const buttons = new Map<number, { rect: ScreenRect; label: string; key: string }>();
  const switchesShown: typeof toggles = new Map();
  for (const occ of placed) {
    const key = String(occ.instanceId);
    activity.set(key, engine.isBusy(occ.instanceId), now);
    if (occ.bbox) {
      drawActivityBadge(
        ctx,
        { x: (occ.bbox.x + camera.pan_x) * camera.zoom, y: (occ.bbox.y + camera.pan_y) * camera.zoom, w: occ.bbox.w * camera.zoom },
        activity.state(key, now),
        now,
        activity.fade(key, now),
      );
      const run = occ.depth === 0 && engine.has(occ.instanceId) && camera.zoom >= RUN_MIN_ZOOM ? runButtonOf(protoOf(occ)?.properties) : null;
      if (run) {
        const rect = runButtonRect({ x: (occ.bbox.x + camera.pan_x) * camera.zoom, y: (occ.bbox.y + camera.pan_y) * camera.zoom, w: occ.bbox.w * camera.zoom });
        drawRunButton(ctx, rect);
        buttons.set(occ.instanceId, { rect, label: run.label, key: run.key });
      }
      const proto = occ.depth === 0 && engine.has(occ.instanceId) && camera.zoom >= RUN_MIN_ZOOM ? protoOf(occ) : undefined;
      const mode = proto && toggleOf(proto.properties);
      if (mode) {
        const rect = toggleRect({ x: (occ.bbox.x + camera.pan_x) * camera.zoom, y: (occ.bbox.y + camera.pan_y) * camera.zoom, w: occ.bbox.w * camera.zoom }, !!run);
        const state = toggleState(propertyOf(proto, engine.node(occ.instanceId), mode.key), engine.inputs(occ.instanceId)[mode.key]);
        drawToggle(ctx, rect, state);
        switchesShown.set(occ.instanceId, { rect, label: mode.label, key: mode.key, ...state });
      }
    }
    const error = engine.shown.get(occ.instanceId)?.error;
    if (error && occ.bbox) {
      ctx.fillStyle = "#b91c1c";
      ctx.font = "11px sans-serif";
      ctx.fillText(error.slice(0, 90), (occ.bbox.x + camera.pan_x) * camera.zoom, (occ.bbox.y + occ.bbox.h + camera.pan_y) * camera.zoom + 14);
    }
    if (occ.instanceId === selected && occ.bbox) {
      ctx.strokeStyle = "#1f6feb";
      ctx.setLineDash([5, 4]);
      ctx.strokeRect((occ.bbox.x + camera.pan_x) * camera.zoom, (occ.bbox.y + camera.pan_y) * camera.zoom, occ.bbox.w * camera.zoom, occ.bbox.h * camera.zoom);
      ctx.setLineDash([]);
    }
    for (const handle of handles(occ)) {
      ctx.beginPath();
      ctx.arc((handle.world.x + camera.pan_x) * camera.zoom, (handle.world.y + camera.pan_y) * camera.zoom, 6, 0, Math.PI * 2);
      ctx.fillStyle = "#ff8c00";
      ctx.fill();
      ctx.strokeStyle = "#ffffff";
      ctx.lineWidth = 1.5;
      ctx.stroke();
    }
  }
  runButtons = buttons;
  toggles = switchesShown;
  if (activity.animating(now)) redraw();
}

function handles(occ: ResolvedOccurrence) {
  if (!engine.has(occ.instanceId)) return [];
  const proto = data.prototypes.find((p) => p.id === occ.prototypeId);
  return occurrenceHotspots(occ, proto, engine.node(occ.instanceId)).filter((h) => !h.shared);
}

function fit() {
  let box: BBox | null = entitiesBBox(data.entities);
  for (const occ of occurrences()) box = unionBBox(box, occ.bbox ?? drawCmdsBBox([]));
  box ??= { x: 0, y: 0, w: 800, h: 600 };
  const zoom = Math.min(1.25, (view.clientWidth - 40) / box.w, (view.clientHeight - 40) / box.h);
  camera.zoom = Math.max(0.1, zoom);
  camera.pan_x = (view.clientWidth / camera.zoom - box.w) / 2 - box.x;
  camera.pan_y = (view.clientHeight / camera.zoom - box.h) / 2 - box.y;
  redraw();
}

// ---------------------------------------------------------------- pointer

const world = (ev: { clientX: number; clientY: number }) => {
  const r = view.getBoundingClientRect();
  return { x: (ev.clientX - r.left) / camera.zoom - camera.pan_x, y: (ev.clientY - r.top) / camera.zoom - camera.pan_y };
};

type Drag =
  | { kind: "pan"; x: number; y: number; moved: boolean; pick: number | null }
  | { kind: "handle"; occ: ResolvedOccurrence; key: string }
  | { kind: "push"; id: number };
let drag: Drag | null = null;

view.addEventListener("pointerdown", (ev) => {
  view.setPointerCapture(ev.pointerId);
  const at = world(ev);
  const placed = occurrences().reverse();
  if (!ev.shiftKey) {
    const r = view.getBoundingClientRect();
    for (const [id, b] of runButtons) {
      if (!inRect(b.rect, ev.clientX - r.left, ev.clientY - r.top)) continue;
      pressRun(id, b.key);
      return;
    }
    for (const [id, t] of toggles) {
      if (!inRect(t.rect, ev.clientX - r.left, ev.clientY - r.top)) continue;
      if (!t.locked) engine.edit(id, "propertyValues", t.key, !t.on);
      redraw();
      return;
    }
    for (const occ of placed) {
      if (occ.depth !== 0 || !occ.bbox || !engine.has(occ.instanceId)) continue;
      const proto = protoOf(occ);
      const id = occ.instanceId;
      const control = bodyControlAt(proto, engine.node(id), occ.bbox, at.x, at.y);
      if (!control) continue;
      if (control.kind === "switch") {
        const edit = switchEdit(engine.node(id), proto!, control.index, engine.inputs(id));
        if (edit) engine.edit(id, "propertyValues", edit.key, edit.value);
      } else {
        activity.press(String(id));
        engine.edit(id, "propertyValues", "which", control.index + 1);
        engine.edit(id, "propertyValues", "press", pressValue(engine.node(id)?.propertyValues?.press));
        engine.edit(id, "propertyValues", "down", true);
        drag = { kind: "push", id };
      }
      redraw();
      return;
    }
  }
  for (const occ of placed) {
    const near = handles(occ).find((h) => Math.hypot(h.world.x - at.x, h.world.y - at.y) * camera.zoom <= 12);
    if (near) {
      drag = { kind: "handle", occ, key: near.key };
      return;
    }
  }
  const hit = placed.find((o) => o.bbox && at.x >= o.bbox.x && at.x <= o.bbox.x + o.bbox.w && at.y >= o.bbox.y && at.y <= o.bbox.y + o.bbox.h);
  if (ev.shiftKey) {
    const inside = (b: BBox) => at.x >= b.x && at.x <= b.x + b.w && at.y >= b.y && at.y <= b.y + b.h;
    const drawing = [...data.entities].reverse().find((e) => inside(entitiesBBox([e])!));
    const found = hit
      ? { kind: "object" as const, id: data.instances.find((r) => r.id === hit.instanceId || r.children?.some((c) => c.id === hit.instanceId))?.id ?? hit.instanceId, box: hit.bbox! }
      : drawing && { kind: "drawing" as const, id: drawing.id, box: entitiesBBox([drawing])! };
    if (found) {
      const key = `${found.kind}:${found.id}`;
      if (!picked.delete(key)) picked.set(key, found);
      redraw();
    }
    return;
  }
  drag = { kind: "pan", x: ev.clientX, y: ev.clientY, moved: false, pick: hit?.instanceId ?? null };
});
view.addEventListener("pointermove", (ev) => {
  if (!drag) {
    const r = view.getBoundingClientRect();
    const run = [...runButtons.values(), ...toggles.values()].find((b) => inRect(b.rect, ev.clientX - r.left, ev.clientY - r.top));
    view.title = run?.label ?? "";
    view.style.cursor = run ? "pointer" : "";
    return;
  }
  if (drag.kind === "push") return;
  if (drag.kind === "handle") {
    const { occ, key } = drag;
    const proto = data.prototypes.find((p) => p.id === occ.prototypeId)!;
    const def = proto.hotspots.find((h) => h.key === key)!;
    const local = applyPoint(invertPlacement(occ.world), [world(ev).x, world(ev).y]);
    // stored without the anchor's offset
    const [ox, oy] = anchorOffset(def, proto, engine.node(occ.instanceId));
    engine.edit(occ.instanceId, "hotspotValues", key, [local[0] - ox, local[1] - oy]);
    return;
  }
  const dx = ev.clientX - drag.x, dy = ev.clientY - drag.y;
  if (!drag.moved && Math.hypot(dx, dy) < 4) return;
  camera.pan_x += dx / camera.zoom;
  camera.pan_y += dy / camera.zoom;
  drag = { ...drag, x: ev.clientX, y: ev.clientY, moved: true };
  redraw();
});
const release = () => {
  if (drag?.kind !== "push") return false;
  engine.edit(drag.id, "propertyValues", "down", false);
  drag = null;
  return true;
};
view.addEventListener("pointercancel", release);
view.addEventListener("pointerup", () => {
  if (release()) return;
  if (drag?.kind === "pan" && !drag.moved) select(drag.pick);
  drag = null;
});
view.addEventListener(
  "wheel",
  (ev) => {
    ev.preventDefault();
    const before = world(ev);
    camera.zoom = Math.min(8, Math.max(0.1, camera.zoom * (ev.deltaY < 0 ? 1.15 : 1 / 1.15)));
    const after = world(ev);
    camera.pan_x += after.x - before.x;
    camera.pan_y += after.y - before.y;
    redraw();
  },
  { passive: false },
);

// ---------------------------------------------------------------- panels

let stateBox: HTMLElement | null = null;
function showState() {
  if (selected === null || !stateBox) return;
  const shown = engine.shown.get(selected);
  const outputs = Object.entries(engine.outputs(selected)).map(([k, v]) => `${k} = ${JSON.stringify(v)?.slice(0, 300)}`);
  stateBox.textContent = [shown?.error, ...outputs].filter(Boolean).join("\n");
}

function field(label: string, control: HTMLElement) {
  return el("label", {}, el("span", { textContent: label }), control);
}

function editor(p: PrototypeProperty, value: unknown, save: (v: unknown) => void): HTMLElement {
  switch (p.kind) {
    case "button":
      return el("button", { type: "button", textContent: p.label, onclick: () => save(Date.now()) });
    case "boolean": {
      const box = el("input", { type: "checkbox", checked: value === true });
      box.onchange = () => save(box.checked);
      return field(p.label, box);
    }
    case "enum": {
      const choice = el("select", {}, ...(p.options ?? []).map((o) => el("option", { value: o, textContent: o })));
      choice.value = String(value ?? "");
      choice.onchange = () => save(choice.value);
      return field(p.label, choice);
    }
    case "multiline": {
      const area = el("textarea", { rows: 5, value: String(value ?? "") });
      area.onchange = () => save(area.value);
      return field(p.label, area);
    }
    case "location": {
      const place = (value ?? {}) as { name?: string; lat?: number; lon?: number };
      const name = el("input", { placeholder: "name", value: place.name ?? "" });
      const lat = el("input", { placeholder: "latitude", value: String(place.lat ?? "") });
      const lon = el("input", { placeholder: "longitude", value: String(place.lon ?? "") });
      const commit = () => {
        const a = Number(lat.value), b = Number(lon.value);
        if (lat.value && lon.value && Math.abs(a) <= 90 && Math.abs(b) <= 180) save({ name: name.value, lat: a, lon: b });
      };
      name.onchange = lat.onchange = lon.onchange = commit;
      const here = el("button", { type: "button", textContent: "Use my position" });
      here.onclick = () =>
        navigator.geolocation?.getCurrentPosition((found) => {
          lat.value = found.coords.latitude.toFixed(5);
          lon.value = found.coords.longitude.toFixed(5);
          commit();
        });
      return field(p.label, el("span", { className: "place" }, name, lat, lon, here));
    }
    default: {
      const path = pathOf(p);
      if (path?.target === "file") return fileEditor(p.label, String(value ?? ""), path.extensions, save);
      const input = el("input", { type: p.kind === "number" ? "number" : "text", value: String(value ?? "") });
      input.onchange = () => {
        if (p.kind !== "number") save(input.value);
        else if (input.value !== "" && Number.isFinite(Number(input.value))) save(Number(input.value));
      };
      return field(p.label, input);
    }
  }
}

/** A file path: typed, or chosen from the visitor's computer under that name. */
function fileEditor(label: string, value: string, extensions: string[], save: (v: unknown) => void): HTMLElement {
  const input = el("input", { type: "text", value });
  input.onchange = () => save(input.value);
  const pick = el("input", { type: "file", accept: extensions.map((e) => `.${e}`).join(",") });
  pick.setAttribute("aria-label", `Choose ${label}`);
  const problem = el("span", {});
  problem.setAttribute("role", "alert");
  pick.onchange = async () => {
    const file = pick.files?.[0];
    if (!file) return;
    if (file.size > MAX_FILE) {
      problem.textContent = `${file.name} is larger than 10 MB.`;
      return;
    }
    files.chosen.set(file.name, { name: file.name, data: new Uint8Array(await file.arrayBuffer()) });
    files.wanted.add(file.name);
    input.value = file.name;
    save(file.name);
    restart();
  };
  return field(label, el("span", {}, input, pick, problem));
}

function open(...children: Node[]) {
  const close = el("button", { type: "button", textContent: "Close", onclick: () => select(null) });
  panel.replaceChildren(close, ...children);
  panel.hidden = false;
}

function select(id: number | null) {
  selected = id !== null && engine.has(id) ? id : null;
  stateBox = null;
  if (selected === null) {
    panel.hidden = true;
    redraw();
    return;
  }
  const node = engine.node(selected)!;
  const proto = data.prototypes.find((p) => p.id === node.prototype)!;
  const own = proto.properties.filter((p) => p.scope !== "Prototype");
  const linked = new Set(data.links.filter((l) => l.to.instance === selected).map((l) => l.to.slot));
  // a box may have thousands of inputs: the panel lists the first ones
  const inputs = slotsFor(proto, node, data.links).filter((s) => s.direction === "input" && !linked.has(s.key)).slice(0, 64);
  const target = selected;
  stateBox = el("pre", {});
  open(
    el("h2", { textContent: proto.name }),
    ...own.map((p) => editor(p, node.propertyValues?.[p.key] ?? p.default, (v) => engine.edit(target, "propertyValues", p.key, v))),
    ...inputs.map((s) => {
      const area = el("textarea", { rows: 3, value: textOf(engine.inputs(target)[s.key]) });
      area.onchange = () => engine.edit(target, "slotValues", s.key, parsed(area.value));
      return field(`Input: ${s.label}`, area);
    }),
    stateBox,
  );
  showState();
  redraw();
}

const textOf = (v: unknown) => (v === undefined || v === null ? "" : typeof v === "string" ? v : JSON.stringify(v));
const parsed = (text: string): unknown => {
  try {
    return JSON.parse(text);
  } catch {
    return text;
  }
};

/** Run everything again, with what the visitor has just given. */
function restart() {
  allowed.clear();
  engine.stop();
  engine = new Engine(data, world_(), () => {
    redraw();
    showState();
  });
  engine.start();
}

filesButton.onclick = () => {
  selected = null;
  stateBox = null;
  const problem = el("p", { role: "alert" });
  const rows = [...files.wanted].sort().map((path) => {
    const pick = el("input", { type: "file" });
    pick.onchange = async () => {
      const file = pick.files?.[0];
      if (!file) return;
      if (file.size > MAX_FILE) {
        problem.textContent = `${file.name} is larger than 10 MB.`;
        return;
      }
      files.chosen.set(path, { name: file.name, data: new Uint8Array(await file.arrayBuffer()) });
      restart();
      filesButton.click();
    };
    const have = files.chosen.get(path);
    return field(have ? `${path} — using ${have.name}` : path, pick);
  });
  open(
    el("h2", { textContent: "Files" }),
    el("p", {
      textContent: rows.length
        ? "The objects ask for these files. Choose them from your computer; they stay in this page and are gone when you close it."
        : "No object has asked for a file.",
    }),
    ...rows,
    problem,
  );
  redraw();
};

const IDS = `firecanvas:clients:${data.id}`;
function readClients(): { google: string; microsoft: string; tenant: string } {
  const none = { google: "", microsoft: "", tenant: "" };
  try {
    return { ...none, ...JSON.parse(localStorage.getItem(IDS) ?? "{}") };
  } catch {
    return none;
  }
}
const clients = readClients();

accountsButton.onclick = () => {
  selected = null;
  stateBox = null;
  const why = mail.canSignIn();
  const problem = el("p", { role: "alert" });
  const google = el("input", { value: clients.google, placeholder: "….apps.googleusercontent.com" });
  const microsoft = el("input", { value: clients.microsoft, placeholder: "application (client) ID" });
  const tenant = el("input", { value: clients.tenant, placeholder: "common" });
  const keepIds = () => {
    Object.assign(clients, { google: google.value.trim(), microsoft: microsoft.value.trim(), tenant: tenant.value.trim() });
    try {
      localStorage.setItem(IDS, JSON.stringify(clients));
    } catch {
      /* kept while the page is open */
    }
  };
  const signedIn = (session: mail.Session) => {
    const old = sessions.findIndex((s) => s.provider === session.provider);
    if (old >= 0) sessions.splice(old, 1);
    sessions.push(session);
    restart();
    accountsButton.click();
  };
  const failed = (e: unknown) => (problem.textContent = String((e as Error).message ?? e));
  // Google's code is fetched first: its window must open straight from a click
  const googleButton = el("button", { type: "button", textContent: "Load Google sign-in", disabled: !!why });
  googleButton.onclick = () => {
    problem.textContent = "";
    keepIds();
    if (!clients.google) return failed(new Error("enter the Google client ID first"));
    if (googleButton.textContent === "Sign in with Google") return void mail.signInGoogle(clients.google).then(signedIn, failed);
    mail.loadGoogle().then(() => (googleButton.textContent = "Sign in with Google"), failed);
  };
  if ((window as { google?: unknown }).google) googleButton.textContent = "Sign in with Google";
  const microsoftButton = el("button", { type: "button", textContent: "Sign in with Microsoft", disabled: !!why });
  microsoftButton.onclick = () => {
    problem.textContent = "";
    keepIds();
    if (!clients.microsoft) return failed(new Error("enter the Microsoft client ID first"));
    const popup = window.open("", "fc-signin", "width=520,height=680");
    if (!popup) return failed(new Error("the browser blocked the sign-in window"));
    mail.signInMicrosoft(clients.microsoft, clients.tenant, popup).then(signedIn, failed);
  };
  open(
    el("h2", { textContent: "Accounts" }),
    el("p", { textContent: why || "Sign in with an app registration of your own. The sign-in is kept only while this page is open. The scripts of this app run in this page: use only a file you trust." }),
    ...sessions.map((s, i) =>
      el("p", {}, `Signed in: ${s.address} `, el("button", { type: "button", textContent: "Sign out", onclick: () => { sessions.splice(i, 1); restart(); accountsButton.click(); } })),
    ),
    el("h3", { textContent: "Google (Gmail)" }),
    el("p", { textContent: `In Google Cloud, make an OAuth client of type "Web application" with the authorised JavaScript origin ${why ? "of the address you open the app from" : location.origin}.` }),
    field("Client ID", google),
    googleButton,
    el("h3", { textContent: "Microsoft (Outlook, Exchange Online)" }),
    el("p", { textContent: `In Microsoft Entra, register an app with a "Single-page application" redirect URI: ${why ? "the address you open the app from" : mail.redirectAddress()}` }),
    field("Client ID", microsoft),
    field("Tenant", tenant),
    microsoftButton,
    problem,
  );
  redraw();
};

keysButton.onclick = () => {
  selected = null;
  stateBox = null;
  const ai = credentials.ai;
  const provider = el("select", {}, ...["anthropic", "openai", "openai-compatible"].map((v) => el("option", { value: v, textContent: v })));
  provider.value = ai.provider;
  const address = el("input", { value: ai.address, placeholder: "the provider's own" });
  const key = el("input", { type: "password", value: ai.key, autocomplete: "off" });
  const model = el("input", { value: ai.model, placeholder: "default (Claude)" });
  const names = Object.keys(credentials.keys);
  const apiName = el("input", { value: names[0] ?? "google-places" });
  const first = credentials.keys[apiName.value] ?? { host: "places.googleapis.com", header: "X-Goog-Api-Key", key: "" };
  const host = el("input", { value: first.host });
  const header = el("input", { value: first.header });
  const apiKey = el("input", { type: "password", value: first.key, autocomplete: "off" });
  const keep = el("input", { type: "checkbox", checked: remember });
  const save = el("button", { type: "button", textContent: "Save and run again" });
  save.onclick = () => {
    credentials = {
      ai: { provider: provider.value as Credentials["ai"]["provider"], address: address.value.trim(), key: key.value.trim(), model: model.value.trim() },
      keys: { ...credentials.keys, ...(apiKey.value && apiName.value ? { [apiName.value.trim()]: { host: host.value.trim(), header: header.value.trim(), key: apiKey.value.trim() } } : {}) },
    };
    remember = keep.checked;
    keepKeys();
    restart();
    select(null);
  };
  open(
    el("h2", { textContent: "Keys" }),
    el("p", { textContent: "Keys are typed here and are not part of this file. The scripts of this app run in this page: use only a file you trust." }),
    el("h3", { textContent: "AI" }),
    field("Provider", provider), field("Address", address), field("API key", key), field("Model", model),
    el("h3", { textContent: "Web service key" }),
    field("Name", apiName), field("Host", host), field("Header", header), field("Key", apiKey),
    field("Remember in this browser", keep),
    save,
  );
};

const reportSource = (): ReportSource => ({
  title: data.name,
  entities: data.entities,
  instances: data.instances,
  prototypes: data.prototypes,
  links: data.links,
  frames: frames(),
  values: (id) => ({ inputs: engine.inputs(id), outputs: engine.outputs(id) }),
  selected: [...picked.values()],
});

function download(format: Format) {
  const report = buildReport(reportSource(), format);
  const url = URL.createObjectURL(new Blob([report.data as BlobPart], { type: report.type }));
  const link = el("a", { href: url, download: `${data.name}-report.${report.extension}` });
  link.click();
  setTimeout(() => URL.revokeObjectURL(url), 10_000);
}

reportButton.onclick = () => {
  selected = null;
  stateBox = null;
  const problem = el("p", { role: "alert" });
  const button = (label: string, work: () => void | Promise<void>) =>
    el("button", {
      type: "button",
      textContent: label,
      onclick: async () => {
        problem.textContent = "";
        try {
          await work();
        } catch (e) {
          problem.textContent = String((e as Error).message ?? e);
        }
      },
    });
  open(
    el("h2", { textContent: "Report" }),
    el("p", {
      textContent: picked.size
        ? `The ${picked.size} selected, from top to bottom.`
        : "The whole drawing, branch by branch. Shift+click elements to report only those.",
    }),
    button("Save PDF", () => download("pdf")),
    button("Save PNG picture", () => download("png")),
    button("Save Markdown", () => download("md")),
    button("Print", () => printReport(reportSource())),
    ...(picked.size ? [button("Clear the selection", () => { picked.clear(); select(null); })] : []),
    problem,
  );
  redraw();
};

fitButton.onclick = fit;
window.addEventListener("resize", redraw);
// a window the sign-in came back to only hands the answer on
if (!mail.answerSignIn()) {
  engine.start();
  fit();
  // the first results change what there is to fit; pictures load meanwhile
  setTimeout(fit, 700);
  setTimeout(redraw, 2000);
}
