/**
 * Canvas2D viewport (M5.8): paints the open document and implements the
 * full interaction contract (DESIGN.md §4, user rulings 2025-11-26):
 *
 * **Pointer routing (binding):**
 * - **Panning = middle-drag only** (plus space+drag as modifier); zoom on
 *   wheel/pinch. The LEFT button is NEVER used for panning.
 * - **Select tool owns the left button** (default tool):
 *   - press on an entity → drag-move it (multi-move when part of a selection);
 *   - press on empty space → marquee (window) selection with a live preview;
 *   - click = select entity / clear when hitting nothing;
 *   - shift-click / shift-marquee **adds** to the selection.
 *   - single selection shows resize handles (corners + edges) and a rotate
 *     handle; drag those to resize/rotate (rotation-aware, opposite corner
 *     fixed in world space).
 * - **Creation tools** (rect/ellipse/line/ink/text) keep press → drag →
 *   release; a plain click commits a default-size entity at the press point.
 *   **Ink records the real pointer path** (min-distance filtered, quadratic-
 *   midpoint smoothed); line stays a straight start→release segment.
 *
 * Camera semantics follow `firecanvas-core`: `screen = (world + pan) * zoom`.
 * All mutations dispatch registry commands (`selection.set`, `entity.update`,
 * `entity.create.*`) — no bespoke backend calls (DESIGN.md §8.1). Hit-testing
 * mirrors `firecanvas-core` (see `./hittest`), editing math lives in
 * `./editing`, painting in `./draw`.
 */

import { useCallback, useEffect, useMemo, useRef, useState } from "react";

import { cameraSet, runCommand } from "@/ipc";
import type { Entity, PrototypeSummary, Snapshot } from "@/types";
import type { Tool } from "@/components/Toolbar";
import {
  ROTATE_SNAP_STEP,
  SNAP_GRID,
  type AnyHandle,
  type Cam,
  cursorForHandle,
  handleScreenPositions,
  hitHandle,
  resizeEntity,
  rotateEntity,
  snappedMoveDelta,
  snapPoint,
  screenToWorld as editScreenToWorld,
} from "./editing";
import {
  CANVAS_BG,
  drawCreationPreview,
  drawDrawCmds,
  drawEntity,
  drawGrid,
  drawHotspotHandle,
  drawMarquee,
  drawScriptErrorBadge,
  drawSelectionOverlay,
  type HotspotHandle,
} from "./draw";
import { marqueeIntersects, pickEntity, type WorldPoint } from "./hittest";

interface CanvasViewProps {
  snapshot: Snapshot | null;
  tool: Tool;
  /** Snap-to-grid toggle (25-unit grid, toolbar toggle, default on). */
  snap: boolean;
  /** Prototype registry (§5.3) — hotspot defs for instance dragging (14.7). */
  prototypes: PrototypeSummary[];
  onCommandRun: () => void;
  /** Report the viewport size up (App uses it to compute placement points). */
  onViewportChange?: (size: { width: number; height: number }) => void;
}

/** In-progress creation: press point + current drag point (+ ink path). */
interface CreationDraft {
  start: WorldPoint;
  current: WorldPoint;
  /**
   * Ink only: the REAL pointer path captured during the drag (world coords,
   * min-distance filtered — see INK_MIN_POINT_DIST). Committed verbatim to
   * `entity.create.ink`; the backend derives the bounding box.
   */
  points?: [number, number][];
}

/** Live editing preview applied to entities while a select-tool gesture runs. */
interface EditPreview {
  move?: { dx: number; dy: number };
  resize?: { id: number; anchor: WorldPoint; w: number; h: number };
  rotate?: { id: number; rotation: number };
  /** Hotspot current-point drag preview (M14.7): prototype-local point. */
  hotspot?: { id: number; key: string; point: WorldPoint };
}

