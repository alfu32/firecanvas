/**
 * Client-side instance-tree resolution (M16, TASKS 16.5 — DESIGN §5.4, D-025).
 *
 * The BACKEND (`firecanvas_core::instance`) owns the authoritative math; this
 * module MIRRORS it for the canvas so instances paint, hit-test and preview
 * without a round-trip per pointer move:
 *
 * - `Placement` — origin + axisU/axisV columns of the 2×2 linear part
 *   (`applyPoint(p) = origin + U·x + V·y`), `compose`, similarity
 *   decomposition (uniform scale + rotation; shearing axes fall back to a
 *   lossy bbox, exactly like core's `transform_entity_by_placement`).
 * - Hotspot **operator transforms** (§5.4, derived — never accumulated):
 *   Move / Scale / Rotate about the attached-set bbox-center pivot, and +X
 *   directional Stretch. Applied to the attached drawing entities BEFORE the
 *   placement (prototype-local), matching `apply_hotspot_operators`.
 * - `resolveInstances` — walks `Document.instances` (+ `Prototype.children`
 *   nested placements) into flat, paint-ready occurrences: world-space
 *   entities, resolved bbox (hit-testing / marquee), prototype-local
 *   `hotspotTransforms` (for script drawables), cycle-guarded and
 *   depth-capped (MAX_TREE_DEPTH = 64, core parity).
 * - In-place editing: when an edit context is active the edited prototype's
 *   DEFINITION content resolves at identity placement (`resolveDefinition`)
 *   — that content is "inside"; the root scene renders faded and is not
 *   hit-testable (§5.4 editing isolation).
 *
 * Simplifications mirrored from core (documented in §5.4): pivot = bbox
 * center of the attached set; Stretch is +X-directional; script drawables get
 * the operator transforms + placement applied point-wise.
 */

import { geometryPoints, hasPoints, mapGeometry } from "./path";
import type { DrawCmd, Entity, HotspotDef, InstanceNode, PrototypeSummary, Rgba } from "@/types";

/** Max nesting depth (core parity: `MAX_TREE_DEPTH`). */
export const MAX_TREE_DEPTH = 64;

// ------------------------------------------------------------------ placement

/** origin + basis axes (columns U, V of the 2×2 linear part). */
export interface Placement {
  origin: [number, number];
  axisU: [number, number];
  axisV: [number, number];
}

export const IDENTITY_PLACEMENT: Placement = { origin: [0, 0], axisU: [1, 0], axisV: [0, 1] };

/** Tolerant reader: `origin` may arrive as `[x,y]` or `{x,y}` (defensive). */
export function placementOf(node: InstanceNode | undefined | null): Placement {
  const origin = readXY(node?.origin) ?? [0, 0];
  return {
    origin,
    axisU: readXY(node?.axisU) ?? [1, 0],
    axisV: readXY(node?.axisV) ?? [0, 1],
  };
}

function readXY(v: unknown): [number, number] | null {
  if (Array.isArray(v) && v.length >= 2 && typeof v[0] === "number" && typeof v[1] === "number") {
    return [v[0], v[1]];
  }
  if (v && typeof v === "object" && typeof (v as { x?: unknown }).x === "number" && typeof (v as { y?: unknown }).y === "number") {
    return [(v as { x: number }).x, (v as { y: number }).y];
  }
  return null;
}

/** `Placement::apply_point` — origin + U·x + V·y. */
export function applyPoint(t: Placement, p: [number, number]): [number, number] {
  return [
    t.origin[0] + t.axisU[0] * p[0] + t.axisV[0] * p[1],
    t.origin[1] + t.axisU[1] * p[0] + t.axisV[1] * p[1],
  ];
}

/** `Placement::apply_linear` — U·x + V·y (no origin). */
export function applyLinear(t: Placement, v: [number, number]): [number, number] {
  return [t.axisU[0] * v[0] + t.axisV[0] * v[1], t.axisU[1] * v[0] + t.axisV[1] * v[1]];
}

/** `Placement::compose(outer, inner)` — outer ∘ inner. */
export function composePlacement(outer: Placement, inner: Placement): Placement {
  return {
    origin: applyPoint(outer, inner.origin),
    axisU: applyLinear(outer, inner.axisU),
    axisV: applyLinear(outer, inner.axisV),
  };
}

