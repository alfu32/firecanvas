/**
 * Canvas2D viewport (M5.7): paints the entities of the open document with
 * pan/zoom and the interaction contract from DESIGN.md §4 (user feedback,
 * 2025-11-26):
 *
 * - **select** (default tool): click entity → select via the registry
 *   (`selection.set`); drag empty space → pan.
 * - **creation tools** (rect/ellipse/line/ink/text): press plants the first
 *   corner/point, drag sizes/shapes the entity live (dashed preview),
 *   release commits via `entity.create.*` (registry). A plain click commits
 *   a default-size entity **at the press point** — never at the origin.
 * - middle-drag always pans; wheel zooms to cursor.
 *
 * Camera semantics follow `firecanvas-core`: `screen = (world + pan) * zoom`.
 * Pan/zoom are optimistic (instant local repaint, debounced `camera_set`
 * sync); backend `zoom.*` commands arrive as snapshot updates via the
 * `document-changed` event. Full tools (move/resize/rotate/marquee) land in
 * 5.8/5.9.
 */

import { useCallback, useEffect, useMemo, useRef, useState } from "react";

import { cameraSet, runCommand } from "@/ipc";
import type { Entity, Snapshot } from "@/types";
import type { Tool } from "@/components/Toolbar";

interface CanvasViewProps {
  snapshot: Snapshot | null;
  tool: Tool;
  onCommandRun: () => void;
}

interface WorldPoint {
  x: number;
  y: number;
}

/** In-progress creation: press point + current drag point (world coords). */
interface CreationDraft {
  start: WorldPoint;
  current: WorldPoint;
}

/** Drag shorter than this (screen px) commits a default-size entity. */
const CLICK_THRESHOLD_PX = 4;

/** Default sizes for click-committed entities (world units). */
const DEFAULT_SIZES: Record<Exclude<Tool, "select">, { w: number; h: number }> = {
  rect: { w: 120, h: 80 },
  ellipse: { w: 120, h: 80 },
  line: { w: 100, h: 0 },
  ink: { w: 100, h: 0 },
  text: { w: 160, h: 40 },
};

/** Hit-target tolerance in screen px for thin shapes. */
const HIT_TOLERANCE = 6;