type Drag =
  | { kind: "pan"; sx: number; sy: number; pan_x: number; pan_y: number }
  | { kind: "move"; start: WorldPoint; ids: number[] }
  | { kind: "resize"; id: number; handle: Exclude<AnyHandle, "rotate">; start: WorldPoint }
  | { kind: "rotate"; id: number; start: WorldPoint; startRotation: number }
  | { kind: "marquee"; start: WorldPoint; current: WorldPoint; additive: boolean }
  | { kind: "create"; draft: CreationDraft }
  /** Instance-mode hotspot current-point drag (M14.7) → `hotspot.set`. */
  | { kind: "hotspot"; entityId: number; key: string; origin: WorldPoint; start: WorldPoint };

/** Grab radius for hotspot handles (screen px). */
const HOTSPOT_HIT_PX = 11;

/** Drag shorter than this (screen px) commits a default-size entity. */
const CLICK_THRESHOLD_PX = 4;

/** Drag shorter than this (screen px) in the select tool counts as a click. */
const SELECT_CLICK_THRESHOLD_PX = 4;

/** Pointer-picking tolerance in screen px (converted to world by zoom). */
const PICK_TOLERANCE_PX = 6;

/**
 * Ink path filter: a new point is appended only when it lies ≥ this many
 * WORLD UNITS from the previous one — keeps the array small on slow drags
 * without visibly degrading the stroke.
 */
const INK_MIN_POINT_DIST = 2;

/** Default sizes for click-committed entities (world units). */
const DEFAULT_SIZES: Record<Exclude<Tool, "select">, { w: number; h: number }> = {
  rect: { w: 120, h: 80 },
  ellipse: { w: 120, h: 80 },
  line: { w: 100, h: 0 },
  ink: { w: 100, h: 0 },
  text: { w: 160, h: 40 },
};

