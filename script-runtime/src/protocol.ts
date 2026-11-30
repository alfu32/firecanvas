//! Wire protocol for the FireCanvas Bun script host (DESIGN.md §5, D-005).
//!
//! One host process per open document; JSON lines over stdio. The Rust
//! backend (src-tauri) implements the other side of this contract against
//! `script-runtime/PROTOCOL.md` — this module is the TypeScript mirror of
//! that document and must be kept in sync with it (same rule as the
//! `firecanvas.d.ts` sync requirement, D-006..D-012 note).
//!
//! Message families (the eight from DESIGN.md §5 plus documented extensions,
//! `host_call_result`, `ready` and `stop_script`, and `document_changed` for
//! the model re-entrancy guard, DESIGN.md §5.2 / D-018):
//!
//!   Backend → Host : run_script, ui_event, timer_fire, host_call_result,
//!                    stop_script*, document_changed*, shutdown
//!   Host → Backend : ready*, draw_list_frame, ui_frame, host_call, error
//!
//! Prototype & hotspot support (DESIGN.md §5.4, D-019/D-025) extends
//! `run_script` with `prototype` / `properties` / `hotspots` / `changed` —
//! shapes in `PrototypeInfo` / `HotspotPosition` / `ChangedTrigger`, contract
//! in PROTOCOL.md §2.12. Since M16 (D-025) instances are `InstanceNode`
//! placements: `scriptId`/`args.id` address an instance, `hotspots[key]`
//! gains `operation`, and change re-dispatch is computed over the tree.
//!
//! Every message is a JSON object with a `"type"` discriminator (serde
//! `#[serde(tag = "type", rename_all = "snake_case")]` on the Rust side).

import type { Manifest } from "./declare.ts";

// ---------------------------------------------------------------------------
// Draw commands — must match crates/firecanvas-core/src/draw_list.rs exactly:
// enum DrawCmd with serde(tag = "type", rename_all = "snake_case");
// Rgba = [u8; 4] serializes as a JSON array of four numbers.
// ---------------------------------------------------------------------------

/** RGBA color as serialized by `firecanvas-core`'s `Rgba = [u8; 4]`. */
export type Rgba = [number, number, number, number];

export interface LineCmd {
  type: "line";
  x1: number;
  y1: number;
  x2: number;
  y2: number;
  color: Rgba | null;
  width: number;
}

export interface RectCmd {
  type: "rect";
  x: number;
  y: number;
  w: number;
  h: number;
  fill: Rgba | null;
  stroke: Rgba | null;
  stroke_width: number;
  radius: number;
}

export interface CircleCmd {
  type: "circle";
  cx: number;
  cy: number;
  r: number;
  fill: Rgba | null;
  stroke: Rgba | null;
  stroke_width: number;
}

export interface PathCmd {
  type: "path";
  points: Array<[number, number]>;
  color: Rgba | null;
  width: number;
  close: boolean;
  /** Fill color for closed paths (pie slices, area charts — D-017).
   *  `null` = stroke-only (v1 parity); core field is `#[serde(default)]`. */
  fill: Rgba | null;
}

export interface TextCmd {
  type: "text";
  x: number;
  y: number;
  content: string;
  size: number;
  color: Rgba | null;
  weight: number;
  family: string;
}

export type DrawCmd = LineCmd | RectCmd | CircleCmd | PathCmd | TextCmd;

/** The five primitive command type tags (used for frame normalization, D-010). */
export const DRAW_CMD_TYPES = ["line", "rect", "circle", "path", "text"] as const;

