//! `table` — rows and columns. Reading and writing files and parsing content
//! runs in the backend; select, filter and join are plain functions over rows (objects
//! whose keys are the column names).

import { hostCall } from "./bridge.ts";

export type Row = Record<string, unknown>;

export interface TableOptions {
  /** `auto` (default), `csv`, `tsv`, `xlsx`, `xls`, `ods`, `html`. */
  format?: string;
  /** Sheet or HTML table: a name, or a number from 1. */
  sheet?: string | number;
  /** The first row names the columns (default). */
  header?: boolean;
  /** CSV delimiter: one character or `tab`; guessed when absent. */
  delimiter?: string;
}

export interface Table {
  columns: string[];
  rows: Row[];
  format: string;
  sheet: string;
  sheets: string[];
  /** More than 10 000 rows or 256 columns; the rest was left out. */
  truncated: boolean;
}

export type JoinType = "inner" | "left" | "right" | "full" | "semi" | "anti";

const MAX_JOINED = 100_000;

/**
 * Rows from whatever a link delivers: a list of rows, a `{ columns, rows }`
 * table or query result, or a list of plain values (column `value`).
 */
export function rows(source: unknown): Row[] {
  if (source === null || source === undefined || source === "") return [];
  const table = source as { rows?: unknown; columns?: unknown };
  const list = Array.isArray(source) ? source : Array.isArray(table.rows) ? table.rows : null;
  if (!list) {
    if (typeof source !== "object") throw new Error("this is not a table: link a list of rows (parse text with 'Table from content')");
    return [source as Row];
  }
  const names = Array.isArray(table.columns) ? table.columns.map(String) : null;
  return list.map((item) => {
    if (Array.isArray(item)) return Object.fromEntries(item.map((v, i) => [names?.[i] ?? `column ${i + 1}`, v]));
    if (item !== null && typeof item === "object") return item as Row;
    return { value: item };
  });
}

/** Every column of the rows, in order of first appearance. */
export function columns(source: unknown): string[] {
  const seen = new Set<string>();
  for (const row of rows(source)) for (const key in row) seen.add(key);
  return [...seen];
}

const unquote = (text: string) => {
  const s = text.trim();
  return s.length > 1 && (s[0] === '"' || s[0] === "'") && s.endsWith(s[0]) ? s.slice(1, -1) : s;
};

/** The column meant by `name`: exact, else ignoring case. */
function column(name: string, names: string[]): string {
  const wanted = unquote(name);
  const found = names.includes(wanted) ? wanted : names.find((n) => n.toLowerCase() === wanted.toLowerCase());
  if (found === undefined) throw new Error(`no column '${wanted}'; there are: ${names.join(", ")}`);
  return found;
}

