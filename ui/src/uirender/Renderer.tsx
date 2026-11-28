/**
 * UiTree renderer / reconciler (D-011, D-014): takes serialized
 * `UiNode { type, props, children }` trees and renders the *real* app
 * components via the ComponentRegistry — with props schema-validated at the
 * boundary and unknown types rejected.
 *
 * This is the single rendering path for component-UI panels (script JSX in
 * M6, HTML export snapshots in M12) — never a bespoke per-script DOM.
 */

import { Fragment, type ReactNode } from "react";

import { getRegistryEntry } from "./registry";
import { validateNode } from "./schema";
import type { UiChild, UiEvent, UiNode, UiTree } from "./types";

export interface UiTreeRendererProps {
  nodes: UiTree;
  /** Receives control events (M6: forwarded to backend → script hook). */
  onUiEvent?: (ev: UiEvent) => void;
}

/** Render a whole tree; invalid nodes render as visible rejection cards. */
export function UiTreeRenderer({ nodes, onUiEvent }: UiTreeRendererProps) {
  return (
    <div className="flex flex-col gap-3">
      {nodes.map((node, i) => (
        <UiNodeView key={node.props?.key ? String(node.props.key) : `#${i}`} node={node} onUiEvent={onUiEvent} />
      ))}
    </div>
  );
}

function UiNodeView({
  node,
  onUiEvent,
}: {
  node: UiNode;
  onUiEvent?: (ev: UiEvent) => void;
}) {
  const entry = getRegistryEntry(node.type);

  // Boundary safety (D-014): unknown types are rejected, not guessed.
  if (!entry) {
    return <RejectedNode type={node.type} reason="not in the ComponentRegistry" />;
  }

  const errors = validateNode(node, (t) => !!getRegistryEntry(t), (t) => getRegistryEntry(t)?.schema);
  if (errors.length > 0) {
    return <RejectedNode type={node.type} reason={errors.join("; ")} />;
  }

  const key = typeof node.props?.key === "string" ? node.props.key : "";
  const Comp = entry.component;

  // Wire the standard onChange contract to the UiEvent sink.
  const onChange = (value: unknown) =>
    onUiEvent?.({ key: key || node.type, component: node.type, value });

  // `key` is React-reserved: never spread it into JSX (React 19 warns).
  const { key: _reserved, ...restProps } = node.props ?? {};

  const children = renderChildren(node.children, onUiEvent);

  return (
    <Comp {...restProps} key={key || undefined} onChange={onChange}>
      {children}
    </Comp>
  );
}

function renderChildren(children: UiChild[] | undefined, onUiEvent?: (ev: UiEvent) => void): ReactNode {
  if (!children || children.length === 0) return undefined;
  return children.map((child, i) => {
    // Text/number children (host `UiChild::Text/Number`) render verbatim.
    if (typeof child !== "object" || child === null) {
      return <Fragment key={`#${i}`}>{String(child)}</Fragment>;
    }
    return (
      <Fragment key={child.props?.key ? String(child.props.key) : `#${i}`}>
        <UiNodeView node={child} onUiEvent={onUiEvent} />
      </Fragment>
    );
  });
}

/** Visible rejection card — boundary failures must never fail silently. */
function RejectedNode({ type, reason }: { type: string; reason: string }) {
  return (
    <div
      role="alert"
      className="rounded-md border border-destructive/50 bg-destructive/10 px-3 py-2 text-xs text-destructive"
    >
      <span className="font-medium">Component UI rejected:</span>{" "}
      unknown or invalid node <code className="font-mono">{type}</code> — {reason}
    </div>
  );
}
