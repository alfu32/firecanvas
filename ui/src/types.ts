/**
 * TypeScript mirrors of the `firecanvas-core` serde types, as serialized by
 * the backend `document_get` command. Keep in sync with
 * `crates/firecanvas-core/src/{document,entity,geometry}.rs` and
 * `src-tauri/src/state.rs` (`ScriptFrameState`, `ScriptErrorState` — M6.12).
 *
 * Prototype types (§5.3) mirror the DESIGN.md contract; the `proto-core`
 * backend lane owns the Rust side — fields here are read defensively so the
 * UI degrades gracefully until that lane lands.
 *
 * M16 (§5.4, D-025): `InstanceNode`, the extended `HotspotDef` fields and the
 * `Document.instances` / `Document.editContext` payload additions mirror the
 * pinned §5.4 wire shapes. They are OPTIONAL in TS until the m16-core /
 * m16-backend lanes land — every consumer reads them defensively.
 */

import type { UiNode } from "./uirender/types";

export interface Point {
  x: number;
  y: number;
}

export interface Size {
  width: number;
  height: number;
}

export interface Camera {
  pan_x: number;
  pan_y: number;
  zoom: number;
}

/** A Bézier path node: straight segments have no control points. */
export interface PathNode {
  p: [number, number];
  in?: [number, number];
  out?: [number, number];
}

export interface PathData {
  nodes: PathNode[];
  closed: boolean;
}

export type EntityKind =
  | "Path"
  | "Rect"
  | "Ellipse"
  | "Line"
  | "Ink"
  | "Text"
  | "Image"
  | "Table"
  | "Screenshot"
  | "Scripted";

/** RGBA, 0–255 per channel (as serialized from `firecanvas_core::Rgba`). */
export type Rgba = [number, number, number, number];

export interface Style {
  fill: Rgba | null;
  stroke: Rgba | null;
  stroke_width: number;
  opacity: number;
  font_family: string;
  font_size: number;
  font_weight: number;
  text_color: Rgba | null;
}

export interface Entity {
  id: number;
  kind: EntityKind;
  anchor: Point;
  size: Size;
  rotation_deg: number;
  style: Style;
  text: { content: string; wrap_width: number } | null;
  script: { source: string; class_name: string } | null;
  /**
   * Prototype reference (DESIGN §5.3) — present only on Scripted entities
   * once the `proto-core` lane lands (`PrototypeRef` on core `Entity`).
   * Optional + defensively read everywhere so the UI works without it.
   */
  prototype?: PrototypeRef;
  /** Per-kind payload (ink/line points, table cells, image b64, …). */
  data: unknown;
}

export interface Document {
  version: number;
  next_id: number;
  entities: Entity[];
  camera: Camera;
  /**
   * Prototype registry (DESIGN §5.3) — present once `proto-core` lands.
   * Until then the UI fetches `prototype.list` through the registry instead.
   */
  prototypes?: PrototypeSummary[];
  /**
   * M16 (§5.4): root-scene instance placements (tree roots). Optional until
   * the m16-core lane lands; consumed defensively (16.5 rendering).
   */
  instances?: InstanceNode[];
  /**
   * M16 (§5.4): in-place definition editing — the prototype currently being
   * edited in place, or null. Optional until the m16-core lane lands; the
   * edit-context chrome (16.4) falls back to local UI state.
   */
  editContext?: number | null;
  /** Database connections scripts may use (no passwords). */
  connections?: ConnectionDef[];
  /** Slot links between instances (D-028). */
  links?: Link[];
}

/** `firecanvas-core` `ConnectionDef`. */
export interface ConnectionDef {
  name: string;
  driver: string;
  host: string;
  port: number | null;
  database: string;
  user: string;
  /** `env:VARIABLE` / `file:/path` — never the password. */
  secret_ref: string;
}

/** A database kept in the document (#141): the window never gets its data. */
export interface DocumentDatabase {
  name: string;
  /** Size of its data in the file. */
  bytes: number;
}