/** Inverse placement (assumes an invertible 2×2 — placements always are). */
export function invertPlacement(t: Placement): Placement {
  const [a, b] = t.axisU;
  const [c, d] = t.axisV;
  const det = a * d - b * c;
  if (Math.abs(det) < 1e-12) return IDENTITY_PLACEMENT;
  // inverse of [[a, c], [b, d]] (columns U, V)
  const ia = d / det;
  const ib = -b / det;
  const ic = -c / det;
  const id = a / det;
  // inverse linear part
  const invU: [number, number] = [ia, ib];
  const invV: [number, number] = [ic, id];
  // origin: −M⁻¹ · origin
  const ox = -(invU[0] * t.origin[0] + invV[0] * t.origin[1]);
  const oy = -(invU[1] * t.origin[0] + invV[1] * t.origin[1]);
  return { origin: [ox, oy], axisU: invU, axisV: invV };
}

/**
 * `Placement::similarity` — uniform scale + rotation (deg) when the axes are
 * an orthonormal pair up to one scale factor; `null` when sheared (the bbox
 * fallback applies).
 */
export function placementSimilarity(t: Placement): { scale: number; rotationDeg: number } | null {
  const su = Math.hypot(t.axisU[0], t.axisU[1]);
  const sv = Math.hypot(t.axisV[0], t.axisV[1]);
  if (su < 1e-9 || sv < 1e-9) return null;
  const dot = (t.axisU[0] * t.axisV[0] + t.axisU[1] * t.axisV[1]) / (su * sv);
  if (Math.abs(Math.abs(sv / su) - 1) > 1e-3 || Math.abs(dot) > 1e-3) return null;
  return { scale: su, rotationDeg: (Math.atan2(t.axisU[1], t.axisU[0]) * 180) / Math.PI };
}

// ------------------------------------------------------- hotspot operator math

/**
 * A derived hotspot operator (§5.4): an affine placement (move/scale/rotate)
 * or a +X directional stretch. Operators are PURE functions of
 * (definition, current) — recomputed each resolution, never accumulated.
 */
export type OperatorTransform =
  | { kind: "affine"; placement: Placement }
  | { kind: "stretch"; reference: [number, number]; delta: [number, number] };

/** Wire tags arrive camelCase per §5.4 ("move"); accept any case (defensive). */
export function hotspotOperation(def: HotspotDef): "move" | "scale" | "rotate" | "stretch" {
  const op = String(def.operation ?? "move").toLowerCase();
  if (op === "scale" || op === "rotate" || op === "stretch") return op;
  return "move";
}

/** bbox center of the attached set (core `attached_pivot`), prototype-local. */
export function attachedPivot(drawing: Entity[], attached: number[] | undefined): [number, number] {
  const set = attached && attached.length > 0 ? new Set(attached) : null;
  let minX = Infinity, minY = Infinity, maxX = -Infinity, maxY = -Infinity;
  for (const e of drawing) {
    if (set && !set.has(e.id)) continue;
    const [x0, y0, x1, y1] = entityLocalBounds(e);
    minX = Math.min(minX, x0);
    minY = Math.min(minY, y0);
    maxX = Math.max(maxX, x1);
    maxY = Math.max(maxY, y1);
  }
  if (!Number.isFinite(minX) || maxX < minX || maxY < minY) return [0, 0];
  return [(minX + maxX) / 2, (minY + maxY) / 2];
}

/**
 * Axis-aligned bounds of one entity in its own coordinate space (core
 * `entity_bbox`: point cloud for Line/Ink, anchor+size corners otherwise;
 * rotation-aware via the rotated corners).
 */
export function entityLocalBounds(e: Entity): [number, number, number, number] {
  if (hasPoints(e)) {
    const points = geometryPoints(e);
    if (points.length === 0) return [e.anchor.x, e.anchor.y, e.anchor.x + e.size.width, e.anchor.y + e.size.height];
    const xs = points.map((p) => p[0]);
    const ys = points.map((p) => p[1]);
    return [Math.min(...xs), Math.min(...ys), Math.max(...xs), Math.max(...ys)];
  }
  const corners = rectCorners(e);
  let minX = Infinity, minY = Infinity, maxX = -Infinity, maxY = -Infinity;
  for (const [x, y] of corners) {
    minX = Math.min(minX, x);
    minY = Math.min(minY, y);
    maxX = Math.max(maxX, x);
    maxY = Math.max(maxY, y);
  }
  return [minX, minY, maxX, maxY];
}

