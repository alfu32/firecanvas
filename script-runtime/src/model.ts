//! Script-side model access API (DESIGN.md §5.2, D-018).
//!
//! Scripted objects can read the open document and make **punctual changes**
//! to *other* entities (a script mutating itself is unnecessary — it already
//! receives its data in `onUpdate`). Every call is async: it round-trips to
//! the Rust backend over the HostCall bridge (`capability: "model"`, `method`
//! = op, `params` = payload) and is executed against the open `Document`
//! through the same ops layer as registry commands.
//!
//! Capability model (D-018): reads (`get/query/selection`) are granted by
//! default; mutations (`update/create/delete`) pass through the backend ops
//! layer — validated and journalled like any other document change, so they
//! are covered by the future undo stack. `model.*` is deliberately NOT part
//! of the UI-agnostic command registry (DESIGN §8.1) — it is a script-bridge
//! capability.
//!
//! Re-entrancy (binding, DESIGN §5.2): a mutation caused by worker W during
//! tick N does not re-dispatch `onUpdate` to W within the same tick; the
//! guard is host-side (see `src/host.ts` + PROTOCOL.md §2.11). Scripts need
//! not — and cannot — opt out.
//!
//! Wire shapes below mirror `crates/firecanvas-core` serde exactly:
//!  - `Point { x, y }`, `Size { width, height }`, `Rect { origin, size }`
//!    (geometry.rs, `#[serde(default)]` structs, camelCase-free field names);
//!  - `Style` fields per entity.rs (`fill/stroke/stroke_width/opacity/
//!    font_family/font_size/font_weight/text_color`), `Rgba = [u8; 4]`;
//!  - `EntityKind` serializes as its PascalCase variant name;
//!  - `EntityId = u64` → JS `number`.
//! The one rename: core's `rotation_deg` is projected as `rotation` in
//! `EntityView` (DESIGN §5.2 names the field `rotation`).

import { hostCall } from "./bridge.ts";
import type { Rgba } from "./protocol.ts";

/** World-space point — firecanvas-core `Point` serde. */
export interface PointView {
  x: number;
  y: number;
}

/** World-space size — firecanvas-core `Size` serde. */
export interface SizeView {
  width: number;
  height: number;
}

/** Axis-aligned rect — firecanvas-core `Rect` serde (`{ origin, size }`). */
export interface RectView {
  origin: PointView;
  size: SizeView;
}

/** Entity kind as serialized by firecanvas-core's `EntityKind` enum. */
export type EntityKindName =
  | "Rect"
  | "Ellipse"
  | "Line"
  | "Ink"
  | "Text"
  | "Image"
  | "Table"
  | "Screenshot"
  | "Scripted";

/** Per-entity style — fields per firecanvas-core's `Style` struct (entity.rs). */
export interface EntityStyleView {
  fill: Rgba | null;
  stroke: Rgba | null;
  stroke_width: number;
  opacity: number;
  font_family: string;
  font_size: number;
  font_weight: number;
  text_color: Rgba | null;
}

/** Entity id — firecanvas-core `EntityId = u64`, a JS number here. */
export type EntityId = number;

/**
 * Read-only projection of a core `Entity` (DESIGN.md §5.2). Field shapes
 * match the core serde representation; `rotation` is core's `rotation_deg`.
 */
export interface EntityView {
  id: EntityId;
  kind: EntityKindName;
  anchor: PointView;
  size: SizeView;
  rotation: number;
  style: EntityStyleView;
  /** Per-kind payload (ink points, table cells, image reference, …). */
  data: unknown;
}

/** `model.query` filter (DESIGN.md §5.2). All keys optional. */
export interface ModelQuery {
  /** Exact kind match (core `EntityKind` variant name, e.g. `"Rect"`). */
  kind?: EntityKindName;
  /** Only entities whose bounds intersect this rect (core `Rect` serde). */
  within?: RectView;
  /** Only entities whose bounds contain this world point. */
  contains?: [number, number];
  /** Cap on returned entities (backend default applies when omitted). */
  limit?: number;
}

/**
 * Patch accepted by `model.update` — geometry/style/data only, never
 * `kind` (or `id`); a script re-kindings an entity would break hit-testing
 * and persistence invariants. The Rust ops layer is the enforcement point;
 * this type keeps mistakes local.
 */