/** One thing a document's scripts may be allowed to do. */
export type Grant =
  | { kind: "net"; host: string }
  | { kind: "read"; folder: string }
  | { kind: "write"; folder: string }
  | { kind: "database"; name: string; definition: string }
  | { kind: "ai"; account: string; endpoint: string }
  | { kind: "mail"; account: string; server: string }
  | { kind: "key"; name: string; host: string }
  | { kind: "send"; account: string; server: string; to: string };

export interface PermissionRequest {
  grant: Grant;
  label: string;
}

/** One end of a slot link. */
export interface SlotRef {
  instance: number;
  slot: string;
}

/** An output (`from`) feeding an input (`to`). */
export interface Link {
  id: number;
  from: SlotRef;
  to: SlotRef;
}

/** A prototype-level input or output slot. */
export interface SlotDef {
  key: string;
  label: string;
  direction: "input" | "output" | string;
  /** Instance → a value per object; Prototype → shared by all. */
  scope: "Instance" | "Prototype" | string;
  default: unknown;
  /** Declared by the script: the script owns it. */
  declared?: boolean;
  /** The first of a series: as many as the property of this name says. */
  each?: string;
  /** An input read by level (a toggle). */
  level?: boolean;
}

/** How clicks build a new instance (`$CONSTRUCTION`). */
export interface Construction {
  base: "point" | "box" | "segment" | "circle" | string;
  /** Hotspot keys placed by the clicks after the base. */
  steps: string[];
}

/** Snapshot carried per scripted entity (src-tauri/src/state.rs). */
export interface Snapshot {
  document: Document;
  /** Entity ids of the selection (derived from `selectionTargets` in ipc.ts). */
  selection: number[];
  /** Raw §5.4 target list (entities + instances). */
  selectionTargets: SelectionTarget[];
  path: string | null;
  /** Latest script-host output per scripted entity (drawables/UI/errors). */
  script_frames: ScriptFrameState[];
  /** Current slot values per instance id (only instances that have slots). */
  slot_values?: Record<string, { inputs: Record<string, unknown>; outputs: Record<string, unknown> }>;
  /** The databases kept in the document. */
  databases?: DocumentDatabase[];
  /** Granted and requested script permissions. */
  permissions?: { granted: Grant[]; pending: PermissionRequest[] };
  /** Whether there is a step to undo / redo. */
  /** Changed since the document was created, opened or saved. */
  unsaved?: boolean;
  can_undo?: boolean;
  /** Library copies upgraded on opening, and changed ones (D-064). */
  library?: LibraryState;
  can_redo?: boolean;
}

// ---------------------------------------------------------------- M6 frames

/** Component-UI panel placement declared by a script (DESIGN §5.1). */
export type UiPlacement = "inspector" | "overlay" | "modal";

/** PROTOCOL.md §2.10 error kinds. */
export interface ScriptErrorState {
  kind: "script" | "timeout" | "worker_crash" | "protocol" | "host" | string;
  message: string;
  detail?: string;
}

/**
 * Latest script-host output for one scripted entity
 * (`src-tauri/src/state.rs` `ScriptFrameState`; snapshot + `script-frames`
 * event payload — M6.12).
 */
export interface ScriptFrameState {
  /** Script id (the entity id as string). */
  script_id: string;
  entity_id: number | null;
  /** Latest draw surface (`DrawCmd[]`), translated by the entity anchor. */
  draw?: DrawCmd[] | null;
  draw_revision: number;
  /** Latest component-UI tree root node (§5.1), when the script mounts one. */
  ui?: UiNode | null;
  ui_revision: number;
  placement: UiPlacement;
  /** Host-side structural-diff verdict (D-010). */
  last_changed: boolean;
  error?: ScriptErrorState | null;
  /** Long-running asynchronous operations in flight for this object. */
  busy?: number;
  /** Counts the user's aborts of this object's calls (#139). */
  aborted?: number;
}

// --------------------------------------------------- script drawables (core)