export function CanvasView({ snapshot, tool, snap, prototypes, onCommandRun, onViewportChange }: CanvasViewProps) {
  const containerRef = useRef<HTMLDivElement>(null);
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const [viewport, setViewport] = useState({ width: 800, height: 600 });
  const [camera, setCamera] = useState({ pan_x: 0, pan_y: 0, zoom: 1 });
  const [dashPhase, setDashPhase] = useState(0);
  const [creation, setCreation] = useState<CreationDraft | null>(null);
  const [preview, setPreview] = useState<EditPreview | null>(null);
  const [marquee, setMarquee] = useState<{ x: number; y: number; w: number; h: number } | null>(null);
  const [cursor, setCursor] = useState("default");
  const [spaceHeld, setSpaceHeld] = useState(false);

  const cameraDirty = useRef(false);
  const dragRef = useRef<Drag | null>(null);
  const spaceRef = useRef(false);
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
      const size = { width: el.clientWidth, height: el.clientHeight };
      setViewport(size);
      onViewportChange?.(size);
    });
    ro.observe(el);
    return () => ro.disconnect();
  }, [onViewportChange]);

  // ---- space = alternative panning modifier (DESIGN.md §4)
  useEffect(() => {
    const down = (ev: KeyboardEvent) => {
      if (ev.code === "Space" && !isTextField(ev.target)) {
        spaceRef.current = true;
        setSpaceHeld(true);
        ev.preventDefault(); // keep the page from scrolling
      }
    };
    const up = (ev: KeyboardEvent) => {
      if (ev.code === "Space") {
        spaceRef.current = false;
        setSpaceHeld(false);
      }
    };
    window.addEventListener("keydown", down);
    window.addEventListener("keyup", up);
    return () => {
      window.removeEventListener("keydown", down);
      window.removeEventListener("keyup", up);
    };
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

  // ---- apply the live editing preview to an entity (draw-time only)
  const applyPreview = useCallback(
    (e: Entity): Entity => {
      const pv = preview;
      if (!pv) return e;
      if (pv.move && (snapshot?.selection ?? []).includes(e.id)) {
        return { ...e, anchor: { x: e.anchor.x + pv.move.dx, y: e.anchor.y + pv.move.dy } };
      }
      if (pv.resize && pv.resize.id === e.id) {
        return { ...e, anchor: pv.resize.anchor, size: { width: pv.resize.w, height: pv.resize.h } };
      }
      if (pv.rotate && pv.rotate.id === e.id) {
        return { ...e, rotation_deg: pv.rotate.rotation };
      }
      return e;
    },
    [preview, snapshot],
  );

  // ---- hotspots (M14.7): resolved handles for a scripted entity
  const resolvedHotspots = useCallback(
    (e: Entity): HotspotHandle[] => {
      const ref = e.prototype;
      if (!ref) return [];
      const proto = prototypes.find((p) => p.id === ref.prototype);
      if (!proto) return [];
      return (proto.hotspots ?? []).map((def) => {
        const isInstance = def.mode !== "Prototype";
        const current = isInstance ? ref.hotspot_current?.[def.key] : undefined;
        const local: [number, number] = current ?? def.reference ?? [0, 0];
        // live drag preview overrides the stored point
        const dragged =
          preview?.hotspot && preview.hotspot.id === e.id && preview.hotspot.key === def.key
            ? [preview.hotspot.point.x, preview.hotspot.point.y]
            : null;
        const point = dragged ? { x: dragged[0], y: dragged[1] } : { x: local[0], y: local[1] };
        return { key: def.key, label: def.label || def.key, mode: def.mode, point };
      });
    },
    [prototypes, preview],
  );

  /** Hotspot handle under the pointer, for the single selected instance. */
  const hitHotspot = useCallback(
    (entities: Entity[], selection: number[], sx: number, sy: number, cam: Cam): HotspotHandle | null => {
      if (selection.length !== 1 || tool !== "select") return null;
      const e = entities.find((en) => en.id === selection[0]);
      if (!e || e.kind !== "Scripted") return null;
      for (const hs of resolvedHotspots(e)) {
        const s = {
          x: (e.anchor.x + hs.point.x + cam.pan_x) * cam.zoom,
          y: (e.anchor.y + hs.point.y + cam.pan_y) * cam.zoom,
        };
        if (Math.hypot(s.x - sx, s.y - sy) <= HOTSPOT_HIT_PX) return hs;
      }
      return null;
    },
    [tool, resolvedHotspots],
  );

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

    // The canvas is ALWAYS white, independent of the app theme.
    ctx.fillStyle = CANVAS_BG;
    ctx.fillRect(0, 0, w, h);

    drawGrid(ctx, camera, w, h, snap ? SNAP_GRID : null);

    const entities = snapshot?.document.entities ?? [];
    const selection = snapshot?.selection ?? [];
    const painted = entities.map(applyPreview);

    for (const e of painted) drawEntity(ctx, e, camera);

    // ---- scripted entities (M6.12): paint the latest DrawList frame,
    // translated by the instance anchor + camera. Frame lookup from the
    // snapshot's script_frames (state.rs ScriptFrameState.draw).
    const frames = snapshot?.script_frames ?? [];
    const frameByEntity = new Map<number, (typeof frames)[number]>();
    for (const f of frames) {
      if (f.entity_id != null) frameByEntity.set(f.entity_id, f);
    }
    for (const e of painted) {
      if (e.kind !== "Scripted") continue;
      const frame = frameByEntity.get(e.id);
      if (frame?.draw && frame.draw.length > 0) drawDrawCmds(ctx, frame.draw, e.anchor, camera);
    }

    const zIndexOf = new Map(entities.map((e, i) => [e.id, i + 1]));
    for (const id of selection) {
      const e = painted.find((en) => en.id === id);
      if (!e) continue;
      const idx = zIndexOf.get(id) ?? 1;
      drawSelectionOverlay(ctx, e, camera, {
        dashPhase,
        zIndex: idx,
        handles: selection.length === 1 && !preview?.move,
        rotateDeg: preview?.rotate?.id === id ? preview.rotate.rotation : null,
      });
    }

    // ---- hotspot handles (M14.7): single selected scripted instance only.
    // Instance-mode current points are live handles; prototype-mode points
    // render the locked/shared visual (draw.ts).
    if (selection.length === 1) {
      const e = painted.find((en) => en.id === selection[0] && en.kind === "Scripted");
      if (e) {
        for (const hs of resolvedHotspots(e)) {
          drawHotspotHandle(ctx, hs, e.anchor, camera, { active: hs.mode !== "Prototype" });
        }
      }
    }

    // ---- script error badges (M6.9): red marker on failing scripted entities
    for (const e of painted) {
      if (e.kind === "Scripted" && frameByEntity.get(e.id)?.error) {
        drawScriptErrorBadge(ctx, e, camera);
      }
    }

    if (marquee) drawMarquee(ctx, marquee, camera, dashPhase);
    if (creation) drawCreationPreview(ctx, creation, tool, camera, dashPhase);
  }, [camera, snapshot, viewport, dashPhase, creation, tool, snap, marquee, preview, applyPreview, resolvedHotspots]);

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

  const screenToWorld = useCallback((clientX: number, clientY: number, cam: typeof camera): WorldPoint => {
    const rect = canvasRef.current?.getBoundingClientRect();
    return editScreenToWorld(clientX - (rect?.left ?? 0), clientY - (rect?.top ?? 0), cam);
  }, []);

  const screenPos = useCallback((clientX: number, clientY: number) => {
    const rect = canvasRef.current!.getBoundingClientRect();
    return { sx: clientX - rect.left, sy: clientY - rect.top };
  }, []);

  // ---- wheel: zoom to cursor
  const onWheel = useCallback(
    (ev: React.WheelEvent) => {
      ev.preventDefault();
      const cam = cameraRef.current;
      const { sx, sy } = screenPos(ev.clientX, ev.clientY);
      const factor = Math.exp(-ev.deltaY * 0.0015);
      const zoom2 = Math.min(64, Math.max(0.05, cam.zoom * factor));
      // world under cursor stays put: w = s/zoom - pan ⇒ pan' = s/zoom2 - w
      const wx = sx / cam.zoom - cam.pan_x;
      const wy = sy / cam.zoom - cam.pan_y;
      syncCamera({ zoom: zoom2, pan_x: sx / zoom2 - wx, pan_y: sy / zoom2 - wy });
    },
    [syncCamera, screenPos],
  );

  // ------------------------------------------------------------- press
  const onPointerDown = useCallback(
    (ev: React.PointerEvent) => {
      (ev.target as HTMLElement).setPointerCapture(ev.pointerId);
      const cam = cameraRef.current;
      const { sx, sy } = screenPos(ev.clientX, ev.clientY);
      const world = screenToWorld(ev.clientX, ev.clientY, cam);

      // ---- pan: middle-drag, or left-drag while space is held (§4)
      if (ev.button === 1 || (ev.button === 0 && spaceRef.current)) {
        ev.preventDefault();
        dragRef.current = { kind: "pan", sx, sy, pan_x: cam.pan_x, pan_y: cam.pan_y };
        setCursor("grabbing");
        return;
      }
      if (ev.button !== 0) return;

      // ---- creation tools: press plants the first corner/point (§4 contract)
      if (tool !== "select") {
        // snap the press point; ink keeps its path freehand (only the first
        // point rides the grid)
        const start = snap && tool !== "ink" ? snapPoint(world) : world;
        const draft: CreationDraft =
          tool === "ink" ? { start, current: world, points: [[world.x, world.y]] } : { start, current: start };
        dragRef.current = { kind: "create", draft };
        setCreation(draft);
        return;
      }

      // ---- select tool owns the left button (§4)
      const entities = snapshot?.document.entities ?? [];
      const selection = snapshot?.selection ?? [];

      // 1) handles of a single selection (screen space, before entity picking)
      if (selection.length === 1) {
        const e = entities.find((en) => en.id === selection[0]);
        if (e) {
          const eff = applyPreview(e);
          const handles = handleScreenPositions(eff, cam);
          const h = hitHandle(handles, sx, sy);
          if (h === "rotate") {
            dragRef.current = { kind: "rotate", id: e.id, start: world, startRotation: e.rotation_deg };
            return;
          }
          if (h) {
            dragRef.current = { kind: "resize", id: e.id, handle: h, start: world };
            return;
          }
        }
      }

      // 1.5) hotspot current-point handles of the selected scripted instance
      // (M14.7): instance mode = draggable (→ `hotspot.set`); prototype mode
      // renders locked/shared and is NOT draggable (DESIGN §5.3).
      const hotspot = hitHotspot(entities, selection, sx, sy, cam);
      if (hotspot && hotspot.mode !== "Prototype") {
        const e = entities.find((en) => en.id === selection[0]);
        if (e) {
          dragRef.current = {
            kind: "hotspot",
            entityId: e.id,
            key: hotspot.key,
            origin: hotspot.point,
            start: world,
          };
          setCursor("grabbing");
          return;
        }
      }

      // 2) entity picking → move or (shift-)select
      const hit = pickEntity(entities, world, PICK_TOLERANCE_PX / cam.zoom);
      if (hit) {
        if (ev.shiftKey) {
          // shift-click toggles membership
          const ids = selection.includes(hit.id)
            ? selection.filter((id) => id !== hit.id)
            : [...selection, hit.id];
          void runCommand("selection.set", { ids })
            .then(onCommandRun)
            .catch(() => {});
          return;
        }
        if (!selection.includes(hit.id)) {
          // plain click on an unselected entity: select it and start moving it
          void runCommand("selection.set", { ids: [hit.id] }).catch(() => {});
        }
        const ids = selection.includes(hit.id) ? selection : [hit.id];
        dragRef.current = { kind: "move", start: world, ids };
        setCursor("move");
        return;
      }

      // 3) empty space → marquee (window) selection; shift adds to selection
      dragRef.current = { kind: "marquee", start: world, current: world, additive: ev.shiftKey };
      setMarquee({ x: world.x, y: world.y, w: 0, h: 0 });
    },
    [tool, snapshot, screenToWorld, screenPos, snap, onCommandRun, applyPreview, hitHotspot],
  );

  // ------------------------------------------------------------- move
  const onPointerMove = useCallback(
    (ev: React.PointerEvent) => {
      const cam = cameraRef.current;
      const drag = dragRef.current;
      const { sx, sy } = screenPos(ev.clientX, ev.clientY);

      // ---- hover cursor (no active drag)
      if (!drag) {
        const world = screenToWorld(ev.clientX, ev.clientY, cam);
        const entities = snapshot?.document.entities ?? [];
        const selection = snapshot?.selection ?? [];
        const hs = hitHotspot(entities, selection, sx, sy, cam);
        if (hs) {
          // shared/prototype-mode points are locked; only live ones grab
          setCursor(hs.mode === "Prototype" ? "not-allowed" : "grab");
          return;
        }
        setCursor(hoverCursor(snapshot, world, cam, sx, sy, tool, spaceRef.current));
        return;
      }

      switch (drag.kind) {
        case "pan": {
          ev.preventDefault();
          syncCamera({
            zoom: cam.zoom,
            pan_x: drag.pan_x + (sx - drag.sx) / cam.zoom,
            pan_y: drag.pan_y + (sy - drag.sy) / cam.zoom,
          });
          return;
        }
        case "create": {
          const world = screenToWorld(ev.clientX, ev.clientY, cam);
          const draft = { ...drag.draft, current: world };
          if (drag.draft.points) {
            // INK: accumulate the REAL pointer path, min-distance filtered
            const pts = [...drag.draft.points];
            const last = pts[pts.length - 1];
            if (!last || Math.hypot(world.x - last[0], world.y - last[1]) >= INK_MIN_POINT_DIST) {
              pts.push([world.x, world.y]);
            }
            draft.points = pts;
          }
          dragRef.current = { kind: "create", draft };
          setCreation(draft);
          return;
        }
        case "move": {
          const world = screenToWorld(ev.clientX, ev.clientY, cam);
          const dx = world.x - drag.start.x;
          const dy = world.y - drag.start.y;
          let delta = { x: dx, y: dy };
          if (snap) {
            const entities = snapshot?.document.entities ?? [];
            const primary = entities.find((e) => e.id === drag.ids[0]);
            if (primary) delta = snappedMoveDelta(primary, delta, SNAP_GRID);
          }
          setPreview({ move: { dx: delta.x, dy: delta.y } });
          return;
        }
        case "resize": {
          const world = screenToWorld(ev.clientX, ev.clientY, cam);
          const target = snap ? snapPoint(world) : world;
          const e = (snapshot?.document.entities ?? []).find((en) => en.id === drag.id);
          if (!e) return;
          const next = resizeEntity(e, drag.handle, target);
          setPreview({
            resize: { id: drag.id, anchor: next.anchor, w: next.size.width, h: next.size.height },
          });
          return;
        }
        case "rotate": {
          const world = screenToWorld(ev.clientX, ev.clientY, cam);
          const e = (snapshot?.document.entities ?? []).find((en) => en.id === drag.id);
          if (!e) return;
          const rotation = rotateEntity(e, world, drag.start, drag.startRotation, ev.shiftKey ? ROTATE_SNAP_STEP : undefined);
          setPreview({ rotate: { id: drag.id, rotation } });
          return;
        }
        case "hotspot": {
          // live prototype-local preview of the dragged current point
          const world = screenToWorld(ev.clientX, ev.clientY, cam);
          setPreview({
            hotspot: {
              id: drag.entityId,
              key: drag.key,
              point: {
                x: drag.origin.x + (world.x - drag.start.x),
                y: drag.origin.y + (world.y - drag.start.y),
              },
            },
          });
          return;
        }
        case "marquee": {
          const world = screenToWorld(ev.clientX, ev.clientY, cam);
          dragRef.current = { ...drag, current: world };
          setMarquee({
            x: Math.min(drag.start.x, world.x),
            y: Math.min(drag.start.y, world.y),
            w: Math.abs(world.x - drag.start.x),
            h: Math.abs(world.y - drag.start.y),
          });
          return;
        }
      }
    },
    [screenToWorld, screenPos, syncCamera, snapshot, tool, snap, spaceHeld, hitHotspot],
  );

  // ------------------------------------------------------------- release
  const onPointerUp = useCallback(
    (ev: React.PointerEvent) => {
      const drag = dragRef.current;
      dragRef.current = null;
      if (!drag) return;

      const cam = cameraRef.current;

      switch (drag.kind) {
        case "pan":
          setCursor("grab");
          return;
        case "create": {
          setCreation(null);
          const draft = drag.draft;
          const dragPx =
            draft.points && draft.points.length > 1
              ? Infinity // a captured ink path is always a real drag
              : Math.hypot((draft.current.x - draft.start.x) * cam.zoom, (draft.current.y - draft.start.y) * cam.zoom);
          const isClick = dragPx < CLICK_THRESHOLD_PX;
          const args = commitArgs(tool, draft, isClick, snap);
          void runCommand(`entity.create.${tool}`, args)
            .then(onCommandRun)
            .catch((err) => console.error(`entity.create.${tool} failed:`, err));
          return;
        }
        case "move": {
          const pv = preview?.move;
          setPreview(null);
          if (!pv || (Math.abs(pv.dx) < 1e-6 && Math.abs(pv.dy) < 1e-6)) return; // click, no move
          // resolve anchors from the CURRENT entity list at gesture end
          void runEntityUpdates(drag.ids, (e) => ({ id: e.id, x: e.anchor.x + pv.dx, y: e.anchor.y + pv.dy }));
          return;
        }
        case "resize": {
          const pv = preview?.resize;
          setPreview(null);
          if (!pv) return;
          void runCommand("entity.update", {
            id: pv.id,
            x: pv.anchor.x,
            y: pv.anchor.y,
            w: pv.w,
            h: pv.h,
          })
            .then(onCommandRun)
            .catch((err) => console.error("entity.update (resize) failed:", err));
          return;
        }
        case "rotate": {
          const pv = preview?.rotate;
          setPreview(null);
          if (!pv) return;
          void runCommand("entity.update", { id: pv.id, rotation_deg: pv.rotation })
            .then(onCommandRun)
            .catch((err) => console.error("entity.update (rotate) failed:", err));
          return;
        }
        case "hotspot": {
          // Commit the dragged current point (M14.7): `hotspot.set` fires the
          // instance's `onUpdate` backend-side (args.changed.hotspot = key).
          const pv = preview?.hotspot;
          setPreview(null);
          if (!pv || pv.id !== drag.entityId || pv.key !== drag.key) return;
          void runCommand("prototype.hotspot.set", {
            instanceId: drag.entityId,
            key: drag.key,
            x: pv.point.x,
            y: pv.point.y,
          })
            .then(onCommandRun)
            .catch((err) => console.error("hotspot.set failed (proto-core lane?):", err));
          return;
        }
        case "marquee": {
          setMarquee(null);
          const world = screenToWorld(ev.clientX, ev.clientY, cam);
          const dragPx = Math.hypot((world.x - drag.start.x) * cam.zoom, (world.y - drag.start.y) * cam.zoom);
          const entities = snapshot?.document.entities ?? [];
          if (dragPx < SELECT_CLICK_THRESHOLD_PX) {
            // plain click on empty space → clear (shift-click keeps selection)
            if (!drag.additive) {
              void runCommand("selection.set", { ids: [] })
                .then(onCommandRun)
                .catch(() => {});
            }
            return;
          }
          const rect = {
            x: Math.min(drag.start.x, world.x),
            y: Math.min(drag.start.y, world.y),
            w: Math.abs(world.x - drag.start.x),
            h: Math.abs(world.y - drag.start.y),
          };
          const hitIds = entities.filter((e) => marqueeIntersects(e, rect)).map((e) => e.id);
          const ids = drag.additive ? Array.from(new Set([...(snapshot?.selection ?? []), ...hitIds])) : hitIds;
          void runCommand("selection.set", { ids })
            .then(onCommandRun)
            .catch(() => {});
          return;
        }
      }
    },
    [tool, snap, snapshot, preview, screenToWorld, screenPos, onCommandRun],
  );

  const onPointerCancel = useCallback(() => {
    dragRef.current = null;
    setCreation(null);
    setMarquee(null);
    setPreview(null);
  }, []);

  // entity.update with a resolver needs the CURRENT entity list — wrap the
  // resolver pattern: the move path builds args from the fresh snapshot.
  async function runEntityUpdates(ids: number[], resolve: (e: Entity) => Record<string, unknown> | null) {
    const entities = latestEntities.current;
    await Promise.allSettled(
      ids.map((id) => {
        const e = entities.find((en) => en.id === id);
        if (!e) return Promise.resolve();
        const args = resolve(e);
        return args ? runCommand("entity.update", args) : Promise.resolve();
      }),
    );
    onCommandRun();
  }

  // latest entities (for arg resolution at gesture end, after moves)
  const latestEntities = useRef<Entity[]>([]);
  latestEntities.current = snapshot?.document.entities ?? [];

  const cursorFinal = useMemo(() => {
    if (cursor === "grabbing") return "grabbing";
    if (spaceHeld && tool === "select") return "grab";
    if (creation) return "crosshair";
    if (tool !== "select") return "crosshair";
    return cursor;
  }, [cursor, creation, tool, spaceHeld]);

  const zoomLabel = useMemo(() => `${Math.round(camera.zoom * 100)}%`, [camera.zoom]);

  return (
    <div ref={containerRef} className="relative h-full w-full overflow-hidden">
      <canvas
        ref={canvasRef}
        className="absolute inset-0 h-full w-full touch-none select-none"
        style={{ width: "100%", height: "100%", cursor: cursorFinal }}
        onWheel={onWheel}
        onPointerDown={onPointerDown}
        onPointerMove={onPointerMove}
        onPointerUp={onPointerUp}
        onPointerCancel={onPointerCancel}
        onContextMenu={(ev) => ev.preventDefault()}
      />
      <div className="pointer-events-none absolute bottom-2 left-2 rounded bg-muted/70 px-2 py-0.5 font-mono text-[11px] text-muted-foreground">
        {zoomLabel} · {snapshot?.document.entities.length ?? 0} entities ·{" "}
        {snapshot?.selection.length ?? 0} selected{snap ? " · snap 25" : ""}
      </div>
    </div>
  );
}

