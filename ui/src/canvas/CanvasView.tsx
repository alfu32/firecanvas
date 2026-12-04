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
import { ActivityTracker, drawActivityBadge } from "./activity";
import { RUN_MIN_ZOOM, bodyControlAt, drawRunButton, drawToggle, inRect, pressValue, runButtonOf, runButtonRect, switchEdit, toggleOf, toggleRect, toggleState, type BodyControl, type ScreenRect } from "./runButton";

import { cameraSet, runCommand, undoGroup } from "@/ipc";
import {
  instanceAddChild,
  instanceTransform,
  configureInstance,
  createLink,
  type InstanceConfig,
  instantiatePrototype,
  instanceDelete,
  setInstanceProperty,
} from "@/prototypes/api";
import type { DrawCmd, Entity, InstanceNode, PrototypeSummary, SelectionTarget, Snapshot } from "@/types";
import { selectionTarget } from "@/types";
import type { Tool } from "@/actions";
import {
  ROTATE_SNAP_STEP,
  SNAP_GRID,
  type AnyHandle,
  type Cam,
  cursorForHandle,
  handleScreenPositions,
  hitHandle,
  reshaped,
  resizeEntity,
  rotateEntity,
  snappedMoveDelta,
  snapPoint,
  snapVal,
  screenToWorld as editScreenToWorld,
  worldToScreen,
} from "./editing";
import { usePathTools } from "./usePathTools";
import {
  applyPoint,
  invertPlacement,
  drawCmdsBBox,
  entitiesBBox,
  IDENTITY_PLACEMENT,
  occurrenceHotspots,
  propertyOf,
  unionBBox,
  resolveInstances,
  transformDrawCmds,
  type ResolvedOccurrence,
} from "./instances";
import {
  CANVAS_BG,
  drawCreationPreview,
  drawDrawCmds,
  drawBoxHandles,
  drawEntity,
  drawGrid,
  drawHotspotHandle,
  drawInsertPreview,
  drawInstanceOverlay,
  drawPlacedCmds,
  drawLink,
  drawMarquee,
  drawPort,
  drawScriptErrorBadge,
  drawSelectionOverlay,
  setCullView,
  type HotspotHandle,
} from "./draw";
import {
  isCrossingDrag,
  marqueeSelects,
  marqueeSelectsBox,
  pickEntity,
  type WorldPoint,
} from "./hittest";
import { baseClicks, basePose, latestOnly, type Pose } from "./construction";
import { instanceBox, resized, rotated, type InstanceBox } from "./instanceBox";
import { isLineEnd, moveEnd, type LineEnd } from "./lineEnds";
import { hitPort, latestValue, linkCurve, linkEnds, marqueeSelectsCurve, nearCurve, portsOf, type Port } from "./ports";

interface CanvasViewProps {
  snapshot: Snapshot | null;
  tool: Tool;
  /** Snap-to-grid toggle (25-unit grid, toolbar toggle, default on). */
  snap: boolean;
  /** Prototype registry (§5.3) — hotspot defs for instance dragging (14.7). */
  prototypes: PrototypeSummary[];
  /**
   * M16 (16.4): the prototype chosen for the insert-placement tool
   * (double-click in the browser). Null with the insert tool active ⇒ the
   * canvas shows a "pick a prototype" hint and clicks do nothing.
   */
  insertPrototype?: PrototypeSummary | null;
  /** The prototype the construct tool builds by clicks (`$CONSTRUCTION`). */
  constructPrototype?: PrototypeSummary | null;
  /**
   * M16 (16.5): selected INSTANCE ids (the instance half of the §5.4
   * SelectionTarget selection — the entity half stays in `snapshot.selection`).
   */
  selectedInstances?: number[];
  /** Selected link ids. */
  selectedLinks?: number[];
  /** Replace the selection (click / marquee / shift-toggle). */
  onSelect: (targets: SelectionTarget[], links?: number[]) => void;
  /** M16 (16.5): active edit context (prototype id) — fades + confines picking. */
  editContextId?: number | null;
  /** M16 (16.5): double-click an instance → enter in-place editing. */
  onEnterEditContext?: (prototypeId: number) => void;
  onCommandRun: () => void;
  /** A pan or zoom is being stored: the snapshot should carry it from now on. */
  onCameraSent: (camera: Cam) => void;
  /** Report the viewport size up (App uses it to compute placement points). */
  onViewportChange?: (size: { width: number; height: number }) => void;
  /** Right click: pointer position, world point and the targets it applies to. */
  onContextMenu?: (request: ContextMenuRequest) => void;
}

export interface ContextMenuRequest {
  x: number;
  y: number;
  world: { x: number; y: number };
  /** The selection the menu acts on ([] = empty canvas). */
  targets: SelectionTarget[];
  /** The link under the pointer, if any. */
  linkId?: number;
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
  /** A line with one end being dragged. */
  line?: Entity;
  /** Hotspot current-point drag preview (M14.7): prototype-local point. */
  hotspot?: { id: number; key: string; point: WorldPoint };
  /**
   * M16 (16.5) instance drag-move preview: world-unit delta applied to the
   * drag-start origins of the selected placements (resolution re-derives the
   * whole subtree, children included).
   */
  instanceMove?: {
    ids: number[];
    starts: Map<number, [number, number]>;
    dx: number;
    dy: number;
  };
  /**
   * M16 (16.5) instance hotspot operator drag: the live PROTOTYPE-LOCAL
   * current point; resolution re-applies the derived operator client-side.
   */
  instanceHotspot?: { instanceId: number; key: string; local: [number, number] };
}

type Drag =
  | { kind: "pan"; sx: number; sy: number; pan_x: number; pan_y: number }
  /** A push-button box is held down (#137). */
  | { kind: "push"; id: number }
  | { kind: "move"; start: WorldPoint; ids: number[] }
  | { kind: "resize"; id: number; handle: Exclude<AnyHandle, "rotate" | LineEnd>; start: WorldPoint }
  /** Dragging one end of a line. */
  | { kind: "lineEnd"; id: number; end: LineEnd }
  | { kind: "rotate"; id: number; start: WorldPoint; startRotation: number }
  | { kind: "marquee"; start: WorldPoint; current: WorldPoint; additive: boolean }
  | { kind: "create"; draft: CreationDraft }
  /** Instance-mode hotspot current-point drag (M14.7) → `hotspot.set`. */
  | { kind: "hotspot"; entityId: number; key: string; origin: WorldPoint; start: WorldPoint }
  /** M16 insert placement (16.4): press → release commits `prototype.instantiate`. */
  | { kind: "insert"; start: WorldPoint }
  /** M16 (16.5): drag-move of selected instances → `instance.transform`. */
  | { kind: "instanceMove"; start: WorldPoint; ids: number[]; starts: Map<number, [number, number]> }
  /** Hotspot drag: the object redraws while the handle moves. */
  | { kind: "instanceHotspot"; instanceId: number; key: string }
  /** Resizing or rotating an object by its box handles. */
  | { kind: "box"; id: number; handle: AnyHandle; box: InstanceBox; sized: boolean; start: WorldPoint }
  /** Dragging a new link from a port. */
  | { kind: "link"; from: Port }
  /** Press during click construction (a drag completes the base). */
  | { kind: "construct"; sx: number; sy: number };

/** An object being built by clicks. */
interface Construct {
  prototype: PrototypeSummary;
  /** The placed instance (created on the first click). */
  id: Promise<number | null>;
  first: WorldPoint;
  /** `null` while the base is open, then the index of the hotspot step. */
  step: number | null;
  pose: Pose;
  send: (config: Omit<InstanceConfig, "instanceId">) => Promise<void>;
  /** Settles when the latest update has been applied. */
  applied: Promise<void>;
}

const NO_ENTITIES: Entity[] = [];

/** Grab radius for hotspot handles (screen px). */
const HOTSPOT_HIT_PX = 11;

const NO_LINKS: number[] = [];

/** Alpha for content OUTSIDE the active edit context (§5.4: faded, unpickable). */
const EDIT_CONTEXT_FADE = 0.25;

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
const DEFAULT_SIZES: Record<Exclude<Tool, "select" | "insert" | "construct" | "path">, { w: number; h: number }> = {
  rect: { w: 120, h: 80 },
  ellipse: { w: 120, h: 80 },
  line: { w: 100, h: 0 },
  ink: { w: 100, h: 0 },
  text: { w: 160, h: 40 },
};