/**
 * One `firecanvas_core::draw_list::DrawCmd`, serde `snake_case`-tagged
 * (`type: "line" | "rect" | "circle" | "path" | "text"`). Painted by the
 * canvas translated by the owning entity's anchor (M6.12); `Path.fill` is
 * the D-017 addition.
 */
export type DrawCmd =
  | { type: "line"; x1: number; y1: number; x2: number; y2: number; color: Rgba | null; width: number }
  | { type: "rect"; x: number; y: number; w: number; h: number; fill: Rgba | null; stroke: Rgba | null; stroke_width: number; radius: number }
  | { type: "circle"; cx: number; cy: number; r: number; fill: Rgba | null; stroke: Rgba | null; stroke_width: number }
  | { type: "path"; points: [number, number][]; color: Rgba | null; width: number; close: boolean; fill?: Rgba | null }
  | { type: "text"; x: number; y: number; content: string; size: number; color: Rgba | null; weight: number; family: string };

/** `commands_list` entry (DESIGN.md §8.1). */
export interface CommandInfo {
  id: string;
  title: string;
  icon: string;
  category: string;
  /** JSON Schema of the args object. */
  args: Record<string, unknown>;
}

/** Viewport size reported to the backend for zoom-around-center. */
export interface ViewportSize {
  width: number;
  height: number;
}

// ----------------------------------------------------- prototypes (§5.3, M14)

/**
 * Property value kind (`firecanvas-core` `PropKind`, once `proto-core`
 * lands; `enum` carries its option list inside `options`).
 */
export type PropKind = "number" | "text" | "multiline" | "location" | "button" | "boolean" | "color" | "enum" | string;

/** A prototype-declared, instance-editable parameter (DESIGN §5.3). */
export interface PrototypeProperty {
  key: string;
  label: string;
  kind: PropKind;
  default: unknown;
  /** Instance → per-instance values; Prototype → shared default (propagates). */
  scope: "Instance" | "Prototype" | string;
  /** `enum` kind only. */
  options?: string[];
  /** `text` kind only: what the value names, or the kind of path. */
  reference?: string;
  /** Of a path: extensions the picker offers. */
  extensions?: string[];
  /** Declared by the script: the script owns it. */
  declared?: boolean;
}

/**
 * Hotspot operator kind (M16 §5.4, D-025 core set: MULTIPLY_* rejected —
 * 3D ops degenerate on a 2D canvas). Operators are derived at resolution
 * from the immutable definition + the instance's stored `current`.
 * Wire tags are camelCase per §5.4 (`"move" | "scale" | "rotate" |
 * "stretch"`); consumers normalize case-defensively.
 */
export type HotspotOperation = "Move" | "Scale" | "Rotate" | "Stretch" | "move" | "scale" | "rotate" | "stretch" | string;

/**
 * Hotspot handle shape (M16 §5.4). Wire tags per §5.4:
 * `"triangleUp" | "square" | "circle" | "diamond" | "triangleDown"`;
 * consumers match case-insensitively (unknown strings fall back to the
 * M14 look).
 */
export type HotspotShape =
  | "TriangleUp"
  | "Square"
  | "Circle"
  | "Diamond"
  | "TriangleDown"
  | "triangleUp"
  | "square"
  | "circle"
  | "diamond"
  | "triangleDown"
  | string;

/** Prototype-level hotspot definition (DESIGN §5.3). */
export interface HotspotDef {
  key: string;
  label: string;
  /** Reference point in prototype-local coords (editable in the editor). */
  reference: [number, number];
  /** Instance → per-instance current point; Prototype → shared by all. */
  mode: "Instance" | "Prototype" | string;
  // ---- M16 operator fields (§5.4, D-025) — optional until m16-core lands;
  // absent ⇒ the renderer uses the M14 fallbacks (§5.3 look).
  /** Operator this handle drives (default Move). */
  operation?: HotspotOperation;
  /** Handle glyph shape (default Square per §5.4; renderer falls back). */
  shape?: HotspotShape;
  /** RGBA 0–255 handle color (renderer falls back to the M14 accent). */
  color?: Rgba;
  /** Prototype-drawing entities the operator transforms. */
  attached?: number[];
  /** Fraction of width/height the points are measured from. */
  anchor?: [number, number];
  /** Shared current point of a Prototype-mode hotspot once dragged. */
  current?: [number, number];
  /** Declared by the script: the script owns it. */
  declared?: boolean;
}