/** Type guard: is `v` structurally one of the primitive draw commands? */
export function isDrawCmd(v: unknown): v is DrawCmd {
  if (typeof v !== "object" || v === null) return false;
  const o = v as Record<string, unknown>;
  if (typeof o.type !== "string") return false;
  if (!(DRAW_CMD_TYPES as readonly string[]).includes(o.type)) return false;
  const nums = (keys: string[]) =>
    keys.every((k) => typeof o[k] === "number" && Number.isFinite(o[k]));
  switch (o.type) {
    case "line":
      return nums(["x1", "y1", "x2", "y2", "width"]);
    case "rect":
      return nums(["x", "y", "w", "h", "stroke_width", "radius"]);
    case "circle":
      return nums(["cx", "cy", "r", "stroke_width"]);
    case "path":
      return (
        Array.isArray(o.points) &&
        o.points.every(
          (p: unknown) =>
            Array.isArray(p) &&
            p.length === 2 &&
            typeof p[0] === "number" &&
            typeof p[1] === "number",
        ) &&
        typeof o.width === "number" &&
        typeof o.close === "boolean" &&
        // fill is `#[serde(default)]` in core (D-017): absent (old frames)
        // deserializes to None, so accept absent/null/array alike.
        (o.fill === undefined || o.fill === null || Array.isArray(o.fill))
      );
    case "text":
      return (
        typeof o.content === "string" &&
        nums(["x", "y", "size", "weight"]) &&
        typeof o.family === "string"
      );
    default:
      return false;
  }
}

// ---------------------------------------------------------------------------
// UiNode — the serialized JSX element tree (D-014: open element names;
// the webview ComponentRegistry resolves `type` → real React component).
// ---------------------------------------------------------------------------

/**
 * Structural fragment marker (JSX `<Fragment>…</Fragment>` / `<>…</>`).
 * It is a *function* (a valid JSX element type for both the transform and
 * tsc) that must never be called — the host collapses fragments into their
 * children during UI normalization, before anything reaches the wire.
 */
export function Fragment(): never {
  throw new TypeError("firecanvas.Fragment is a JSX structural marker — it is not callable");
}

/** A serialized element: component name, resolved-props, children. */
export interface UiNode {
  type: string;
  props: Record<string, unknown>;
  children: UiChild[];
}

export type UiChild = UiNode | string | number;

/** Panel placement declared by the script (DESIGN.md §5.1). */
export type UiPlacement = "inspector" | "overlay" | "modal";

/** Shallow structural check for a serialized UiNode. */
export function isUiNode(v: unknown): v is UiNode {
  if (typeof v !== "object" || v === null) return false;
  const o = v as Record<string, unknown>;
  return (
    typeof o.type === "string" &&
    o.type.length > 0 &&
    typeof o.props === "object" &&
    o.props !== null &&
    Array.isArray(o.children)
  );
}

// ---------------------------------------------------------------------------
// Hook results (D-010): hooks RETURN drawables/trees, never paint directly.
// ---------------------------------------------------------------------------

/**
 * Sentinel returned by `canvas.done()`: "no draw-surface update this tick".
 * The host omits the draw frame from the outgoing message when a hook
 * returns this, so an unchanged surface skips repaint entirely.
 */
export const DONE: unique symbol = Symbol.for("firecanvas.canvas.done");

/** Normalized result of a hook call, as it maps onto RPC messages. */
export interface NormalizedResult {
  /** `null` = no draw update this tick (nothing sent / previous frame kept). */
  draw: DrawCmd[] | null;
  /** `null` = no UI panel update this tick. */
  ui: UiNode | null;
}

function isDone(v: unknown): boolean {
  return v === DONE;
}

function looksLikeUiNode(v: unknown): boolean {
  return typeof v === "object" && v !== null && typeof (v as any).type === "string";
}

/**
 * Normalize a hook's return value (D-010) into `{ draw, ui }`.
 *
 * Accepted shapes:
 *  - `undefined` / `null`                → no updates
 *  - `DrawCmd | DrawCmd[]`               → draw frame
 *  - `UiNode`                            → UI frame
 *  - `canvas.done()`                     → explicit "no draw update"
 *  - `{ draw?, ui? }`                    → both surfaces at once
 *
 * Disambiguation: an object with `type` in {line,rect,circle,path,text} is a
 * draw command; any other `{type, props, children}` object is a UiNode
 * (D-014 open element names). Component names must therefore not shadow the
 * five primitive command tags — documented in PROTOCOL.md.
 */
