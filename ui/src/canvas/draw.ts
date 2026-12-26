/**
 * Canvas2D painting (M5.7 viewport + M5.9 selection visuals).
 *
 * Split out of `CanvasView.tsx` so gesture state stays separate from pixels.
 * Everything here is a pure function of (ctx, entities, camera, overlays).
 *
 * Selection visuals (DESIGN.md §4): contrast-aware accent outline (dashed,
 * animated), a contrasting casing + soft glow so it reads on **any** entity
 * fill and on the always-white canvas, corner + edge resize handles, rotate
 * handle, and a z-order badge. Accent colors are never derived from entity
 * styles — only *chosen between* based on the fill underneath.
 */

import { pathOf, tracePath } from "./path";
import type { DrawCmd, Entity } from "@/types";
import type { Cam, AnyHandle } from "./editing";
import { handleScreenPositions, worldToScreen } from "./editing";
import { lineEnds } from "./lineEnds";
import { entityLocalBounds } from "./instances";
import { entityCenter, rotateAround, entityPoints, type WorldPoint } from "./hittest";
import type { Curve } from "./ports";

/** The canvas surface is always white, whatever the app theme is. */
export const CANVAS_BG = "#ffffff";

/**
 * Selection accents (M5.9): dark-blue reads on white/light fills, light-blue
 * reads on dark fills. Choice is contrast-driven (`accentFor`), never
 * style-derived.
 */
export const ACCENT_DARK = "#1f6feb";
export const ACCENT_LIGHT = "#8ecbff";

export interface SelectionColors {
  /** Outline/handle color. */
  accent: string;
  /** Casing drawn behind the outline (guarantees contrast on both sides). */
  casing: string;
}

/** Simple 0–1 relative luminance of an RGBA color (null = white canvas). */
function luminance(c: [number, number, number, number] | null): number {
  if (!c) return 1;
  return (0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]) / 255;
}

/**
 * Contrast-aware accent: look at the dominant surface under the outline (the
 * entity fill, falling back to its stroke) plus the white canvas. Dark
 * surfaces get the light accent (with a dark casing); everything else gets
 * the dark accent (with a white casing).
 */
export function accentFor(e: Entity): SelectionColors {
  const lum = luminance(e.style.fill ?? e.style.stroke);
  return lum < 0.5
    ? { accent: ACCENT_LIGHT, casing: "#0d1117" }
    : { accent: ACCENT_DARK, casing: "#ffffff" };
}

function rgba(c: [number, number, number, number] | null, opacity: number): string | null {
  if (!c) return null;
  return `rgba(${c[0]},${c[1]},${c[2]},${(c[3] / 255) * opacity})`;
}

// --------------------------------------------------------------------- grid

export function drawGrid(
  ctx: CanvasRenderingContext2D,
  cam: Cam,
  w: number,
  h: number,
  /** When snap is on, the 25-unit snap grid is emphasized over the adaptive one. */
  snapGrid: number | null,
) {
  // adaptive nice step so gridlines stay ~24+ px apart
  const steps = [1, 2, 5, 10, 25, 50, 100, 250, 500, 1000, 2500, 5000, 10000];
  const step = steps.find((s) => s * cam.zoom >= 24) ?? 10000;
  const startX = Math.floor((0 / cam.zoom - cam.pan_x) / step) * step;
  const startY = Math.floor((0 / cam.zoom - cam.pan_y) / step) * step;
  const endX = w / cam.zoom - cam.pan_x;
  const endY = h / cam.zoom - cam.pan_y;

  ctx.lineWidth = 1;
  ctx.strokeStyle = "rgba(30,35,50,0.10)";
  ctx.beginPath();
  for (let x = startX; x <= endX; x += step) {
    const sx = Math.round((x + cam.pan_x) * cam.zoom) + 0.5;
    ctx.moveTo(sx, 0);
    ctx.lineTo(sx, h);
  }
  for (let y = startY; y <= endY; y += step) {
    const sy = Math.round((y + cam.pan_y) * cam.zoom) + 0.5;
    ctx.moveTo(0, sy);
    ctx.lineTo(w, sy);
  }
  ctx.stroke();

  // world origin axes slightly stronger
  ctx.strokeStyle = "rgba(40,70,150,0.30)";
  ctx.beginPath();
  const ox = (0 + cam.pan_x) * cam.zoom;
  const oy = (0 + cam.pan_y) * cam.zoom;
  if (ox >= 0 && ox <= w) {
    ctx.moveTo(ox + 0.5, 0);
    ctx.lineTo(ox + 0.5, h);
  }
  if (oy >= 0 && oy <= h) {
    ctx.moveTo(0, oy + 0.5);
    ctx.lineTo(w, oy + 0.5);
  }
  ctx.stroke();

  // emphasized snap grid (drawn only when the pitch is visible enough)
  if (snapGrid && snapGrid * cam.zoom >= 14) {
    ctx.strokeStyle = "rgba(31,111,235,0.14)";
    ctx.beginPath();
    const sx0 = Math.floor(startX / snapGrid) * snapGrid;
    const sy0 = Math.floor(startY / snapGrid) * snapGrid;
    for (let x = sx0; x <= endX; x += snapGrid) {
      const sx = Math.round((x + cam.pan_x) * cam.zoom) + 0.5;
      ctx.moveTo(sx, 0);
      ctx.lineTo(sx, h);
    }
    for (let y = sy0; y <= endY; y += snapGrid) {
      const sy = Math.round((y + cam.pan_y) * cam.zoom) + 0.5;
      ctx.moveTo(0, sy);
      ctx.lineTo(w, sy);
    }
    ctx.stroke();
  }
}

// ------------------------------------------------------------------ entity