export function CanvasView({ snapshot, tool, onCommandRun }: CanvasViewProps) {
  const containerRef = useRef<HTMLDivElement>(null);
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const [viewport, setViewport] = useState({ width: 800, height: 600 });
  const [camera, setCamera] = useState({ pan_x: 0, pan_y: 0, zoom: 1 });
  const [dashPhase, setDashPhase] = useState(0);
  const [creation, setCreation] = useState<CreationDraft | null>(null);
  const cameraDirty = useRef(false);
  const panRef = useRef<{ sx: number; sy: number; pan_x: number; pan_y: number } | null>(null);
  const creatingRef = useRef<CreationDraft | null>(null);
  const cameraRef = useRef(camera);
  cameraRef.current = camera;

  // ---- initial + backend-driven camera sync (skipped during gestures)
  useEffect(() => {
    if (!snapshot || cameraDirty.current) return;
    setCamera(snapshot.document.camera);
  }, [snapshot]);

  // ---- canvas size (DPR aware)
  useEffect(() => {
    const el = containerRef.current;
    if (!el) return;
    const ro = new ResizeObserver(() => {
      setViewport({ width: el.clientWidth, height: el.clientHeight });
    });
    ro.observe(el);
    return () => ro.disconnect();
  }, []);

  // ---- animated dash for selection outlines & creation previews
  useEffect(() => {
    let raf = 0;
    const tick = () => {
      setDashPhase((p) => (p + 0.35) % 1000);
      raf = requestAnimationFrame(tick);
    };
    raf = requestAnimationFrame(tick);
    return () => cancelAnimationFrame(raf);
  }, []);

  // ---- painting
  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    const ctx = canvas.getContext("2d");
    if (!ctx) return;

    const dpr = window.devicePixelRatio || 1;
    const w = viewport.width;
    const h = viewport.height;
    if (canvas.width !== w * dpr || canvas.height !== h * dpr) {
      canvas.width = w * dpr;
      canvas.height = h * dpr;
    }
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);

    // The canvas is ALWAYS white, independent of the app theme
    // (user requirement 2025-11-26; theme toggles only the app chrome).
    ctx.fillStyle = CANVAS_BG;
    ctx.fillRect(0, 0, w, h);

    drawGrid(ctx, camera, w, h);

    const entities = snapshot?.document.entities ?? [];
    for (const e of entities) drawEntity(ctx, e, camera);
    for (const id of snapshot?.selection ?? []) {
      const e = entities.find((en) => en.id === id);
      if (e) drawSelectionOutline(ctx, e, camera, dashPhase);
    }
    if (creation) drawCreationPreview(ctx, creation, tool, camera, dashPhase);
  }, [camera, snapshot, viewport, dashPhase, creation, tool]);

  // ---- debounced camera sync to backend
  const cameraTimer = useRef<ReturnType<typeof setTimeout> | null>(null);
  const syncCamera = useCallback((cam: typeof camera) => {
    cameraDirty.current = true;
    setCamera(cam);
    if (cameraTimer.current) clearTimeout(cameraTimer.current);
    cameraTimer.current = setTimeout(() => {
      cameraDirty.current = false;
      void cameraSet(cam, {
        width: containerRef.current?.clientWidth ?? 0,
        height: containerRef.current?.clientHeight ?? 0,
      }).catch(() => {});
    }, 150);
  }, []);

  const screenToWorld = useCallback((sx: number, sy: number, cam: typeof camera): WorldPoint => {
    const rect = canvasRef.current?.getBoundingClientRect();
    const x = (sx - (rect?.left ?? 0)) / cam.zoom - cam.pan_x;
    const y = (sy - (rect?.top ?? 0)) / cam.zoom - cam.pan_y;
    return { x, y };
  }, []);

  // ---- wheel: zoom to cursor
  const onWheel = useCallback(
    (ev: React.WheelEvent) => {
      ev.preventDefault();
      const cam = cameraRef.current;
      const rect = canvasRef.current?.getBoundingClientRect();
      if (!rect) return;
      const sx = ev.clientX - rect.left;
      const sy = ev.clientY - rect.top;
      const factor = Math.exp(-ev.deltaY * 0.0015);
      const zoom2 = Math.min(64, Math.max(0.05, cam.zoom * factor));
      // world under cursor stays put: w = s/zoom - pan ⇒ pan' = s/zoom2 - w
      const wx = sx / cam.zoom - cam.pan_x;
      const wy = sy / cam.zoom - cam.pan_y;
      syncCamera({ zoom: zoom2, pan_x: sx / zoom2 - wx, pan_y: sy / zoom2 - wy });
    },
    [syncCamera],
  );

  // ---- press
  const onPointerDown = useCallback(
    (ev: React.PointerEvent) => {
      if (ev.button !== 0 && ev.button !== 1) return;
      (ev.target as HTMLElement).setPointerCapture(ev.pointerId);
      const cam = cameraRef.current;

      if (ev.button === 1) {
        // middle-drag always pans
        const rect = canvasRef.current!.getBoundingClientRect();
        panRef.current = {
          sx: ev.clientX - rect.left,
          sy: ev.clientY - rect.top,
          pan_x: cam.pan_x,
          pan_y: cam.pan_y,
        };
        return;
      }

      const world = screenToWorld(ev.clientX, ev.clientY, cam);

      if (tool === "select") {
        const hit = hitTest(snapshot?.document.entities ?? [], world);
        void runCommand("selection.set", { ids: hit ? [hit] : [] }).catch(() => {});
        if (!hit) {
          // drag on empty space pans (marquee multi-select comes in 5.9)
          const rect = canvasRef.current!.getBoundingClientRect();
          panRef.current = {
            sx: ev.clientX - rect.left,
            sy: ev.clientY - rect.top,
            pan_x: cam.pan_x,
            pan_y: cam.pan_y,
          };
        }
        return;
      }

      // creation tool: press plants the first corner/point (§4 contract)
      const draft = { start: world, current: world };
      creatingRef.current = draft;
      setCreation(draft);
    },
    [tool, snapshot, screenToWorld],
  );

  // ---- move
  const onPointerMove = useCallback(
    (ev: React.PointerEvent) => {
      const cam = cameraRef.current;
      if (panRef.current) {
        const rect = canvasRef.current?.getBoundingClientRect();
        if (!rect) return;
        const sx = ev.clientX - rect.left;
        const sy = ev.clientY - rect.top;
        syncCamera({
          zoom: cam.zoom,
          pan_x: panRef.current.pan_x + (sx - panRef.current.sx) / cam.zoom,
          pan_y: panRef.current.pan_y + (sy - panRef.current.sy) / cam.zoom,
        });
        return;
      }
      if (creatingRef.current) {
        const world = screenToWorld(ev.clientX, ev.clientY, cam);
        const draft = { ...creatingRef.current, current: world };
        creatingRef.current = draft;
        setCreation(draft);
      }
    },
    [screenToWorld, syncCamera],
  );

  // ---- release: commit creation (or stop panning)
  const onPointerUp = useCallback(() => {
    const draft = creatingRef.current;
    panRef.current = null;
    if (!draft) return;
    creatingRef.current = null;
    setCreation(null);

    const cam = cameraRef.current;
    const dragPx = Math.hypot(
      (draft.current.x - draft.start.x) * cam.zoom,
      (draft.current.y - draft.start.y) * cam.zoom,
    );
    const isClick = dragPx < CLICK_THRESHOLD_PX;
    const args = commitArgs(tool, draft, isClick);
    void runCommand(`entity.create.${tool}`, args)
      .then(onCommandRun)
      .catch((err) => console.error(`entity.create.${tool} failed:`, err));
  }, [tool, onCommandRun]);

  const onPointerCancel = useCallback(() => {
    panRef.current = null;
    creatingRef.current = null;
    setCreation(null);
  }, []);  const zoomLabel = useMemo(() => `${Math.round(camera.zoom * 100)}%`, [camera.zoom]);
  const cursor = creation ? "crosshair" : tool !== "select" ? "crosshair" : "default";

  return (
    <div ref={containerRef} className="relative h-full w-full overflow-hidden">
      <canvas
        ref={canvasRef}
        className="absolute inset-0 h-full w-full touch-none select-none"
        style={{ width: "100%", height: "100%", cursor }}
        onWheel={onWheel}
        onPointerDown={onPointerDown}
        onPointerMove={onPointerMove}
        onPointerUp={onPointerUp}
        onPointerCancel={onPointerCancel}
      />
      <div className="pointer-events-none absolute bottom-2 left-2 rounded bg-muted/70 px-2 py-0.5 font-mono text-[11px] text-muted-foreground">
        {zoomLabel} · {snapshot?.document.entities.length ?? 0} entities
      </div>
    </div>
  );
}