/** The entity bounds' 4 corners, rotation-aware. */
function rectCorners(e: Entity): [number, number][] {
  const cx = e.anchor.x + e.size.width / 2;
  const cy = e.anchor.y + e.size.height / 2;
  const hw = e.size.width / 2;
  const hh = e.size.height / 2;
  const rad = (e.rotation_deg * Math.PI) / 180;
  const cos = Math.cos(rad);
  const sin = Math.sin(rad);
  const out: [number, number][] = [];
  for (const [lx, ly] of [[-hw, -hh], [hw, -hh], [hw, hh], [-hw, hh]] as const) {
    out.push([cx + lx * cos - ly * sin, cy + lx * sin + ly * cos]);
  }
  return out;
}

/**
 * `hotspot_operator_transform` (§5.4 math, pivot = attached bbox center):
 * - Move: translate by current − reference.
 * - Scale: uniform scale about the pivot by |current−pivot| / |reference−pivot|.
 * - Rotate: rotate about the pivot by the angle delta.
 * - Stretch: +X directional — vertices with x ≥ reference.x move by
 *   current − reference.
 */
export function hotspotOperatorTransform(
  def: HotspotDef,
  current: [number, number],
  pivot: [number, number],
): OperatorTransform {
  const op = hotspotOperation(def);
  const reference = readXY(def.reference) ?? [0, 0];
  if (op === "move") {
    return {
      kind: "affine",
      placement: { origin: [current[0] - reference[0], current[1] - reference[1]], axisU: [1, 0], axisV: [0, 1] },
    };
  }
  if (op === "stretch") {
    return { kind: "stretch", reference, delta: [current[0] - reference[0], current[1] - reference[1]] };
  }
  // scale / rotate about the pivot
  const rvx = reference[0] - pivot[0];
  const rvy = reference[1] - pivot[1];
  const cvx = current[0] - pivot[0];
  const cvy = current[1] - pivot[1];
  const rLen = Math.hypot(rvx, rvy);
  const cLen = Math.hypot(cvx, cvy);
  if (op === "scale") {
    const k = rLen < 1e-9 ? 1 : cLen / rLen;
    return {
      kind: "affine",
      placement: {
        origin: [pivot[0] * (1 - k), pivot[1] * (1 - k)],
        axisU: [k, 0],
        axisV: [0, k],
      },
    };
  }
  // rotate
  const ang = Math.atan2(cvy, cvx) - Math.atan2(rvy, rvx);
  const cos = Math.cos(ang);
  const sin = Math.sin(ang);
  return {
    kind: "affine",
    placement: {
      origin: [pivot[0] - (pivot[0] * cos - pivot[1] * sin), pivot[1] - (pivot[0] * sin + pivot[1] * cos)],
      axisU: [cos, sin],
      axisV: [-sin, cos],
    },
  };
}

/** Apply one operator transform to a point (prototype-local space). */
export function applyOperatorPoint(t: OperatorTransform, p: [number, number]): [number, number] {
  if (t.kind === "affine") return applyPoint(t.placement, p);
  return p[0] >= t.reference[0] ? [p[0] + t.delta[0], p[1] + t.delta[1]] : p;
}

/**
 * `OperatorTransform::apply_to_entity` (core parity): affine → placement
 * transform (similarity, bbox fallback when sheared); stretch → Line/Ink
 * per-vertex (x ≥ reference.x), box entities move-or-stay by their center.
 */
export function applyOperatorToEntity(t: OperatorTransform, e: Entity): Entity {
  if (t.kind === "affine") return transformEntityByPlacement(e, t.placement);
  // stretch
  if (hasPoints(e)) {
    if (geometryPoints(e).length === 0) return e;
    return refit(mapGeometry(e, (p) => applyOperatorPoint(t, p)));
  }
  const cx = e.anchor.x + e.size.width / 2;
  if (cx >= t.reference[0]) {
    return { ...e, anchor: { x: e.anchor.x + t.delta[0], y: e.anchor.y + t.delta[1] } };
  }
  return e;
}