/**
 * Viewport (CSS px) outside which simple entities are not painted. Set by the
 * canvas view around its paint, null otherwise (exports paint everything).
 */
let cullView: { w: number; h: number } | null = null;
export function setCullView(view: { w: number; h: number } | null) {
  cullView = view;
}

const CULLABLE = new Set(["Rect", "Ellipse", "Path", "Line", "Ink", "Table", "Image", "Screenshot", "Text"]);
// world bounds per entity object: independent of the camera, so computed once
const boundsCache = new WeakMap<Entity, [number, number, number, number]>();

/** Line count and longest line of a text, per entity object (the content does not change while the object lives). */
const textShape = new WeakMap<Entity, [number, number]>();

/**
 * Where a text can reach, in world units at this zoom: from its anchor, as wide and tall as its lines may run
 * (generous, so it is never culled while visible). The drawn font is never below 6 px (see drawEntity), so
 * at low zoom a text is larger than its font size says: measure with the floored size.
 */
function textBounds(e: Entity, zoom: number): [number, number, number, number] {
  let shape = textShape.get(e);
  if (!shape) {
    const lines = (e.text?.content ?? "").split("\n");
    shape = [lines.length, lines.reduce((n, line) => Math.max(n, line.length), 0)];
    textShape.set(e, shape);
  }
  const [lines, longest] = shape;
  const fs = e.style.font_size;
  const drawn = Math.max(fs, 6 / zoom);
  return [
    e.anchor.x,
    e.anchor.y,
    e.anchor.x + Math.max(e.size.width, longest * drawn * 1.5),
    e.anchor.y + Math.max(e.size.height, (lines - 1) * fs * 1.3 + drawn * 1.5),
  ];
}

/** True when a simple entity lies wholly outside the viewport. */
export function isCulled(e: Entity, cam: Cam): boolean {
  if (!cullView || !CULLABLE.has(e.kind)) return false;
  // text is drawn from its anchor and may run past its box; a rotated one turns about the box centre
  if (e.kind === "Text" && e.rotation_deg !== 0) return false;
  let b: [number, number, number, number] | undefined;
  if (e.kind === "Text") b = textBounds(e, cam.zoom); // depends on the zoom: not cached
  else {
    b = boundsCache.get(e);
    if (!b) {
      b = entityLocalBounds(e);
      boundsCache.set(e, b);
    }
  }
  // margin: stroke, arrow heads and line caps
  const m = 48 + e.style.stroke_width * cam.zoom;
  const x0 = (b[0] + cam.pan_x) * cam.zoom;
  const y0 = (b[1] + cam.pan_y) * cam.zoom;
  const x1 = (b[2] + cam.pan_x) * cam.zoom;
  const y1 = (b[3] + cam.pan_y) * cam.zoom;
  return x1 < -m || y1 < -m || x0 > cullView.w + m || y0 > cullView.h + m;
}

/** Rotation-aware entity painting (transform around the bounds center). */
export function drawEntity(ctx: CanvasRenderingContext2D, e: Entity, cam: Cam) {
  if (isCulled(e, cam)) return;
  ctx.save();
  ctx.globalAlpha = e.style.opacity;

  const S = (v: number) => v * cam.zoom; // world → screen scale
  const x = (e.anchor.x + cam.pan_x) * cam.zoom;
  const y = (e.anchor.y + cam.pan_y) * cam.zoom;
  const c = entityCenter(e);

  // rotate around the bounds center (matches hit-testing's inverse transform)
  if (e.rotation_deg !== 0) {
    const cs = worldToScreen(c, cam);
    ctx.translate(cs.x, cs.y);
    ctx.rotate((e.rotation_deg * Math.PI) / 180);
    ctx.translate(-cs.x, -cs.y);
  }

  const fill = rgba(e.style.fill, e.style.opacity);
  const stroke = rgba(e.style.stroke, e.style.opacity);
  if (stroke) {
    ctx.strokeStyle = stroke;
    ctx.lineWidth = Math.max(1, e.style.stroke_width * cam.zoom);
  }
  if (fill) ctx.fillStyle = fill;

  switch (e.kind) {
    case "Rect":
      ctx.beginPath();
      ctx.rect(x, y, S(e.size.width), S(e.size.height));
      if (fill) ctx.fill();
      if (stroke) ctx.stroke();
      break;
    case "Ellipse":
      ctx.beginPath();
      ctx.ellipse(x + S(e.size.width) / 2, y + S(e.size.height) / 2, S(e.size.width) / 2, S(e.size.height) / 2, 0, 0, Math.PI * 2);
      if (fill) ctx.fill();
      if (stroke) ctx.stroke();
      break;
    case "Path": {
      const path = pathOf(e);
      if (!path) break;
      ctx.beginPath();
      tracePath(ctx, path, ([px, py]) => [(px + cam.pan_x) * cam.zoom, (py + cam.pan_y) * cam.zoom]);
      if (fill && path.closed) ctx.fill();
      ctx.lineJoin = "round";
      ctx.lineCap = "round";
      if (stroke) ctx.stroke();
      break;
    }
    case "Line":
    case "Ink": {
      const pts = entityPoints(e);
      if (pts.length > 0) {
        ctx.beginPath();
        if (e.kind === "Ink" && pts.length > 2) {
          strokeSmoothPolyline(
            ctx,
            pts.map(([px, py]) => ({ x: (px + cam.pan_x) * cam.zoom, y: (py + cam.pan_y) * cam.zoom })),
          );
        } else {
          ctx.moveTo((pts[0][0] + cam.pan_x) * cam.zoom, (pts[0][1] + cam.pan_y) * cam.zoom);
          for (const [px, py] of pts.slice(1)) {
            ctx.lineTo((px + cam.pan_x) * cam.zoom, (py + cam.pan_y) * cam.zoom);
          }
        }
        ctx.lineJoin = "round";
        ctx.lineCap = "round";
        if (stroke) ctx.stroke();
      }
      break;
    }
    case "Text": {
      const content = e.text?.content ?? "";
      ctx.fillStyle = rgba(e.style.text_color, e.style.opacity) ?? stroke ?? "#1f2937";
      ctx.font = `${e.style.font_weight} ${Math.max(6, e.style.font_size * cam.zoom)}px ${e.style.font_family}, sans-serif`;
      ctx.textBaseline = "top";
      for (const [i, line] of content.split("\n").entries()) {
        ctx.fillText(line, x, y + i * e.style.font_size * cam.zoom * 1.3);
      }
      break;
    }
    case "Image":
    case "Screenshot":
      drawRaster(ctx, e, cam, x, y);
      break;
    case "Table": {
      if (fill) ctx.fillRect(x, y, S(e.size.width), S(e.size.height));
      if (stroke) {
        ctx.strokeRect(x, y, S(e.size.width), S(e.size.height));
        const data = e.data as { rows?: number; cols?: number } | null;
        const rows = data?.rows ?? 0;
        const cols = data?.cols ?? 0;
        if (rows > 0 && cols > 0) {
          ctx.beginPath();
          for (let r = 1; r < rows; r++) {
            const yy = Math.round(y + (S(e.size.height) * r) / rows) + 0.5;
            ctx.moveTo(x, yy);
            ctx.lineTo(x + S(e.size.width), yy);
          }
          for (let c2 = 1; c2 < cols; c2++) {
            const xx = Math.round(x + (S(e.size.width) * c2) / cols) + 0.5;
            ctx.moveTo(xx, y);
            ctx.lineTo(xx, y + S(e.size.height));
          }
          ctx.stroke();
        }
      }
      break;
    }
    default: {
      // Scripted / other: neutral placeholder box
      if (stroke) {
        ctx.setLineDash([4, 3]);
        ctx.strokeRect(x, y, S(e.size.width), S(e.size.height));
        ctx.setLineDash([]);
        ctx.fillStyle = stroke;
        ctx.font = "11px sans-serif";
        ctx.fillText(e.kind, x + 4, y + 14);
      }
    }
  }
  ctx.restore();
}

