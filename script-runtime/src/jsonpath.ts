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

// ---------------------------------------------------------------- composing (#146)

export interface Placement {
  /** Where it goes: a path; `.` is the whole result, `[]` appends. */
  target: string;
  /** The input it comes from. */
  port: string;
  /** What of the input: a path, `.` for all of it. */
  path: string;
}

const MAX_INDEX = 10_000;

/** One placement per line: `target = port` or `target = port.path`. */
export function parsePlacements(text: unknown, ports: string[]): Placement[] {
  return String(text ?? "")
    .split("\n")
    .map((s) => s.trim())
    .filter(Boolean)
    .map((line) => {
      // a quoted name in the target may hold `=`
      const found = /^((?:\["(?:[^"\\]|\\.)*"\]|[^="])*)=(.*)$/.exec(line);
      const source = found ? /^\s*([^.[\s]+)\s*(.*)$/.exec(found[2]) : null;
      if (!found || !found[1].trim() || !source) throw new Error(`'${line}': write target = input, e.g. customer.name = a`);
      const [, port, rest] = source;
      if (!ports.includes(port)) throw new Error(`'${line}': there is no input '${port}'; there are: ${ports.join(", ")}`);
      const target = found[1].trim();
      if (parsePath(target).root) throw new Error(`'${line}': the target starts in the result, without $`);
      parsePath(rest || ".");
      return { target, port, path: rest.trim() || "." };
    });
}

export const formatPlacements = (placements: Placement[]): string =>
  placements.map((p) => `${p.target} = ${p.port}${p.path === "." ? "" : p.path.startsWith("[") ? p.path : `.${p.path}`}`).join("\n");

/** An own property, whatever its name (`__proto__` included). */
const define = (into: object, key: string | number, value: unknown) =>
  Object.defineProperty(into, key, { value, enumerable: true, writable: true, configurable: true });

const copy = (v: unknown): unknown => (v !== null && typeof v === "object" ? JSON.parse(JSON.stringify(v)) : v);

/** `value` put at `segments` of `into`, which it returns. Nothing is written over. */
function place(into: unknown, segments: Segment[], value: unknown, where: string): unknown {
  const clash = () => new Error(`'${where}' is already taken by another line`);
  if (!segments.length) {
    if (into === undefined) return value;
    if (!isObject(into) || !isObject(value)) throw clash();
    for (const [key, v] of Object.entries(value)) {
      if (Object.hasOwn(into, key)) throw clash();
      define(into, key, v);
    }
    return into;
  }
  const [s, ...rest] = segments;
  if (typeof s === "string") {
    const object = into === undefined ? {} : into;
    if (!isObject(object)) throw clash();
    define(object, s, place(Object.hasOwn(object, s) ? object[s] : undefined, rest, value, where));
    return object;
  }
  const list = into === undefined ? [] : into;
  if (!Array.isArray(list)) throw clash();
  const at = s ?? list.length;
  if (at > MAX_INDEX) throw new Error(`'${where}': list positions go up to ${MAX_INDEX}`);
  while (list.length < at) list.push(null);
  // a gap filled with null may still be given a value
  list[at] = place(list[at] ?? undefined, rest, value, where);
  return list;
}

export interface Composed {
  value: unknown;
  /** The lines whose input says nothing; they are left out. */
  missing: Placement[];
}

/** The structure the placements make of the inputs (by port). */
export function compose(spec: unknown, inputs: Record<string, unknown>, ports: string[] = Object.keys(inputs)): Composed {
  const missing: Placement[] = [];
  let value: unknown;
  for (const p of parsePlacements(spec, ports)) {
    const raw = inputs[p.port];
    const found = raw === undefined || raw === null ? null : lookup(read(raw), parsePath(p.path).segments);
    if (!found?.found) {
      missing.push(p);
      continue;
    }
    value = place(value, parsePath(p.target).segments, copy(found.value), p.target);
  }
  return { value: value === undefined ? null : value, missing };
}

// ---------------------------------------------------------------- wrapping (#146)

const PLACEHOLDER = /^\{\{\s*input(?![\w])\s*([\s\S]*?)\}\}$/;

export interface Wrapped {
  value: unknown;
  /** Paths of the input that placeholders name and it does not have. */
  missing: string[];
}

/**
 * The template with `"{{input}}"` (or `"{{input.path}}"`) replaced by the
 * input. The template is JSON, and a placeholder is a whole string in it.
 * Without an input the template is only checked and the value is `null`.
 */
export function wrap(template: unknown, input: unknown): Wrapped {
  let parsed: unknown;
  try {
    parsed = JSON.parse(String(template ?? ""));
  } catch (e) {
    throw new Error(`the template is not JSON (write the placeholder in quotes, "{{input}}"): ${(e as Error).message}`);
  }
  const absent = input === undefined || input === null;
  const source = absent ? input : read(input);
  const missing: string[] = [];
  let placed = 0;
  const walk = (node: unknown): unknown => {
    if (typeof node === "string") {
      const found = PLACEHOLDER.exec(node);
      if (!found) {
        if (/\{\{\s*input\b/.test(node)) throw new Error(`'${node}': a placeholder is the whole string, "{{input}}" or "{{input.name}}"`);
        return node;
      }
      placed++;
      const at = lookup(source, parsePath(found[1].trim() || ".").segments);
      if (absent) return null;
      if (!at.found) missing.push(found[1].trim().replace(/^\./, ""));
      return at.found ? copy(at.value) : null;
    }
    if (Array.isArray(node)) return node.map(walk);
    if (!isObject(node)) return node;
    return Object.fromEntries(
      Object.entries(node).map(([key, v]) => {
        if (/\{\{\s*input\b/.test(key)) throw new Error(`'${key}': a placeholder cannot be a name`);
        return [key, walk(v)];
      }),
    );
  };
  const value = walk(parsed);
  if (!placed) throw new Error('the template has no placeholder: write "{{input}}" where the input goes');
  return { value: absent ? null : value, missing };
}

/** The placeholder for the value clicked in the input's tree. */
export const placeholderFor = (clicked: Segment[]): string => {
  const path = formatPath(clicked);
  return `"{{input${path === "." ? "" : path.startsWith("[") ? path : `.${path}`}}}"`;
};

export const json = { read, parsePath, formatPath, lookup, rowsAt, parseColumns, map, csv, parsePlacements, compose, wrap } as const;
