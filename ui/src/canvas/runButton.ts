/**
 * Run buttons on boxes (#137). A prototype that declares a button property
 * `run` (Run now, Send now, Make report, Look now) gets a small play button
 * drawn above the top-right corner of every placement. It does
 * what the Properties button does: set the property to the time of the press.
 * Shared by the app canvas and the exported web app.
 */

import type { PrototypeProperty } from "@/types";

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

/** Draw the play button; `hot` while the pointer is over it. */
export function drawRunButton(ctx: CanvasRenderingContext2D, r: ScreenRect, hot = false): void {
  ctx.save();
  ctx.beginPath();
  ctx.roundRect(r.x, r.y, r.w, r.h, 4);
  ctx.fillStyle = hot ? "#1d4ed8" : "#2563eb";
  ctx.fill();
  ctx.fillStyle = "#ffffff";
  ctx.beginPath();
  ctx.moveTo(r.x + r.w * 0.38, r.y + r.h * 0.26);
  ctx.lineTo(r.x + r.w * 0.38, r.y + r.h * 0.74);
  ctx.lineTo(r.x + r.w * 0.76, r.y + r.h * 0.5);
  ctx.closePath();
  ctx.fill();
  ctx.restore();
}