/** Quadratic midpoint smoothing — shared by ink rendering and live preview. */
export function strokeSmoothPolyline(ctx: CanvasRenderingContext2D, pts: { x: number; y: number }[]) {
  if (pts.length === 0) return;
  if (pts.length < 3) {
    ctx.moveTo(pts[0].x, pts[0].y);
    if (pts.length === 2) ctx.lineTo(pts[1].x, pts[1].y);
    return;
  }
  ctx.moveTo(pts[0].x, pts[0].y);
  for (let i = 1; i < pts.length - 1; i++) {
    const mx = (pts[i].x + pts[i + 1].x) / 2;
    const my = (pts[i].y + pts[i + 1].y) / 2;
    ctx.quadraticCurveTo(pts[i].x, pts[i].y, mx, my);
  }
  const last = pts[pts.length - 1];
  ctx.lineTo(last.x, last.y);
}

/** Raster cache for image/screenshot b64 payloads. */
const imageCache = new Map<string, HTMLImageElement>();

function drawRaster(ctx: CanvasRenderingContext2D, e: Entity, cam: Cam, x: number, y: number) {
  const b64 = (e.data as { b64?: string } | null)?.b64;
  if (!b64) {
    ctx.strokeStyle = "rgba(150,150,160,0.6)";
    ctx.setLineDash([4, 3]);
    ctx.strokeRect(x, y, e.size.width * cam.zoom, e.size.height * cam.zoom);
    ctx.setLineDash([]);
    return;
  }
  let img = imageCache.get(b64);
  if (!img) {
    img = new Image();
    img.src = `data:image/png;base64,${b64}`;
    imageCache.set(b64, img);
  }
  if (img.complete && img.naturalWidth > 0) {
    ctx.drawImage(img, x, y, e.size.width * cam.zoom, e.size.height * cam.zoom);
  }
}

// ------------------------------------------------- scripted drawables (M6.12)

/** Serde `Rgba` → CSS color string (alpha 0–255). */
function cmdColor(c: [number, number, number, number] | null): string | null {
  return c ? `rgba(${c[0]},${c[1]},${c[2]},${c[3] / 255})` : null;
}

/**
 * Paint a script frame (object-local coordinates) at a placement. The canvas
 * carries the placement, so rotation and scale apply to everything, text
 * included.
 */
export function drawPlacedCmds(
  ctx: CanvasRenderingContext2D,
  cmds: DrawCmd[],
  placement: { origin: [number, number]; axisU: [number, number]; axisV: [number, number] },
  cam: Cam,
) {
  const { origin, axisU, axisV } = placement;
  ctx.save();
  ctx.translate(cam.pan_x * cam.zoom, cam.pan_y * cam.zoom);
  ctx.scale(cam.zoom, cam.zoom);
  ctx.transform(axisU[0], axisU[1], axisV[0], axisV[1], origin[0], origin[1]);
  drawDrawCmds(ctx, cmds, { x: 0, y: 0 }, { pan_x: 0, pan_y: 0, zoom: 1 });
  ctx.restore();
}

/**
 * Paint a scripted entity's latest `DrawList` frame (M6.12): the commands are
 * in prototype-local coords, translated by the instance anchor + camera
 * (world = local + anchor; screen = (world + pan) * zoom).
 */
