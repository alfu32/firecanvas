/**
 * The editing steps of the JSON editors (#144), apart from their screens.
 */

import {
  columnPathFor,
  formatColumns,
  formatPath,
  freeTitle,
  type ColumnSpec,
  type Placement,
  type Segment,
} from "../../../../script-runtime/src/jsonpath.ts";

/** The rows path of a list clicked in the tree: every item of the lists above it. */
export const rowsPathFor = (clicked: Segment[]): string => formatPath(clicked.map((s) => (typeof s === "number" ? null : s)));

/** The column list with one more column for the value clicked; unchanged when it has it. */
export function addColumn(columns: ColumnSpec[], rowsPath: string, data: unknown, clicked: Segment[]): ColumnSpec[] {
  const path = columnPathFor(rowsPath, data, clicked);
  if (columns.some((c) => c.path === path)) return columns;
  const name = [...clicked].reverse().find((s) => typeof s === "string");
  const title = freeTitle(path === "." || name === undefined ? "value" : String(name), columns.map((c) => c.title));
  return [...columns, { title, path }];
}

export function moveItem<T>(list: T[], at: number, by: -1 | 1): T[] {
  const to = at + by;
  if (to < 0 || to >= list.length) return list;
  const out = [...list];
  [out[at], out[to]] = [out[to], out[at]];
  return out;
}

/** The lines of a column list, also those not yet right. */
export const columnLines = (text: string): ColumnSpec[] =>
  text.split("\n").map((s) => s.trim()).filter(Boolean).map((line) => {
    const at = line.indexOf("=");
    return at < 0 ? { title: "", path: line } : { title: line.slice(0, at).trim(), path: line.slice(at + 1).trim() };
  });

export const columnText = (columns: ColumnSpec[]): string =>
  formatColumns(columns.map((c) => ({ title: c.title.replaceAll("=", "-"), path: c.path })).filter((c) => c.title || c.path));

/** A placement for the value clicked in an input's tree, named after it. */
export function addPlacement(placements: Placement[], port: string, clicked: Segment[]): Placement[] {
  const path = formatPath(clicked);
  if (placements.some((p) => p.port === port && p.path === path)) return placements;
  const name = [...clicked].reverse().find((s) => typeof s === "string");
  const target = formatPath([freeTitle(name === undefined ? port : String(name), placements.map((p) => p.target))]);
  return [...placements, { target, port, path }];
}

/** The template with the placeholder put in place of the selected text. */
export const insertAt = (text: string, start: number, end: number, insert: string): string => text.slice(0, start) + insert + text.slice(end);

/** A value as one short line. */
export function short(value: unknown, limit = 60): string {
  const text = value === undefined ? "" : (JSON.stringify(value) ?? "");
  return text.length > limit ? `${text.slice(0, limit - 1)}…` : text;
}
