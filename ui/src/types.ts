/**
 * TypeScript mirrors of the `firecanvas-core` serde types, as serialized by
 * the backend `document_get` command. Keep in sync with
 * `crates/firecanvas-core/src/{document,entity,geometry}.rs`.
 */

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
  /** Per-kind payload (ink/line points, table cells, image b64, …). */
  data: unknown;
}

export interface Document {
  version: number;
  next_id: number;
  entities: Entity[];
  camera: Camera;
}

/** `document_get` response. */
export interface Snapshot {
  document: Document;
  selection: number[];
  path: string | null;
}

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
