//! Public surface of the `firecanvas` script module (what user scripts import
//! and what `firecanvas.d.ts` (M7) mirrors — keep in sync, D-006..D-012 note).
//!
//! ```ts
//! import { canvas, graph } from "firecanvas";
//! ```
//!
//! http/db/fs, the model API (§5.2) and the JSX runtime are exported too for
//! explicit imports; JSX resolves automatically via `firecanvas/jsx-runtime`
//! (D-011).

export { canvas, parseColor } from "./canvas.ts";
export type {
  LineOpts, RectOpts, CircleOpts, PathOpts, TextOpts, ColorInput, Point,
} from "./canvas.ts";

export { graph, DEFAULT_PALETTE, niceStep, ticks, fmtTick } from "./graph.ts";
export type { GraphOpts, LineOpts as GraphLineOpts, BarOpts, PieOpts, ScatterOpts } from "./graph.ts";

export { Fragment, isFragment, jsx, jsxs, jsxDEV } from "./jsx-runtime.ts";

export { xml } from "./xml.ts";
export type { XmlElement } from "./xml.ts";

export * from "./declare.ts";

export { ai, mail, http, db, fs, hostCall } from "./bridge.ts";
export type { FetchInit, FetchResponse, DbResult } from "./bridge.ts";

export { model } from "./model.ts";
export type {
  EntityId,
  EntityKindName,
  EntityStyleView,
  EntityView,
  ModelPatch,
  ModelQuery,
  PointView,
  RectView,
  SizeView,
} from "./model.ts";

export type {
  DrawCmd,
  UiNode,
  UiChild,
  UiPlacement,
  Rgba,
  // Object prototypes & hotspots (DESIGN §5.3, D-019 — PROTOCOL.md §2.12).
  PrototypeInfo,
  HotspotPosition,
  PropertiesMap,
  HotspotsMap,
  ChangedTrigger,
} from "./protocol.ts";
