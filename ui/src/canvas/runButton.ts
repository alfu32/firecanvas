/**
 * Controls on boxes (#137, #138). One-shot actions get a momentary push
 * button: a prototype with a button property `run` (Run now, Send now, Make
 * report, Look now) shows it above the top-right corner of every placement,
 * and setting it writes the time of the press. Automatic and running modes (a
 * boolean property `running`, `enabled` or `auto`) get a latching toggle
 * switch beside it. A Push button box and a Switches box are operated on
 * their own bodies. Shared by the app canvas and the exported web app.
 */

import type { InstanceNode, PrototypeProperty, PrototypeSummary } from "../types";
import { countOf, letters, levelOf, seriesKey } from "./slots";

/** Side of the play button in screen pixels. */
export const RUN_SIZE = 16;
/** Below this zoom the button would only clutter the drawing. */
export const RUN_MIN_ZOOM = 0.3;

export interface RunButton {
  key: string;
  label: string;
}

const isButton = (p: PrototypeProperty) => p.kind === "button";

/** The run button a prototype offers on its boxes, if any. */
export function runButtonOf(properties: readonly PrototypeProperty[] | undefined): RunButton | null {
  const p = properties?.find((q) => q.key === "run" && isButton(q));
  return p ? { key: p.key, label: p.label } : null;
}

/** Whether the body of the box is itself a push button. */
export function isPushButton(properties: readonly PrototypeProperty[] | undefined): boolean {
  return !!properties?.some((q) => q.key === "press" && isButton(q));
}

export interface ScreenRect {
  x: number;
  y: number;
  w: number;
  h: number;
}

/** Where the play button sits: above the top-right corner of the box, in screen pixels. */
export function runButtonRect(box: { x: number; y: number; w: number }): ScreenRect {
  return { x: box.x + box.w - RUN_SIZE - 2, y: box.y - RUN_SIZE - 4, w: RUN_SIZE, h: RUN_SIZE };
}

export function inRect(r: ScreenRect, sx: number, sy: number): boolean {
  return sx >= r.x && sx <= r.x + r.w && sy >= r.y && sy <= r.y + r.h;
}

/** The value a press writes: the time in ms, always above the last press. */
export function pressValue(last: unknown, now = Date.now()): number {
  const n = typeof last === "number" && Number.isFinite(last) ? last : 0;
  return Math.max(now, n + 1);
}

/**
 * The push area of a push-button box in world units: the round button the
 * script draws, centred 8 units above the middle of the box.
 */
export function pushArea(box: { x: number; y: number; w: number; h: number }): { x: number; y: number; r: number } {
  return { x: box.x + box.w / 2, y: box.y + box.h / 2 - 8, r: Math.max(8, Math.min(box.w, box.h) * 0.32) + 5 };
}

export function inPushArea(box: { x: number; y: number; w: number; h: number }, wx: number, wy: number): boolean {
  const a = pushArea(box);
  return Math.hypot(wx - a.x, wy - a.y) <= a.r;
}

/** Draw the momentary push button: a round cap in its ring; `hot` under the pointer. */
export function drawRunButton(ctx: CanvasRenderingContext2D, r: ScreenRect, hot = false): void {
  const circle = (radius: number, fill: string) => {
    ctx.beginPath();
    ctx.arc(r.x + r.w / 2, r.y + r.h / 2, radius, 0, Math.PI * 2);
    ctx.fillStyle = fill;
    ctx.fill();
  };
  ctx.save();
  ctx.beginPath();
  ctx.roundRect(r.x, r.y, r.w, r.h, 4);
  ctx.fillStyle = hot ? "#1d4ed8" : "#2563eb";
  ctx.fill();
  circle(r.w * 0.36, "#ffffff");
  circle(r.w * 0.26, "#2563eb");
  circle(r.w * 0.17, "#ffffff");
  ctx.restore();
}

// ------------------------------------------------------------ latching toggle

const TOGGLE_KEYS = ["running", "enabled", "auto"];
export const TOGGLE_W = 28;

