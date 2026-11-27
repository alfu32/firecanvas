//! `canvas` API — builders that RETURN Drawable nodes (D-010).
//!
//! Hooks never paint directly: `onCreate`/`onUpdate` return what they built
//! (`Drawable | Drawable[]`, `{ draw, ui }`, or `canvas.done()`), and the host
//! ships the returned frame as a `DrawListFrame` after structural diffing.
//! These builders are pure functions: each call constructs a node and returns
//! it; nothing accumulates and nothing renders until a hook returns.
//!
//! Shapes must match `crates/firecanvas-core/src/draw_list.rs` exactly
//! (serde `tag = "type"`, snake_case fields, `Rgba = [u8; 4]` arrays).
//! Option names and defaults keep v1 parity (legacy/firecanvas-script).

import { DONE, type DrawCmd, type Rgba } from "./protocol.ts";

// ---------------------------------------------------------------------------
// Color parsing (v1 parity): `#rrggbb`, `#rrggbbaa`, `rrggbb`, `rrggbbaa`,
// `[r,g,b(,a)]`, `{r,g,b,a}` → Rgba. `null`/`undefined`/unparseable → null.
// ---------------------------------------------------------------------------

export type ColorInput =
  | string
  | number[]
  | { r: number; g: number; b: number; a?: number }
  | null
  | undefined;

/** Parse a script-author color value into the wire `Rgba` form.
 *  Accepts `#rgb(a)`/`#rrggbb(aa)` shorthand, `rrggbb(aa)`, arrays and objects. */
