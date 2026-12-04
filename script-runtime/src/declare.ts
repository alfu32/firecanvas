//! Object declarations (D-028, DESIGN §5.5) — the Meshcraft-style `$…` API.
//!
//! A script declares its interface by calling these globals:
//!
//!  - **at module top level** → *prototype* scope: one value shared by every
//!    instance (a static member);
//!  - **inside `onCreate`** → *instance* scope: an independent value per
//!    instance (a field).
//!
//! Declarations are collected, sent to the backend after `onCreate`
//! (`declarations` message, PROTOCOL.md §2.13) and edited in the UI. Values
//! come back through `args.properties`, `args.hotspots` and `args.inputs`.

export type Scope = "prototype" | "instance";
export type PathTarget = "file" | "folder" | "save-file";
export type ReferenceTarget = "apikey" | "ai-account" | "mail-account" | "db-connection" | "column";
/** What a multi-line text describes, so the app can offer an editor for it. */
export type TextEditor = "json-columns" | "json-places" | "json-template";
export type PropertyKind = "text" | "multiline" | "location" | "button" | "number" | "boolean" | "color" | "enum";
export type HotspotShapeName = "circle" | "square" | "diamond" | "triangleUp" | "triangleDown";
export type HotspotOperationName = "move" | "scale" | "rotate" | "stretch";
/** How the first clicks of an interactive placement are read. */
export type ConstructionBase = "point" | "box" | "segment" | "circle";

export interface PropertyDecl {
  type: "property";
  key: string;
  label: string;
  scope: Scope;
  kind: PropertyKind;
  options?: string[];
  /** On text: what the value names, so the editor offers the entries. */
  reference?: ReferenceTarget | PathTarget | TextEditor;
  /** Of a path: the file name extensions the picker offers. */
  extensions?: string[];
  default: unknown;
}
export interface HotspotDecl {
  type: "hotspot";
  key: string;
  label: string;
  scope: Scope;
  position: [number, number];
  shape: HotspotShapeName;
  color: [number, number, number, number];
  operation: HotspotOperationName;
  /** Fraction of width/height `position` is measured from. */
  anchor: [number, number];
}
export interface SlotDecl {
  type: "slot";
  direction: "input" | "output";
  key: string;
  label: string;
  scope: Scope;
  default: unknown;
  each?: string;
  level?: boolean;
}
export type Declaration = PropertyDecl | HotspotDecl | SlotDecl;

export interface Construction {
  base: ConstructionBase;
  /** Hotspot ids placed by the clicks that follow the base. */
  steps: string[];
}

export interface Manifest {
  declarations: Declaration[];
  /** Periodic `onUpdate` interval, or null. */
  refreshMs: number | null;
  construction: Construction | null;
  /** `$SNAPSHOT`: run once and keep the result. */
  snapshot?: boolean;
  /** `$NOCACHE`: results are not saved in the document. */
  volatile?: boolean;
}

/** Fastest allowed `$REFRESH` interval. */
export const MIN_REFRESH_MS = 50;

export function emptyManifest(): Manifest {
  return { declarations: [], refreshMs: null, construction: null };
}

/** Where a `$…` call currently lands; `null` = declarations not allowed. */
export interface DeclarationSink {
  scope: Scope;
  manifest: Manifest;
  /** The class-level manifest, to reject duplicate ids across both scopes. */
  shared?: Manifest;
  /** Called per declaration, so the running hook sees the default at once. */
  onDeclare?: (decl: Declaration) => void;
}

let currentSink: () => DeclarationSink | null = () => null;

/** The worker tells the `$…` globals where declarations go. */
export function setSinkProvider(provider: () => DeclarationSink | null): void {
  currentSink = provider;
}

function sink(name: string): DeclarationSink {
  const s = currentSink();
  if (!s) {
    throw new Error(`${name}() is only allowed at the top level of the script or inside onCreate`);
  }
  return s;
}

function requireId(name: string, id: unknown): string {
  if (typeof id !== "string" || id.trim() === "") {
    throw new Error(`${name}(): the id must be a non-empty string`);
  }
  return id;
}

const groupOf = (d: Declaration): string => (d.type === "slot" ? d.direction : d.type);

function add(name: string, build: (scope: Scope) => Declaration): void {
  const s = sink(name);
  const decl = build(s.scope);
  const clash = [...(s.shared?.declarations ?? []), ...s.manifest.declarations].some(
    (d) => d.key === decl.key && groupOf(d) === groupOf(decl),
  );
  if (clash) throw new Error(`${name}(): duplicate id '${decl.key}'`);
  s.manifest.declarations.push(decl);
  s.onDeclare?.(decl);
}

function property(
  name: string,
  id: unknown,
  label: string | undefined,
  kind: PropertyKind,
  def: unknown,
  options?: string[],
  reference?: ReferenceTarget | PathTarget | TextEditor,
  extensions: string[] = [],
): void {
  const key = requireId(name, id);
  add(name, (scope) => ({
    type: "property",
    key,
    label: label ?? key,
    scope,
    kind,
    ...(options ? { options } : {}),
    ...(reference ? { reference } : {}),
    ...(extensions.length ? { extensions } : {}),
    default: def,
  }));
}