// ------------------------------------------------------- entity by placement

/**
 * `transform_entity_by_placement` (core parity): similarity decomposition →
 * anchor/size/rotation transform; sheared axes → lossy bbox fallback of the
 * transformed corners. Line/Ink transform exactly per point (data points are
 * absolute coordinates; anchor/size re-derived from the point cloud).
 */
export function transformEntityByPlacement(e: Entity, t: Placement): Entity {
  if (hasPoints(e)) {
    if (geometryPoints(e).length > 0) return refit(mapGeometry(e, (p) => applyPoint(t, p)));
    return { ...e, anchor: arrToPt(applyPoint(t, [e.anchor.x, e.anchor.y])) };
  }

  const sim = placementSimilarity(t);
  if (sim) {
    return {
      ...e,
      anchor: arrToPt(applyPoint(t, [e.anchor.x, e.anchor.y])),
      size: { width: e.size.width * sim.scale, height: e.size.height * sim.scale },
      rotation_deg: normalizeDeg(e.rotation_deg + sim.rotationDeg),
    };
  }
  // shear fallback: transform the bounds corners, take the bbox (lossy)
  const corners = rectCorners(e).map((p) => applyPoint(t, p));
  const xs = corners.map((p) => p[0]);
  const ys = corners.map((p) => p[1]);
  const minX = Math.min(...xs);
  const minY = Math.min(...ys);
  return {
    ...e,
    anchor: { x: minX, y: minY },
    size: { width: Math.max(1, Math.max(...xs) - minX), height: Math.max(1, Math.max(...ys) - minY) },
    rotation_deg: 0,
  };
}

/** Box and rotation of a transformed line, stroke or path, from its points. */
function refit(e: Entity): Entity {
  const points = geometryPoints(e);
  const xs = points.map((p) => p[0]);
  const ys = points.map((p) => p[1]);
  const minX = Math.min(...xs);
  const minY = Math.min(...ys);
  return {
    ...e,
    anchor: { x: minX, y: minY },
    size: { width: Math.max(0, Math.max(...xs) - minX), height: Math.max(0, Math.max(...ys) - minY) },
    rotation_deg: 0,
  };
}

function arrToPt(p: [number, number]): { x: number; y: number } {
  return { x: p[0], y: p[1] };
}

export function normalizeDeg(deg: number): number {
  return (((deg % 360) + 540) % 360) - 180;
}

// --------------------------------------------------------------- resolution

/** One paintable/hit-testable resolved placement (flat, DFS order). */
export interface ResolvedOccurrence {
  instanceId: number;
  prototypeId: number;
  prototypeName: string;
  /** Depth in the tree (root placements = 0). */
  depth: number;
  /** World placement of this occurrence (parent chain composed). */
  world: Placement;
  /** Drawing entities: hotspot operators + world placement applied. */
  entities: Entity[];
  /** Resolved world bbox (null when the prototype has no drawable content). */
  bbox: { x: number; y: number; w: number; h: number } | null;
  /** Prototype-local operator transforms (for script drawables), def order. */
  hotspotTransforms: OperatorTransform[];
  /** True when this occurrence lives INSIDE the active edit context. */
  inside: boolean;
  /** True when resolution detected a cycle / missing prototype above us. */
  broken: boolean;
  /**
   * Prototype-local DrawCmds shown while the script has drawn nothing (#151):
   * a snapshot's saved drawing, else a placeholder with the name and size.
   * Absent once there is a frame (or static content). Paint it exactly as a
   * script frame.
   */
  standIn?: DrawCmd[];
}

export interface ResolutionOptions {
  /** Document root instances. */
  instances?: InstanceNode[] | null;
  /** Prototype registry (definitions). */
  prototypes: PrototypeSummary[];
  /** Active edit context (prototype id) — null/undefined = root scene only. */
  editContext?: number | null;
  /**
   * Latest script frame per instance id (prototype-local DrawCmds): scripted
   * objects have no static drawing, so their bounds come from the frame.
   */
  scriptFrames?: Map<number, DrawCmd[]>;
  /** Live drag previews: instanceId → {origin, hotspot key → current}. */
  originOverride?: Map<number, [number, number]>;
  hotspotOverride?: Map<number, Map<string, [number, number]>>;
}