/**
 * M16 placement node (§5.4, D-025): an instance of a prototype in a parent
 * context (root scene, or another prototype's definition). Instances are
 * NOT entities — identity is `InstanceId`, there is no `Document.entities`
 * entry. All payload fields except `id` are optional until the m16-core
 * lane lands (consumers read defensively).
 */
export interface InstanceNode {
  id: number;
  /** PrototypeId this node places. */
  prototype: number;
  /** Placement in the PARENT context's coordinates. */
  origin?: [number, number] | { x: number; y: number };
  /** Columns U / V of the 2×2 linear part (defaults [1,0] / [0,1]). */
  axisU?: [number, number];
  axisV?: [number, number];
  /** Instance-scope property values (override prototype defaults, §5.3). */
  propertyValues?: Record<string, unknown>;
  /** Instance-mode hotspot current points, PROTOTYPE-LOCAL coords. */
  hotspotValues?: Record<string, [number, number]>;
  /** Input slot values set by hand. */
  slotValues?: Record<string, unknown>;
  /** A snapshot object's saved result; `at` is when it was taken (ms). */
  captured?: { at: number; draw?: DrawCmd[] };
  /**
   * Nested placements owned by the parent PROTOTYPE's definition (shared by
   * all its instances); absent at the document root list.
   */
  children?: InstanceNode[];
}

/**
 * A full prototype as returned by `prototype.list` (fields read
 * defensively — the `proto-core` lane owns the exact serde shape).
 */
export interface PrototypeSummary {
  id: number;
  name: string;
  /** The prototype's script source (edited in the code panel). */
  source: string;
  /** Base drawing entities ("from selection" content). */
  drawing: Entity[];
  properties: PrototypeProperty[];
  hotspots: HotspotDef[];
  /**
   * M16 (§5.4): recursive placement count across the whole document
   * (root scene + nested placements inside other prototypes). Present once
   * the m16-backend lane lands; the browser shows "—" until then.
   */
  occurrences?: number;
  /** M16 (§5.4): nested placements owned by this definition. */
  children?: InstanceNode[];
  /** M16 (§5.4): `external: false` for local prototypes (xrefs deferred). */
  external?: boolean;
  slots?: SlotDef[];
  construction?: Construction | null;
  /** `$SNAPSHOT`: instances run once and keep the result. */
  snapshot?: boolean;
  /** `$NOCACHE`: results are not saved. */
  volatile?: boolean;
}

/** `Entity.prototype` (core `PrototypeRef`) — Scripted instances only. */
export interface PrototypeRef {
  prototype: number;
  /** Instance-scope resolved values (over prototype defaults). */
  property_values: Record<string, unknown>;
  /** Instance-mode current points, prototype-local coords. */
  hotspot_current: Record<string, [number, number]>;
}

/**
 * M16 (§5.4, D-025) selection addressing: selection covers BOTH entities and
 * instances. Wire shape (core `SelectionTarget`, serde camelCase-tagged):
 * `{"type":"entity","id":9}` / `{"type":"instance","id":3}`.
 *
 * The snapshot's `selection: number[]` stays the backend ENTITY selection;
 * instance selection lives App-side (`selectedInstances`) until the backend
 * round-trips target lists — UI code should treat the two together.
 */
export type SelectionTarget =
  | { type: "entity"; id: number }
  | { type: "instance"; id: number };

/** Build the §5.4 wire shape from its parts. */
export function selectionTarget(type: "entity" | "instance", id: number): SelectionTarget {
  return { type, id };
}

/** A copy of a built-in that differs from the library (D-064). */
export interface EditedCopy {
  id: number;
  name: string;
}

export interface LibraryState {
  upgraded: string[];
  /** Changed copies the opened file already had. */
  left: EditedCopy[];
  edited: EditedCopy[];
}
