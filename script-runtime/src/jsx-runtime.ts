//! Custom Bun JSX runtime for component UI panels (D-011, D-014).
//!
//! JSX in script files compiles to calls into this module via Bun's automatic
//! runtime (`tsconfig.json`: `jsx: "react-jsx"`, `jsxImportSource: "firecanvas"`).
//!
//! D-014 boundary: JSX does **not** build DOM or React elements — it
//! serializes to `UiNode { type, props, children }` with OPEN element names.
//! The webview `ComponentRegistry` (ui/src/uirender) resolves `type` names to
//! the app's real React components and validates props against a JSON Schema
//! at that boundary; unknown names are rejected there. This runtime therefore
//! does not restrict kinds beyond basic structure.
//!
//! JSX-transform notes:
//!  - `key` is consumed by the automatic runtime as the third argument, but
//!    in FireCanvas UI `key` is a *control* prop (UiEvent routing, §5.1) —
//!    so this runtime moves it back into `props.key`.
//!  - `Fragment` compiles to a `jsx(Fragment, …)` node; the host's UI
//!    normalization (`normalizeUiTree`) collapses fragments into their
//!    children since fragments are structural, not components.
//!  - `children` always becomes an array (JSX semantics: jsxs for static
//!    children) — normalized to strings/numbers/nodes by the host.

import { Fragment } from "./protocol.ts";

export { Fragment };

export interface RawUiNode {
  type: string | symbol;
  props: Record<string, unknown>;
  children: unknown;
}

function build(type: string | symbol, config: Record<string, unknown>, key: unknown): RawUiNode {
  const props: Record<string, unknown> = {};
  let children: unknown;
  if (config !== null && typeof config === "object") {
    for (const [k, v] of Object.entries(config)) {
      if (k === "children") {
        children = v;
        continue;
      }
      if (v !== undefined) props[k] = v;
    }
  }
  // FireCanvas control key: round-trip the JSX key arg into props.
  if (key !== undefined && key !== null && props.key === undefined) {
    props.key = key;
  }
  return { type, props, children };
}

/** JSX element (possibly with dynamic children). */
export function jsx(type: string | symbol, config: Record<string, unknown>, key?: unknown): RawUiNode {
  return build(type, config, key);
}

/** JSX element with statically-known children (same output). */
export const jsxs = jsx;

/** Dev-mode entry (Bun emits `jsxDEV` in development transpile). */
export const jsxDEV = jsx;

/** True when a node is the structural fragment marker. */
export function isFragment(node: unknown): boolean {
  return typeof node === "object" && node !== null && (node as { type?: unknown }).type === Fragment;
}