export function parseColor(v: ColorInput): Rgba | null {
  if (v === undefined || v === null) return null;
  if (Array.isArray(v)) {
    const out: Rgba = [0, 0, 0, 255];
    for (let i = 0; i < Math.min(4, v.length); i++) {
      out[i] = clampByte(v[i]);
    }
    return out;
  }
  if (typeof v === "object") {
    return [
      clampByte((v as { r: number }).r),
      clampByte((v as { g: number }).g),
      clampByte((v as { b: number }).b),
      (v as { a?: number }).a !== undefined ? clampByte((v as { a: number }).a) : 255,
    ];
  }
  if (typeof v === "string") {
    const raw = v.trim().replace(/^#/, "");
    const hex = (s: string) => {
      const n = Number.parseInt(s, 16);
      return Number.isNaN(n) ? null : n;
    };
    // 3- (#rgb) and 4-digit (#rgba) shorthand: double each nibble.
    if (raw.length === 3 || raw.length === 4) {
      const doubled = raw
        .split("")
        .map((c) => c + c)
        .join("");
      return parseColor(doubled);
    }
    if (raw.length === 6) {
      const r = hex(raw.slice(0, 2));
      const g = hex(raw.slice(2, 4));
      const b = hex(raw.slice(4, 6));
      if (r === null || g === null || b === null) return null;
      return [r, g, b, 255];
    }
    if (raw.length === 8) {
      const r = hex(raw.slice(0, 2));
      const g = hex(raw.slice(2, 4));
      const b = hex(raw.slice(4, 6));
      const a = hex(raw.slice(6, 8));
      if (r === null || g === null || b === null || a === null) return null;
      return [r, g, b, a];
    }
    return null;
  }
  return null;
}

function clampByte(n: number): number {
  return Math.max(0, Math.min(255, Math.round(n))) & 0xff;
}

// ---------------------------------------------------------------------------
// Option bags (v1 parity names: `strokeWidth` camelCase on the script side,
// `stroke_width` snake_case on the wire).
// ---------------------------------------------------------------------------

export interface LineOpts {
  color?: ColorInput;
  width?: number;
}
export interface RectOpts {
  fill?: ColorInput;
  stroke?: ColorInput;
  strokeWidth?: number;
  radius?: number;
}
export interface CircleOpts {
  fill?: ColorInput;
  stroke?: ColorInput;
  strokeWidth?: number;
}
export interface PathOpts {
  color?: ColorInput;
  width?: number;
  close?: boolean;
  /** Fill for closed paths (D-017; core `DrawCmd::Path.fill`). */
  fill?: ColorInput;
}
export interface TextOpts {
  size?: number;
  color?: ColorInput;
  weight?: number;
  family?: string;
}

export type Point = [number, number] | { x: number; y: number };

/** Accept `[[x,y], ...]` or flat pair arguments (`path([a,b],[c,d])`). */
export function toPoints(values: Point[]): Array<[number, number]> {
  return values.map((p) =>
    Array.isArray(p) ? [p[0] as number, p[1] as number] : [(p as { x: number }).x, (p as { y: number }).y],
  );
}

function finite(n: number, fallback: number): number {
  return typeof n === "number" && Number.isFinite(n) ? n : fallback;
}

// ---------------------------------------------------------------------------
// Builders. Each returns a fresh, immutable DrawCmd (JSON-ready).
// ---------------------------------------------------------------------------

export const canvas = {
  /** Horizontal/vertical line segment. Default width 2. */
  line(x1: number, y1: number, x2: number, y2: number, opts: LineOpts = {}): DrawCmd {
    return {
      type: "line",
      x1, y1, x2, y2,
      color: parseColor(opts.color),
      width: finite(opts.width ?? 2, 2),
    };
  },

  /** Axis-aligned rectangle. Default: no stroke, radius 0. */
  rect(x: number, y: number, w: number, h: number, opts: RectOpts = {}): DrawCmd {
    return {
      type: "rect",
      x, y, w, h,
      fill: parseColor(opts.fill),
      stroke: parseColor(opts.stroke),
      stroke_width: finite(opts.strokeWidth ?? 0, 0),
      radius: finite(opts.radius ?? 0, 0),
    };
  },

  /** Circle at (cx, cy). Default: no stroke. */
  circle(cx: number, cy: number, r: number, opts: CircleOpts = {}): DrawCmd {
    return {
      type: "circle",
      cx, cy, r,
      fill: parseColor(opts.fill),
      stroke: parseColor(opts.stroke),
      stroke_width: finite(opts.strokeWidth ?? 0, 0),
    };
  },

  /** Polyline/polygon through points (relative to the entity anchor).
   *  `close: true` + `fill` renders a filled polygon (D-017). */
  path(points: Point[], opts: PathOpts = {}): DrawCmd {
    return {
      type: "path",
      points: toPoints(points),
      color: parseColor(opts.color),
      width: finite(opts.width ?? 2, 2),
      close: opts.close === true,
      fill: parseColor(opts.fill),
    };
  },

  /** Text at (x, y) baseline-left (v1 parity). Default size 14, weight 400. */
  text(x: number, y: number, content: string, opts: TextOpts = {}): DrawCmd {
    return {
      type: "text",
      x, y,
      content: String(content),
      size: finite(opts.size ?? 14, 14),
      color: parseColor(opts.color),
      weight: Math.round(finite(opts.weight ?? 400, 400)),
      family: opts.family ?? "",
    };
  },

  /**
   * "Clear" the draw surface (v1 parity): since hooks start from a fresh
   * surface and RETURN frames, an empty list is the cleared state — so
   * `canvas.clear()` returns an empty drawable list. `return canvas.clear()`
   * from a hook paints nothing (the previous frame is replaced by empty).
   */
  clear(): DrawCmd[] {
    return [];
  },

  /**
   * Explicit "nothing to draw this tick" (D-010). Returning `canvas.done()`
   * from a hook keeps the previous frame untouched — the host omits the draw
   * frame from the DrawListFrame message entirely (cheaper than an empty
   * frame, which would *erase* the surface).
   */
  done(): typeof DONE {
    return DONE;
  },

  /** Concatenate drawables comfortably: `return canvas.list(a, b, c)`. */
  list(...nodes: Array<DrawCmd | DrawCmd[]>): DrawCmd[] {
    return nodes.flat();
  },
} as const;

export type CanvasApi = typeof canvas;