export function drawDrawCmds(
  ctx: CanvasRenderingContext2D,
  cmds: DrawCmd[],
  anchor: { x: number; y: number },
  cam: Cam,
) {
  const X = (v: number) => (v + anchor.x + cam.pan_x) * cam.zoom;
  const Y = (v: number) => (v + anchor.y + cam.pan_y) * cam.zoom;
  const S = (v: number) => v * cam.zoom;

  for (const cmd of cmds) {
    ctx.save();
    switch (cmd.type) {
      case "line": {
        const color = cmdColor(cmd.color);
        if (!color) break;
        ctx.strokeStyle = color;
        ctx.lineWidth = Math.max(0.5, S(cmd.width));
        ctx.lineCap = "round";
        ctx.beginPath();
        ctx.moveTo(X(cmd.x1), Y(cmd.y1));
        ctx.lineTo(X(cmd.x2), Y(cmd.y2));
        ctx.stroke();
        break;
      }
      case "rect": {
        const fill = cmdColor(cmd.fill);
        const stroke = cmdColor(cmd.stroke);
        const x = X(cmd.x);
        const y = Y(cmd.y);
        const w = S(cmd.w);
        const h = S(cmd.h);
        if (cmd.radius > 0) {
          ctx.beginPath();
          ctx.roundRect(x, y, w, h, S(cmd.radius));
          if (fill) {
            ctx.fillStyle = fill;
            ctx.fill();
          }
          if (stroke) {
            ctx.strokeStyle = stroke;
            ctx.lineWidth = Math.max(0.5, S(cmd.stroke_width));
            ctx.stroke();
          }
        } else {
          if (fill) {
            ctx.fillStyle = fill;
            ctx.fillRect(x, y, w, h);
          }
          if (stroke) {
            ctx.strokeStyle = stroke;
            ctx.lineWidth = Math.max(0.5, S(cmd.stroke_width));
            ctx.strokeRect(x, y, w, h);
          }
        }
        break;
      }
      case "circle": {
        const fill = cmdColor(cmd.fill);
        const stroke = cmdColor(cmd.stroke);
        ctx.beginPath();
        ctx.arc(X(cmd.cx), Y(cmd.cy), Math.max(0.25, S(cmd.r)), 0, Math.PI * 2);
        if (fill) {
          ctx.fillStyle = fill;
          ctx.fill();
        }
        if (stroke) {
          ctx.strokeStyle = stroke;
          ctx.lineWidth = Math.max(0.5, S(cmd.stroke_width));
          ctx.stroke();
        }
        break;
      }
      case "path": {
        // D-017: closed paths may carry a fill (pie slices, area charts).
        const color = cmdColor(cmd.color);
        const fill = cmdColor(cmd.fill ?? null);
        if (!color && !fill) break;
        const pts = cmd.points.map(([px, py]) => ({ x: X(px), y: Y(py) }));
        if (pts.length < 2) break;
        ctx.beginPath();
        ctx.moveTo(pts[0].x, pts[0].y);
        for (const p of pts.slice(1)) ctx.lineTo(p.x, p.y);
        if (cmd.close) ctx.closePath();
        if (fill) {
          ctx.fillStyle = fill;
          ctx.fill();
        }
        if (color) {
          ctx.strokeStyle = color;
          ctx.lineWidth = Math.max(0.5, S(cmd.width));
          ctx.lineJoin = "round";
          ctx.lineCap = "round";
          ctx.stroke();
        }
        break;
      }
      case "text": {
        const color = cmdColor(cmd.color) ?? "#1f2937";
        ctx.fillStyle = color;
        // an empty family would make the whole font string invalid (and the
        // canvas silently keep the previous font)
        const family = cmd.family ? `${cmd.family}, sans-serif` : "sans-serif";
        ctx.font = `${cmd.weight} ${Math.max(6, S(cmd.size))}px ${family}`;
        // PROTOCOL: text (x, y) is baseline-left
        ctx.textBaseline = "alphabetic";
        for (const [i, line] of cmd.content.split("\n").entries()) {
          ctx.fillText(line, X(cmd.x), Y(cmd.y) + i * S(cmd.size) * 1.3);
        }
        break;
      }
    }
    ctx.restore();
  }
}

/**
 * Script error badge (M6.9, canvas side): a small red marker at the bounds'
 * top-right corner of a scripted entity whose host reported an error. The
 * full message lives in the inspector's script panel.
 */
export function drawScriptErrorBadge(ctx: CanvasRenderingContext2D, e: Pick<Entity, "anchor" | "size">, cam: Cam) {
  const s = worldToScreen({ x: e.anchor.x + e.size.width, y: e.anchor.y }, cam);
  const r = 7;
  ctx.save();
  ctx.beginPath();
  ctx.arc(s.x + r + 2, s.y - r - 2, r, 0, Math.PI * 2);
  ctx.fillStyle = "#dc2626";
  ctx.fill();
  ctx.strokeStyle = "#ffffff";
  ctx.lineWidth = 1.5;
  ctx.stroke();
  // exclamation mark
  ctx.strokeStyle = "#ffffff";
  ctx.lineWidth = 1.6;
  ctx.lineCap = "round";
  ctx.beginPath();
  ctx.moveTo(s.x + r + 2, s.y - r - 4.2);
  ctx.lineTo(s.x + r + 2, s.y - r - 0.6);
  ctx.moveTo(s.x + r + 2, s.y - r + 1.6);
  ctx.stroke();
  ctx.restore();
}

// ------------------------------------------------------------- hotspots (M14)

export interface HotspotHandle {
  key: string;
  label: string;
  mode: string;
  /** Prototype-local point (reference or resolved current). */
  point: WorldPoint;
  /** The hotspot's reference point, in the same coordinates as `point`. */
  reference?: WorldPoint;
  /**
   * M16 (§5.4): handle glyph + RGBA color from the HotspotDef. Absent ⇒
   * the M14 fallbacks below (instance = circle pin, prototype = diamond).
   */
  shape?: string;
  color?: [number, number, number, number];
}