export interface Resolution {
  /** All occurrences, DFS order (parents before children). */
  occurrences: ResolvedOccurrence[];
  /** Root-scene entities flagged in/out of the edit context. */
  rootEntitiesInside: boolean;
  /** The edited prototype's definition resolution (identity placement), when editing. */
  definition: ResolvedOccurrence | null;
  /** Prototype ids that failed to resolve (cycle / unknown) — error badges. */
  brokenPrototypes: Set<number>;
}

/** Prototype registry lookup map. */
function protoMap(prototypes: PrototypeSummary[]): Map<number, PrototypeSummary> {
  return new Map(prototypes.map((p) => [p.id, p]));
}

/**
 * Resolve the whole instance forest + (when editing) the edited definition.
 * Cycle-guarded per chain; depth-capped at `MAX_TREE_DEPTH`.
 */
export function resolveInstances(opts: ResolutionOptions): Resolution {
  const protos = protoMap(opts.prototypes);
  const editCtx = opts.editContext ?? null;
  const occurrences: ResolvedOccurrence[] = [];
  const brokenPrototypes = new Set<number>();

  const resolveNode = (
    node: InstanceNode,
    parentWorld: Placement,
    chain: Set<number>,
    depth: number,
    inside: boolean,
  ): void => {
    if (depth > MAX_TREE_DEPTH) return;
    const proto = protos.get(node.prototype);
    if (!proto) {
      brokenPrototypes.add(node.prototype);
      return;
    }
    if (chain.has(node.prototype)) {
      // Cycle (§5.4): surface as a broken occurrence — the placement still
      // renders its own prototype's drawing (no recursion) and the canvas
      // draws an error badge over it; never a hang or crash.
      brokenPrototypes.add(node.prototype);
      const world = composePlacement(parentWorld, placementOf(node));
      const proto2 = protos.get(node.prototype)!;
      const entities = (proto2.drawing ?? []).map((e) => transformEntityByPlacement(e, world));
      occurrences.push({
        instanceId: node.id,
        prototypeId: node.prototype,
        prototypeName: proto2.name,
        depth,
        world,
        entities,
        bbox: entitiesBBox(entities),
        hotspotTransforms: [],
        inside,
        broken: true,
      });
      return;
    }

    let placement = placementOf(node);
    const originFix = opts.originOverride?.get(node.id);
    if (originFix) {
      placement = { ...placement, origin: originFix };
    }
    const world = composePlacement(parentWorld, placement);

    // hotspot operator transforms (prototype-local, derived from definition +
    // the instance's stored currents — never accumulated)
    const hotspotValues = node.hotspotValues ?? {};
    const override = opts.hotspotOverride?.get(node.id);
    const transforms: OperatorTransform[] = [];
    let drawing = (proto.drawing ?? []).map((e) => ({ ...e, style: { ...e.style } }));
    for (const def of proto.hotspots ?? []) {
      // operators act on attached geometry only; a hotspot without any is an
      // input of the script, which draws its own result
      if (!def.attached || def.attached.length === 0) continue;
      const saved = def.mode === "Prototype" ? readXY(def.current) : readXY(hotspotValues[def.key]);
      const stored = override?.get(def.key) ?? saved ?? readXY(def.reference) ?? [0, 0];
      const pivot = attachedPivot(proto.drawing ?? [], def.attached);
      const t = hotspotOperatorTransform(def, stored, pivot);
      if (isIdentityTransform(t)) continue;
      transforms.push(t);
      const attached = def.attached && def.attached.length > 0 ? new Set(def.attached) : null;
      drawing = drawing.map((e) => (attached && attached.has(e.id) ? applyOperatorToEntity(t, e) : e));
    }

    const entities = drawing.map((e) => transformEntityByPlacement(e, world));
    const frame = opts.scriptFrames?.get(node.id) ?? [];
    // nothing to show yet (the script still waits, or has not started): the
    // object keeps its place, so its ports and links are there from the start
    const blank = frame.length === 0 && entities.length === 0 && !proto.children?.length;
    const standIn = blank ? standInFor(proto, node) : undefined;
    occurrences.push({
      instanceId: node.id,
      prototypeId: node.prototype,
      prototypeName: proto.name,
      depth,
      world,
      entities,
      bbox: unionBBox(
        entitiesBBox(entities),
        placedBBox(
          drawCmdsBBox(transformDrawCmds(standIn ?? frame, transforms, IDENTITY_PLACEMENT)),
          world,
        ),
      ),
      hotspotTransforms: transforms,
      inside,
      broken: false,
      standIn,
    });

    // nested placements: owned by the PROTOTYPE's definition, placed in
    // prototype-local coords, shared by all instances of it
    const nextChain = new Set(chain).add(node.prototype);
    for (const child of proto.children ?? []) {
      resolveNode(child, world, nextChain, depth + 1, inside);
    }
  };

  // ---- root scene placements (outside when an edit context is active)
  for (const node of opts.instances ?? []) {
    resolveNode(node, IDENTITY_PLACEMENT, new Set(), 0, editCtx == null);
  }

  // ---- in-place editing: the edited prototype's DEFINITION at identity
  let definition: ResolvedOccurrence | null = null;
  if (editCtx != null) {
    const proto = protos.get(editCtx);
    if (proto) {
      // definition editing renders from reference points; prototype-mode
      // operators are identity at reference (core resolve_definition parity),
      // instance-mode operators have no stored current in a definition.
      const entities = (proto.drawing ?? []).map((e) => ({ ...e, style: { ...e.style } }));
      definition = {
        instanceId: -1,
        prototypeId: proto.id,
        prototypeName: proto.name,
        depth: 0,
        world: IDENTITY_PLACEMENT,
        entities,
        bbox: entitiesBBox(entities),
        hotspotTransforms: [],
        inside: true,
        broken: false,
      };
      occurrences.push(definition);
      // definition-owned children (the in-place editable nest)
      for (const child of proto.children ?? []) {
        resolveNode(child, IDENTITY_PLACEMENT, new Set([proto.id]), 1, true);
      }
    } else {
      brokenPrototypes.add(editCtx);
    }
  }

  return { occurrences, rootEntitiesInside: editCtx == null, definition, brokenPrototypes };
}