// ------------------------------------------------- creation → command args

/**
 * Build `entity.create.<tool>` args from a press→drag draft.
 * Plain click → default-size entity anchored at the press point (§4).
 */
function commitArgs(tool: Tool, draft: CreationDraft, isClick: boolean): Record<string, unknown> {
  if (tool === "select") return {}; // not a creation tool; no commit path
  const s = draft.start;
  const c = draft.current;
  if (tool === "line" || tool === "ink") {
    if (isClick) {
      const def = DEFAULT_SIZES[tool];
      const end = { x: s.x + def.w, y: s.y };
      return { x: 0, y: 0, w: 0, h: 0, points: densify(s, end, tool === "ink" ? 8 : 2) };
    }
    return { x: 0, y: 0, w: 0, h: 0, points: densify(s, c, tool === "ink" ? 16 : 2) };
  }
  if (isClick) {
    const def = DEFAULT_SIZES[tool];
    return { x: s.x, y: s.y, w: def.w, h: def.h, text: tool === "text" ? "Text" : undefined };
  }
  // dragged: normalize so w/h are positive regardless of drag direction
  return {
    x: Math.min(s.x, c.x),
    y: Math.min(s.y, c.y),
    w: Math.abs(c.x - s.x),
    h: Math.abs(c.y - s.y),
    text: tool === "text" ? "Text" : undefined,
  };
}

/** Interpolate `n` points from a→b (ink gets a smooth-looking stroke). */
function densify(a: WorldPoint, b: WorldPoint, n: number): [number, number][] {
  if (n <= 1) return [[a.x, a.y]];
  const pts: [number, number][] = [];
  for (let i = 0; i < n; i++) {
    const t = i / (n - 1);
    pts.push([a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t]);
  }
  return pts;
}

// -------------------------------------------------------------- painting

function drawGrid(ctx: CanvasRenderingContext2D, cam: { pan_x: number; pan_y: number; zoom: number }, w: number, h: number) {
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
}

function rgba(c: [number, number, number, number] | null, opacity: number): string | null {
  if (!c) return null;
  return `rgba(${c[0]},${c[1]},${c[2]},${(c[3] / 255) * opacity})`;
}

type Cam = { pan_x: number; pan_y: number; zoom: number };

