/**
 * TypeScript mirrors of the `firecanvas-core` serde types, as serialized by
 * the backend `document_get` command. Keep in sync with
 * `crates/firecanvas-core/src/{document,entity,geometry}.rs` and
 * `src-tauri/src/state.rs` (`ScriptFrameState`, `ScriptErrorState` — M6.12).
 *
 * Prototype types (§5.3) mirror the DESIGN.md contract; the `proto-core`
 * backend lane owns the Rust side — fields here are read defensively so the
 * UI degrades gracefully until that lane lands.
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

export type EntityKind =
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
}

/** Snapshot carried per scripted entity (src-tauri/src/state.rs). */
export interface Snapshot {
  document: Document;
  selection: number[];
  path: string | null;
  /** Latest script-host output per scripted entity (drawables/UI/errors). */
  script_frames: ScriptFrameState[];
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
export type PropKind = "number" | "text" | "boolean" | "color" | "enum" | string;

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
}

/** Prototype-level hotspot definition (DESIGN §5.3). */
export interface HotspotDef {
  key: string;
  label: string;
  /** Reference point in prototype-local coords (editable in the editor). */
  reference: [number, number];
  /** Instance → per-instance current point; Prototype → shared by all. */
  mode: "Instance" | "Prototype" | string;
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
}

/** `Entity.prototype` (core `PrototypeRef`) — Scripted instances only. */
export interface PrototypeRef {
  prototype: number;
  /** Instance-scope resolved values (over prototype defaults). */
  property_values: Record<string, unknown>;
  /** Instance-mode current points, prototype-local coords. */
  hotspot_current: Record<string, [number, number]>;
}
