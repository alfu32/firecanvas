/**
 * FireCanvas object scripts — the injected API.
 *
 * This file is the single source of editor completion, hover help and argument
 * hints (Monaco loads it as is). Keep it in step with `src/`: the UI test
 * `tests/dts.test.ts` fails when an injected name is missing here.
 *
 * Type your hooks to get completion on their argument:
 * `export function onCreate(args: HookArgs) { … }`
 */

// ------------------------------------------------------------------ drawing

/** `#rgb(a)` / `#rrggbb(aa)`, `[r, g, b, a?]` (0–255) or `{ r, g, b, a? }`. */
type ColorInput = string | number[] | { r: number; g: number; b: number; a?: number } | null | undefined;
type Point = [number, number] | { x: number; y: number };

/** One primitive to paint. Build them with `canvas.*` and return them. */
interface DrawCmd {
  type: "line" | "rect" | "circle" | "path" | "text";
  [field: string]: unknown;
}

interface CanvasApi {
  /** Line segment (default width 2). */
  line(x1: number, y1: number, x2: number, y2: number, opts?: { color?: ColorInput; width?: number }): DrawCmd;
  /** Axis-aligned rectangle (no stroke unless given). */
  rect(x: number, y: number, w: number, h: number, opts?: { fill?: ColorInput; stroke?: ColorInput; strokeWidth?: number; radius?: number }): DrawCmd;
  /** Circle centred at (cx, cy). */
  circle(cx: number, cy: number, r: number, opts?: { fill?: ColorInput; stroke?: ColorInput; strokeWidth?: number }): DrawCmd;
  /** Polyline; `close: true` with `fill` paints a polygon. */
  path(points: Point[], opts?: { color?: ColorInput; width?: number; close?: boolean; fill?: ColorInput }): DrawCmd;
  /** Text; (x, y) is the left end of the baseline (default size 14). */
  text(x: number, y: number, content: string | number, opts?: { size?: number; color?: ColorInput; weight?: number; family?: string }): DrawCmd;
  /** An empty surface. */
  clear(): DrawCmd[];
  /** Keep the previous frame: nothing to draw this time. */
  done(): symbol;
  /** Flatten several drawables into one list. */
  list(...nodes: Array<DrawCmd | DrawCmd[]>): DrawCmd[];
}

interface GraphOptions {
  width?: number;
  height?: number;
  padding?: number;
  axes?: boolean;
  legend?: boolean;
  title?: string;
  gridColor?: ColorInput;
  axisColor?: ColorInput;
  labelSize?: number;
}
type Row = Record<string, unknown>;

/** Charts built from rows; each call returns drawables to return from a hook. */
interface GraphApi {
  line(rows: Row[], opts: GraphOptions & { xKey: string; yKey: string | string[] }): DrawCmd[];
  bar(rows: Row[], opts: GraphOptions & { xKey: string; yKeys: string | string[]; stacked?: boolean }): DrawCmd[];
  pie(rows: Row[], opts: Omit<GraphOptions, "axes" | "legend"> & { labelKey: string; valueKey: string }): DrawCmd[];
  scatter(rows: Row[], opts: GraphOptions & { xKey: string; yKey: string; sizeKey?: string }): DrawCmd[];
}

/** A component-panel element (JSX). */
interface UiNode {
  type: string;
  props: Record<string, unknown>;
  children: Array<UiNode | string | number>;
}

// ------------------------------------------------------------------ data

interface FetchInit {
  /** A key of Data ▸ API keys, added by the application (`""`: the only one for the host). Scripts never see it. */
  apiKey?: string;
  /** `base64` returns a binary body (a spreadsheet, an image) as base64. */
  encoding?: "base64";
  method?: string;
  headers?: Record<string, string>;
  body?: string;
}
interface FetchResponse {
  ok: boolean;
  status: number;
  statusText: string;
  headers: Record<string, string>;
  text(): Promise<string>;
  json(): Promise<any>;
}