// ------------------------------------------------------- hover cursor helper

/** Cursor for the pointer position when no gesture is active. */
function hoverCursor(
  snapshot: Snapshot | null,
  world: WorldPoint,
  cam: Cam,
  sx: number,
  sy: number,
  tool: Tool,
  space: boolean,
): string {
  if (space) return "grab";
  if (tool !== "select") return "crosshair";
  const entities = snapshot?.document.entities ?? [];
  const selection = snapshot?.selection ?? [];
  if (selection.length === 1) {
    const e = entities.find((en) => en.id === selection[0]);
    if (e) {
      const h = hitHandle(handleScreenPositions(e, cam), sx, sy);
      if (h) return cursorForHandle(h);
    }
  }
  const hit = pickEntity(entities, world, PICK_TOLERANCE_PX / cam.zoom);
  if (!hit) return "default";
  return selection.includes(hit.id) ? "move" : "default";
}

// ------------------------------------------------- creation → command args

/**
 * Build `entity.create.<tool>` args from a press→drag draft.
 * Plain click → default-size entity anchored at the press point (§4).
 * Snap (25-unit grid) applies to shapes/line endpoints; ink keeps its real
 * captured path (only the press point is snapped) so freehand stays freehand.
 */
function commitArgs(
  tool: Tool,
  draft: CreationDraft,
  isClick: boolean,
  snap: boolean,
): Record<string, unknown> {
  if (tool === "select") return {}; // not a creation tool; no commit path
  const s = draft.start;
  const c = draft.current;
  const sn = (p: WorldPoint) => (snap ? snapPoint(p) : p);

  if (tool === "ink") {
    // REAL captured pointer path (bug fix 2025-11-26: no more straight
    // densify() — the backend derives anchor/size from the points).
    const pts = draft.points ?? [];
    if (!isClick && pts.length >= 2) {
      return { x: 0, y: 0, w: 0, h: 0, points: pts };
    }
    const end = sn({ x: s.x + DEFAULT_SIZES.ink.w, y: s.y });
    return { x: 0, y: 0, w: 0, h: 0, points: densify(sn(s), end, 8) };
  }

  if (tool === "line") {
    const a = sn(s);
    const b = sn(c);
    if (isClick) {
      const end = sn({ x: s.x + DEFAULT_SIZES.line.w, y: s.y });
      return { x: 0, y: 0, w: 0, h: 0, points: densify(a, end, 2) };
    }
    return { x: 0, y: 0, w: 0, h: 0, points: densify(a, b, 2) };
  }

  if (isClick) {
    const def = DEFAULT_SIZES[tool as Exclude<Tool, "select" | "line" | "ink">];
    return { x: s.x, y: s.y, w: def.w, h: def.h, text: tool === "text" ? "Text" : undefined };
  }
  // dragged: normalize so w/h are positive regardless of drag direction
  const a = sn(s);
  const b = sn(c);
  return {
    x: Math.min(a.x, b.x),
    y: Math.min(a.y, b.y),
    w: Math.abs(b.x - a.x),
    h: Math.abs(b.y - a.y),
    text: tool === "text" ? "Text" : undefined,
  };
}

/** Interpolate `n` points from a→b (straight tools only; ink uses real paths). */
function densify(a: WorldPoint, b: WorldPoint, n: number): [number, number][] {
  if (n <= 1) return [[a.x, a.y]];
  const pts: [number, number][] = [];
  for (let i = 0; i < n; i++) {
    const t = i / (n - 1);
    pts.push([a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t]);
  }
  return pts;
}

/** True when the event target is a text-entry widget (keybindings/space guard). */
export function isTextField(target: EventTarget | null): boolean {
  const el = target as HTMLElement | null;
  if (!el) return false;
  return (
    el.tagName === "INPUT" ||
    el.tagName === "TEXTAREA" ||
    el.tagName === "SELECT" ||
    el.isContentEditable === true
  );
}