/** Lines of a specification; a single line may list several with commas. */
function entries(spec: unknown): string[] {
  const text = Array.isArray(spec) ? spec.join("\n") : String(spec ?? "");
  const lines = text.split("\n").map((s) => s.trim()).filter(Boolean);
  if (lines.length !== 1) return lines;
  return (lines[0].match(/(?:"[^"]*"|[^,])+/g) ?? []).map((s) => s.trim()).filter(Boolean);
}

/**
 * Choose, order and rename columns, one entry per line: `*` (all), `name`,
 * `name as Title`, `-name` (leave out). An empty list keeps everything.
 */
export function select(source: unknown, spec: unknown): Row[] {
  const data = rows(source);
  const wanted = entries(spec);
  if (!data.length || !wanted.length) return data;
  const names = columns(data);
  const left = new Set(wanted.filter((e) => e.startsWith("-")).map((e) => column(e.slice(1), names)));
  const picked: Array<[from: string, to: string]> = [];
  const added = wanted.filter((e) => !e.startsWith("-"));
  // only exclusions: everything else
  for (const entry of added.length ? added : ["*"]) {
    if (entry === "*") {
      for (const name of names) if (!left.has(name) && !picked.some(([from]) => from === name)) picked.push([name, name]);
      continue;
    }
    const renamed = /^(.*?)\s+as\s+(.+)$/i.exec(entry);
    const from = column(renamed ? renamed[1] : entry, names);
    const to = renamed ? unquote(renamed[2]) : from;
    // renaming a column that `*` listed renames it in place
    const listed = renamed ? picked.findIndex(([f, t]) => f === from && t === from) : -1;
    if (listed >= 0) picked[listed] = [from, to];
    else picked.push([from, to]);
  }
  const titles = picked.map(([, to]) => to);
  const twice = titles.find((t, i) => titles.indexOf(t) !== i);
  if (twice !== undefined) throw new Error(`two columns would be named '${twice}'`);
  return data.map((row) => Object.fromEntries(picked.map(([from, to]) => [to, row[from] ?? null])));
}

const OPERATOR = /\s*(!=|<=|>=|=|<|>)\s*|\s+(is not empty|is empty|not contains|contains|starts with|ends with|not in|in|matches)(?=\s|$)\s*/i;

const empty = (v: unknown) => v === null || v === undefined || (typeof v === "string" && v.trim() === "");
const textOf = (v: unknown) => (v === null || v === undefined ? "" : typeof v === "object" ? JSON.stringify(v) : String(v));
const numberOf = (v: unknown) => (typeof v === "number" ? v : empty(v) || typeof v === "boolean" ? NaN : Number(v));

/** -1, 0, 1: as numbers when both are, else as text ignoring case. */
function compare(a: unknown, b: unknown): number {
  const x = numberOf(a), y = numberOf(b);
  if (Number.isFinite(x) && Number.isFinite(y)) return Math.sign(x - y);
  const s = textOf(a).toLowerCase(), t = textOf(b).toLowerCase();
  return s < t ? -1 : s > t ? 1 : 0;
}

function condition(line: string, names: string[]): (row: Row) => boolean {
  // a quoted column name may contain operator words
  const quoted = /^\s*("[^"]*"|'[^']*')/.exec(line)?.[0] ?? "";
  const found = OPERATOR.exec(line.slice(quoted.length));
  if (!found) throw new Error(`condition '${line}': write column, operator and value, e.g. amount > 100`);
  const name = column(quoted + line.slice(quoted.length, quoted.length + found.index), names);
  const operator = (found[1] ?? found[2]).toLowerCase();
  const raw = line.slice(quoted.length + found.index + found[0].length).trim();
  const value = unquote(raw);
  if (operator.startsWith("is ")) {
    if (raw) throw new Error(`condition '${line}': '${operator}' takes no value`);
    return (row) => empty(row[name]) === (operator === "is empty");
  }
  const lower = value.toLowerCase();
  const within = (v: unknown) => textOf(v).toLowerCase().includes(lower);
  switch (operator) {
    case "=": return (row) => compare(row[name], value) === 0;
    case "!=": return (row) => compare(row[name], value) !== 0;
    // an empty cell is neither smaller nor larger than anything
    case "<": return (row) => !empty(row[name]) && compare(row[name], value) < 0;
    case "<=": return (row) => !empty(row[name]) && compare(row[name], value) <= 0;
    case ">": return (row) => !empty(row[name]) && compare(row[name], value) > 0;
    case ">=": return (row) => !empty(row[name]) && compare(row[name], value) >= 0;
    case "contains": return (row) => within(row[name]);
    case "not contains": return (row) => !within(row[name]);
    case "starts with": return (row) => textOf(row[name]).toLowerCase().startsWith(lower);
    case "ends with": return (row) => textOf(row[name]).toLowerCase().endsWith(lower);
    case "in":
    case "not in": {
      const list = entries(raw.replace(/^\(([\s\S]*)\)$/, "$1")).map(unquote);
      return (row) => list.some((v) => compare(row[name], v) === 0) === (operator === "in");
    }
    default: {
      let pattern: RegExp;
      try {
        pattern = new RegExp(value, "i");
      } catch (e) {
        throw new Error(`condition '${line}': ${(e as Error).message}`);
      }
      return (row) => pattern.test(textOf(row[name]));
    }
  }
}

/**
 * Keep the rows that satisfy the conditions, one per line: `column operator
 * value` with `= != < <= > >= contains, not contains, starts with, ends with,
 * in, not in, matches, is empty, is not empty`. Text ignores case.
 */
export function filter(source: unknown, conditions: unknown, match: "all" | "any" = "all"): Row[] {
  const data = rows(source);
  const text = Array.isArray(conditions) ? conditions.join("\n") : String(conditions ?? "");
  const lines = text.split("\n").map((s) => s.trim()).filter(Boolean);
  if (!data.length || !lines.length) return data;
  const names = columns(data);
  const tests = lines.map((line) => condition(line, names));
  return data.filter((row) => (match === "any" ? tests.some((t) => t(row)) : tests.every((t) => t(row))));
}

/**
 * Combine two tables on equal keys, one per line: `left column = right
 * column`, or one name present in both. Right columns whose names the left
 * already uses appear as `right.name`. Rows with an empty key match nothing.
 */
export function join(left: unknown, right: unknown, on: unknown, type: JoinType = "inner"): Row[] {
  if (!["inner", "left", "right", "full", "semi", "anti"].includes(type)) throw new Error(`unknown join '${type}'`);
  const a = rows(left), b = rows(right);
  const leftNames = columns(a), rightNames = columns(b);
  // nothing to match against on one side
  if (!a.length) return type === "right" || type === "full" ? b : [];
  if (!b.length) return type === "left" || type === "full" || type === "anti" ? a : [];
  const keys = entries(on).map((entry) => {
    const [l, r = l] = entry.split("=").map((s) => s.trim());
    return [column(l, leftNames), column(r, rightNames)] as const;
  });
  if (!keys.length) throw new Error("name the columns to join on, e.g. id = customer id");

  const keyOf = (row: Row, side: 0 | 1) => {
    const parts = keys.map((pair) => row[pair[side]]);
    return parts.some(empty) ? null : JSON.stringify(parts.map((v) => textOf(v).trim()));
  };
  const index = new Map<string, number[]>();
  b.forEach((row, i) => {
    const key = keyOf(row, 1);
    if (key === null) return;
    const list = index.get(key);
    if (list) list.push(i);
    else index.set(key, [i]);
  });
  const matches = (row: Row) => {
    const key = keyOf(row, 0);
    return key === null ? [] : (index.get(key) ?? []);
  };
  if (type === "semi" || type === "anti") return a.filter((row) => (matches(row).length > 0) === (type === "semi"));

  // a key with the same name on both sides is one column
  const shared = new Set(keys.filter(([l, r]) => l === r).map(([l]) => l));
  const extra = rightNames.filter((n) => !shared.has(n)).map((n) => {
    let title = leftNames.includes(n) ? `right.${n}` : n;
    while (leftNames.includes(title)) title = `right.${title}`;
    return [n, title] as const;
  });
  const out: Row[] = [];
  const add = (l: Row | null, r: Row | null) => {
    if (out.length >= MAX_JOINED) throw new Error(`the join gives more than ${MAX_JOINED} rows; check the key columns`);
    const row: Row = {};
    for (const n of leftNames) row[n] = l ? (l[n] ?? null) : shared.has(n) ? (r![n] ?? null) : null;
    for (const [n, title] of extra) row[title] = r ? (r[n] ?? null) : null;
    out.push(row);
  };
  const used = new Set<number>();
  for (const row of a) {
    const found = matches(row);
    for (const i of found) {
      used.add(i);
      add(row, b[i]);
    }
    if (!found.length && (type === "left" || type === "full")) add(row, null);
  }
  if (type === "right" || type === "full") b.forEach((row, i) => used.has(i) || add(null, row));
  return out;
}

export interface Upserted {
  inserted: number;
  updated: number;
  unchanged: number;
  /** The file was replaced; false when it already said all of this. */
  written: boolean;
}

/**
 * Insert or update records in a CSV or TSV file: with `key` (column names) a
 * record updates the row with the same values, else it is added.
 */
export function upsert(path: string, records: unknown, options: TableOptions & { key?: string | string[] } = {}): Promise<Upserted> {
  return hostCall("table", "upsert", { path, records, options }, 60_000) as Promise<Upserted>;
}

/** A file in a folder the user allowed. */
export function read(path: string, options: TableOptions = {}): Promise<Table> {
  return hostCall("table", "read", { path, options }, 60_000) as Promise<Table>;
}

/** Text, base64, a `data:` URL, `{ base64 }` or a list of bytes. */
export function parse(data: unknown, options: TableOptions = {}): Promise<Table> {
  return hostCall("table", "parse", { data, options }, 60_000) as Promise<Table>;
}

export const table = { read, upsert, parse, rows, columns, select, filter, join } as const;