export type ModelPatch = Partial<
  Pick<EntityView, "anchor" | "size" | "rotation" | "style" | "data">
>;

/** Model ops use the same 30 s default timeout as other capabilities. */
async function modelCall<T>(op: string, payload: Record<string, unknown>): Promise<T> {
  return (await hostCall("model", op, payload)) as T;
}

/** `model.get(id)` — one entity by id, or `null` when it does not exist. */
export function get(id: EntityId): Promise<EntityView | null> {
  return modelCall<EntityView | null>("get", { id });
}

/** `model.query({ kind?, within?, contains?, limit? })` — matching entities. */
export function query(q: ModelQuery = {}): Promise<EntityView[]> {
  // JSON.stringify drops `undefined` values inside objects, so omitted
  // filters simply don't appear in the wire payload.
  return modelCall<EntityView[]>("query", { ...q });
}

/** `model.selection()` — ids of the currently selected entities. */
export function selection(): Promise<EntityId[]> {
  return modelCall<EntityId[]>("selection", {});
}

/** `model.update(id, patch)` — punctual geometry/style/data patch. */
export function update(id: EntityId, patch: ModelPatch): Promise<void> {
  // Defensive projection (the backend still validates): strip `id`/`kind`
  // and anything unknown — `update` must never re-kind or re-id an entity.
  const safe: Record<string, unknown> = {};
  for (const key of ["anchor", "size", "rotation", "style", "data"] as const) {
    const value: unknown = patch[key];
    if (value !== undefined) safe[key] = value;
  }
  return modelCall<void>("update", { id, patch: safe });
}

/** `model.create(kind, anchor, size?, style?, data?)` — returns the new id. */
export function create(
  kind: EntityKindName,
  anchor: PointView,
  size?: SizeView,
  style?: Partial<EntityStyleView>,
  data?: unknown,
): Promise<EntityId> {
  return modelCall<EntityId>("create", { kind, anchor, size, style, data });
}

/** `model.delete(id)` — remove an entity; an unknown id rejects the promise
 *  (the backend reports the failure through the normal error channel). */
function remove(id: EntityId): Promise<void> {
  return modelCall<void>("delete", { id });
}

/**
 * `model.set_hotspot(id, key, current)` — move an instance-mode hotspot's
 * current point (DESIGN.md §5.4, D-019/D-025), e.g. a dimension-annotation
 * object dragging a handle onto a shape edge. Implemented backend-side
 * (ops-layer `prototype.hotspot.set`, instance path): the target must be a
 * prototype instance whose prototype declares `key` with `mode: "Instance"`.
 * **`id` addresses the target placement's `InstanceId` (string) since M16**
 * (D-025 — it was an entity id under the flat model); `args.id` on an
 * instance dispatch carries exactly this value. A successful call moves the
 * target's `hotspot_values[key]`, emits `document_changed` (§2.11) and — for
 * a *cross-instance* move — the moved-to instance receives `onUpdate` with
 * `args.changed = { hotspot: key }` (§2.12). Moving **your own** hotspot
 * does not re-dispatch you: you already know (same-tick self-echo is
 * suppressed host-side).
 *
 * Why a tuple, not `{x, y}`: hotspot current points serialize as
 * `hotspot_values: HashMap<String, [f32; 2]>` in DESIGN §5.4 — the tuple IS
 * the core serde shape for this field.
 */
function setHotspot(id: EntityId | string, key: string, current: [number, number]): Promise<void> {
  if (typeof key !== "string" || key === "") {
    return Promise.reject(new TypeError("model.set_hotspot: key must be a non-empty string"));
  }
  const [x, y] = current;
  if (typeof x !== "number" || typeof y !== "number" || !Number.isFinite(x) || !Number.isFinite(y)) {
    return Promise.reject(new TypeError("model.set_hotspot: current must be a finite [x, y] tuple"));
  }
  return modelCall<void>("set_hotspot", { id, key, current: [x, y] });
}

/**
 * The `model` API injected into every hook's `args` (and importable from
 * `"firecanvas"`). All methods are async — each one round-trips to the
 * backend over the HostCall bridge (DESIGN.md §5.2). `set_hotspot` is the
 * DESIGN §5.3 hotspot-mutation op (implemented backend-side, PROTOCOL §2.12).
 */
export const model = {
  get,
  query,
  selection,
  update,
  create,
  delete: remove,
  set_hotspot: setHotspot,
} as const;