/**
 * Hotspot handle glyph paths (M16 §5.4, D-025): TriangleUp / Square /
 * Circle / Diamond / TriangleDown, centered on (x, y), nominal radius r.
 * Unknown shape strings fall back to `fallback`.
 */
function hotspotShapePath(
  ctx: CanvasRenderingContext2D,
  shape: string | undefined,
  x: number,
  y: number,
  r: number,
  fallback: "circle" | "diamond",
): void {
  ctx.beginPath();
  // §5.4 wire tags are camelCase ("triangleUp"); match case-insensitively
  // (M14 payloads carried PascalCase variants).
  switch (shape?.toLowerCase()) {
    case "triangleup":
      ctx.moveTo(x, y - r);
      ctx.lineTo(x + r, y + r * 0.85);
      ctx.lineTo(x - r, y + r * 0.85);
      ctx.closePath();
      return;
    case "triangledown":
      ctx.moveTo(x - r, y - r * 0.85);
      ctx.lineTo(x + r, y - r * 0.85);
      ctx.lineTo(x, y + r);
      ctx.closePath();
      return;
    case "square":
      ctx.rect(x - r * 0.9, y - r * 0.9, r * 1.8, r * 1.8);
      return;
    case "circle":
      ctx.arc(x, y, r, 0, Math.PI * 2);
      return;
    case "diamond":
      ctx.moveTo(x, y - r);
      ctx.lineTo(x + r, y);
      ctx.lineTo(x, y + r);
      ctx.lineTo(x - r, y);
      ctx.closePath();
      return;
    default:
      // no def (M14 payload) → preserve the M14 look
      if (fallback === "circle") ctx.arc(x, y, r, 0, Math.PI * 2);
      else {
        ctx.moveTo(x, y - r);
        ctx.lineTo(x + r, y);
        ctx.lineTo(x, y + r);
        ctx.lineTo(x - r, y);
        ctx.closePath();
      }
  }
}

/** RGBA 0–255 → css color (null-safe). */
function rgbaCss(c: [number, number, number, number] | undefined): string | null {
  return c ? `rgba(${c[0]},${c[1]},${c[2]},${c[3] / 255})` : null;
}

/**
 * Hotspot handle visuals (M14.7 / M16 §5.4): instance-mode current points are
 * live handles (draggable); prototype-mode points render shared/locked.
 * With M16 `HotspotDef` fields present, the glyph comes from `hs.shape` and
 * the fill from `hs.color` (RGBA 0–255); without them the M14 look is kept:
 * instance = accent/gray circle pin, prototype = gray diamond + white ring,
 * never draggable on canvas (DESIGN §5.3).
 */
export function drawHotspotHandle(
  ctx: CanvasRenderingContext2D,
  hs: HotspotHandle,
  anchor: { x: number; y: number },
  cam: Cam,
  opts: { active?: boolean } = {},
) {
  const s = worldToScreen({ x: anchor.x + hs.point.x, y: anchor.y + hs.point.y }, cam);
  const instance = hs.mode !== "Prototype";
  const fill = rgbaCss(hs.color) ?? (instance ? (opts.active ? ACCENT_DARK : "#94a3b8") : "#64748b");
  ctx.save();
  if (hs.reference) {
    const r = worldToScreen({ x: anchor.x + hs.reference.x, y: anchor.y + hs.reference.y }, cam);
    drawReferencePoint(ctx, r, s, fill);
  }
  hotspotShapePath(ctx, hs.shape, s.x, s.y, 6, instance ? "circle" : "diamond");
  ctx.fillStyle = fill;
  ctx.fill();
  ctx.strokeStyle = "#ffffff";
  ctx.lineWidth = 1.5;
  ctx.stroke();
  if (opts.active) {
    ctx.shadowColor = ACCENT_DARK;
    ctx.shadowBlur = 6;
    ctx.stroke();
  }
  if (hs.label) {
    ctx.font = "10px ui-monospace, monospace";
    ctx.fillStyle = "#334155";
    ctx.textBaseline = "top";
    ctx.fillText(hs.label, s.x + 8, s.y + 4);
  }
  ctx.restore();
}

/**
 * A hotspot's reference point: a ring with cross hairs, tied to the handle by
 * a dashed line. It stays visible around a handle that sits on it.
 */
function drawReferencePoint(
  ctx: CanvasRenderingContext2D,
  r: { x: number; y: number },
  handle: { x: number; y: number },
  color: string,
) {
  const marker = () => {
    ctx.beginPath();
    ctx.arc(r.x, r.y, 9, 0, Math.PI * 2);
    for (const [dx, dy] of [[1, 0], [-1, 0], [0, 1], [0, -1]]) {
      ctx.moveTo(r.x + dx * 6, r.y + dy * 6);
      ctx.lineTo(r.x + dx * 13, r.y + dy * 13);
    }
  };
  ctx.save();
  if (Math.hypot(handle.x - r.x, handle.y - r.y) > 9) {
    ctx.setLineDash([4, 3]);
    ctx.strokeStyle = "#334155";
    ctx.lineWidth = 1;
    ctx.beginPath();
    ctx.moveTo(r.x, r.y);
    ctx.lineTo(handle.x, handle.y);
    ctx.stroke();
    ctx.setLineDash([]);
  }
  // white casing keeps it readable on any fill
  marker();
  ctx.strokeStyle = "#ffffff";
  ctx.lineWidth = 3.5;
  ctx.stroke();
  ctx.strokeStyle = color;
  ctx.lineWidth = 1.5;
  ctx.stroke();
  ctx.restore();
}

// --------------------------------------------------------- selection visuals