export function normalizeHookResult(value: unknown): NormalizedResult {
  if (value === undefined || value === null) return { draw: null, ui: null };
  if (isDone(value)) return { draw: null, ui: null };

  if (Array.isArray(value)) {
    const draw = value.map((item) => {
      if (!isDrawCmd(item)) {
        throw new TypeError(
          `hook returned an array containing a non-drawable element: ${JSON.stringify(item)}`,
        );
      }
      return item;
    });
    return { draw, ui: null };
  }

  if (typeof value === "object") {
    const o = value as Record<string, unknown>;
    if ("draw" in o || "ui" in o) {
      const drawRaw = o.draw;
      let draw: DrawCmd[] | null;
      if (drawRaw === undefined || drawRaw === null || isDone(drawRaw)) {
        draw = null;
      } else if (Array.isArray(drawRaw)) {
        draw = drawRaw.map((c) => {
          if (!isDrawCmd(c)) {
            throw new TypeError(`"draw" must contain drawables only, got ${JSON.stringify(c)}`);
          }
          return c;
        });
      } else if (isDrawCmd(drawRaw)) {
        draw = [drawRaw];
      } else {
        throw new TypeError(`"draw" is not a drawable or array of drawables`);
      }
      const ui = normalizeUiTree(o.ui);
      return { draw, ui };
    }
    if (isDrawCmd(value)) return { draw: [value as DrawCmd], ui: null };
    if (looksLikeUiNode(value)) return { draw: null, ui: normalizeUiTree(value) };
  }

  throw new TypeError(
    `hook returned ${typeof value} — expected drawables, a UiNode, { draw, ui } or canvas.done()`,
  );
}

/**
 * Normalize a JSX-produced tree into JSON-safe `UiNode`s: collapse Fragments
 * (the structural marker) into their children, drop null/undefined/boolean
 * children, flatten nested child arrays, and reject function props.
 * Returns `null` when the input carries no renderable node.
 */
export function normalizeUiTree(value: unknown): UiNode | null {
  const nodes = flattenUi(value);
  if (nodes.length === 0) return null;
  if (nodes.length === 1 && typeof nodes[0] !== "string" && typeof nodes[0] !== "number") {
    return nodes[0];
  }
  return {
    type: "__fragment__",
    props: {},
    children: nodes,
  };
}

function flattenUi(value: unknown): UiChild[] {
  if (value === undefined || value === null || value === true || value === false) return [];
  if (typeof value === "string" || typeof value === "number") return [value];
  if (Array.isArray(value)) return value.flatMap((v) => flattenUi(v));
  if (typeof value === "object") {
    const o = value as Record<string, unknown>;
    // Fragment: collapse into its children (structural marker, not a
    // component; D-014 open names apply to real components only).
    if (o.type === Fragment) {
      return flattenUi(o.children);
    }
    if (typeof o.type !== "string" || typeof o.props !== "object" || o.props === null) {
      throw new TypeError(
        `UI tree node is not a serialized element (expected {type, props, children}), got ${typeof value}`,
      );
    }
    const props: Record<string, unknown> = {};
    for (const [k, v] of Object.entries(o.props)) {
      if (v === undefined) continue;
      if (typeof v === "function") {
        throw new TypeError(
          `UI tree prop "${k}" is a function — events travel UiEvent → script, never script → UI (§5.1)`,
        );
      }
      props[k] = v;
    }
    const node: UiNode = { type: o.type, props, children: flattenUi(o.children) };
    return [node];
  }
  throw new TypeError(`UI tree contains unsupported child: ${typeof value}`);
}

// ---------------------------------------------------------------------------
// Prototype, instance & hotspot hook-arg types (DESIGN.md §5.4, D-019/D-025,
// PROTOCOL.md §2.12)
// ---------------------------------------------------------------------------

/** `args.prototype` — identity of the prototype this instance instantiates.
 *  `null` when the scripted entity is a plain (non-prototype) instance. */