export function $TEXT(id: string, label?: string, defaultValue = ""): void {
  property("$TEXT", id, label, "text", String(defaultValue));
}

const REFERENCES: ReferenceTarget[] = ["apikey", "ai-account", "mail-account", "db-connection", "column"];

/**
 * The name of a stored entry; the editor lists the existing ones. `column`:
 * names of the columns the object reports (its `headers` or `rows` output).
 */
export function $REFERENCE(id: string, target: ReferenceTarget, label?: string, defaultValue = ""): void {
  if (!REFERENCES.includes(target)) {
    throw new Error(`$REFERENCE('${id}'): the target is one of ${REFERENCES.join(", ")}`);
  }
  property("$REFERENCE", id, label, "text", String(defaultValue), undefined, target);
}

const PATHS: PathTarget[] = ["file", "folder", "save-file"];

/**
 * A path, with Browse in the editor. It grants nothing: reading or writing it
 * still asks the user.
 */
export function $PATH(id: string, target: PathTarget, label?: string, extensions: string[] = [], defaultValue = ""): void {
  if (!PATHS.includes(target)) throw new Error(`$PATH('${id}'): the target is one of ${PATHS.join(", ")}`);
  if (!Array.isArray(extensions)) throw new Error(`$PATH('${id}'): the extensions are a list, such as ["csv"]`);
  const list = extensions.map((e) => String(e).replace(/^\*?\./, "")).filter(Boolean);
  property("$PATH", id, label, "text", String(defaultValue), undefined, target, list);
}

/** Text of several lines: rows, lists, queries. */
export function $TEXTAREA(id: string, label?: string, defaultValue = "", editor?: TextEditor): void {
  property("$TEXTAREA", id, label, "multiline", String(defaultValue), undefined, editor);
}

/** A place picked on a map: `{ name, lat, lon }`, `null` until picked. */
export function $LOCATION(id: string, label?: string, defaultValue: { name?: string; lat: number; lon: number } | null = null): void {
  property("$LOCATION", id, label, "location", defaultValue);
}

/** A button in Properties; its value is when it was last pressed, in ms. */
export function $BUTTON(id: string, label?: string): void {
  property("$BUTTON", id, label, "button", 0);
}

export function $NUMBER(id: string, label?: string, defaultValue = 0): void {
  if (!Number.isFinite(defaultValue)) throw new Error(`$NUMBER('${id}'): the default must be a finite number`);
  property("$NUMBER", id, label, "number", defaultValue);
}

export function $CHECKBOX(id: string, label?: string, defaultValue = false): void {
  property("$CHECKBOX", id, label, "boolean", Boolean(defaultValue));
}

export function $COLOR(id: string, label?: string, defaultValue = "#000000ff"): void {
  property("$COLOR", id, label, "color", defaultValue);
}

/** A choice. `values` is a list of keys, or a `{ key: label }` map. */
export function $LIST(
  id: string,
  values: string[] | Record<string, string>,
  label?: string,
  defaultValue?: string,
): void {
  const options = Array.isArray(values) ? values.map(String) : Object.keys(values ?? {});
  if (options.length === 0) throw new Error(`$LIST('${id}'): declare at least one choice`);
  const def = defaultValue ?? options[0]!;
  if (!options.includes(def)) throw new Error(`$LIST('${id}'): the default '${def}' is not a choice`);
  property("$LIST", id, label, "enum", def, options);
}

export const $HOTSPOT_SHAPE_CIRCLE: HotspotShapeName = "circle";
export const $HOTSPOT_SHAPE_RECTANGLE: HotspotShapeName = "square";
export const $HOTSPOT_SHAPE_DIAMOND: HotspotShapeName = "diamond";
export const $HOTSPOT_SHAPE_TRIANGLE: HotspotShapeName = "triangleUp";
export const $HOTSPOT_SHAPE_TRIANGLE_DOWN: HotspotShapeName = "triangleDown";

const SHAPES: HotspotShapeName[] = ["circle", "square", "diamond", "triangleUp", "triangleDown"];
const OPERATIONS: HotspotOperationName[] = ["move", "scale", "rotate", "stretch"];

function hexColor(name: string, value: string): [number, number, number, number] {
  const m = /^#([0-9a-f]{6})([0-9a-f]{2})?$/i.exec(value);
  if (!m) throw new Error(`${name}(): color must be #RRGGBB or #RRGGBBAA, got '${value}'`);
  const rgb = m[1]!;
  const at = (i: number) => Number.parseInt(rgb.slice(i, i + 2), 16);
  return [at(0), at(2), at(4), m[2] ? Number.parseInt(m[2], 16) : 255];
}

export interface HotspotOptions {
  operation?: HotspotOperationName;
  /**
   * Measure `position` from this fraction of the object's `width`/`height`
   * (`[1, 0]` = top-right corner), so the handle follows a resize.
   * `args.hotspots[id].current` is always in object-local coordinates.
   */
  anchor?: [number, number];
}