export interface SelectionOverlayOptions {
  dashPhase: number;
  /** 1-based z-order (index in the document entity array). */
  zIndex: number;
  /** Draw resize + rotate handles (single selection only). */
  handles: boolean;
  /** While rotating: live angle to display in the badge. */
  rotateDeg?: number | null;
}

/**
 * Full selection overlay (M5.9): casing + accent dashed outline with a soft
 * glow, corner + edge handles, rotate handle on a stem above the top edge,
 * and a z-order badge. All geometry is rotation-aware.
 */
export function drawSelectionOverlay(ctx: CanvasRenderingContext2D, e: Entity, cam: Cam, opts: SelectionOverlayOptions) {
  const { accent, casing } = accentFor(e);
  const c = entityCenter(e);

  // outline path through the rotated corners
  const corners = ([
    [-e.size.width / 2, -e.size.height / 2],
    [e.size.width / 2, -e.size.height / 2],
    [e.size.width / 2, e.size.height / 2],
    [-e.size.width / 2, e.size.height / 2],
  ] as const).map(([lx, ly]) => {
    const w = rotateAround({ x: c.x + lx, y: c.y + ly }, c, e.rotation_deg);
    return worldToScreen(w, cam);
  });

  // a line is highlighted along itself, anything else around its box
  const ends = lineEnds(e)?.map(([x, y]) => worldToScreen({ x, y }, cam));
  const outline = ends ?? corners;

  ctx.save();
  ctx.beginPath();
  ctx.moveTo(outline[0].x, outline[0].y);
  for (const p of outline.slice(1)) ctx.lineTo(p.x, p.y);
  if (!ends) ctx.closePath();

  // soft glow so the outline lifts off any fill / the white canvas
  ctx.shadowColor = accent;
  ctx.shadowBlur = 6;
  // casing pass: 3.5px contrasting underlay guarantees both-side visibility
  ctx.strokeStyle = casing;
  ctx.lineWidth = 3.5;
  ctx.setLineDash([]);
  ctx.stroke();
  ctx.shadowBlur = 0;
  // accent pass: animated dash
  ctx.strokeStyle = accent;
  ctx.lineWidth = 1.75;
  ctx.setLineDash([5, 4]);
  ctx.lineDashOffset = -opts.dashPhase;
  ctx.stroke();
  ctx.setLineDash([]);

  if (opts.handles && ends) {
    for (const p of ends) drawEndHandle(ctx, p.x, p.y, accent, casing);
  } else if (opts.handles) {
    const handles = handleScreenPositions(e, cam);
    // stem from the top edge to the rotate handle
    const rotate = handles.find((h) => h.id === "rotate");
    const top = worldToScreen(rotateAround({ x: c.x, y: c.y - e.size.height / 2 }, c, e.rotation_deg), cam);
    if (rotate) {
      ctx.strokeStyle = casing;
      ctx.lineWidth = 3;
      ctx.beginPath();
      ctx.moveTo(top.x, top.y);
      ctx.lineTo(rotate.x, rotate.y);
      ctx.stroke();
      ctx.strokeStyle = accent;
      ctx.lineWidth = 1.5;
      ctx.stroke();
    }
    for (const h of handles) {
      if (h.id === "rotate") {
        // rotate handle: filled circle + white ring
        ctx.beginPath();
        ctx.arc(h.x, h.y, 5, 0, Math.PI * 2);
        ctx.fillStyle = accent;
        ctx.shadowColor = accent;
        ctx.shadowBlur = 5;
        ctx.fill();
        ctx.shadowBlur = 0;
        ctx.strokeStyle = casing;
        ctx.lineWidth = 1.5;
        ctx.stroke();
      } else {
        drawHandleBox(ctx, h.x, h.y, accent, casing);
      }
    }
  }

  // z-order badge (+ live rotation angle while rotating)
  const label = opts.rotateDeg != null ? `${Math.round(opts.rotateDeg)}°` : `z${opts.zIndex}`;
  const tl = outline[0];
  ctx.font = "10px ui-monospace, monospace";
  const tw = ctx.measureText(label).width;
  ctx.fillStyle = casing;
  ctx.beginPath();
  ctx.roundRect(tl.x - 2, tl.y - 18, tw + 8, 14, 3);
  ctx.fill();
  ctx.fillStyle = accent;
  ctx.textBaseline = "middle";
  ctx.fillText(label, tl.x + 2, tl.y - 11);
  ctx.restore();
}

/** A round handle on an end of a line. */
function drawEndHandle(ctx: CanvasRenderingContext2D, x: number, y: number, accent: string, casing: string) {
  ctx.save();
  ctx.beginPath();
  ctx.arc(x, y, 5.5, 0, Math.PI * 2);
  ctx.fillStyle = accent;
  ctx.shadowColor = accent;
  ctx.shadowBlur = 4;
  ctx.fill();
  ctx.shadowBlur = 0;
  ctx.strokeStyle = casing;
  ctx.lineWidth = 1.5;
  ctx.stroke();
  ctx.restore();
}

/** White/accent square handle with glow (corners slightly larger than edges). */
function drawHandleBox(ctx: CanvasRenderingContext2D, x: number, y: number, accent: string, casing: string) {
  const s = 7;
  ctx.save();
  ctx.shadowColor = accent;
  ctx.shadowBlur = 4;
  ctx.fillStyle = accent;
  ctx.fillRect(x - s / 2, y - s / 2, s, s);
  ctx.shadowBlur = 0;
  ctx.strokeStyle = casing;
  ctx.lineWidth = 1;
  ctx.strokeRect(x - s / 2 + 0.5, y - s / 2 + 0.5, s - 1, s - 1);
  ctx.restore();
}

// -------------------------------------------------------- gesture previews