export interface PrototypeInfo {
  /** Prototype id (core `PrototypeId`, serialized as a string on the wire). */
  id: string;
  /** Human-readable prototype name (editable in the prototype browser). */
  name: string;
}

/** Core `HotspotOperation` (DESIGN.md §5.4, D-025): the operator a hotspot's
 *  current point drives. Default `"move"` (v2 flat model parity). */
export type HotspotOperation = "move" | "scale" | "rotate" | "stretch";

export const HOTSPOT_OPERATIONS: readonly HotspotOperation[] = [
  "move",
  "scale",
  "rotate",
  "stretch",
];

/**
 * One hotspot's resolved positions, as received by scripts in
 * `args.hotspots[key]`. Both points are in **prototype-local coordinates**
 * (the backend resolves the instance and passes the points through):
 *  - `reference` — the prototype-level reference point (movable only in the
 *    prototype editor);
 *  - `current` — where the hotspot sits now: the placement's memorized point
 *    (`mode: Instance`, default = `reference` before the first drag) or the
 *    shared point (`mode: Prototype` — always equal to `reference`).
 *  - `operation` (new in M16/D-025) — the hotspot's declared operator; tells
 *    the script how to interpret `current` relative to `reference` (see
 *    PROTOCOL.md §2.12's operator table). Always sent by the v3 backend;
 *    optional in this type (absent = `"move"`) so v2-era payloads and
 *    fixtures still validate at the boundary.
 */
export interface HotspotPosition {
  reference: [number, number];
  current: [number, number];
  operation?: HotspotOperation | null;
}

/** `args.properties` — resolved property values: the instance's
 *  `property_values` (Instance scope) layered over the prototype's declared
 *  defaults (both scopes). Plain map: property key → JSON value. */
export type PropertiesMap = Record<string, unknown>;

/** `args.hotspots` — resolved positions per hotspot key (§2.12). */
export type HotspotsMap = Record<string, HotspotPosition>;

/** Structural guard for a wire-level hotspot `operation` (§2.12). */
export function isHotspotOperation(v: unknown): v is HotspotOperation {
  return typeof v === "string" && (HOTSPOT_OPERATIONS as readonly string[]).includes(v);
}

/**
 * `args.changed` re-dispatch trigger for `onUpdate` (DESIGN.md §5.3): when the
 * backend re-dispatches a run_script because an instance property or hotspot
 * changed, it sets `changed` so `onUpdate` can react selectively:
 *  - `{ property: key }` — instance property set, or prototype-scope default
 *    propagated to this instance;
 *  - `{ hotspot: key }`  — hotspot moved (instance current point, or the
 *    prototype reference point — both are updates for the instance).
 * (`onUiChanged` keeps its `{ key, value }` shape — §2.9; `changed` is absent
 * on pure data/geometry refreshes and `document_changed` re-dispatches.)
 */
export type ChangedTrigger = { property: string } | { hotspot: string } | { slot: string };

/** Structural guard for a wire-level `changed` trigger. */
export function isChangedTrigger(v: unknown): v is ChangedTrigger {
  if (typeof v !== "object" || v === null) return false;
  const o = v as Record<string, unknown>;
  const keys = Object.keys(o);
  if (keys.length !== 1) return false;
  if ("property" in o) return typeof o.property === "string";
  if ("hotspot" in o) return typeof o.hotspot === "string";
  if ("slot" in o) return typeof o.slot === "string";
  return false;
}

/** Structural guard for a wire-level hotspot position (§2.12, v3: `operation`
 *  validated when present — absent tolerated as `"move"`). */
export function isHotspotPosition(v: unknown): v is HotspotPosition {
  const pair = (a: unknown): a is [number, number] =>
    Array.isArray(a) && a.length === 2 && typeof a[0] === "number" && typeof a[1] === "number" &&
    Number.isFinite(a[0]) && Number.isFinite(a[1]);
  if (typeof v !== "object" || v === null) return false;
  const o = v as Record<string, unknown>;
  if (!("reference" in o && "current" in o && pair(o.reference) && pair(o.current))) return false;
  // M16 (D-025): operation is optional at the boundary (absent = "move" for
  // v2-era payloads) but must be a valid operator when sent.
  return o.operation === undefined || o.operation === null || isHotspotOperation(o.operation);
}

