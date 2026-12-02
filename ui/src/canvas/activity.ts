/**
 * Activity indicator for boxes (objects) that wait on a long-running,
 * asynchronous operation. Three states, shared by the app canvas and the
 * exported web app:
 *   - started / waiting: a spinning ring at the box's top-right corner;
 *   - finished: a green check that fades out after `DONE_MS`;
 *   - quiet: nothing is drawn.
 */

export const DONE_MS = 1400;
/** A short operation shows nothing: the loader appears after this wait. */
export const SHOW_AFTER_MS = 200;

/** A pressed run button shows the ring at once, for at least this long. */
export const PRESS_MS = 600;

export type Activity = "busy" | "done" | "aborted" | "quiet";

/** Tracks when each id last stopped being busy, so "done" can fade out. */
export class ActivityTracker {
  private readonly busy = new Map<string, number>();
  private readonly finished = new Map<string, number>();
  private readonly pressed = new Map<string, number>();
  private readonly stopped = new Map<string, number>();
  private readonly abortCount = new Map<string, number>();

  /** The user stopped this id: no ring, no check, a quiet "aborted" mark. */
  abort(id: string, now = performance.now()): void {
    this.busy.delete(id);
    this.pressed.delete(id);
    this.finished.delete(id);
    this.stopped.set(id, now);
  }

  /** Feed the busy state and abort count of an id; a grown count is an abort. */
  feed(id: string, busy: boolean, aborted: number, now = performance.now()): void {
    const last = this.abortCount.get(id);
    this.abortCount.set(id, aborted);
    if (last !== undefined && aborted > last) this.abort(id, now);
    else this.set(id, busy, now);
  }

  /** The user just pressed a run button: show activity before the call starts. */
  press(id: string, now = performance.now()): void {
    this.pressed.set(id, now);
    this.finished.delete(id);
  }

  /** The press window of an id, closed into a "finished" mark when nothing took over. */
  private settle(id: string, now: number): boolean {
    const at = this.pressed.get(id);
    if (at === undefined) return false;
    if (now - at < PRESS_MS) return true;
    this.pressed.delete(id);
    if (!this.busy.has(id) && !this.finished.has(id)) this.finished.set(id, at + PRESS_MS);
    return false;
  }

  /** Feed the current busy state of one id (idempotent). */
  set(id: string, busy: boolean, now = performance.now()): void {
    if (busy) {
      if (!this.busy.has(id)) this.busy.set(id, now);
      this.finished.delete(id);
    } else {
      const since = this.busy.get(id);
      this.busy.delete(id);
      // only an operation that was visibly waiting gets a "finished" mark
      if (since !== undefined && now - since >= SHOW_AFTER_MS) this.finished.set(id, now);
    }
  }

  state(id: string, now = performance.now()): Activity {
    if (this.settle(id, now)) return "busy";
    const since = this.busy.get(id);
    const stoppedAt = this.stopped.get(id);
    if (since === undefined && stoppedAt !== undefined && now - stoppedAt < DONE_MS) return "aborted";
    if (since !== undefined) return now - since >= SHOW_AFTER_MS ? "busy" : "quiet";
    const at = this.finished.get(id);
    if (at !== undefined && now - at < DONE_MS) return "done";
    if (at !== undefined) this.finished.delete(id);
    return "quiet";
  }

  /** Whether something is spinning or fading, so the view must keep repainting. */
  animating(now = performance.now()): boolean {
    for (const id of [...this.pressed.keys()]) this.settle(id, now);
    if (this.busy.size > 0 || this.pressed.size > 0) return true;
    for (const at of this.stopped.values()) if (now - at < DONE_MS) return true;
    for (const at of this.finished.values()) if (now - at < DONE_MS) return true;
    return false;
  }

  /** Age of a finished id in 0..1 (for fading), or 0. */
  fade(id: string, now = performance.now()): number {
    const at = this.finished.get(id) ?? this.stopped.get(id);
    return at === undefined ? 0 : Math.min(1, (now - at) / DONE_MS);
  }
}

/**
 * Draw the indicator at the top-right corner of a screen-space box
 * (`x`,`y` = its top-left, `w` = width, all in pixels).
 */
export function drawActivityBadge(
  ctx: CanvasRenderingContext2D,
  box: { x: number; y: number; w: number },
  state: Activity,
  now: number,
  fade = 0,
): void {
  if (state === "quiet") return;
  const r = 7;
  const cx = box.x + box.w + r + 2;
  const cy = box.y - r - 2;
  ctx.save();
  ctx.lineCap = "round";
  if (state === "busy") {
    ctx.beginPath();
    ctx.arc(cx, cy, r, 0, Math.PI * 2);
    ctx.fillStyle = "#ffffff";
    ctx.fill();
    ctx.strokeStyle = "#cbd5e1";
    ctx.lineWidth = 2;
    ctx.stroke();
    const a = (now / 700) * Math.PI * 2;
    ctx.beginPath();
    ctx.arc(cx, cy, r, a, a + Math.PI * 1.1);
    ctx.strokeStyle = "#2563eb";
    ctx.stroke();
  } else if (state === "aborted") {
    ctx.globalAlpha = 1 - fade * fade;
    ctx.beginPath();
    ctx.arc(cx, cy, r, 0, Math.PI * 2);
    ctx.fillStyle = "#94a3b8";
    ctx.fill();
    ctx.fillStyle = "#ffffff";
    ctx.fillRect(cx - 2.6, cy - 2.6, 5.2, 5.2);
  } else {
    ctx.globalAlpha = 1 - fade * fade;
    ctx.beginPath();
    ctx.arc(cx, cy, r, 0, Math.PI * 2);
    ctx.fillStyle = "#16a34a";
    ctx.fill();
    ctx.strokeStyle = "#ffffff";
    ctx.lineWidth = 1.8;
    ctx.beginPath();
    ctx.moveTo(cx - 3.2, cy + 0.2);
    ctx.lineTo(cx - 0.8, cy + 2.6);
    ctx.lineTo(cx + 3.4, cy - 2.4);
    ctx.stroke();
  }
  ctx.restore();
}