/** Size of a placeholder whose prototype declares no width / height. */
const STAND_IN_SIZE: [number, number] = [160, 80];

/** The saved drawing of a snapshot object, else a named, sized box. */
function standInFor(proto: PrototypeSummary, node: InstanceNode): DrawCmd[] {
  if (proto.snapshot && node.captured?.draw?.length) return node.captured.draw;
  const size = (key: string, fallback: number) => {
    const v = Number(propertyOf(proto, node, key));
    return v > 0 ? v : fallback;
  };
  const w = size("width", STAND_IN_SIZE[0]);
  const h = size("height", STAND_IN_SIZE[1]);
  const text = (content: string, y: number, px: number): DrawCmd => {
    // kept inside the box: a longer text would widen the object's bounds
    const room = Math.max(1, Math.floor((w - 16) / (px * 0.6)));
    const shown = content.length > room ? `${content.slice(0, room - 1)}…` : content;
    return { type: "text", x: 8, y, content: shown, size: px, color: [71, 85, 105, 255], weight: 400, family: "sans-serif" };
  };
  return [
    { type: "rect", x: 0, y: 0, w, h, radius: 6, fill: [248, 250, 252, 255], stroke: [148, 163, 184, 255], stroke_width: 1 },
    text(proto.name, Math.min(18, h), 12),
    text(`${Math.round(w)} × ${Math.round(h)}`, Math.min(34, h), 10),
  ];
}

function isIdentityTransform(t: OperatorTransform): boolean {
  if (t.kind === "stretch") return t.delta[0] === 0 && t.delta[1] === 0;
  const p = t.placement;
  return (
    p.origin[0] === 0 && p.origin[1] === 0 &&
    p.axisU[0] === 1 && p.axisU[1] === 0 &&
    p.axisV[0] === 0 && p.axisV[1] === 1
  );
}