/** Structural guard for a wire-level prototype identity. */
export function isPrototypeInfo(v: unknown): v is PrototypeInfo {
  if (typeof v !== "object" || v === null) return false;
  const o = v as Record<string, unknown>;
  return typeof o.id === "string" && typeof o.name === "string";
}

// ---------------------------------------------------------------------------
// Wire messages. `Rhs`/`Lhs` naming below is from the host's point of view:
// `BackendMessage` = backend → host, `HostMessage` = host → backend.
// ---------------------------------------------------------------------------

export type ScriptLanguage = "ts" | "js";

/** Payload of `run_script`: load (or re-address) a script instance. */
export interface RunScriptMsg {
  type: "run_script";
  /**
   * Dispatch identity (PROTOCOL.md §2.12, M16/D-025): the `InstanceId`
   * (string) when the script runs for a prototype instance, the entity id
   * for plain scripted entities. Surfaced to hooks as `args.id`.
   */
  scriptId: string;
  /** Script class key (workers are shared per class; see PROTOCOL.md §3). */
  classKey: string;
  /** Full script source. Optional on re-dispatch for the same scriptId. */
  source?: string;
  language?: ScriptLanguage;
  /** Entity draw-surface size in canvas units. */
  width: number;
  height: number;
  /** Instance payload (`args.data` in hooks). */
  data: unknown;
  /** Placement/init arguments (`args.init`). */
  init: unknown;
  /** Entity metadata (`args.self`). */
  self: unknown;
  /**
   * Prototype identity (`args.prototype`, PROTOCOL.md §2.12). Optional for
   * backward compatibility: absent/null = plain non-prototype instance.
   */
  prototype?: PrototypeInfo | null;
  /** Resolved property values (`args.properties`, §2.12) — optional/null. */
  properties?: PropertiesMap | null;
  /** Resolved hotspot positions (`args.hotspots`, §2.12) — optional/null. */
  hotspots?: HotspotsMap | null;
  /** Resolved input slot values (§2.13): linked value, else the object's own. */
  inputs?: Record<string, unknown> | null;
  /** Last known output slot values (§2.13). */
  outputs?: Record<string, unknown> | null;
  /**
   * Change trigger that caused this re-dispatch (§2.12): set by the backend
   * when the update is a property set or a hotspot move; absent on plain
   * data/geometry refreshes. The host forwards it as `args.changed`.
   */
  changed?: ChangedTrigger | null;
}

/** Backend → host: a control in the component UI panel changed. */
export interface UiEventMsg {
  type: "ui_event";
  scriptId: string;
  /** Control key (`key` prop in the JSX element). */
  key: string;
  /** Registry component name that produced the event. */
  component: string;
  value: unknown;
  /** Full control state known to the backend (persisted in `.fcx`); optional. */
  ui?: unknown;
}

/**
 * Backend → host: a host-driven timer tick (headless/testing parity with
 * v1's centralized scheduling; see PROTOCOL.md §6 — script-side timers are
 * native and do not use this message).
 */
export interface TimerFireMsg {
  type: "timer_fire";
  scriptId: string;
  timerId: string;
}

/** Backend → host: reply to a `host_call`. */
export interface HostCallResultMsg {
  type: "host_call_result";
  id: string;
  ok: boolean;
  result?: unknown;
  error?: string;
}

/**
 * Change-origin tag carried by `document_changed` (DESIGN.md §5.2, D-018).
 * The backend tags every document mutation with the script (and host tick)
 * that caused it, so the host can run the re-entrancy guard:
 *  - `worker` is the `scriptId` of the script instance whose `model.*`
 *    mutation produced the change, or a backend-chosen token (`"external"`,
 *    `"ui"`, …) for non-script changes;
 *  - `tick` echoes the `host_call.tick` of the originating call — the host's
 *    dispatch sequence number (0 when not attributable to a script tick).
 */