/**
 * HTTP(S) request. The first request to a host asks the user for permission;
 * until then it fails with `permission required: …`.
 */
declare function fetch(url: string, init?: FetchInit): Promise<FetchResponse>;

interface HttpApi {
  fetch: typeof fetch;
}

/** Text files in folders the user allowed. Relative paths start at the document. */
interface FsApi {
  /** The text, or with `"base64"` the bytes of a binary file. */
  readFile(path: string, encoding?: "utf8" | "base64"): Promise<string>;
  writeFile(path: string, content: string): Promise<void>;
  /** Names in a directory, sorted. */
  list(path: string): Promise<string[]>;
  exists(path: string): Promise<boolean>;
}

/** Database connections defined under Data access, allowed per connection. */
interface DbApi {
  /**
   * Read rows. Placeholders are the engine's own: `?` (SQLite, MySQL),
   * `$1` (PostgreSQL, H2), `@P1` (SQL Server).
   */
  query(connection: string, sql: string, params?: unknown[]): Promise<{ columns: string[]; rows: Array<Record<string, any>> }>;
  /** Run a statement; resolves with the number of affected rows. */
  exec(connection: string, sql: string, params?: unknown[]): Promise<{ affected: number }>;
}

/**
 * One request to a language model through an account of Data ▸ AI accounts.
 * The first use by a document asks the user for permission.
 */
interface AiApi {
  complete(request: { prompt: string; system?: string; account?: string; model?: string; /** Search the web (Claude accounts only). */ search?: boolean }): Promise<{ text: string; model: string; stopReason: string }>;
}

interface MailMessage {
  uid: number | string;
  from: string;
  to: string;
  subject: string;
  date: string | null;
  unread: boolean;
  text: string;
}

/**
 * Read mail through an account of Objects ▸ Mail accounts (IMAP, nothing is
 * changed). The first use by a document asks the user for permission.
 */
interface OutgoingMail {
  /** An account of Objects ▸ Mail accounts; the only one when omitted. */
  account?: string;
  /** Addresses, separated by commas, or a list. */
  to: string | string[];
  subject: string;
  text: string;
  /** `content` for text, `base64` for other files. */
  attachments?: Array<{ name: string; type?: string; content?: string; base64?: string }>;
}

/** Calendar files that calendar applications import. */
interface CalendarApi {
  /** `start`: `2026-12-07T08:00` (local time) or `2026-12-07` (all day). */
  ics(events: Array<{ start: string; minutes?: number; title: string; description?: string }>): string;
}

interface MailApi {
  /** Send a message; asks the user's permission for each set of recipients. */
  send(message: OutgoingMail): Promise<{ to: string[] }>;
  search(filter?: { account?: string; folder?: string; from?: string; subject?: string; contains?: string; unread?: boolean; days?: number; limit?: number }): Promise<{ messages: MailMessage[] }>;
}

type TableRow = Record<string, any>;
interface TableOptions {
  /** `auto` (default), `csv`, `tsv`, `xlsx`, `xls`, `ods`, `html`. */
  format?: string;
  /** Sheet or HTML table: a name, or a number from 1. */
  sheet?: string | number;
  /** The first row names the columns (default). */
  header?: boolean;
  /** CSV delimiter: one character or `tab`; guessed when absent. */
  delimiter?: string;
}
interface Table {
  columns: string[];
  rows: TableRow[];
  format: string;
  sheet: string;
  sheets: string[];
  /** More than 10 000 rows or 256 columns; the rest was left out. */
  truncated: boolean;
}
/**
 * Paths into JSON values: `customer.name`, `lines[0].qty`, `lines[]`, `.`,
 * `$.fromTheTop`.
 */