/** Marquee (window selection) rectangle, world coords → accent overlay. */
export function drawMarquee(
  ctx: CanvasRenderingContext2D,
  rect: { x: number; y: number; w: number; h: number },
  cam: Cam,
  dashPhase: number,
  /** Right-to-left (crossing) windows are dashed, left-to-right ones solid. */
  crossing: boolean,
) {
  const x = (rect.x + cam.pan_x) * cam.zoom;
  const y = (rect.y + cam.pan_y) * cam.zoom;
  ctx.save();
  ctx.fillStyle = crossing ? "rgba(22,163,74,0.08)" : "rgba(31,111,235,0.08)";
  ctx.fillRect(x, y, rect.w * cam.zoom, rect.h * cam.zoom);
  ctx.strokeStyle = crossing ? "#16a34a" : ACCENT_DARK;
  ctx.lineWidth = 1;
  if (crossing) {
    ctx.setLineDash([6, 4]);
    ctx.lineDashOffset = -dashPhase;
  }
  ctx.strokeRect(x, y, rect.w * cam.zoom, rect.h * cam.zoom);
  ctx.restore();
}

/** Live creation preview: dashed accent shape from press → current point. */
export function drawCreationPreview(
  ctx: CanvasRenderingContext2D,
  draft: { start: WorldPoint; current: WorldPoint; points?: [number, number][] },
  tool: string,
  cam: Cam,
  dashPhase: number,
) {
  const s = draft.start;
  const c = draft.current;
  const X = (v: number) => (v + cam.pan_x) * cam.zoom;
  const Y = (v: number) => (v + cam.pan_y) * cam.zoom;

  ctx.save();
  ctx.strokeStyle = ACCENT_DARK;
  ctx.lineWidth = 1.5;
  ctx.setLineDash([5, 4]);
  ctx.lineDashOffset = -dashPhase;
  ctx.lineJoin = "round";
  ctx.lineCap = "round";

  if (tool === "line") {
    ctx.beginPath();
    ctx.moveTo(X(s.x), Y(s.y));
    ctx.lineTo(X(c.x), Y(c.y));
    ctx.stroke();
    drawEndpointDots(ctx, [s, c], cam);
  } else if (tool === "ink") {
    // real captured pointer path, smoothed (same curve as the committed stroke)
    const pts = (draft.points ?? []).map(([px, py]) => ({ x: X(px), y: Y(py) }));
    if (pts.length > 0) {
      ctx.beginPath();
      strokeSmoothPolyline(ctx, pts);
      ctx.stroke();
      if (pts.length < 3) drawEndpointDots(ctx, [s, c], cam);
    }
  } else {
    const x = X(Math.min(s.x, c.x));
    const y = Y(Math.min(s.y, c.y));
    const w = Math.abs(c.x - s.x) * cam.zoom;
    const h = Math.abs(c.y - s.y) * cam.zoom;
    if (tool === "ellipse") {
      ctx.beginPath();
      ctx.ellipse(x + w / 2, y + h / 2, w / 2, h / 2, 0, 0, Math.PI * 2);
      ctx.stroke();
    } else {
      ctx.strokeRect(x, y, w, h);
    }
  }
  ctx.restore();
}

function drawEndpointDots(ctx: CanvasRenderingContext2D, pts: WorldPoint[], cam: Cam) {
  ctx.setLineDash([]);
  for (const p of pts) {
    const s = worldToScreen(p, cam);
    ctx.beginPath();
    ctx.arc(s.x, s.y, 3, 0, Math.PI * 2);
    ctx.fillStyle = ACCENT_DARK;
    ctx.fill();
  }
}

// --------------------------------------------------- insert placement (M16)

/** Dashed-accent wireframe color as RGBA (fill is stripped below). */
const INSERT_WIRE: [number, number, number, number] = [31, 111, 235, 255];

/**
 * Insert-placement preview (M16 §5.4 / TASKS 16.4): draws the chosen
 * prototype's base drawing as a dashed-accent WIREFRAME translated so the
 * instance origin sits on `origin` (identity/uniform-scale transform —
 * rotation/scale editing comes with 16.5). Entities render stroke-only so
 * the preview reads as a ghost, not a committed placement.
 */
export function drawInsertPreview(
  ctx: CanvasRenderingContext2D,
  drawing: Entity[],
  origin: WorldPoint,
  cam: Cam,
  dashPhase: number,
) {
  ctx.save();
  for (const e of drawing) {
    const ghost: Entity = {
      ...e,
      anchor: { x: origin.x + e.anchor.x, y: origin.y + e.anchor.y },
      style: { ...e.style, fill: null, stroke: INSERT_WIRE, stroke_width: 1.5, opacity: 1 },
    };
    drawEntity(ctx, ghost, cam);
  }

  // dashed bounding box of the drawing bounds (when any entity has one)
  let minX = Infinity, minY = Infinity, maxX = -Infinity, maxY = -Infinity;
  for (const e of drawing) {
    minX = Math.min(minX, origin.x + e.anchor.x, origin.x + e.anchor.x + e.size.width);
    minY = Math.min(minY, origin.y + e.anchor.y, origin.y + e.anchor.y + e.size.height);
    maxX = Math.max(maxX, origin.x + e.anchor.x, origin.x + e.anchor.x + e.size.width);
    maxY = Math.max(maxY, origin.y + e.anchor.y, origin.y + e.anchor.y + e.size.height);
  }
  if (Number.isFinite(minX) && maxX > minX && maxY > minY) {
    ctx.strokeStyle = ACCENT_DARK;
    ctx.lineWidth = 1;
    ctx.setLineDash([4, 3]);
    ctx.lineDashOffset = -dashPhase;
    ctx.strokeRect(
      (minX + cam.pan_x) * cam.zoom,
      (minY + cam.pan_y) * cam.zoom,
      (maxX - minX) * cam.zoom,
      (maxY - minY) * cam.zoom,
    );
    ctx.setLineDash([]);
  }

  // origin cross: the point that will commit
  const s = worldToScreen(origin, cam);
  ctx.strokeStyle = ACCENT_DARK;
  ctx.lineWidth = 1.5;
  ctx.beginPath();
  ctx.moveTo(s.x - 6, s.y);
  ctx.lineTo(s.x + 6, s.y);
  ctx.moveTo(s.x, s.y - 6);
  ctx.lineTo(s.x, s.y + 6);
  ctx.stroke();
  ctx.restore();
}