export interface ChangeOrigin {
  worker: string;
  tick: number;
}

/**
 * Backend → host: the open document changed. The host re-dispatches
 * `onUpdate` to live script instances, subject to the re-entrancy guard
 * (same-tick self-suppression + cascade depth cap 3 — DESIGN.md §5.2,
 * host-side in src/host.ts, documented in PROTOCOL.md §2.11).
 */
export interface DocumentChangedMsg {
  type: "document_changed";
  origin: ChangeOrigin;
  /** Instances the backend already re-ran for this change. */
  skip?: string[];
}

/** Backend → host: terminate one script instance (worker stays for siblings). */
export interface StopScriptMsg {
  type: "stop_script";
  scriptId: string;
}

/** Backend → host: graceful shutdown of the whole host process. */
export interface ShutdownMsg {
  type: "shutdown";
}

/** Union of everything the backend may send to the host. */
export type BackendMessage =
  | RunScriptMsg
  | UiEventMsg
  | TimerFireMsg
  | HostCallResultMsg
  | StopScriptMsg
  | DocumentChangedMsg
  | ShutdownMsg;

/** Host → backend: boot greeting (extension; lets the backend verify the sidecar). */
export interface ReadyMsg {
  type: "ready";
  version: 1;
}

/** Host → backend: a draw surface update (already diffed by the host). */
export interface DrawListFrameMsg {
  type: "draw_list_frame";
  scriptId: string;
  /** Monotonic per-script counter of *changed* frames. */
  revision: number;
  /** `null` = the hook produced no draw update (e.g. `canvas.done()`). */
  frame: DrawCmd[] | null;
  /** Host-side structural diff verdict (false ⇒ backend may skip repaint). */
  changed: boolean;
  /** The script failed before and has now run: its error is over. */
  recovered?: boolean;
}

/** Host → backend: a component-UI panel update (already diffed by the host). */
export interface UiFrameMsg {
  type: "ui_frame";
  scriptId: string;
  revision: number;
  ui: UiNode | null;
  placement: UiPlacement;
  changed: boolean;
}

/**
 * Capabilities callable from workers. `model` is the document model access
 * API (DESIGN.md §5.2, D-018): `method` carries the op, `params` the op
 * payload — typed in src/model.ts, documented in PROTOCOL.md §2.7.2.
 */
export type HostCapability = "http" | "db" | "fs" | "table" | "memory" | "report" | "ai" | "mail" | "model";

/** Host → backend: capability call bridged to Rust (http/db/fs/model). */
export interface HostCallMsg {
  type: "host_call";
  id: string;
  scriptId: string;
  capability: HostCapability;
  method: string;
  params: Record<string, unknown>;
  /**
   * Host dispatch tick (sequence number) during which the call was made —
   * echoed back by the backend on `document_changed.origin.tick` so the
   * host can suppress same-tick self-echoes (DESIGN.md §5.2). `0` when the
   * call did not originate inside a hook dispatch.
   */
  tick: number;
}

export type ErrorKind = "script" | "timeout" | "worker_crash" | "protocol" | "host";

/** Host → backend: per-entity failure surface (drives error badges). */
export interface ErrorMessage {
  type: "error";
  scriptId?: string;
  kind: ErrorKind;
  message: string;
  detail?: string;
}

/** Union of everything the host sends to the backend. */
/** Host → backend: the object's declared interface (§2.13, D-028). */
export interface DeclarationsMsg extends Manifest {
  type: "declarations";
  scriptId: string;
}

/** Host → backend: the output slot values changed (§2.13). */
export interface OutputsMsg {
  type: "outputs";
  scriptId: string;
  values: Record<string, unknown>;
}

export type HostMessage =
  | DeclarationsMsg
  | OutputsMsg
  | ReadyMsg
  | DrawListFrameMsg
  | UiFrameMsg
  | HostCallMsg
  | ErrorMessage;

// ---------------------------------------------------------------------------
// Parse / serialize. Lines are JSON; unknown types are reported, never thrown
// across the wire boundary (a bad line must not take the host down).
// ---------------------------------------------------------------------------