export function CanvasView({
  snapshot,
  tool,
  snap,
  prototypes,
  insertPrototype,
  constructPrototype,
  selectedInstances,
  selectedLinks = NO_LINKS,
  onSelect,
  editContextId,
  onEnterEditContext,
  onCommandRun,
  onCameraSent,
  onViewportChange,
  onContextMenu,
}: CanvasViewProps) {
  /** Both halves of a selection as one target list. */
  const targetsOf = (entities: number[], instances: number[]): SelectionTarget[] => [
    ...entities.map((id) => selectionTarget("entity", id)),
    ...instances.map((id) => selectionTarget("instance", id)),
  ];
  const containerRef = useRef<HTMLDivElement>(null);
  const paths = usePathTools({
    tool,
    entities: (editContextId != null
      ? prototypes.find((p) => p.id === editContextId)?.drawing
      : snapshot?.document.entities) ?? NO_ENTITIES,
    onCreated: useCallback((id: number) => onSelect([selectionTarget("entity", id)]), [onSelect]),
    onCommandRun,
  });
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const bufferRef = useRef<HTMLCanvasElement | null>(null);
  const [viewport, setViewport] = useState({ width: 800, height: 600 });
  const [camera, setCamera] = useState({ pan_x: 0, pan_y: 0, zoom: 1 });
  const [dashPhase, setDashPhase] = useState(0);
  const [creation, setCreation] = useState<CreationDraft | null>(null);
  const [preview, setPreview] = useState<EditPreview | null>(null);
  const [marquee, setMarquee] = useState<{ x: number; y: number; w: number; h: number; crossing: boolean } | null>(null);
  const [cursor, setCursor] = useState("default");
  const [spaceHeld, setSpaceHeld] = useState(false);
  /** The text entity being typed into on the canvas. */
  const [textEdit, setTextEdit] = useState<{ id: number; value: string } | null>(null);
  /** Click construction in progress. */
  const constructRef = useRef<Construct | null>(null);
  /** Hint shown while constructing: what the next click places. */
  const [constructHint, setConstructHint] = useState<string | null>(null);
  /** The port under the pointer and the link being dragged. */
  const [hoverPort, setHoverPort] = useState<Port | null>(null);
  const [hoverLink, setHoverLink] = useState<number | null>(null);
  const [linkDrag, setLinkDrag] = useState<{ from: Port; to: WorldPoint; target: Port | null } | null>(null);
  /** M16 insert placement: live pointer position (snapped), preview anchor. */
  const [insertCursor, setInsertCursor] = useState<WorldPoint | null>(null);

  // ---- M16 (16.5): instance-tree resolution (client mirror of core §5.4).
  // Re-runs on snapshot/registry changes AND during drag previews (origin /
  // hotspot overrides) so the whole subtree re-derives live.
  const editCtxActive = editContextId != null;
  const originOverride = useMemo(() => {
    const im = preview?.instanceMove;
    if (!im) return undefined;
    const m = new Map<number, [number, number]>();
    for (const id of im.ids) {
      const s = im.starts.get(id);
      if (s) m.set(id, [s[0] + im.dx, s[1] + im.dy]);
    }
    return m;
  }, [preview]);
  const hotspotOverride = useMemo(() => {
    const ih = preview?.instanceHotspot;
    if (!ih) return undefined;
    return new Map([[ih.instanceId, new Map([[ih.key, ih.local]])]]);
  }, [preview]);
  // instance-dispatch frames: entity_id null, script_id = InstanceId string
  const instanceFrames = useMemo(() => {
    const out = new Map<number, DrawCmd[]>();
    for (const f of snapshot?.script_frames ?? []) {
      const n = Number(f.script_id);
      if (f.entity_id == null && Number.isFinite(n) && f.draw) out.set(n, f.draw);
    }
    return out;
  }, [snapshot?.script_frames]);
  const resolution = useMemo(
    () =>
      resolveInstances({
        instances: snapshot?.document.instances ?? [],
        prototypes,
        editContext: editContextId ?? null,
        scriptFrames: instanceFrames,
        originOverride,
        hotspotOverride,
      }),
    [snapshot, prototypes, editContextId, originOverride, hotspotOverride, instanceFrames],
  );
  const occurrenceById = useMemo(
    () => new Map(resolution.occurrences.map((o) => [o.instanceId, o] as const)),
    [resolution],
  );
  // InstanceNode lookup (stored hotspotValues / propertyValues): document
  // roots + definition-owned children from every prototype.
  const instanceNodeById = useMemo(() => {
    const out = new Map<number, InstanceNode>();
    const walk = (nodes: InstanceNode[] | undefined | null) => {
      for (const n of nodes ?? []) {
        out.set(n.id, n);
        walk(n.children);
      }
    };
    walk(snapshot?.document.instances);
    for (const p of prototypes) walk(p.children);
    return out;
  }, [snapshot?.document.instances, prototypes]);

  /**
   * Entities subject to select-tool interaction: the edited prototype's
   * definition drawing while an edit context is active, the root scene
   * otherwise (§5.4 editing isolation — outside content is not pickable).
   */
  const activeEntities = useMemo(
    () => (editCtxActive ? resolution.definition?.entities ?? [] : snapshot?.document.entities ?? []),
    [editCtxActive, resolution, snapshot],
  );

  const cameraDirty = useRef(false);
  const dragRef = useRef<Drag | null>(null);
  const spaceRef = useRef(false);
  const cameraRef = useRef(camera);
  // a camera waiting for the next animation frame is newer than the state
  const pendingCamera = useRef<typeof camera | null>(null);
  const cameraFrame = useRef(0);
  if (!pendingCamera.current) cameraRef.current = camera;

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

  // ---- coming back to the window: rebuild the drawing surface and repaint
  const [surface, setSurface] = useState(0);
  useEffect(() => {
    const rebuild = () => {
      if (document.visibilityState === "hidden") return;
      const canvas = canvasRef.current;
      if (canvas) canvas.width = 0; // the paint effect sizes it again
      setSurface((n) => n + 1);
    };
    const canvas = canvasRef.current;
    window.addEventListener("focus", rebuild);
    document.addEventListener("visibilitychange", rebuild);
    canvas?.addEventListener("contextrestored", rebuild);
    return () => {
      window.removeEventListener("focus", rebuild);
      document.removeEventListener("visibilitychange", rebuild);
      canvas?.removeEventListener("contextrestored", rebuild);
    };
  }, []);

  // ---- animated dash for selection outlines & creation previews. The canvas
  // is repainted only while something dashed is on it: otherwise only changes
  // of what it shows repaint it (#109).
  const animating =
    (snapshot?.selection.length ?? 0) > 0 || (selectedInstances?.length ?? 0) > 0 || !!marquee || !!creation || !!insertCursor;
  useEffect(() => {
    if (!animating) return;
    const timer = setInterval(() => setDashPhase((p) => (p + 1.7) % 1000), 80);
    return () => clearInterval(timer);
  }, [animating]);

  // ---- apply the live editing preview to an entity (draw-time only)
  const applyPreview = useCallback(
    (e: Entity): Entity => {
      const pv = preview;
      if (!pv) return e;
      if (pv.move && (snapshot?.selection ?? []).includes(e.id)) {
        return reshaped(e, { x: e.anchor.x + pv.move.dx, y: e.anchor.y + pv.move.dy }, e.size);
      }
      if (pv.resize && pv.resize.id === e.id) {
        return reshaped(e, pv.resize.anchor, { width: pv.resize.w, height: pv.resize.h });
      }
      if (pv.line && pv.line.id === e.id) {
        return pv.line;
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
        // M16 (§5.4): pass the optional shape/color through; draw.ts falls
        // back to the M14 look when the backend hasn't landed them.
        return {
          key: def.key,
          label: def.label || def.key,
          mode: def.mode,
          point,
          reference: def.reference ? { x: def.reference[0], y: def.reference[1] } : undefined,
          shape: def.shape,
          color: def.color,
        };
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

  // ---- M16 (16.5): instance picking — resolved transformed geometry, bbox
  // test like core's `hit_test_target` (entity-first; instances by resolved
  // bbox). Deepest occurrence wins (children before parents). Outside the
  // edit context occurrences are not hit-testable (§5.4).
  const pickInstanceOccurrence = useCallback(
    (world: WorldPoint, tolWorld = 0): ResolvedOccurrence | null => {
      const candidates = resolution.occurrences
        // instanceId −1 = the edited DEFINITION render (its entities go
        // through the entity picking path above; it is not an instance)
        .filter((o) => o.bbox && o.instanceId >= 0 && (!editCtxActive || o.inside))
        .sort((a, b) => b.depth - a.depth);
      for (const o of candidates) {
        const b = o.bbox!;
        if (
          world.x >= b.x - tolWorld &&
          world.y >= b.y - tolWorld &&
          world.x <= b.x + b.w + tolWorld &&
          world.y <= b.y + b.h + tolWorld
        ) {
          return o;
        }
      }
      return null;
    },
    [resolution, editCtxActive],
  );

  /** Resolved hotspot handles of the single selected instance (16.5). */
  const instanceHotspotHandles = useCallback(
    (instanceId: number): ResolvedOccurrence | null => {
      const occ = occurrenceById.get(instanceId);
      if (!occ || !(!editCtxActive || occ.inside)) return null;
      return occ;
    },
    [occurrenceById, editCtxActive],
  );

  /** Every visible slot port, and the links joining them. */
  const ports = useMemo(
    () =>
      resolution.occurrences
        .filter((o) => !editCtxActive || o.inside)
        .flatMap((o) =>
          portsOf(o, prototypes.find((p) => p.id === o.prototypeId), instanceNodeById.get(o.instanceId), snapshot?.document.links),
        ),
    [resolution, prototypes, editCtxActive, instanceNodeById, snapshot?.document.links],
  );
  const links = useMemo(
    () =>
      (snapshot?.document.links ?? []).flatMap((link) => {
        // a shared (static) slot has a port on every instance: use the linked one
        const from = ports.find((p) => p.direction === "output" && p.instanceId === link.from.instance && p.key === link.from.slot);
        const to = ports.find((p) => p.direction === "input" && p.instanceId === link.to.instance && p.key === link.to.slot);
        return from && to ? [{ id: link.id, curve: linkCurve(from, to) }] : [];
      }),
    [snapshot?.document.links, ports],
  );

  /** The handle box of the one selected root object, if it can have one. */
  const handleBox = useMemo(() => {
    if (tool !== "select" || (selectedInstances ?? []).length !== 1 || (snapshot?.selection.length ?? 0) > 0) return null;
    const occ = occurrenceById.get(selectedInstances![0]);
    if (!occ || occ.depth !== 0 || occ.instanceId < 0 || editCtxActive) return null;
    const proto = prototypes.find((p) => p.id === occ.prototypeId);
    if (!proto) return null;
    const node = instanceNodeById.get(occ.instanceId);
    const sized = ["width", "height"].every((key) => proto.properties.some((p) => p.key === key && p.scope === "Instance"));
    const local = sized
      ? { x: 0, y: 0, w: Number(propertyOf(proto, node, "width")), h: Number(propertyOf(proto, node, "height")) }
      : unionBBox(entitiesBBox(proto.drawing ?? []), drawCmdsBBox(occ.standIn ?? instanceFrames.get(occ.instanceId) ?? []));
    const box = instanceBox(local, occ.world);
    return box ? { id: occ.instanceId, box, sized } : null;
  }, [tool, selectedInstances, snapshot?.selection, occurrenceById, editCtxActive, prototypes, instanceNodeById, instanceFrames]);

  /** Instance hotspot handle under the pointer (screen-space, 16.5). */
  const hitInstanceHotspot = useCallback(
    (sx: number, sy: number, cam: Cam): { occ: ResolvedOccurrence; handle: ReturnType<typeof occurrenceHotspots>[number] } | null => {
      if (tool !== "select" || (selectedInstances ?? []).length !== 1) return null;
      const occ = instanceHotspotHandles(selectedInstances![0]);
      if (!occ) return null;
      const node = instanceNodeById.get(occ.instanceId);
      const proto = prototypes.find((p) => p.id === occ.prototypeId);
      const drag = preview?.instanceHotspot;
      const override =
        drag && drag.instanceId === occ.instanceId
          ? new Map([[drag.key, drag.local]])
          : undefined;
      for (const h of occurrenceHotspots(occ, proto, node, override)) {
        const s = {
          x: (h.world.x + cam.pan_x) * cam.zoom,
          y: (h.world.y + cam.pan_y) * cam.zoom,
        };
        if (Math.hypot(s.x - sx, s.y - sy) <= HOTSPOT_HIT_PX) return { occ, handle: h };
      }
      return null;
    },
    [tool, selectedInstances, instanceHotspotHandles, instanceNodeById, prototypes, preview],
  );

  // ---- activity indicators: boxes waiting on a long-running operation.
  // They animate on their own small overlay canvas, so a spinning ring never
  // repaints the whole drawing.
  const activity = useRef(new ActivityTracker()).current;
  const overlayRef = useRef<HTMLCanvasElement | null>(null);
  const badgesRef = useRef(new Map<string, { x: number; y: number; w: number }>());
  const overlayRaf = useRef(0);
  const paintOverlay = useCallback(() => {
    overlayRaf.current = 0;
    const cv = overlayRef.current;
    const ctx = cv?.getContext("2d");
    if (!cv || !ctx) return;
    const dpr = window.devicePixelRatio || 1;
    const [pw, ph] = [Math.round(viewport.width * dpr), Math.round(viewport.height * dpr)];
    if (cv.width !== pw || cv.height !== ph) {
      cv.width = pw;
      cv.height = ph;
    }
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.clearRect(0, 0, viewport.width, viewport.height);
    const now = performance.now();
    for (const [id, box] of badgesRef.current) {
      drawActivityBadge(ctx, box, activity.state(id, now), now, activity.fade(id, now));
    }
    if (activity.animating(now)) overlayRaf.current = requestAnimationFrame(paintOverlay);
  }, [activity, viewport.width, viewport.height]);
  useEffect(() => {
    for (const f of snapshot?.script_frames ?? []) activity.feed(f.script_id, (f.busy ?? 0) > 0, f.aborted ?? 0);
    if (!overlayRaf.current) overlayRaf.current = requestAnimationFrame(paintOverlay);
  }, [snapshot?.script_frames, activity, paintOverlay]);
  // ---- run buttons (#137): a play button above boxes whose prototype has a
  // `run` button property. Drawn with the drawing; the screen rectangles are
  // kept for hit-testing so a press never selects or drags.
  const runButtonsRef = useRef(new Map<number, { rect: ScreenRect; label: string; key: string }>());
  const togglesRef = useRef(new Map<number, { rect: ScreenRect; label: string; key: string; on: boolean; locked: boolean }>());
  const [hint, setHint] = useState<string | undefined>(undefined);
  const pressProperty = useCallback(
    (id: number, key: string, value?: unknown) => {
      const last = instanceNodeById.get(id)?.propertyValues?.[key];
      void setInstanceProperty(id, key, value ?? pressValue(last))
        .then(onCommandRun)
        .catch((err) => console.error(`pressing ${key} failed:`, err));
    },
    [instanceNodeById, onCommandRun],
  );
  const pressRun = useCallback(
    (id: number, key: string) => {
      // the ring shows at once, before the call starts
      activity.press(String(id));
      if (!overlayRaf.current) overlayRaf.current = requestAnimationFrame(paintOverlay);
      pressProperty(id, key);
    },
    [activity, paintOverlay, pressProperty],
  );
  /** The button or switch drawn on a box under a world point, if any. */
  const bodyTargetAt = useCallback(
    (world: WorldPoint): (BodyControl & { id: number; prototypeId: number }) | null => {
      if (editCtxActive) return null;
      for (const o of [...resolution.occurrences].reverse()) {
        if (o.depth !== 0 || o.instanceId < 0 || !o.bbox) continue;
        const proto = prototypes.find((p) => p.id === o.prototypeId);
        const control = bodyControlAt(proto, instanceNodeById.get(o.instanceId), o.bbox, world.x, world.y);
        if (control) return { ...control, id: o.instanceId, prototypeId: o.prototypeId };
      }
      return null;
    },
    [editCtxActive, resolution, prototypes, instanceNodeById],
  );
  const toggleAt = useCallback((sx: number, sy: number) => {
    for (const [id, t] of togglesRef.current) if (inRect(t.rect, sx, sy)) return { id, ...t };
    return null;
  }, []);
  const runButtonAt = useCallback((sx: number, sy: number) => {
    for (const [id, b] of runButtonsRef.current) if (inRect(b.rect, sx, sy)) return { id, ...b };
    return null;
  }, []);
  const releasePush = useCallback(
    (id: number) => pressProperty(id, "down", false),
    [pressProperty],
  );
  useEffect(
    () => () => {
      cancelAnimationFrame(overlayRaf.current);
      // React StrictMode mounts twice: a stale id would block every later frame
      overlayRaf.current = 0;
    },
    [],
  );

  // ---- painting
  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    // kept in main memory: a GPU-backed canvas can turn black in WebKitGTK
    // after the window loses focus, and then ignores further drawing (#104)
    const screen = canvas.getContext("2d", { willReadFrequently: true });
    // everything is drawn off screen and copied in one go, so that a frame is
    // never shown half painted (#109)
    const buffer = (bufferRef.current ??= document.createElement("canvas"));
    const ctx = buffer.getContext("2d", { willReadFrequently: true });
    if (!screen || !ctx) return;

    const dpr = window.devicePixelRatio || 1;
    const w = viewport.width;
    const h = viewport.height;
    // assigning a size clears the canvas, so only on a real change; a scaled
    // display gives fractions, which the canvas would never equal
    const [pw, ph] = [Math.round(w * dpr), Math.round(h * dpr)];
    // hidden (behind Home) there is nothing to paint, and nothing to copy
    if (pw === 0 || ph === 0) return;
    for (const surface of [canvas, buffer]) {
      if (surface.width !== pw || surface.height !== ph) {
        surface.width = pw;
        surface.height = ph;
      }
    }
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);

    // The canvas is ALWAYS white, independent of the app theme.
    ctx.fillStyle = CANVAS_BG;
    ctx.fillRect(0, 0, w, h);

    drawGrid(ctx, camera, w, h, snap ? SNAP_GRID : null);
    const badges = new Map<string, { x: number; y: number; w: number }>();
    const runButtons = new Map<number, { rect: ScreenRect; label: string; key: string }>();
    const toggles: typeof togglesRef.current = new Map();
    setCullView({ w, h });

    const docEntities = snapshot?.document.entities ?? [];
    const selection = snapshot?.selection ?? [];

    // script frames (M6.12): per-entity frames (entity_id set) + M16
    // instance-dispatch frames (entity_id null, script_id = InstanceId string)
    const frames = snapshot?.script_frames ?? [];
    const frameByEntity = new Map<number, (typeof frames)[number]>();
    for (const f of frames) {
      if (f.entity_id != null) frameByEntity.set(f.entity_id, f);
    }

    // ---- M16 (16.5): content OUTSIDE the active edit context renders faded
    // (§5.4 editing isolation). Entities fade via cloned styles (drawEntity
    // owns globalAlpha); script drawables fade via a globalAlpha wrapper.
    const fadeRoot = editCtxActive && !resolution.rootEntitiesInside;
    const faded = (e: Entity): Entity =>
      fadeRoot ? { ...e, style: { ...e.style, opacity: e.style.opacity * EDIT_CONTEXT_FADE } } : e;

    // faded root scene (only while editing — otherwise it IS the active set)
    if (editCtxActive) {
      for (const e of docEntities) drawEntity(ctx, faded(e), camera);
      for (const e of docEntities) {
        if (e.kind !== "Scripted") continue;
        const frame = frameByEntity.get(e.id);
        if (frame?.draw && frame.draw.length > 0) {
          ctx.globalAlpha = EDIT_CONTEXT_FADE;
          drawDrawCmds(ctx, frame.draw, e.anchor, camera);
          ctx.globalAlpha = 1;
        }
      }
    }

    // ---- the ACTIVE (pickable/selectable) entity set: the edited
    // definition's drawing while editing, the root scene otherwise.
    const painted = activeEntities.map(applyPreview).map(paths.preview);
    for (const e of painted) {
      // a scripted entity's own frame replaces the placeholder box
      if (e.kind === "Scripted" && (frameByEntity.get(e.id)?.draw?.length ?? 0) > 0) continue;
      if (e.id === textEdit?.id) continue; // the text box on top shows it
      drawEntity(ctx, e, camera);
    }

    // ---- scripted entities (M6.12): paint the latest DrawList frame,
    // translated by the instance anchor + camera. Frame lookup from the
    // snapshot's script_frames (state.rs ScriptFrameState.draw).
    for (const e of painted) {
      if (e.kind !== "Scripted") continue;
      const frame = frameByEntity.get(e.id);
      if (frame?.draw && frame.draw.length > 0) {
        drawDrawCmds(ctx, frame.draw, e.anchor, camera);
      }
    }

    // ---- M16 (16.5): instance tree — resolved occurrences in DFS order
    // (parents before children; the edited definition paints last / on top).
    // Script drawables are keyed by INSTANCE id (§5.4: `args.id` of an
    // instance dispatch is the InstanceId string; entity_id is null on those
    // frames) and re-transformed by the occurrence's operator transforms +
    // world placement.
    const frameByInstance = new Map<number, (typeof frames)[number]>();
    for (const f of frames) {
      if (f.entity_id != null) continue;
      const n = Number(f.script_id);
      if (Number.isFinite(n)) frameByInstance.set(n, f);
    }
    for (const occ of resolution.occurrences) {
      const fade = editCtxActive && !occ.inside;
      const drawList = fade
        ? occ.entities.map((e) => ({ ...e, style: { ...e.style, opacity: e.style.opacity * EDIT_CONTEXT_FADE } }))
        : occ.entities;
      for (const e of drawList) drawEntity(ctx, e, camera);
      const frame = frameByInstance.get(occ.instanceId);
      const cmds = occ.standIn ?? frame?.draw;
      if (cmds && cmds.length > 0) {
        if (fade) ctx.globalAlpha = EDIT_CONTEXT_FADE;
        drawPlacedCmds(ctx, transformDrawCmds(cmds, occ.hotspotTransforms, IDENTITY_PLACEMENT), occ.world, camera);
        if (fade) ctx.globalAlpha = 1;
      }
      if (frame?.error) {
        // a script that never drew leaves no box: mark the placement point
        const b = occ.bbox ?? { x: occ.world.origin[0], y: occ.world.origin[1], w: 0, h: 0 };
        drawScriptErrorBadge(ctx, { anchor: { x: b.x, y: b.y }, size: { width: b.w, height: b.h } }, camera);
      }
      {
        const b = occ.bbox ?? { x: occ.world.origin[0], y: occ.world.origin[1], w: 0, h: 0 };
        const s = worldToScreen({ x: b.x, y: b.y }, camera);
        badges.set(String(occ.instanceId), { x: s.x, y: s.y, w: b.w * camera.zoom });
        const run = occ.depth === 0 && occ.instanceId >= 0 && !editCtxActive && camera.zoom >= RUN_MIN_ZOOM && occ.bbox
          ? runButtonOf(prototypes.find((p) => p.id === occ.prototypeId)?.properties)
          : null;
        if (run) {
          const rect = runButtonRect({ x: s.x, y: s.y, w: b.w * camera.zoom });
          drawRunButton(ctx, rect);
          runButtons.set(occ.instanceId, { rect, label: run.label, key: run.key });
        }
        const proto = occ.depth === 0 && occ.instanceId >= 0 && !editCtxActive && camera.zoom >= RUN_MIN_ZOOM && occ.bbox
          ? prototypes.find((p) => p.id === occ.prototypeId)
          : undefined;
        const mode = proto && toggleOf(proto.properties);
        if (mode) {
          const rect = toggleRect({ x: s.x, y: s.y, w: b.w * camera.zoom }, !!run);
          const state = toggleState(
            propertyOf(proto, instanceNodeById.get(occ.instanceId), mode.key),
            snapshot?.slot_values?.[String(occ.instanceId)]?.inputs?.[mode.key],
          );
          drawToggle(ctx, rect, state);
          toggles.set(occ.instanceId, { rect, label: mode.label, key: mode.key, ...state });
        }
      }
      // §5.4: a cyclic placement surfaces as an error badge — never a hang
      if (occ.broken && occ.bbox) {
        const b = occ.bbox;
        ctx.save();
        ctx.strokeStyle = "#dc2626";
        ctx.lineWidth = 1.5;
        ctx.setLineDash([4, 3]);
        ctx.strokeRect(
          (b.x + camera.pan_x) * camera.zoom,
          (b.y + camera.pan_y) * camera.zoom,
          b.w * camera.zoom,
          b.h * camera.zoom,
        );
        ctx.setLineDash([]);
        ctx.font = "10px ui-monospace, monospace";
        ctx.fillStyle = "#dc2626";
        ctx.textBaseline = "bottom";
        ctx.fillText("cycle — placement not rendered", (b.x + camera.pan_x) * camera.zoom, (b.y + camera.pan_y) * camera.zoom - 2);
        ctx.restore();
      }
    }

    const zIndexOf = new Map(activeEntities.map((e, i) => [e.id, i + 1] as const));
    if (!fadeRoot) {
      for (const id of selection) {
        const e = painted.find((en) => en.id === id);
        if (!e || e.id === paths.editingId) continue; // its nodes show instead
        const idx = zIndexOf.get(id) ?? 1;
        drawSelectionOverlay(ctx, e, camera, {
          dashPhase,
          zIndex: idx,
          handles: selection.length === 1 && !preview?.move,
          rotateDeg: preview?.rotate?.id === id ? preview.rotate.rotation : null,
        });
      }
    }

    // ---- hotspot handles (M14.7): single selected scripted instance only.
    // Instance-mode current points are live handles; prototype-mode points
    // render the locked/shared visual (draw.ts).
    if (!fadeRoot && selection.length === 1) {
      const e = painted.find((en) => en.id === selection[0] && en.kind === "Scripted");
      if (e) {
        for (const hs of resolvedHotspots(e)) {
          drawHotspotHandle(ctx, hs, e.anchor, camera, { active: hs.mode !== "Prototype" });
        }
      }
    }

    // ---- M16 (16.5): instance selection overlays + operator handles.
    for (const id of selectedInstances ?? []) {
      const occ = occurrenceById.get(id);
      if (!occ || occ.instanceId < 0 || !occ.bbox || (editCtxActive && !occ.inside)) continue;
      drawInstanceOverlay(ctx, occ.bbox, `#${occ.instanceId} ${occ.prototypeName}`, camera, dashPhase);
      // placement-origin cross (what a drag-move commits)
      const s = {
        x: (occ.world.origin[0] + camera.pan_x) * camera.zoom,
        y: (occ.world.origin[1] + camera.pan_y) * camera.zoom,
      };
      ctx.strokeStyle = "#1f6feb";
      ctx.lineWidth = 1.25;
      ctx.beginPath();
      ctx.moveTo(s.x - 5, s.y);
      ctx.lineTo(s.x + 5, s.y);
      ctx.moveTo(s.x, s.y - 5);
      ctx.lineTo(s.x, s.y + 5);
      ctx.stroke();
    }

    if (handleBox) drawBoxHandles(ctx, handleBox.box.entity, camera);

    // single selected instance → its prototype's instance-mode operator
    // handles, in world space, def shape/color (§5.4); the dragged one glows.
    if ((selectedInstances ?? []).length === 1) {
      const occ = instanceHotspotHandles(selectedInstances![0]);
      if (occ) {
        const node = instanceNodeById.get(occ.instanceId);
        const proto = prototypes.find((p) => p.id === occ.prototypeId);
        const drag = preview?.instanceHotspot;
        const override =
          drag && drag.instanceId === occ.instanceId
            ? new Map([[drag.key, drag.local]])
            : undefined;
        for (const h of occurrenceHotspots(occ, proto, node, override)) {
          const hs: HotspotHandle = {
            key: h.key,
            label: h.shared ? `${h.label} (shared)` : h.label,
            mode: h.shared ? "Prototype" : "Instance",
            point: h.world,
            reference: h.reference,
            shape: h.shape,
            color: h.color,
          };
          drawHotspotHandle(ctx, hs, { x: 0, y: 0 }, camera, { active: true });
        }
      }
    }

    // ---- slot links and ports (DESIGN §5.5)
    const selectedSet = new Set(selectedInstances ?? []);
    const lit = (id: number) => selectedLinks.includes(id) || (tool === "select" && hoverLink === id);
    for (const link of links) if (!lit(link.id)) drawLink(ctx, link.curve, camera);
    // picked and pointed-at links on top
    for (const link of links) {
      if (lit(link.id)) drawLink(ctx, link.curve, camera, { highlight: true, selected: selectedLinks.includes(link.id) });
    }
    if (linkDrag) {
      const end = linkDrag.target ?? linkDrag.to;
      const [a, b] = linkDrag.from.direction === "output" ? [linkDrag.from, end] : [end, linkDrag.from];
      drawLink(ctx, linkCurve(a, b), camera, { preview: true, highlight: !!linkDrag.target });
    }
    if (tool === "select" || linkDrag) {
      for (const port of ports) {
        // a box may have thousands: paint those in view
        const at = worldToScreen(port, camera);
        if (at.x < -200 || at.y < -20 || at.x > w + 200 || at.y > h + 20) continue;
        const hot = [hoverPort, linkDrag?.from, linkDrag?.target].some(
          (p) => p && p.instanceId === port.instanceId && p.key === port.key && p.direction === port.direction,
        );
        const named = hot || !!linkDrag || selectedSet.has(port.instanceId);
        const values = snapshot?.slot_values?.[String(port.instanceId)];
        const value = values?.[port.direction === "input" ? "inputs" : "outputs"]?.[port.key];
        drawPort(ctx, port, camera, { highlight: hot, label: named ? portLabel(port.label, value) : undefined });
      }
    }

    // ---- script error badges (M6.9): red marker on failing scripted entities
    for (const e of painted) {
      if (e.kind === "Scripted" && frameByEntity.get(e.id)?.error) {
        drawScriptErrorBadge(ctx, e, camera);
      }
      if (e.kind === "Scripted") {
        const s = worldToScreen(e.anchor, camera);
        badges.set(String(e.id), { x: s.x, y: s.y, w: e.size.width * camera.zoom });
      }
    }
    badgesRef.current = badges;
    runButtonsRef.current = runButtons;
    togglesRef.current = toggles;
    if (!overlayRaf.current) overlayRaf.current = requestAnimationFrame(paintOverlay);

    paths.draw(ctx, camera);
    if (marquee) drawMarquee(ctx, marquee, camera, dashPhase, marquee.crossing);
    if (creation) drawCreationPreview(ctx, creation, tool, camera, dashPhase);

    // ---- insert placement (M16 16.4): live wireframe of the chosen
    // prototype's base drawing under the cursor (identity transform).
    if (tool === "insert" && insertPrototype && insertCursor) {
      drawInsertPreview(ctx, insertPrototype.drawing ?? [], insertCursor, camera, dashPhase);
    }
    setCullView(null);
    screen.setTransform(1, 0, 0, 1, 0, 0);
    screen.drawImage(buffer, 0, 0);
  }, [camera, snapshot, viewport, dashPhase, creation, tool, snap, marquee, preview, applyPreview, resolvedHotspots, insertPrototype, insertCursor, editCtxActive, resolution, occurrenceById, selectedInstances, instanceHotspotHandles, instanceNodeById, ports, links, hoverPort, hoverLink, selectedLinks, linkDrag, textEdit, handleBox, surface, paths.version, paintOverlay, prototypes]);

  // ---- debounced camera sync to backend
  const cameraTimer = useRef<ReturnType<typeof setTimeout> | null>(null);
  const syncCamera = useCallback((cam: typeof camera) => {
    cameraDirty.current = true;
    // many wheel/pointer events can arrive per frame: keep the newest camera
    // and render once per animation frame (#135)
    cameraRef.current = cam;
    pendingCamera.current = cam;
    if (!cameraFrame.current) {
      cameraFrame.current = requestAnimationFrame(() => {
        cameraFrame.current = 0;
        const next = pendingCamera.current;
        pendingCamera.current = null;
        if (next) setCamera(next);
      });
    }
    if (cameraTimer.current) clearTimeout(cameraTimer.current);
    cameraTimer.current = setTimeout(() => {
      cameraDirty.current = false;
      onCameraSent(cam);
      void cameraSet(cam, {
        width: containerRef.current?.clientWidth ?? 0,
        height: containerRef.current?.clientHeight ?? 0,
      }).catch(() => {});
    }, 150);
  }, [onCameraSent]);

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

  /** Live update while a handle is dragged: only the newest point is sent. */
  const sendHotspot = useMemo(() => latestOnly(configureInstance), []);
  const sendBox = useMemo(() => latestOnly(configureInstance), []);

  // ------------------------------------------------------------- construction

  const stepHint = (c: Construct): string => {
    const construction = c.prototype.construction!;
    if (c.step == null) {
      const second: Record<string, string> = { box: "the opposite corner", segment: "the end point", circle: "the radius" };
      return second[construction.base] ?? "the position";
    }
    const key = construction.steps[c.step];
    return c.prototype.hotspots.find((h) => h.key === key)?.label ?? key;
  };

  /** Move on to the next hotspot step, or finish the object. */
  const advanceConstruction = (c: Construct) => {
    c.step = c.step == null ? 0 : c.step + 1;
    if (c.step < c.prototype.construction!.steps.length) {
      setConstructHint(stepHint(c));
      return;
    }
    constructRef.current = null;
    setConstructHint(null);
    // the last update is on its way: close the undo step after it
    void c.applied
      .then(() => runCommand("history.end"))
      .then(() => c.id)
      .then((id) => {
        if (id == null) return;
        onSelect(targetsOf([], [id]));
        onCommandRun();
      });
  };

  /** The pointer moved (or clicked) at `world`: update the unfinished object. */
  const shapeConstruction = (c: Construct, world: WorldPoint): Promise<void> => {
    if (c.step == null) {
      const size = {
        width: Number(propertyOf(c.prototype, undefined, "width")) || 140,
        height: Number(propertyOf(c.prototype, undefined, "height")) || 90,
      };
      const moved = Math.hypot(world.x - c.first.x, world.y - c.first.y) * cameraRef.current.zoom >= CLICK_THRESHOLD_PX;
      c.pose = basePose(c.prototype.construction!.base, c.first, moved ? world : null, size);
      const { origin, axisU, axisV, properties } = c.pose;
      return (c.applied = c.send({ origin, axisU, axisV, properties }));
    }
    const local = applyPoint(invertPlacement(c.pose), [world.x, world.y]);
    return (c.applied = c.send({ hotspots: { [c.prototype.construction!.steps[c.step]]: local } }));
  };

  const constructionClick = (world: WorldPoint) => {
    const prototype = constructPrototype;
    if (!prototype?.construction) return;
    let c = constructRef.current;
    if (!c) {
      // placing, shaping (or cancelling) the object is one undo step
      const id = runCommand("history.begin").then(() => instantiatePrototype(prototype.id, world.x, world.y));
      const send = latestOnly(async (config: Omit<InstanceConfig, "instanceId">) => {
        const instanceId = await id;
        if (instanceId != null) await configureInstance({ instanceId, ...config });
      });
      const pose = basePose("point", world, null, { width: 0, height: 0 });
      c = { prototype, id, send, first: world, step: null, pose, applied: Promise.resolve() };
      constructRef.current = c;
      void id.then(onCommandRun).catch((err) => console.error("construct: placement failed:", err));
      if (baseClicks(prototype.construction.base) === 1) {
        void shapeConstruction(c, world);
        advanceConstruction(c);
      } else {
        setConstructHint(stepHint(c));
      }
      return;
    }
    void shapeConstruction(c, world);
    advanceConstruction(c);
  };

  // leaving the tool (Escape) or switching shapes discards the unfinished object
  useEffect(() => {
    const c = constructRef.current;
    if (!c || (tool === "construct" && c.prototype.id === constructPrototype?.id)) return;
    constructRef.current = null;
    setConstructHint(null);
    void c.applied
      .then(() => c.id)
      .then((id) => (id == null ? undefined : instanceDelete(id)))
      .then(() => runCommand("history.end"))
      .then(onCommandRun)
      .catch((err) => console.error("construct: cancel failed:", err));
  }, [tool, constructPrototype?.id, onCommandRun]);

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

      // ---- run buttons and push buttons act before anything is selected or dragged (#137)
      if (tool === "select" && !ev.shiftKey) {
        const run = runButtonAt(sx, sy);
        if (run) {
          pressRun(run.id, run.key);
          dragRef.current = null;
          return;
        }
        const toggle = toggleAt(sx, sy);
        if (toggle) {
          // while an input feeds it, a click changes nothing
          if (!toggle.locked) pressProperty(toggle.id, toggle.key, !toggle.on);
          dragRef.current = null;
          return;
        }
        const control = bodyTargetAt(world);
        if (control?.kind === "switch") {
          const proto = prototypes.find((p) => p.id === control.prototypeId)!;
          const edit = switchEdit(instanceNodeById.get(control.id), proto, control.index, snapshot?.slot_values?.[String(control.id)]?.inputs);
          if (edit) pressProperty(control.id, edit.key, edit.value);
          dragRef.current = null;
          return;
        }
        if (control) {
          const push = control.id;
          activity.press(String(push));
          if (!overlayRaf.current) overlayRaf.current = requestAnimationFrame(paintOverlay);
          dragRef.current = { kind: "push", id: push };
          const node = instanceNodeById.get(push);
          // `which` first: the box acts when `press` changes
          void (node?.propertyValues?.which === undefined && control.index === 0
            ? Promise.resolve()
            : setInstanceProperty(push, "which", control.index + 1))
            .then(() => setInstanceProperty(push, "press", pressValue(node?.propertyValues?.press)))
            .then(() => setInstanceProperty(push, "down", true))
            .then(onCommandRun)
            .catch((err) => console.error("push failed:", err));
          return;
        }
      }

      // ---- pen tool and node editing
      const raw: [number, number] = [world.x, world.y];
      const grid = snap ? snapPoint(world) : world;
      if (paths.pointerDown(raw, [grid.x, grid.y], cam)) return;

      // ---- M16 insert placement: press → release commits; the preview
      // already follows the pointer, so release position is the commit point.
      if (tool === "insert") {
        dragRef.current = { kind: "insert", start: world };
        setInsertCursor(snap ? snapPoint(world) : world);
        return;
      }

      if (tool === "construct") {
        dragRef.current = { kind: "construct", sx, sy };
        constructionClick(snap ? snapPoint(world) : world);
        return;
      }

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
      // M16 (16.5): with an edit context active the pickable set is the
      // edited definition's drawing (root scene is faded + unpickable).
      const entities = activeEntities;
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
          if (h && isLineEnd(h)) {
            dragRef.current = { kind: "lineEnd", id: e.id, end: h };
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

      // 1.55) slot ports: drag from one to another to link them
      const port = hitPort(ports, world, HOTSPOT_HIT_PX / cam.zoom);
      if (port) {
        dragRef.current = { kind: "link", from: port };
        setLinkDrag({ from: port, to: world, target: null });
        setCursor("crosshair");
        return;
      }

      // 1.6) M16 (16.5): hotspot OPERATOR handles of the single selected
      // instance — drag updates the prototype-local current (inverse
      // placement transform), the derived operator previews client-side,
      // release commits `prototype.hotspot.set {instanceId, key, current}`.
      const instHs = hitInstanceHotspot(sx, sy, cam);
      if (instHs) {
        void runCommand("history.begin"); // the whole drag is one undo step
        dragRef.current = {
          kind: "instanceHotspot",
          instanceId: instHs.handle.instanceId,
          key: instHs.handle.key,
        };
        setPreview({
          instanceHotspot: {
            instanceId: instHs.handle.instanceId,
            key: instHs.handle.key,
            local: instHs.handle.local,
          },
        });
        setCursor("grabbing");
        return;
      }

      // 1.7) resize / rotate handles of the selected object
      const grip = handleBox && hitHandle(handleScreenPositions(handleBox.box.entity, cam), sx, sy);
      if (handleBox && grip) {
        void runCommand("history.begin"); // the whole drag is one undo step
        dragRef.current = { kind: "box", handle: grip, start: world, ...handleBox };
        setCursor(grip === "rotate" ? "grabbing" : cursorForHandle(grip));
        return;
      }

      // 1.8) links are drawn over the objects, so they are picked before them
      const link = links.find((l) => nearCurve(l.curve, world, PICK_TOLERANCE_PX / cam.zoom));
      if (link) {
        const picked = selectedLinks.includes(link.id);
        const kept = targetsOf(selection, selectedInstances ?? []);
        if (ev.shiftKey) {
          onSelect(kept, picked ? selectedLinks.filter((id) => id !== link.id) : [...selectedLinks, link.id]);
        } else if (!picked) {
          onSelect([], [link.id]);
        }
        return;
      }

      // 2) entity picking → move or (shift-)select
      const hit = pickEntity(entities, world, PICK_TOLERANCE_PX / cam.zoom);
      if (hit) {
        if (ev.shiftKey) {
          // shift-click toggles membership
          const ids = selection.includes(hit.id)
            ? selection.filter((id) => id !== hit.id)
            : [...selection, hit.id];
          onSelect(targetsOf(ids, selectedInstances ?? []), selectedLinks);
          return;
        }
        if (!selection.includes(hit.id)) {
          // plain click on an unselected entity: select it and start moving it
          onSelect(targetsOf([hit.id], []));
        }
        const ids = selection.includes(hit.id) ? selection : [hit.id];
        dragRef.current = { kind: "move", start: world, ids };
        setCursor("move");
        return;
      }

      // 2.5) M16 (16.5): instance picking (resolved bbox, deepest first) —
      // click-select, shift-click toggles, press starts a placement drag.
      const occ = pickInstanceOccurrence(world, PICK_TOLERANCE_PX / cam.zoom);
      if (occ) {
        const prev = selectedInstances ?? [];
        let next: number[];
        if (ev.shiftKey) {
          next = prev.includes(occ.instanceId)
            ? prev.filter((id) => id !== occ.instanceId)
            : [...prev, occ.instanceId];
        } else if (!prev.includes(occ.instanceId)) {
          next = [occ.instanceId];
        } else {
          next = prev;
        }
        // clicking an object drops the entities, unless shift-adding
        if (ev.shiftKey || !prev.includes(occ.instanceId)) onSelect(targetsOf(ev.shiftKey ? selection : [], next), ev.shiftKey ? selectedLinks : []);
        const starts = new Map<number, [number, number]>();
        for (const id of next) {
          const o = occurrenceById.get(id);
          if (o) starts.set(id, [o.world.origin[0], o.world.origin[1]]);
        }
        dragRef.current = { kind: "instanceMove", start: world, ids: next.filter((id) => starts.has(id)), starts };
        setCursor("move");
        return;
      }

      // 3) empty space → marquee (window) selection; shift adds to selection
      dragRef.current = { kind: "marquee", start: world, current: world, additive: ev.shiftKey };
      setMarquee({ x: world.x, y: world.y, w: 0, h: 0, crossing: false });
    },
    [tool, snapshot, screenToWorld, screenPos, snap, onCommandRun, runButtonAt, toggleAt, bodyTargetAt, pressProperty, prototypes, applyPreview, hitHotspot, activeEntities, hitInstanceHotspot, pickInstanceOccurrence, selectedInstances, onSelect, occurrenceById, ports, links, selectedLinks, constructPrototype, handleBox, paths],
  );

  // ------------------------------------------------------------- move
  const onPointerMove = useCallback(
    (ev: React.PointerEvent) => {
      const cam = cameraRef.current;
      const drag = dragRef.current;
      const { sx, sy } = screenPos(ev.clientX, ev.clientY);

      if (!drag) {
        const world = screenToWorld(ev.clientX, ev.clientY, cam);
        const grid = snap ? snapPoint(world) : world;
        if (paths.pointerMove([world.x, world.y], [grid.x, grid.y], cam, ev.ctrlKey)) return;
      }

      // ---- hover cursor (no active drag)
      if (!drag) {
        const world = screenToWorld(ev.clientX, ev.clientY, cam);
        // M16 insert placement: the preview anchor tracks the pointer
        // (snapped to the grid when snap is on — "snap to existing point-
        // snapping if cheap").
        if (tool === "insert") {
          setInsertCursor(snap ? snapPoint(world) : world);
          return;
        }
        if (tool === "construct") {
          const c = constructRef.current;
          if (c) void shapeConstruction(c, snap ? snapPoint(world) : world);
          return;
        }
        if (tool === "select") {
          const run = runButtonAt(sx, sy);
          if (run) {
            setHint(run.label);
            setCursor("pointer");
            return;
          }
          const toggle = toggleAt(sx, sy);
          if (toggle) {
            setHint(`${toggle.label}: ${toggle.on ? "on" : "off"}${toggle.locked ? " (set by its input)" : ""}`);
            setCursor(toggle.locked ? "not-allowed" : "pointer");
            return;
          }
          const control = bodyTargetAt(world);
          if (control) {
            setHint(control.kind === "push" ? "Push" : "Switch");
            setCursor("pointer");
            return;
          }
          setHint(undefined);
        }
        const over = tool === "select" ? hitPort(ports, world, HOTSPOT_HIT_PX / cam.zoom) : null;
        setHoverPort(over);
        const overLink = over ? undefined : links.find((l) => nearCurve(l.curve, world, PICK_TOLERANCE_PX / cam.zoom));
        setHoverLink(overLink?.id ?? null);
        if (over) {
          setCursor("crosshair");
          return;
        }
        const entities = activeEntities;
        const selection = snapshot?.selection ?? [];
        const hs = hitHotspot(entities, selection, sx, sy, cam);
        if (hs) {
          // shared/prototype-mode points are locked; only live ones grab
          setCursor(hs.mode === "Prototype" ? "not-allowed" : "grab");
          return;
        }
        // M16 (16.5): instance operator handles + instance bodies
        const ihs = hitInstanceHotspot(sx, sy, cam);
        if (ihs) {
          setCursor("grab");
          return;
        }
        const grip = handleBox && hitHandle(handleScreenPositions(handleBox.box.entity, cam), sx, sy);
        if (grip) {
          setCursor(cursorForHandle(grip));
          return;
        }
        if (overLink) {
          setCursor("pointer");
          return;
        }
        if (pickInstanceOccurrence(world, PICK_TOLERANCE_PX / cam.zoom)) {
          setCursor("move");
          return;
        }
        setCursor(hoverCursor(snapshot, entities, world, cam, sx, sy, tool, spaceRef.current));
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
            const entities = activeEntities;
            const primary = entities.find((e) => e.id === drag.ids[0]);
            if (primary) delta = snappedMoveDelta(primary, delta, SNAP_GRID);
          }
          setPreview({ move: { dx: delta.x, dy: delta.y } });
          return;
        }
        case "instanceMove": {
          // M16 (16.5): placement drag — the preview re-derives the whole
          // subtree through `originOverride` in the resolution.
          const world = screenToWorld(ev.clientX, ev.clientY, cam);
          let dx = world.x - drag.start.x;
          let dy = world.y - drag.start.y;
          if (snap) {
            const primary = drag.starts.get(drag.ids[0]);
            if (primary) {
              dx = snapVal(primary[0] + dx) - primary[0];
              dy = snapVal(primary[1] + dy) - primary[1];
            }
          }
          setPreview({ instanceMove: { ids: drag.ids, starts: drag.starts, dx, dy } });
          return;
        }
        case "instanceHotspot": {
          // M16 (16.5): pointer → PROTOTYPE-LOCAL current via the inverse
          // world placement; the derived operator preview runs at resolution.
          const world = screenToWorld(ev.clientX, ev.clientY, cam);
          const occ = occurrenceById.get(drag.instanceId);
          if (!occ) return;
          const local = applyPoint(invertPlacement(occ.world), [world.x, world.y]);
          setPreview({ instanceHotspot: { instanceId: drag.instanceId, key: drag.key, local } });
          // the script redraws the object while the handle moves
          void sendHotspot({ instanceId: drag.instanceId, hotspots: { [drag.key]: local } }).then(onCommandRun);
          return;
        }
        case "box": {
          const world = screenToWorld(ev.clientX, ev.clientY, cam);
          const { box, handle } = drag;
          // an object's box is not a line: it has no end points
          if (isLineEnd(handle)) return;
          const change =
            handle === "rotate"
              ? rotated(box, rotateEntity(box.entity, world, drag.start, box.entity.rotation_deg, ev.shiftKey ? ROTATE_SNAP_STEP : undefined))
              : resized(box, resizeEntity(box.entity, handle, snap ? snapPoint(world) : world), drag.sized);
          void sendBox({ instanceId: drag.id, ...change }).then(onCommandRun);
          return;
        }
        case "construct": {
          const c = constructRef.current;
          const world = screenToWorld(ev.clientX, ev.clientY, cam);
          if (c) void shapeConstruction(c, snap ? snapPoint(world) : world);
          return;
        }
        case "link": {
          const world = screenToWorld(ev.clientX, ev.clientY, cam);
          const over = hitPort(ports, world, HOTSPOT_HIT_PX / cam.zoom);
          setLinkDrag({ from: drag.from, to: world, target: over && linkEnds(drag.from, over) ? over : null });
          return;
        }
        case "lineEnd": {
          const world = screenToWorld(ev.clientX, ev.clientY, cam);
          const target = snap ? snapPoint(world) : world;
          const e = activeEntities.find((en) => en.id === drag.id);
          if (!e) return;
          setPreview({ line: moveEnd(e, drag.end, [target.x, target.y]) });
          return;
        }
        case "resize": {
          const world = screenToWorld(ev.clientX, ev.clientY, cam);
          const target = snap ? snapPoint(world) : world;
          const e = activeEntities.find((en) => en.id === drag.id);
          if (!e) return;
          const next = resizeEntity(e, drag.handle, target);
          setPreview({
            resize: { id: drag.id, anchor: next.anchor, w: next.size.width, h: next.size.height },
          });
          return;
        }
        case "rotate": {
          const world = screenToWorld(ev.clientX, ev.clientY, cam);
          const e = activeEntities.find((en) => en.id === drag.id);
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
            crossing: isCrossingDrag(drag.start, world),
          });
          return;
        }
        case "insert": {
          // keep the preview glued to the pointer during a placement drag
          const world = screenToWorld(ev.clientX, ev.clientY, cam);
          setInsertCursor(snap ? snapPoint(world) : world);
          return;
        }
      }
    },
    [screenToWorld, screenPos, syncCamera, snapshot, tool, snap, spaceHeld, hitHotspot, activeEntities, hitInstanceHotspot, pickInstanceOccurrence, occurrenceById, ports, links, constructPrototype, sendHotspot, onCommandRun, handleBox, sendBox],
  );

  // ------------------------------------------------------------- release
  const onPointerUp = useCallback(
    (ev: React.PointerEvent) => {
      if (paths.pointerUp()) return;
      const drag = dragRef.current;
      dragRef.current = null;
      if (!drag) return;

      const cam = cameraRef.current;

      switch (drag.kind) {
        case "push":
          releasePush(drag.id);
          return;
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
        case "instanceMove": {
          // M16 (16.5): commit `instance.transform {instanceId, origin}` per
          // dragged placement (children re-derive from the definition).
          const pv = preview?.instanceMove;
          setPreview(null);
          if (!pv || (Math.abs(pv.dx) < 1e-6 && Math.abs(pv.dy) < 1e-6)) return;
          void undoGroup(() =>
            Promise.allSettled(
              pv.ids.map((id) => {
                const s = pv.starts.get(id);
                if (!s) return Promise.resolve();
                return instanceTransform({ instanceId: id, origin: [s[0] + pv.dx, s[1] + pv.dy] });
              }),
            ),
          )
            .then(onCommandRun)
            .catch((err) => console.error("instance.transform failed (m16-backend lane?):", err));
          return;
        }
        case "instanceHotspot": {
          // commit the release point; keep the preview until it is applied
          const pv = preview?.instanceHotspot;
          if (!pv || pv.instanceId !== drag.instanceId || pv.key !== drag.key) {
            setPreview(null);
            void runCommand("history.end");
            return;
          }
          void sendHotspot({ instanceId: pv.instanceId, hotspots: { [pv.key]: pv.local } })
            .then(() => runCommand("history.end"))
            .then(() => {
              onCommandRun();
              if (dragRef.current == null) setPreview(null);
            });
          return;
        }
        case "box": {
          // close the undo step once the last update is applied
          void sendBox.settled().then(() => runCommand("history.end")).then(onCommandRun);
          return;
        }
        case "construct": {
          // press-drag-release also completes the base, like the basic tools
          const c = constructRef.current;
          const { sx, sy } = screenPos(ev.clientX, ev.clientY);
          if (c && c.step == null && Math.hypot(sx - drag.sx, sy - drag.sy) >= CLICK_THRESHOLD_PX) {
            const world = screenToWorld(ev.clientX, ev.clientY, cam);
            constructionClick(snap ? snapPoint(world) : world);
          }
          return;
        }
        case "link": {
          setLinkDrag(null);
          const world = screenToWorld(ev.clientX, ev.clientY, cam);
          const over = hitPort(ports, world, HOTSPOT_HIT_PX / cam.zoom);
          const ends = over && linkEnds(drag.from, over);
          if (!ends) return;
          void createLink(
            { instance: ends.from.instanceId, slot: ends.from.key },
            { instance: ends.to.instanceId, slot: ends.to.key },
          )
            .then(onCommandRun)
            .catch((err) => console.error("link.create failed:", err));
          return;
        }
        case "lineEnd": {
          const pv = preview?.line;
          setPreview(null);
          if (!pv) return;
          void runCommand("entity.update", { id: pv.id, points: pv.data, rotation_deg: 0 })
            .then(onCommandRun)
            .catch((err) => console.error("entity.update (line end) failed:", err));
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
          const entities = activeEntities;
          if (dragPx < SELECT_CLICK_THRESHOLD_PX) {
            // plain click on empty space → clear (shift-click keeps selection)
            if (!drag.additive) onSelect([]);
            return;
          }
          const rect = {
            x: Math.min(drag.start.x, world.x),
            y: Math.min(drag.start.y, world.y),
            w: Math.abs(world.x - drag.start.x),
            h: Math.abs(world.y - drag.start.y),
          };
          const crossing = isCrossingDrag(drag.start, world);
          const hitIds = entities.filter((e) => marqueeSelects(e, rect, crossing)).map((e) => e.id);
          const ids = drag.additive ? Array.from(new Set([...(snapshot?.selection ?? []), ...hitIds])) : hitIds;
          // M16 (16.5): the window select applies the same rule to instances
          // through their resolved bbox (the instance half of the target set).
          const hitInstanceIds = resolution.occurrences
            .filter(
              (o) =>
                o.bbox &&
                o.instanceId >= 0 &&
                (!editCtxActive || o.inside) &&
                marqueeSelectsBox(o.bbox, rect, crossing),
            )
            .map((o) => o.instanceId);
          const nextInstances = drag.additive
            ? Array.from(new Set([...(selectedInstances ?? []), ...hitInstanceIds]))
            : hitInstanceIds;
          const hitLinks = links.filter((l) => marqueeSelectsCurve(l.curve, rect, crossing)).map((l) => l.id);
          onSelect(
            targetsOf(ids, nextInstances),
            drag.additive ? Array.from(new Set([...selectedLinks, ...hitLinks])) : hitLinks,
          );
          return;
        }
        case "insert": {
          // M16 (16.4/16.5): commit the placement at the release point.
          // Root scene → `prototype.instantiate {prototypeId, x, y}`; inside
          // an edit context → `instance.add_child` (the edited prototype's
          // definition owns the new placement, §5.4).
          setInsertCursor(null);
          if (!insertPrototype) return;
          const world = screenToWorld(ev.clientX, ev.clientY, cam);
          const p = snap ? snapPoint(world) : world;
          const commit = editCtxActive
            ? instanceAddChild({ prototypeId: insertPrototype.id, x: p.x, y: p.y })
            : instantiatePrototype(insertPrototype.id, p.x, p.y);
          void commit
            .then(onCommandRun)
            .catch((err) => console.error("insert placement failed (proto/m16 lane?):", err));
          return;
        }
      }
    },
    [tool, snap, snapshot, preview, screenToWorld, screenPos, onCommandRun, runButtonAt, toggleAt, bodyTargetAt, pressRun, activity, paintOverlay, instanceNodeById, insertPrototype, activeEntities, editCtxActive, resolution, selectedInstances, selectedLinks, onSelect, ports, links, constructPrototype, sendHotspot, sendBox, paths],
  );

  const onPointerCancel = useCallback(() => {
    if (dragRef.current?.kind === "push") releasePush(dragRef.current.id);
    dragRef.current = null;
    setCreation(null);
    setMarquee(null);
    setPreview(null);
    setInsertCursor(null);
    setLinkDrag(null);
  }, [releasePush]);

  // insert placement is tool-scoped: leaving the tool clears the preview
  useEffect(() => {
    if (tool !== "insert") setInsertCursor(null);
  }, [tool]);

  // ---- M16 (16.5): double-click an instance → enter in-place editing of
  // its prototype (`prototype.edit.enter {prototypeId}` via App; optimistic
  // local edit-context state there keeps the chrome responsive even while
  // the backend command is still landing).
  const onDoubleClick = useCallback(
    (ev: React.MouseEvent) => {
      const cam = cameraRef.current;
      const world = screenToWorld(ev.clientX, ev.clientY, cam);
      const tolerance = PICK_TOLERANCE_PX / cam.zoom;
      const hit = pickEntity(activeEntities, world, tolerance);
      if (paths.doubleClick([world.x, world.y], hit ?? null, cam)) return;
      if (tool !== "select") return;
      if (hit?.kind === "Text") {
        setTextEdit({ id: hit.id, value: hit.text?.content ?? "" });
        return;
      }
      const occ = pickInstanceOccurrence(world, tolerance);
      if (occ) onEnterEditContext?.(occ.prototypeId);
    },
    [tool, screenToWorld, activeEntities, pickInstanceOccurrence, onEnterEditContext, paths],
  );

  /** Save the typed text (unchanged text is not a change). */
  const commitText = () => {
    const edit = textEdit;
    setTextEdit(null);
    if (!edit) return;
    const entity = activeEntities.find((e) => e.id === edit.id);
    if (!entity || (entity.text?.content ?? "") === edit.value) return;
    void runCommand("entity.update", { id: edit.id, text: edit.value })
      .then(onCommandRun)
      .catch((err) => console.error("entity.update (text) failed:", err));
  };
  const editedEntity = textEdit ? activeEntities.find((e) => e.id === textEdit.id) : undefined;

  // right click: pick under the pointer; a hit outside the current selection
  // replaces it, a hit inside keeps the whole selection.
  const handleContextMenu = (ev: React.MouseEvent) => {
    ev.preventDefault();
    const cam = cameraRef.current;
    const world = screenToWorld(ev.clientX, ev.clientY, cam);
    const tolerance = PICK_TOLERANCE_PX / cam.zoom;
    const entityIds = snapshot?.selection ?? [];
    const instanceIds = selectedInstances ?? [];
    const link = links.find((l) => nearCurve(l.curve, world, tolerance));
    if (link) {
      if (!selectedLinks.includes(link.id)) onSelect([], [link.id]);
      onContextMenu?.({ x: ev.clientX, y: ev.clientY, world, targets: [], linkId: link.id });
      return;
    }
    const hit = pickEntity(activeEntities, world, tolerance);
    const occ = hit ? null : pickInstanceOccurrence(world, tolerance);
    let targets: SelectionTarget[] = [];
    if (hit || occ) {
      const inSelection = hit ? entityIds.includes(hit.id) : instanceIds.includes(occ!.instanceId);
      if (inSelection) {
        targets = targetsOf(entityIds, instanceIds);
      } else {
        targets = [hit ? selectionTarget("entity", hit.id) : selectionTarget("instance", occ!.instanceId)];
        onSelect(targets);
      }
    }
    onContextMenu?.({ x: ev.clientX, y: ev.clientY, world, targets });
  };

  // entity.update with a resolver needs the CURRENT entity list — wrap the
  // resolver pattern: the move path builds args from the fresh snapshot.
  async function runEntityUpdates(ids: number[], resolve: (e: Entity) => Record<string, unknown> | null) {
    const entities = latestEntities.current;
    await undoGroup(() =>
      Promise.allSettled(
        ids.map((id) => {
          const e = entities.find((en) => en.id === id);
          if (!e) return Promise.resolve();
          const args = resolve(e);
          return args ? runCommand("entity.update", args) : Promise.resolve();
        }),
      ),
    );
    onCommandRun();
  }

  // latest entities (for arg resolution at gesture end, after moves) — the
  // active pickable set (definition drawing while editing, root scene otherwise)
  const latestEntities = useRef<Entity[]>([]);
  latestEntities.current = activeEntities;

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
        title={hint}
        onWheel={onWheel}
        onPointerDown={onPointerDown}
        onPointerMove={onPointerMove}
        onPointerUp={onPointerUp}
        onPointerCancel={onPointerCancel}
        onDoubleClick={onDoubleClick}
        onContextMenu={handleContextMenu}
      />
      <canvas
        ref={overlayRef}
        className="pointer-events-none absolute inset-0 h-full w-full"
        style={{ width: "100%", height: "100%" }}
      />
      {textEdit && editedEntity && (
        <textarea
          autoFocus
          aria-label="Text content"
          className="absolute resize-none overflow-hidden border border-dashed border-[#1f6feb] bg-white/90 p-0 outline-none"
          style={{
            left: (editedEntity.anchor.x + camera.pan_x) * camera.zoom,
            top: (editedEntity.anchor.y + camera.pan_y) * camera.zoom,
            fontSize: Math.max(6, editedEntity.style.font_size * camera.zoom),
            fontWeight: editedEntity.style.font_weight,
            fontFamily: `${editedEntity.style.font_family}, sans-serif`,
            lineHeight: 1.3,
            color: editedEntity.style.text_color ? `rgb(${editedEntity.style.text_color.slice(0, 3).join(",")})` : "#1f2937",
            width: Math.max(
              editedEntity.size.width * camera.zoom,
              (Math.max(...textEdit.value.split("\n").map((l) => l.length), 4) + 2) * editedEntity.style.font_size * camera.zoom * 0.62,
            ),
            height: (textEdit.value.split("\n").length + 0.3) * editedEntity.style.font_size * camera.zoom * 1.3,
          }}
          value={textEdit.value}
          onChange={(e) => setTextEdit({ id: textEdit.id, value: e.target.value })}
          onFocus={(e) => e.target.select()}
          onBlur={commitText}
          onKeyDown={(e) => {
            // Enter adds a line; Ctrl+Enter or Escape leaves the box
            if (e.key === "Escape") {
              e.stopPropagation();
              setTextEdit(null);
            } else if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) {
              commitText();
            }
          }}
        />
      )}
      {paths.hint && (
        <div className="pointer-events-none absolute top-2 left-1/2 -translate-x-1/2 whitespace-nowrap rounded bg-muted/90 px-2 py-1 text-[11px] text-muted-foreground">
          {paths.hint}
        </div>
      )}
      {tool === "insert" && !insertPrototype && (
        <div className="pointer-events-none absolute top-2 left-1/2 -translate-x-1/2 rounded bg-muted/80 px-2 py-1 text-[11px] text-muted-foreground">
          Insert placement: double-click a prototype in the <span className="font-medium">Prototypes</span> panel first
        </div>
      )}
      {tool === "insert" && insertPrototype && (
        <div className="pointer-events-none absolute top-2 left-1/2 -translate-x-1/2 rounded bg-muted/80 px-2 py-1 text-[11px] text-muted-foreground">
          Inserting <span className="font-medium text-foreground">{insertPrototype.name}</span> — click to place, Esc to cancel
        </div>
      )}
      {tool === "construct" && constructPrototype && (
        <div className="pointer-events-none absolute top-2 left-1/2 -translate-x-1/2 rounded bg-muted/90 px-2 py-1 text-[11px] text-muted-foreground">
          <span className="font-medium text-foreground">{constructPrototype.name}</span> — click{" "}
          {constructHint ?? (constructPrototype.construction?.base === "circle" ? "the centre" : constructPrototype.construction?.base === "point" ? "the position" : "the first point")}
          {" · "}Esc {constructHint ? "cancels" : "finishes"}
        </div>
      )}
      <div className="pointer-events-none absolute bottom-2 left-2 rounded bg-muted/70 px-2 py-0.5 font-mono text-[11px] text-muted-foreground">
        {zoomLabel}{snap ? " · snap 25" : ""}
      </div>
    </div>
  );
}

/** `label` or `label = value`, shortened. */
function portLabel(label: string, slot: unknown): string {
  const value = latestValue(slot);
  if (value === null || value === undefined) return label;
  const text = typeof value === "object" ? JSON.stringify(value) : String(value);
  return `${label} = ${text.length > 24 ? `${text.slice(0, 23)}…` : text}`;
}

// ------------------------------------------------------- hover cursor helper

/** Cursor for the pointer position when no gesture is active. */
function hoverCursor(
  snapshot: Snapshot | null,
  entities: Entity[],
  world: WorldPoint,
  cam: Cam,
  sx: number,
  sy: number,
  tool: Tool,
  space: boolean,
): string {
  if (space) return "grab";
  if (tool !== "select") return "crosshair";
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
  if (tool === "select" || tool === "insert" || tool === "construct" || tool === "path") return {}; // no commit path here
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
    const def = DEFAULT_SIZES[tool as Exclude<Tool, "select" | "insert" | "construct" | "path" | "line" | "ink">];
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