/** The automatic or running mode a prototype offers on its boxes, if any. */
export function toggleOf(properties: readonly PrototypeProperty[] | undefined): RunButton | null {
  const p = properties?.find((q) => TOGGLE_KEYS.includes(q.key) && q.kind === "boolean");
  return p ? { key: p.key, label: p.label } : null;
}

/** What the toggle shows: a fed input of the same name rules over the property. */
export function toggleState(property: unknown, input: unknown): { on: boolean; locked: boolean } {
  const level = levelOf(input);
  return level === null ? { on: !!property, locked: false } : { on: level, locked: true };
}

/** Left of the push button when there is one. */
export function toggleRect(box: { x: number; y: number; w: number }, besideButton: boolean): ScreenRect {
  const right = box.x + box.w - 2 - (besideButton ? RUN_SIZE + 4 : 0);
  return { x: right - TOGGLE_W, y: box.y - RUN_SIZE - 4, w: TOGGLE_W, h: RUN_SIZE };
}

export function drawToggle(ctx: CanvasRenderingContext2D, r: ScreenRect, state: { on: boolean; locked: boolean }): void {
  ctx.save();
  ctx.globalAlpha = state.locked ? 0.55 : 1;
  ctx.beginPath();
  ctx.roundRect(r.x, r.y, r.w, r.h, r.h / 2);
  ctx.fillStyle = state.on ? "#16a34a" : "#94a3b8";
  ctx.fill();
  ctx.beginPath();
  ctx.arc(state.on ? r.x + r.w - r.h / 2 : r.x + r.h / 2, r.y + r.h / 2, r.h / 2 - 2, 0, Math.PI * 2);
  ctx.fillStyle = "#ffffff";
  ctx.fill();
  ctx.restore();
}

// ------------------------------------------------------- controls on a body

export type BodyControl = { kind: "push" | "switch"; index: number };

type Box = { x: number; y: number; w: number; h: number };

const isSwitches = (proto: PrototypeSummary) => !!proto.slots?.some((s) => s.each && s.level);

/**
 * The button or switch of a box under a world point. Rows are level with the
 * ports, as the scripts draw them; one push button is the round one.
 */
export function bodyControlAt(
  proto: PrototypeSummary | undefined,
  node: InstanceNode | undefined,
  box: Box,
  wx: number,
  wy: number,
): BodyControl | null {
  if (!proto) return null;
  const kind = isPushButton(proto.properties) ? "push" : isSwitches(proto) ? "switch" : null;
  if (!kind) return null;
  const count = countOf(node?.propertyValues?.count ?? proto.properties?.find((p) => p.key === "count")?.default);
  if (kind === "push" && count === 1) return inPushArea(box, wx, wy) ? { kind, index: 0 } : null;
  // a push button has one more output ("held") than it has rows
  const gaps = count + (kind === "push" ? 2 : 1);
  const index = Math.round(((wy - box.y) / box.h) * gaps) - 1;
  if (index < 0 || index >= count) return null;
  const y = box.y + (box.h * (index + 1)) / gaps;
  const [from, to] = kind === "push" ? [9, 35] : [8, 46];
  return Math.abs(wy - y) <= (kind === "push" ? 13 : 10) && wx >= box.x + from && wx <= box.x + to ? { kind, index } : null;
}

/** The property a click on switch `index` writes; null while an input rules it. */
export function switchEdit(
  node: InstanceNode | undefined,
  proto: PrototypeSummary,
  index: number,
  inputs: Record<string, unknown> | undefined,
): { key: string; value: unknown } | null {
  if (levelOf(inputs?.[seriesKey("set_a", index + 1)]) !== null) return null;
  const name = letters(index + 1);
  const value = (key: string) => node?.propertyValues?.[key] ?? proto.properties?.find((p) => p.key === key)?.default;
  // the first four have a property each; the rest share a list
  if (index < 4) return { key: name, value: !value(name) };
  const on = String(value("more") ?? "").split(",").map((k) => k.trim().toLowerCase()).filter(Boolean);
  return { key: "more", value: (on.includes(name) ? on.filter((k) => k !== name) : [...on, name]).join(",") };
}