interface JsonApi {
  /** Text that is JSON as the value it means; anything else unchanged. */
  read(value: unknown): any;
  /** `null` stands for `[]`, every item. */
  parsePath(text: string): { root: boolean; segments: Array<string | number | null> };
  formatPath(segments: Array<string | number | null>, root?: boolean): string;
  lookup(value: unknown, segments: Array<string | number | null>): { found: boolean; value: any };
  /** The items at a path, as rows. */
  rowsAt(data: unknown, path: string): { found: boolean; items: any[] };
  /** One column per line: `title = path`. */
  parseColumns(text: unknown): Array<{ title: string; path: string }>;
  /** A table from a JSON value: `columns` are lines `title = path`. */
  map(data: unknown, rowsPath?: string, columns?: string): { columns: Array<{ title: string; path: string; missing: number }>; rows: TableRow[]; total: number; noRows: boolean };
  /** CSV text with a header line. */
  csv(rows: TableRow[], columns: string[], delimiter?: string): string;
  /** One per line: `target = input` or `target = input.path`. */
  parsePlacements(text: unknown, ports: string[]): Array<{ target: string; port: string; path: string }>;
  /** Inputs placed into one structure; lines without a value are `missing`. */
  compose(spec: unknown, inputs: Record<string, unknown>, ports?: string[]): { value: any; missing: Array<{ target: string; port: string; path: string }> };
  /** A JSON template with `"{{input}}"` or `"{{input.path}}"` replaced. */
  wrap(template: unknown, input: unknown): { value: any; missing: string[] };
}

/** Rows and columns: CSV, Excel, OpenDocument and HTML tables. */
interface TableApi {
  /** A file in a folder the user allowed. */
  read(path: string, options?: TableOptions): Promise<Table>;
  /** Insert or update records in a CSV / TSV file (asks to write). With `key`, a record updates the row with the same values; else it is added. */
  upsert(path: string, records: TableRow | TableRow[], options?: TableOptions & { key?: string | string[] }): Promise<{ inserted: number; updated: number; unchanged: number; written: boolean }>;
  /** Text, base64, a `data:` URL, `{ base64 }` or a list of bytes. */
  parse(data: unknown, options?: TableOptions): Promise<Table>;
  /** Rows from a list, a query result or a `{ columns, rows }` table. */
  rows(source: unknown): TableRow[];
  columns(source: unknown): string[];
  /** One per line: `*`, `name`, `name as Title`, `-name`. */
  select(source: unknown, spec: string | string[]): TableRow[];
  /** One condition per line: `column operator value`. */
  filter(source: unknown, conditions: string | string[], match?: "all" | "any"): TableRow[];
  /** `on`, one per line: `left column = right column` or a shared name. */
  join(left: unknown, right: unknown, on: string | string[], type?: "inner" | "left" | "right" | "full" | "semi" | "anti"): TableRow[];
}

/** What this object keeps in the document between runs. */
interface MemoryApi {
  /** The saved value, `null` when there is none. */
  load<T = any>(): Promise<T | null>;
  /** Keep a JSON value (at most 1 MB); `null` forgets. */
  save(value: unknown): Promise<void>;
}

/** A file a script can attach or send on. */
interface FileValue {
  name: string;
  type: string;
  base64: string;
}
/** Reports, drawn by the application window. */
interface ReportApi {
  /** A report of the objects linked into this one (the whole drawing when none). */
  make(request?: { format?: "pdf" | "png" | "md"; title?: string; upstream?: boolean }): Promise<FileValue>;
}

interface XmlElement {
  name: string;
  attributes: Record<string, string>;
  children: XmlElement[];
  /** This element's own text, trimmed. */
  text: string;
}
interface XmlApi {
  /** Parse a document and return its root element; throws when malformed. */
  parse(source: string): XmlElement;
  /** Every descendant (including `element`) with this name. */
  findAll(element: XmlElement, name: string): XmlElement[];
}
/** XML reader (JSON is the built-in `JSON.parse`). */
declare const xml: XmlApi;

// ------------------------------------------------------------------ model

