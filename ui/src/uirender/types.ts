/**
 * UiNode tree types — the serialization currency between script JSX
 * (`firecanvas/jsx-runtime`, M6) and the webview renderer (D-011/D-014).
 *
 * A script's `onUiInit`/`onUiChanged` hooks return JSX which compiles to
 * trees of these nodes; `Renderer.tsx` reconciles them against the
 * ComponentRegistry into the app's real components.
 */

export interface UiNode {
  /** Registry name, e.g. "panel", "select", "editor". */
  type: string;
  /** Serializable props; values must pass the registry entry's JSON Schema. */
  props?: Record<string, unknown>;
  /** Children (for container components like `panel`). */
  children?: UiChild[];
}

/**
 * One child as serialized by the host (`protocol.rs` `UiChild`, untagged):
 * a nested node, a text string or a number. (The host drops null/bool
 * children and collapses fragments before send.)
 */
export type UiChild = UiNode | string | number;

/** Control event flowing back UI → backend → script hook (M6 round trip). */
export interface UiEvent {
  /** The `key` prop of the control that changed. */
  key: string;
  /** Registry type of the control, e.g. "slider". */
  component: string;
  /** New value (string | number | boolean | null). */
  value: unknown;
}

/** Alias used in DESIGN.md §5.1 prose. */
export type UiTree = UiNode[];