function drawEntity(ctx: CanvasRenderingContext2D, e: Entity, cam: Cam) {
  ctx.save();
  ctx.globalAlpha = e.style.opacity;

  const S = (v: number) => v * cam.zoom; // world → screen scale
  const x = (e.anchor.x + cam.pan_x) * cam.zoom;
  const y = (e.anchor.y + cam.pan_y) * cam.zoom;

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
      ctx.ellipse(
        x + S(e.size.width) / 2,
        y + S(e.size.height) / 2,
        S(e.size.width) / 2,
        S(e.size.height) / 2,
        0,
        0,
        Math.PI * 2,
      );
      if (fill) ctx.fill();
      if (stroke) ctx.stroke();
      break;
    case "Line":
    case "Ink": {
      const pts = Array.isArray(e.data) ? e.data : [];
      if (pts.length > 0) {
        ctx.beginPath();
        const p0 = pts[0] as [number, number];
        ctx.moveTo((p0[0] + cam.pan_x) * cam.zoom, (p0[1] + cam.pan_y) * cam.zoom);
        for (const p of pts.slice(1) as [number, number][]) {
          ctx.lineTo((p[0] + cam.pan_x) * cam.zoom, (p[1] + cam.pan_y) * cam.zoom);
        }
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
          for (let c = 1; c < cols; c++) {
            const xx = Math.round(x + (S(e.size.width) * c) / cols) + 0.5;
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

/** Live creation preview: dashed accent shape from press → current point. */
function drawCreationPreview(
  ctx: CanvasRenderingContext2D,
  draft: CreationDraft,
  tool: Tool,
  cam: Cam,
  dashPhase: number,
) {
  const s = draft.start;
  const c = draft.current;
  const X = (v: number) => (v + cam.pan_x) * cam.zoom;
  const Y = (v: number) => (v + cam.pan_y) * cam.zoom;

  ctx.save();
  ctx.strokeStyle = SELECTION_ACCENT;
  ctx.lineWidth = 1.5;
  ctx.setLineDash([5, 4]);
  ctx.lineDashOffset = -dashPhase;

  if (tool === "line" || tool === "ink") {
    ctx.beginPath();
    ctx.moveTo(X(s.x), Y(s.y));
    ctx.lineTo(X(c.x), Y(c.y));
    ctx.stroke();
    // endpoint dots
    ctx.setLineDash([]);
    for (const p of [s, c]) {
      ctx.beginPath();
      ctx.arc(X(p.x), Y(p.y), 3, 0, Math.PI * 2);
      ctx.fillStyle = SELECTION_ACCENT;
      ctx.fill();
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

/**
 * Selection overlay (M5 basics; full handles/marquee in 5.9): contrast-safe
 * accent outline + corner handles, never derived from the entity style
 * (DESIGN.md §4).
 */
/** The canvas surface is always white, whatever the app theme is. */
const CANVAS_BG = "#ffffff";

const SELECTION_ACCENT = "#4da3ff";

function drawSelectionOutline(ctx: CanvasRenderingContext2D, e: Entity, cam: Cam, dashPhase: number) {
  const x = (e.anchor.x + cam.pan_x) * cam.zoom;
  const y = (e.anchor.y + cam.pan_y) * cam.zoom;
  const w = e.size.width * cam.zoom;
  const h = e.size.height * cam.zoom;

  ctx.save();
  ctx.strokeStyle = SELECTION_ACCENT;
  ctx.lineWidth = 1.5;
  ctx.setLineDash([5, 4]);
  ctx.lineDashOffset = -dashPhase;
  ctx.strokeRect(x - 2, y - 2, w + 4, h + 4);
  ctx.setLineDash([]);

  ctx.fillStyle = "#111318";
  const hs = 7; // handle size
  for (const [hx, hy] of [
    [x - 2, y - 2],
    [x - 2 + w + 4 - hs, y - 2],
    [x - 2, y - 2 + h + 4 - hs],
    [x - 2 + w + 4 - hs, y - 2 + h + 4 - hs],
  ]) {
    ctx.fillRect(hx, hy, hs, hs);
    ctx.strokeRect(hx + 0.5, hy + 0.5, hs - 1, hs - 1);
  }
  ctx.restore();
}

// ------------------------------------------------------------- hit-test

/** TS mirror of `firecanvas-core` hit-testing (formal parity in 5.8). */
function hitTest(entities: Entity[], p: WorldPoint): number | null {
  for (const e of [...entities].reverse()) {
    if (entityContains(e, p)) return e.id;
  }
  return null;
}

function entityContains(e: Entity, p: WorldPoint): boolean {
  const tol = HIT_TOLERANCE; // screen px ≈ world at zoom 1 (skeleton tolerance)
  switch (e.kind) {
    case "Rect":
    case "Text":
    case "Image":
    case "Table":
    case "Screenshot":
    case "Scripted":
      return (
        p.x >= e.anchor.x - tol &&
        p.y >= e.anchor.y - tol &&
        p.x <= e.anchor.x + e.size.width + tol &&
        p.y <= e.anchor.y + e.size.height + tol
      );
    case "Ellipse": {
      const dx = (p.x - (e.anchor.x + e.size.width / 2)) / (e.size.width / 2 || 1);
      const dy = (p.y - (e.anchor.y + e.size.height / 2)) / (e.size.height / 2 || 1);
      return dx * dx + dy * dy <= 1 + tol / 10;
    }
    case "Line":
    case "Ink": {
      const pts = (Array.isArray(e.data) ? e.data : []) as [number, number][];
      return pts.some(([px, py]) => Math.hypot(p.x - px, p.y - py) <= tol);
    }
    default:
      return false;
  }
}