interface EntityView {
  id: number;
  kind: "Rect" | "Ellipse" | "Line" | "Ink" | "Text" | "Image" | "Table" | "Screenshot" | "Scripted" | "Path";
  anchor: { x: number; y: number };
  size: { width: number; height: number };
  rotation: number;
  style: Record<string, any>;
  data: any;
}

/** Read and change the other objects of the document. */
interface ModelApi {
  get(id: number): Promise<EntityView | null>;
  query(filter?: { kind?: EntityView["kind"]; within?: { origin: { x: number; y: number }; size: { width: number; height: number } }; contains?: [number, number]; limit?: number }): Promise<EntityView[]>;
  selection(): Promise<number[]>;
  update(id: number, patch: Partial<Pick<EntityView, "anchor" | "size" | "rotation" | "style" | "data">>): Promise<void>;
  create(kind: EntityView["kind"], anchor: { x: number; y: number }, size?: { width: number; height: number }, style?: Record<string, unknown>, data?: unknown): Promise<number>;
  delete(id: number): Promise<void>;
  /** Move a hotspot of an object (object-local coordinates). */
  set_hotspot(id: number | string, key: string, current: [number, number]): Promise<void>;
}

// ------------------------------------------------------------------ hooks

interface HotspotValue {
  /** Where the hotspot was declared, object-local. */
  reference: [number, number];
  /** Where it is now, object-local. */
  current: [number, number];
  operation?: "move" | "scale" | "rotate" | "stretch" | null;
}

/** The object's declared names; the editor fills these in per object. */
interface ScriptProperties {
  [id: string]: any;
}
interface ScriptHotspots {
  [id: string]: HotspotValue;
}
interface ScriptInputs {
  [id: string]: any;
}
interface ScriptOutputs {
  [id: string]: any;
}

/** What every hook receives. */
interface HookArgs {
  /** This instance's id. */
  id: string;
  canvas: CanvasApi;
  graph: GraphApi;
  http: HttpApi;
  fs: FsApi;
  table: TableApi;
  json: JsonApi;
  calendar: CalendarApi;
  memory: MemoryApi;
  report: ReportApi;
  /** Document connections, and the databases kept in the document. */
  db: DbApi;
  ai: AiApi;
  mail: MailApi;
  xml: XmlApi;
  model: ModelApi;
  /** Ask for another `onUpdate` pass. */
  refresh(): void;
  width: number;
  height: number;
  data: any;
  init: any;
  self: any;
  prototype: { id: string; name: string } | null;
  /** Declared property values, by id. */
  properties: ScriptProperties;
  /** Declared hotspots, by id. */
  hotspots: ScriptHotspots;
  /** Input slot values: the linked output, else the value set by hand. */
  inputs: ScriptInputs;
  /** Send a packet on an output: every one reaches the linked inputs, in order. */
  emit(output: string, value: unknown): void;
  /** The packets of an input not yet received (a plain value counts when it changes). */
  receive(input: string): any[];
  /** Assign here to publish output slot values. */
  outputs: ScriptOutputs;
  /** Why this `onUpdate` runs, when a property, hotspot or input changed. */
  changed?: { property?: string; hotspot?: string; slot?: string; key?: string; value?: unknown };
  /** Component panel state (`onUiChanged`). */
  ui?: any;
}

/** Request another `onUpdate` for the running instance. */
declare function refresh(): void;

declare function setTimeout(callback: () => void, ms?: number): number;
declare function clearTimeout(handle: number | undefined): void;
declare function setInterval(callback: () => void, ms?: number): number;
declare function clearInterval(handle: number | undefined): void;
declare const console: { log(...data: unknown[]): void; warn(...data: unknown[]): void; error(...data: unknown[]): void };

// ------------------------------------------------------------------ declarations
// At the top level of the script: one value shared by all instances.
// Inside onCreate: a value per instance.

/** A text property. */
declare function $TEXT(id: string, label?: string, defaultValue?: string): void;
/**
 * The name of a stored API key, AI account, mail account or database
 * connection. Properties lists the existing ones; the value is the name only.
 */