// ---------------------------------------------------- instance overlays (M16)

/**
 * Instance selection overlay (M16 §5.4, TASKS 16.5): dashed accent bbox
 * around the occurrence's resolved bounds + an `#id protoName` badge. The
 * hotspot handles (operator shapes/colors) are drawn separately by
 * `drawHotspotHandle` (anchor {0,0} + world point).
 */
export function drawInstanceOverlay(
  ctx: CanvasRenderingContext2D,
  bbox: { x: number; y: number; w: number; h: number },
  label: string,
  cam: Cam,
  dashPhase: number,
) {
  const x = (bbox.x + cam.pan_x) * cam.zoom;
  const y = (bbox.y + cam.pan_y) * cam.zoom;
  const w = bbox.w * cam.zoom;
  const h = bbox.h * cam.zoom;
  ctx.save();
  // casing + accent dashed outline (same contrast pair as entity selection)
  ctx.strokeStyle = "#ffffff";
  ctx.lineWidth = 3.5;
  ctx.strokeRect(x, y, w, h);
  ctx.strokeStyle = ACCENT_DARK;
  ctx.lineWidth = 1.75;
  ctx.setLineDash([5, 4]);
  ctx.lineDashOffset = -dashPhase;
  ctx.strokeRect(x, y, w, h);
  ctx.setLineDash([]);

  if (label) {
    ctx.font = "10px ui-monospace, monospace";
    const tw = ctx.measureText(label).width;
    ctx.fillStyle = "#ffffff";
    ctx.beginPath();
    ctx.roundRect(x - 2, y - 18, tw + 8, 14, 3);
    ctx.fill();
    ctx.fillStyle = ACCENT_DARK;
    ctx.textBaseline = "middle";
    ctx.fillText(label, x + 2, y - 11);
  }
  ctx.restore();
}

/** Convenience re-export for consumers that need the handle type at call sites. */
export type { AnyHandle };

// ------------------------------------------------------------ slots and links

/** A link from an output to an input (also the preview while dragging one). */
export function drawLink(
  ctx: CanvasRenderingContext2D,
  curve: Curve,
  cam: Cam,
  opts: { highlight?: boolean; preview?: boolean; selected?: boolean } = {},
) {
  const [a, b, c, d] = curve.map(([x, y]) => worldToScreen({ x, y }, cam));
  ctx.save();
  ctx.strokeStyle = opts.highlight ? ACCENT_DARK : "#7c3aed";
  ctx.lineWidth = opts.selected ? 3.5 : opts.highlight ? 2.5 : 1.75;
  if (opts.preview) ctx.setLineDash([5, 4]);
  ctx.beginPath();
  ctx.moveTo(a.x, a.y);
  ctx.bezierCurveTo(b.x, b.y, c.x, c.y, d.x, d.y);
  ctx.stroke();
  ctx.restore();
}

/** A slot port: hollow for inputs, filled for outputs; square when shared. */
export function drawPort(
  ctx: CanvasRenderingContext2D,
  port: { x: number; y: number; direction: "input" | "output"; shared: boolean },
  cam: Cam,
  opts: { label?: string; highlight?: boolean } = {},
) {
  const s = worldToScreen(port, cam);
  const r = opts.highlight ? 6.5 : 4.5;
  ctx.save();
  ctx.beginPath();
  if (port.shared) ctx.rect(s.x - r, s.y - r, r * 2, r * 2);
  else ctx.arc(s.x, s.y, r, 0, Math.PI * 2);
  ctx.fillStyle = port.direction === "output" ? "#7c3aed" : "#ffffff";
  ctx.fill();
  ctx.strokeStyle = opts.highlight ? ACCENT_DARK : "#7c3aed";
  ctx.lineWidth = 1.5;
  ctx.stroke();
  if (opts.label) {
    const input = port.direction === "input";
    ctx.font = "10px ui-monospace, monospace";
    ctx.textBaseline = "middle";
    ctx.textAlign = input ? "right" : "left";
    const x = s.x + (input ? -r - 4 : r + 4);
    const width = ctx.measureText(opts.label).width;
    ctx.fillStyle = "rgba(255,255,255,0.88)";
    ctx.fillRect(input ? x - width - 2 : x - 2, s.y - 7, width + 4, 14);
    ctx.fillStyle = "#4c1d95";
    ctx.fillText(opts.label, x, s.y);
  }
  ctx.restore();
}

/** The resize squares and the rotate knob of a selected object. */
export function drawBoxHandles(ctx: CanvasRenderingContext2D, e: Entity, cam: Cam) {
  ctx.save();
  ctx.fillStyle = "#ffffff";
  ctx.strokeStyle = ACCENT_DARK;
  ctx.lineWidth = 1.5;
  for (const h of handleScreenPositions(e, cam)) {
    ctx.beginPath();
    if (h.id === "rotate") ctx.arc(h.x, h.y, 5, 0, Math.PI * 2);
    else ctx.rect(h.x - 3.5, h.y - 3.5, 7, 7);
    ctx.fill();
    ctx.stroke();
  }
  ctx.restore();
}
