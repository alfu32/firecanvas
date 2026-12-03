//! `json` — paths into JSON values and the table a mapping makes of one (#144).
//! Plain functions without imports: the script host, the exported web app and
//! the editor's live preview all run this same file.
//!
//! A path: `customer.name`, `lines[0].qty`, `["odd.name"]`, `lines[]` (every
//! item), `.` (the value itself), `$.currency` (from the top of the document).

/** A property name, an index, or `null` for every item of a list. */
export type Segment = string | number | null;

export interface Path {
  /** Starts at the top of the document (`$`), not at the row. */
  root: boolean;
  segments: Segment[];
}

const MAX_ROWS = 10_000;

export function parsePath(text: string): Path {
  let rest = String(text).trim();
  const fail = () => new Error(`path '${text}': write names joined by dots, [0] or [] for list items, ["a name with dots"]`);
  let root = false;
  if (rest === "$" || rest.startsWith("$.") || rest.startsWith("$[")) {
    root = true;
    rest = rest.slice(1);
  }
  if (rest === ".") rest = "";
  if (rest.startsWith(".")) rest = rest.slice(1);
  const segments: Segment[] = [];
  let at = 0;
  while (at < rest.length) {
    if (rest[at] === "[") {
      const found = /^\[\s*(?:(\d+)|(\*)?|("(?:[^"\\]|\\.)*"))\s*\]/.exec(rest.slice(at));
      if (!found) throw fail();
      segments.push(found[1] !== undefined ? Number(found[1]) : found[3] !== undefined ? (JSON.parse(found[3]) as string) : null);
      at += found[0].length;
    } else {
      const name = /^[^.[\]]+/.exec(rest.slice(at));
      if (!name) throw fail();
      segments.push(name[0].trim());
      at += name[0].length;
    }
    if (rest[at] === ".") {
      at++;
      if (at === rest.length) throw fail();
    } else if (at < rest.length && rest[at] !== "[") throw fail();
  }
  return { root, segments };
}

/** A name that can be written without brackets and quotes. */
const plain = (name: string) => name !== "$" && /^[^.[\]="\s]([^.[\]="]*[^.[\]="\s])?$/.test(name);

export function formatPath(segments: Segment[], root = false): string {
  let out = root ? "$" : "";
  for (const s of segments) {
    if (s === null) out += "[]";
    else if (typeof s === "number") out += `[${s}]`;
    else if (!plain(s)) out += `[${JSON.stringify(s)}]`;
    else out += out ? `.${s}` : s;
  }
  return out || ".";
}

const isObject = (v: unknown): v is Record<string, unknown> => v !== null && typeof v === "object" && !Array.isArray(v);

/** What is at the path. A `null` that is there is found. */
export function lookup(value: unknown, segments: Segment[]): { found: boolean; value: unknown } {
  const none = { found: false, value: undefined };
  let current = value;
  for (let i = 0; i < segments.length; i++) {
    const s = segments[i];
    if (s === null) {
      if (!Array.isArray(current)) return none;
      const rest = segments.slice(i + 1);
      const found = current.map((item) => lookup(item, rest)).filter((r) => r.found);
      return !found.length && current.length ? none : { found: true, value: found.map((r) => r.value) };
    }
    if (Array.isArray(current)) {
      if (typeof s !== "number" || s >= current.length) return none;
      current = current[s];
    } else if (isObject(current) && Object.hasOwn(current, String(s))) current = current[String(s)];
    else return none;
  }
  return { found: true, value: current };
}

/** Linked or typed text that is JSON is read as JSON; other values stay. */
export function read(value: unknown): unknown {
  if (typeof value !== "string") return value;
  try {
    return JSON.parse(value);
  } catch {
    return value;
  }
}

/**
 * The items that become rows: the list at the path, or the one value there.
 * `orders[].lines` gathers the lines of every order.
 */
export function rowsAt(data: unknown, path: string): { found: boolean; items: unknown[] } {
  const { segments } = parsePath(path);
  let current: unknown[] = data === undefined || data === null ? [] : [data];
  for (const s of segments) {
    current = current.flatMap((item) => {
      if (s === null) return Array.isArray(item) ? item : [];
      const next = lookup(item, [s]);
      return next.found ? [next.value] : [];
    });
  }
  if (!current.length) {
    // an empty list is there, a name that nothing has is not
    const there = lookup(data, segments);
    return { found: there.found, items: [] };
  }
  const items = segments.at(-1) === null ? current : current.flatMap((v) => (Array.isArray(v) ? v : [v]));
  return { found: true, items };
}

export interface ColumnSpec {
  title: string;
  path: string;
}

/** One column per line: `title = path`, or the path alone. */
export function parseColumns(text: unknown): ColumnSpec[] {
  const out: ColumnSpec[] = [];
  for (const line of String(text ?? "").split("\n").map((s) => s.trim()).filter(Boolean)) {
    const at = line.indexOf("=");
    const path = at < 0 ? line : line.slice(at + 1).trim();
    const { segments, root } = parsePath(path);
    const last = [...segments].reverse().find((s) => typeof s === "string");
    const title = at < 0 ? String(last ?? (formatPath(segments, root) === "." ? "value" : path)) : line.slice(0, at).trim();
    if (!title || !path) throw new Error(`column '${line}': write title = path`);
    if (out.some((c) => c.title === title)) throw new Error(`two columns are named '${title}'`);
    out.push({ title, path });
  }
  return out;
}

export const formatColumns = (columns: ColumnSpec[]): string => columns.map((c) => `${c.title} = ${c.path}`).join("\n");

/** A title not yet taken, without the `=` that separates it from the path. */
export function freeTitle(wanted: string, taken: string[]): string {
  const base = wanted.replaceAll("=", "-").trim() || "value";
  let title = base;
  for (let n = 2; taken.includes(title); n++) title = `${base} ${n}`;
  return title;
}

/**
 * The column path of a value clicked in the tree (`clicked` holds names and
 * indices from the top): from the row when it lies within the rows, else from
 * the top of the document.
 */
export function columnPathFor(rowsPath: string, data: unknown, clicked: Segment[]): string {
  const rows = parsePath(rowsPath).segments;
  const outside = formatPath(clicked, true);
  let at = 0;
  let value = data;
  const take = () => {
    value = lookup(value, [clicked[at]]).value;
    at++;
  };
  for (const s of rows) {
    // a name that goes into a list on the way, or `[]`
    while (at < clicked.length && typeof clicked[at] === "number" && typeof s === "string") take();
    if (at >= clicked.length || (s === null ? typeof clicked[at] !== "number" : s !== clicked[at])) return outside;
    take();
  }
  if (rows.at(-1) !== null && Array.isArray(value)) {
    if (typeof clicked[at] !== "number") return outside;
    at++;
  }
  return formatPath(clicked.slice(at));
}

export interface Column extends ColumnSpec {
  /** Rows without anything at the path; their cell is `null`. */
  missing: number;
}

export interface Mapped {
  columns: Column[];
  rows: Array<Record<string, unknown>>;
  /** Items at the rows path; more than 10 000 are cut. */
  total: number;
  /** Nothing is at the rows path. */
  noRows: boolean;
}

/**
 * The table a mapping makes of a JSON value. Without columns: every property
 * of the row objects (`value` for rows that are not objects).
 */
export function map(data: unknown, rowsPath: string = "", columns: unknown = ""): Mapped {
  const source = read(data);
  const { found, items } = rowsAt(source, rowsPath);
  const kept = items.slice(0, MAX_ROWS);
  let wanted = parseColumns(columns);
  if (!wanted.length) {
    const names = new Set<string>();
    let other = false;
    for (const item of kept) {
      if (isObject(item)) for (const key of Object.keys(item)) names.add(key);
      else other = true;
    }
    wanted = [...names].map((name) => ({ title: name, path: formatPath([name]) }));
    if (other) wanted.push({ title: freeTitle("value", [...names]), path: "." });
  }
  const parsed = wanted.map((c) => ({ ...c, ...parsePath(c.path), path: c.path }));
  const missing = parsed.map(() => 0);
  const rows = kept.map((item) =>
    Object.fromEntries(
      parsed.map((c, i) => {
        const cell = lookup(c.root ? source : item, c.segments);
        if (!cell.found) missing[i]++;
        return [c.title, cell.found ? cell.value : null];
      }),
    ),
  );
  return {
    columns: parsed.map((c, i) => ({ title: c.title, path: c.path, missing: missing[i] })),
    rows,
    total: items.length,
    noRows: !found && source !== undefined && source !== null,
  };
}

/**
 * Rows as CSV text with a header line, columns in the order given. `null` is
 * an empty field; lists and objects are written as JSON.
 */
export function csv(rows: Array<Record<string, unknown>>, columns: string[], delimiter = ","): string {
  const d = delimiter === "tab" ? "\t" : delimiter || ",";
  if (d.length !== 1 || d === '"' || d === "\r" || d === "\n") throw new Error("the delimiter is one character, or tab");
  if (!columns.length) return "";
  const field = (v: unknown) => {
    const s = v === null || v === undefined ? "" : typeof v === "object" ? JSON.stringify(v) : String(v);
    return s.includes(d) || /["\r\n]|^\s|\s$/.test(s) ? `"${s.replaceAll('"', '""')}"` : s;
  };
  // a single empty field would read as a blank line
  const line = (cells: unknown[]) => cells.map(field).join(d) || '""';
  return [line(columns), ...rows.map((row) => line(columns.map((c) => (Object.hasOwn(row, c) ? row[c] : null))))].join("\n") + "\n";
}

export const json = { read, parsePath, formatPath, lookup, rowsAt, parseColumns, map, csv } as const;
