/**
 * A JSON value as a tree whose nodes can be clicked (#144, #146). A node is
 * named by the names and indices that lead to it.
 */

import { useState, type ReactNode } from "react";

import type { Segment } from "../../../../script-runtime/src/jsonpath.ts";
import { short } from "./edit";

const SHOWN = 50;

export function JsonTree({
  value,
  onPick,
  pickTitle,
  action,
}: {
  value: unknown;
  onPick: (path: Segment[]) => void;
  /** What a click does, for the tooltip. */
  pickTitle: string;
  /** Extra buttons of a node. */
  action?: (path: Segment[], value: unknown) => ReactNode;
}) {
  if (value === undefined) return <p className="text-muted-foreground">Nothing arrives yet.</p>;
  return (
    <ul role="tree" className="font-mono text-[11px] leading-5">
      <Node name="(top)" path={[]} value={value} onPick={onPick} pickTitle={pickTitle} action={action} />
    </ul>
  );
}

function Node({
  name,
  path,
  value,
  onPick,
  pickTitle,
  action,
}: {
  name: string;
  path: Segment[];
  value: unknown;
  onPick: (path: Segment[]) => void;
  pickTitle: string;
  action?: (path: Segment[], value: unknown) => ReactNode;
}) {
  const branch = value !== null && typeof value === "object";
  const list = Array.isArray(value);
  // the first item of a list is enough to pick from
  const [open, setOpen] = useState(path.length < 2 || (path.length < 5 && (typeof path.at(-1) !== "number" || path.at(-1) === 0)));
  const [limit, setLimit] = useState(SHOWN);
  const entries: [Segment, unknown][] = !branch ? [] : list ? value.map((v, i) => [i, v]) : Object.entries(value);
  return (
    <li role="treeitem" aria-expanded={branch ? open : undefined}>
      <div className="flex items-center gap-1 whitespace-nowrap">
        {branch ? (
          <button type="button" className="w-3 text-muted-foreground" aria-label={`${open ? "Close" : "Open"} ${name}`} onClick={() => setOpen(!open)}>
            {open ? "▾" : "▸"}
          </button>
        ) : (
          <span className="w-3" />
        )}
        <button type="button" className="rounded px-1 text-left hover:bg-accent" title={pickTitle} onClick={() => onPick(path)}>
          <span className="font-semibold">{name}</span>
          <span className="text-muted-foreground">
            {branch ? ` ${list ? `[${entries.length}]` : `{${entries.length}}`}` : `: ${short(value, 40)}`}
          </span>
        </button>
        {action?.(path, value)}
      </div>
      {branch && open && (
        <ul role="group" className="ml-3 border-l pl-1">
          {entries.slice(0, limit).map(([key, v]) => (
            <Node key={key} name={String(key)} path={[...path, key]} value={v} onPick={onPick} pickTitle={pickTitle} action={action} />
          ))}
          {entries.length > limit && (
            <li>
              <button type="button" className="px-4 text-muted-foreground underline" onClick={() => setLimit(limit + SHOWN)}>
                {entries.length - limit} more
              </button>
            </li>
          )}
        </ul>
      )}
    </li>
  );
}