export class ProtocolError extends Error {}

/** Parse one JSON line into a {@link BackendMessage} (throws ProtocolError). */
export function parseMessage(line: string): BackendMessage {
  let raw: unknown;
  try {
    raw = JSON.parse(line);
  } catch (e) {
    throw new ProtocolError(`malformed JSON line: ${(e as Error).message}`);
  }
  if (typeof raw !== "object" || raw === null) {
    throw new ProtocolError("message must be a JSON object");
  }
  const msg = raw as Record<string, unknown>;
  switch (msg.type) {
    case "run_script": {
      if (typeof msg.scriptId !== "string" || typeof msg.classKey !== "string") {
        throw new ProtocolError("run_script: scriptId and classKey must be strings");
      }
      if (msg.source !== undefined && typeof msg.source !== "string") {
        throw new ProtocolError("run_script: source must be a string when present");
      }
      // Prototype/hotspot extensions (§2.12): optional, but validated when
      // present so a malformed backend payload fails loudly at the boundary.
      if (msg.prototype !== undefined && msg.prototype !== null && !isPrototypeInfo(msg.prototype)) {
        throw new ProtocolError("run_script: prototype must be { id: string, name: string } when present");
      }
      if (msg.properties !== undefined && msg.properties !== null) {
        if (typeof msg.properties !== "object" || Array.isArray(msg.properties)) {
          throw new ProtocolError("run_script: properties must be an object (key → value) when present");
        }
      }
      if (msg.hotspots !== undefined && msg.hotspots !== null) {
        if (typeof msg.hotspots !== "object" || Array.isArray(msg.hotspots)) {
          throw new ProtocolError("run_script: hotspots must be an object (key → position) when present");
        }
        for (const [key, pos] of Object.entries(msg.hotspots as Record<string, unknown>)) {
          if (!isHotspotPosition(pos)) {
            throw new ProtocolError(
              `run_script: hotspots["${key}"] must be { reference: [x, y], current: [x, y], operation? } (operation: move|scale|rotate|stretch)`,
            );
          }
        }
      }
      if (msg.changed !== undefined && msg.changed !== null && !isChangedTrigger(msg.changed)) {
        throw new ProtocolError('run_script: changed must be { property: key } or { hotspot: key } when present');
      }
      return raw as RunScriptMsg;
    }
    case "ui_event": {
      if (typeof msg.scriptId !== "string" || typeof msg.key !== "string") {
        throw new ProtocolError("ui_event: scriptId and key must be strings");
      }
      return raw as UiEventMsg;
    }
    case "timer_fire": {
      if (typeof msg.scriptId !== "string" || typeof msg.timerId !== "string") {
        throw new ProtocolError("timer_fire: scriptId and timerId must be strings");
      }
      return raw as TimerFireMsg;
    }
    case "host_call_result": {
      if (typeof msg.id !== "string" || typeof msg.ok !== "boolean") {
        throw new ProtocolError("host_call_result: id must be a string and ok a boolean");
      }
      return raw as HostCallResultMsg;
    }
    case "stop_script": {
      if (typeof msg.scriptId !== "string") {
        throw new ProtocolError("stop_script: scriptId must be a string");
      }
      return raw as StopScriptMsg;
    }
    case "document_changed": {
      const origin = msg.origin as Record<string, unknown> | undefined;
      if (
        typeof origin !== "object" ||
        origin === null ||
        typeof origin.worker !== "string" ||
        typeof origin.tick !== "number" ||
        !Number.isFinite(origin.tick)
      ) {
        throw new ProtocolError("document_changed: origin {worker, tick} is required");
      }
      return raw as DocumentChangedMsg;
    }
    case "shutdown":
      return raw as ShutdownMsg;
    default:
      throw new ProtocolError(`unknown message type: ${String(msg.type)}`);
  }
}

/** Serialize a host message to one JSON line (no trailing newline). */
export function serializeMessage(msg: HostMessage): string {
  return JSON.stringify(msg);
}