declare function $REFERENCE(id: string, target: "apikey" | "ai-account" | "mail-account" | "db-connection" | "column", label?: string, defaultValue?: string): void;
/**
 * A path with Browse in Properties; `extensions` such as `["csv"]` filter the
 * picker. It grants nothing: reading or writing still asks the user.
 */
declare function $PATH(id: string, target: "file" | "folder" | "save-file", label?: string, extensions?: string[], defaultValue?: string): void;
/** A number property. */
/** Text of several lines: rows, lists, queries. */
declare function $TEXTAREA(id: string, label?: string, defaultValue?: string, editor?: "json-columns" | "json-places" | "json-template"): void;
/** A place picked on a map: `{ name, lat, lon }`, `null` until picked. */
declare function $LOCATION(id: string, label?: string, defaultValue?: { name?: string; lat: number; lon: number } | null): void;
/** A button in Properties. Its value is the time of the last press (0: never). */
declare function $BUTTON(id: string, label?: string): void;
declare function $NUMBER(id: string, label?: string, defaultValue?: number): void;
/** A yes / no property. */
declare function $CHECKBOX(id: string, label?: string, defaultValue?: boolean): void;
/** A color property (`#rrggbb` or `#rrggbbaa`). */
declare function $COLOR(id: string, label?: string, defaultValue?: string): void;
/** A choice among keys (or a `{ key: label }` map); default: the first. */
declare function $LIST(id: string, values: string[] | Record<string, string>, label?: string, defaultValue?: string): void;

type HotspotShape = "circle" | "square" | "diamond" | "triangleUp" | "triangleDown";
declare const $HOTSPOT_SHAPE_CIRCLE: HotspotShape;
declare const $HOTSPOT_SHAPE_RECTANGLE: HotspotShape;
declare const $HOTSPOT_SHAPE_DIAMOND: HotspotShape;
declare const $HOTSPOT_SHAPE_TRIANGLE: HotspotShape;
declare const $HOTSPOT_SHAPE_TRIANGLE_DOWN: HotspotShape;

/**
 * A draggable point on the object. `anchor` measures the position from a
 * fraction of width / height (`[1, 0]` = top-right) so it follows a resize.
 */
declare function $HOTSPOT(
  position: Point,
  id: string,
  label?: string,
  shape?: HotspotShape,
  color?: string,
  options?: { operation?: "move" | "scale" | "rotate" | "stretch"; anchor?: [number, number] },
): void;
/** A slot a link can feed; read `args.inputs[id]`. */
declare function $INPUT(id: string, label?: string, defaultValue?: unknown): void;
/** A slot links can read; assign `args.outputs[id]`. */
declare function $OUTPUT(id: string, label?: string, defaultValue?: unknown): void;
/** Call `onUpdate` every `ms` milliseconds (at least 50). */
declare function $REFRESH(ms: number): void;
/** How clicks place a new object; then one click per hotspot id. */
/** Run once when placed; keep the drawing and outputs until "Capture again". */
/** Results are not saved in the document (for data that may not be stored). */
declare function $NOCACHE(): void;
declare function $SNAPSHOT(): void;
declare function $CONSTRUCTION(base: "point" | "box" | "segment" | "circle", ...hotspotIds: string[]): void;

// ------------------------------------------------------------------ module

declare module "firecanvas" {
  export const canvas: CanvasApi;
  export const graph: GraphApi;
  export const http: HttpApi;
  export const fs: FsApi;
  export const db: DbApi;
  export const xml: XmlApi;
  export const model: ModelApi;
  export type DrawCmd = globalThis.DrawCmd;
  export type UiNode = globalThis.UiNode;
  export function Fragment(): never;
}

// Component panels written in JSX.
declare namespace JSX {
  interface Element {}
  interface IntrinsicElements {
    [element: string]: any;
  }
}