/** World bbox across transformed entities (null when empty). */
export function entitiesBBox(entities: Entity[]): { x: number; y: number; w: number; h: number } | null {
  let minX = Infinity, minY = Infinity, maxX = -Infinity, maxY = -Infinity;
  for (const e of entities) {
    const [x0, y0, x1, y1] = entityLocalBounds(e);
    minX = Math.min(minX, x0);
    minY = Math.min(minY, y0);
    maxX = Math.max(maxX, x1);
    maxY = Math.max(maxY, y1);
  }
  if (!Number.isFinite(minX) || maxX < minX || maxY < minY) return null;
  return { x: minX, y: minY, w: maxX - minX, h: maxY - minY };
}

// ------------------------------------------------------------ draw cmds (scripts)

export type BBox = { x: number; y: number; w: number; h: number };

/** World bounds of a local box after placement (rotation included). */
export function placedBBox(box: BBox | null, placement: Placement): BBox | null {
  if (!box) return null;
  const corners = [
    [box.x, box.y],
    [box.x + box.w, box.y],
    [box.x + box.w, box.y + box.h],
    [box.x, box.y + box.h],
  ].map((c) => applyPoint(placement, c as [number, number]));
  const xs = corners.map((c) => c[0]);
  const ys = corners.map((c) => c[1]);
  const x = Math.min(...xs);
  const y = Math.min(...ys);
  return { x, y, w: Math.max(...xs) - x, h: Math.max(...ys) - y };
}

/** Smallest box covering both (either may be absent). */
export function unionBBox(a: BBox | null, b: BBox | null): BBox | null {
  if (!a || !b) return a ?? b;
  const x = Math.min(a.x, b.x);
  const y = Math.min(a.y, b.y);
  return { x, y, w: Math.max(a.x + a.w, b.x + b.w) - x, h: Math.max(a.y + a.h, b.y + b.h) - y };
}

/**
 * Bounds of already-transformed DrawCmds. Text has no measured width here, so
 * it is estimated from the size (0.6 em per character, baseline-left).
 */
export function drawCmdsBBox(cmds: DrawCmd[]): BBox | null {
  const pts: [number, number][] = [];
  for (const cmd of cmds) {
    switch (cmd.type) {
      case "line":
        pts.push([cmd.x1, cmd.y1], [cmd.x2, cmd.y2]);
        break;
      case "rect":
        pts.push([cmd.x, cmd.y], [cmd.x + cmd.w, cmd.y + cmd.h]);
        break;
      case "circle":
        pts.push([cmd.cx - cmd.r, cmd.cy - cmd.r], [cmd.cx + cmd.r, cmd.cy + cmd.r]);
        break;
      case "path":
        pts.push(...cmd.points);
        break;
      case "text":
        pts.push([cmd.x, cmd.y - cmd.size], [cmd.x + cmd.content.length * cmd.size * 0.6, cmd.y]);
        break;
    }
  }
  if (pts.length === 0) return null;
  const xs = pts.map((p) => p[0]);
  const ys = pts.map((p) => p[1]);
  const x = Math.min(...xs);
  const y = Math.min(...ys);
  return { x, y, w: Math.max(...xs) - x, h: Math.max(...ys) - y };
}

/**
 * Transform a script frame's DrawCmds from prototype-local coords into world
 * coords: hotspot operator transforms (prototype-local) then the world
 * placement, point-wise. Line widths / text sizes scale by the cumulative
 * similarity scale (stretch never scales).
 */