/** A draggable point: a graphical input, in object-local coordinates. */
export function $HOTSPOT(
  position: [number, number] | { x: number; y: number },
  id: string,
  label?: string,
  shape: HotspotShapeName = "circle",
  color = "#ff8c00ff",
  options: HotspotOptions = {},
): void {
  const { operation = "move", anchor = [0, 0] } = options;
  const key = requireId("$HOTSPOT", id);
  const p: [number, number] = Array.isArray(position) ? [position[0], position[1]] : [position?.x, position?.y];
  if (!p.every((n) => Number.isFinite(n))) throw new Error(`$HOTSPOT('${key}'): the position must be [x, y]`);
  if (!SHAPES.includes(shape)) throw new Error(`$HOTSPOT('${key}'): unknown shape '${shape}'`);
  if (!OPERATIONS.includes(operation)) throw new Error(`$HOTSPOT('${key}'): unknown operation '${operation}'`);
  const rgba = hexColor("$HOTSPOT", color);
  add("$HOTSPOT", (scope) => ({
    type: "hotspot",
    key,
    label: label ?? key,
    scope,
    position: p,
    shape,
    color: rgba,
    operation,
    anchor: [anchor[0], anchor[1]],
  }));
}

export interface SlotOptions {
  /**
   * The first of a series: every object has as many as its number property of
   * this name says. The others are `<id>2`, `<id>3`, … or, when the id is `a`
   * or ends in `_a`, `b`, `c`, …, `z`, `aa`, ….
   */
  each?: string;
  /** An input read by level: `"pending"` while linked and nothing has arrived. */
  level?: boolean;
}

function slot(name: string, direction: "input" | "output", id: string, label: string | undefined, def: unknown, options: SlotOptions): void {
  const key = requireId(name, id);
  const { each, level } = options;
  add(name, (scope) => ({
    type: "slot",
    direction,
    key,
    label: label ?? key,
    scope,
    default: def,
    ...(each ? { each: String(each) } : {}),
    ...(level && direction === "input" ? { level: true } : {}),
  }));
}

/** A value that can be fed by a link; read it from `args.inputs[id]`. */
export function $INPUT(id: string, label?: string, defaultValue: unknown = null, options: SlotOptions = {}): void {
  slot("$INPUT", "input", id, label, defaultValue, options);
}

/** A value this object offers to links; assign `args.outputs[id]`. */
export function $OUTPUT(id: string, label?: string, defaultValue: unknown = null, options: SlotOptions = {}): void {
  slot("$OUTPUT", "output", id, label, defaultValue, options);
}

/** Call `onUpdate` every `ms` milliseconds (at least {@link MIN_REFRESH_MS}). */
export function $REFRESH(ms: number): void {
  if (!Number.isFinite(ms) || ms <= 0) throw new Error("$REFRESH(): the interval must be a positive number of ms");
  sink("$REFRESH").manifest.refreshMs = Math.max(MIN_REFRESH_MS, Math.round(ms));
}

/**
 * Interactive placement by clicks: `base` consumes the first one or two
 * clicks (`point`: position; `box`: opposite corners → `width`/`height`;
 * `segment`: start and end → `width` + direction; `circle`: centre and
 * radius → `width`/`height`), then one click per hotspot id in `steps`.
 */
export function $CONSTRUCTION(base: ConstructionBase, ...steps: string[]): void {
  if (!["point", "box", "segment", "circle"].includes(base)) {
    throw new Error(`$CONSTRUCTION(): unknown base '${base}'`);
  }
  const s = sink("$CONSTRUCTION");
  if (s.scope !== "prototype") throw new Error("$CONSTRUCTION() belongs at the top level of the script");
  s.manifest.construction = { base, steps };
}

/**
 * The object captures a moment: it runs once when placed, its drawing and
 * outputs are saved with the document, and it runs again only on request.
 */
/** The object's results are not saved in the document (data that may not be stored). */
export function $NOCACHE(): void {
  const s = sink("$NOCACHE");
  if (s.scope !== "prototype") throw new Error("$NOCACHE() belongs at the top level of the script");
  s.manifest.volatile = true;
}

export function $SNAPSHOT(): void {
  const s = sink("$SNAPSHOT");
  if (s.scope !== "prototype") throw new Error("$SNAPSHOT() belongs at the top level of the script");
  s.manifest.snapshot = true;
}

/** Everything injected into the script's global scope. */
export const declarationGlobals = {
  $TEXT,
  $REFERENCE,
  $PATH,
  $TEXTAREA,
  $LOCATION,
  $BUTTON,
  $NUMBER,
  $CHECKBOX,
  $COLOR,
  $LIST,
  $HOTSPOT,
  $INPUT,
  $OUTPUT,
  $REFRESH,
  $CONSTRUCTION,
  $SNAPSHOT,
  $NOCACHE,
  $HOTSPOT_SHAPE_CIRCLE,
  $HOTSPOT_SHAPE_RECTANGLE,
  $HOTSPOT_SHAPE_DIAMOND,
  $HOTSPOT_SHAPE_TRIANGLE,
  $HOTSPOT_SHAPE_TRIANGLE_DOWN,
} as const;