export function transformDrawCmds(cmds: DrawCmd[], transforms: OperatorTransform[], placement: Placement): DrawCmd[] {
  const chain: OperatorTransform[] = [...transforms, { kind: "affine", placement }];
  const scale =
    transforms.reduce(
      (s, t) => s * (t.kind === "affine" ? placementSimilarity(t.placement)?.scale ?? 1 : 1),
      1,
    ) * (placementSimilarity(placement)?.scale ?? 1);
  const W = ([x, y]: [number, number]): [number, number] => {
    let px = x;
    let py = y;
    for (const t of chain) {
      if (t.kind === "affine") {
        [px, py] = applyPoint(t.placement, [px, py]);
      } else if (px >= t.reference[0]) {
        px += t.delta[0];
        py += t.delta[1];
      }
    }
    return [px, py];
  };

  return cmds.map((cmd): DrawCmd => {
    switch (cmd.type) {
      case "line": {
        const [x1, y1] = W([cmd.x1, cmd.y1]);
        const [x2, y2] = W([cmd.x2, cmd.y2]);
        return { ...cmd, x1, y1, x2, y2, width: cmd.width * scale };
      }
      case "rect": {
        const [x, y] = W([cmd.x, cmd.y]);
        return { ...cmd, x, y, w: cmd.w * scale, h: cmd.h * scale, radius: cmd.radius * scale, stroke_width: cmd.stroke_width * scale };
      }
      case "circle": {
        const [cx, cy] = W([cmd.cx, cmd.cy]);
        return { ...cmd, cx, cy, r: cmd.r * scale, stroke_width: cmd.stroke_width * scale };
      }
      case "path": {
        return { ...cmd, points: cmd.points.map(W), width: cmd.width * scale };
      }
      case "text": {
        const [x, y] = W([cmd.x, cmd.y]);
        return { ...cmd, x, y, size: cmd.size * scale };
      }
    }
  });
}

// ----------------------------------------------------------- hotspot handles

/** A resolved, canvas-ready hotspot handle of ONE instance occurrence. */
export interface InstanceHotspotHandle {
  instanceId: number;
  key: string;
  label: string;
  /** World position of the current point (operators + placement applied). */
  world: { x: number; y: number };
  /** The reference point, in world coordinates. */
  reference: { x: number; y: number };
  /** Prototype-local current (what `prototype.hotspot.set` stores). */
  local: [number, number];
  mode: string;
  operation: string;
  shape?: string;
  color?: Rgba;
  /** Shared by every instance of the prototype (Prototype mode). */
  shared: boolean;
}

/**
 * Resolved hotspot handles for one occurrence: instance-mode currents
 * (the instance's stored `hotspotValues`, over the reference) + prototype-mode
 * references (shared/locked), placed into world coords. `override` supplies
 * the live drag point for the key being dragged.
 */
export function occurrenceHotspots(
  occurrence: ResolvedOccurrence,
  proto: PrototypeSummary | undefined,
  node?: InstanceNode,
  /** Live drag previews, object-local. */
  override?: Map<string, [number, number]>,
): InstanceHotspotHandle[] {
  if (!proto) return [];
  const out: InstanceHotspotHandle[] = [];
  for (const def of proto.hotspots ?? []) {
    const shared = def.mode === "Prototype";
    const offset = anchorOffset(def, proto, node);
    const reference = readXY(def.reference) ?? [0, 0];
    const stored = shared ? readXY(def.current) : readXY(node?.hotspotValues?.[def.key]);
    const point = stored ?? reference;
    const local: [number, number] = override?.get(def.key) ?? [point[0] + offset[0], point[1] + offset[1]];
    const w = applyPoint(occurrence.world, local);
    const r = applyPoint(occurrence.world, [reference[0] + offset[0], reference[1] + offset[1]]);
    out.push({
      instanceId: occurrence.instanceId,
      key: def.key,
      label: def.label || def.key,
      world: { x: w[0], y: w[1] },
      reference: { x: r[0], y: r[1] },
      local,
      mode: def.mode,
      operation: hotspotOperation(def),
      shape: def.shape,
      color: def.color,
      shared,
    });
  }
  return out;
}

/** A property of an instance: its own value, else the prototype default. */
export function propertyOf(proto: PrototypeSummary, node: InstanceNode | undefined, key: string): unknown {
  const own = node?.propertyValues?.[key];
  return own !== undefined ? own : proto.properties?.find((p) => p.key === key)?.default;
}

/** Where a hotspot's anchor sits for this instance (core `anchor_offset`). */
export function anchorOffset(def: HotspotDef, proto: PrototypeSummary, node?: InstanceNode): [number, number] {
  const size = (key: string) => Number(propertyOf(proto, node, key)) || 0;
  const [ax, ay] = def.anchor ?? [0, 0];
  return [ax * size("width"), ay * size("height")];
}
