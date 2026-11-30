/**
 * Excel (xlsx) and OpenDocument (ods) sheets in the browser, read the way the
 * desktop backend reads them. Both are zipped XML.
 */

const MAX_ROWS = 10_000;
const MAX_COLUMNS = 256;
const MAX_PART = 50 * 1024 * 1024;

export interface Sheet {
  grid: unknown[][];
  sheet: string;
  sheets: string[];
  format: "xlsx" | "ods";
  truncated: boolean;
}

// ---------------------------------------------------------------- zip

async function inflate(data: Uint8Array): Promise<Uint8Array> {
  const stream = new Blob([data as BlobPart]).stream().pipeThrough(new DecompressionStream("deflate-raw"));
  const parts: Uint8Array[] = [];
  let size = 0;
  for (const reader = stream.getReader(); ; ) {
    const { done, value } = await reader.read();
    if (done) break;
    size += value.length;
    // a small file must not unpack into all the memory there is
    if (size > MAX_PART) throw new Error("the file unpacks to more than 50 MB");
    parts.push(value);
  }
  const out = new Uint8Array(size);
  parts.reduce((at, p) => (out.set(p, at), at + p.length), 0);
  return out;
}

/** The files of a zip, by name, unpacked when asked for. */
export function unzip(bytes: Uint8Array): Map<string, () => Promise<string>> {
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  let end = bytes.length - 22;
  while (end >= 0 && view.getUint32(end, true) !== 0x06054b50) end--;
  if (end < 0) throw new Error("not a zip file");
  const files = new Map<string, () => Promise<string>>();
  let at = view.getUint32(end + 16, true);
  for (let n = view.getUint16(end + 10, true); n > 0; n--) {
    if (view.getUint32(at, true) !== 0x02014b50) throw new Error("the zip directory is damaged");
    const method = view.getUint16(at + 10, true);
    const packed = view.getUint32(at + 20, true);
    const nameLength = view.getUint16(at + 28, true);
    const local = view.getUint32(at + 42, true);
    const name = new TextDecoder().decode(bytes.subarray(at + 46, at + 46 + nameLength));
    files.set(name, async () => {
      const start = local + 30 + view.getUint16(local + 26, true) + view.getUint16(local + 28, true);
      const data = bytes.subarray(start, start + packed);
      if (method !== 0 && method !== 8) throw new Error("the file is packed in a way this page cannot read");
      return new TextDecoder().decode(method === 8 ? await inflate(data) : data);
    });
    at += 46 + nameLength + view.getUint16(at + 30, true) + view.getUint16(at + 32, true);
  }
  return files;
}

// ---------------------------------------------------------------- xml

/** An element with its text and children in order, spaces kept. */
export interface Node {
  /** The name without its namespace prefix. */
  tag: string;
  /** Attributes by their full names, and by their names without prefix. */
  at: Record<string, string>;
  kids: Array<Node | string>;
}

const ENTITIES: Record<string, string> = { amp: "&", lt: "<", gt: ">", quot: '"', apos: "'" };
const decode = (s: string) =>
  s.replace(/&(#x[0-9a-f]+|#\d+|[a-z]+);/gi, (whole, body: string) => {
    if (body[0] !== "#") return ENTITIES[body] ?? whole;
    const code = body[1] === "x" || body[1] === "X" ? Number.parseInt(body.slice(2), 16) : Number(body.slice(1));
    return code >= 0 && code <= 0x10ffff ? String.fromCodePoint(code) : whole;
  });

const TOKEN =
  /<!--[\s\S]*?-->|<!\[CDATA\[([\s\S]*?)\]\]>|<[?!][^>]*>|<\/[^>]*>|<([^\s/>]+)((?:\s+[^\s=/>]+\s*=\s*(?:"[^"]*"|'[^']*'))*)\s*(\/?)>|([^<]+)/g;
const ATTRIBUTE = /([^\s=/>]+)\s*=\s*(?:"([^"]*)"|'([^']*)')/g;
const local = (name: string) => name.slice(name.indexOf(":") + 1);

export function tree(source: string): Node {
  const root: Node = { tag: "", at: {}, kids: [] };
  const open = [root];
  for (const m of source.matchAll(TOKEN)) {
    const [whole, cdata, name, attributes, closed, text] = m;
    const parent = open[open.length - 1];
    if (name !== undefined) {
      const node: Node = { tag: local(name), at: {}, kids: [] };
      for (const a of attributes.matchAll(ATTRIBUTE)) {
        const value = decode(a[2] ?? a[3] ?? "");
        node.at[a[1]] = value;
        node.at[local(a[1])] ??= value;
      }
      parent.kids.push(node);
      if (!closed) open.push(node);
    } else if (whole.startsWith("</")) {
      if (open.length > 1) open.pop();
    } else if (cdata !== undefined) parent.kids.push(cdata);
    else if (text !== undefined) parent.kids.push(decode(text));
  }
  return root;
}

const elements = (node: Node) => node.kids.filter((k): k is Node => typeof k !== "string");
const child = (node: Node | undefined, tag: string) => node && elements(node).find((e) => e.tag === tag);
function all(node: Node, tag: string, found: Node[] = []): Node[] {
  for (const e of elements(node)) {
    if (e.tag === tag) found.push(e);
    else all(e, tag, found);
  }
  return found;
}
const textOf = (node: Node): string => node.kids.map((k) => (typeof k === "string" ? k : textOf(k))).join("");

// ---------------------------------------------------------------- shared

function choose(wanted: string, names: string[]): number {
  if (!names.length) throw new Error("there is no sheet");
  if (!wanted) return 0;
  let index = names.findIndex((n) => n.toLowerCase() === wanted.toLowerCase());
  if (index < 0 && /^\d+$/.test(wanted) && Number(wanted) >= 1 && Number(wanted) <= names.length) index = Number(wanted) - 1;
  if (index < 0) throw new Error(`no sheet '${wanted}'; there are: ${names.join(", ")}`);
  return index;
}

/** Cells by place; empty rows above and columns left of the table are dropped. */
class Cells {
  private readonly rows: unknown[][] = [];
  private top: number | null = null;
  truncated = false;
  put(y: number, x: number, value: unknown): void {
    if (value === null || value === "") return;
    this.top ??= y;
    const row = y - this.top;
    if (row > MAX_ROWS || x >= MAX_COLUMNS) {
      this.truncated = true;
      return;
    }
    while (this.rows.length <= row) this.rows.push([]);
    while (this.rows[row].length <= x) this.rows[row].push(null);
    this.rows[row][x] = value;
  }
  grid(): unknown[][] {
    const left = Math.min(MAX_COLUMNS, ...this.rows.map((r) => r.findIndex((v) => v !== null)).filter((x) => x >= 0));
    return this.rows.map((r) => r.slice(left));
  }
}

// ---------------------------------------------------------------- xlsx

const BUILT_IN_DATES = (id: number) => (id >= 14 && id <= 22) || (id >= 27 && id <= 36) || (id >= 45 && id <= 47) || (id >= 50 && id <= 58);

/** Whether a number format shows a date or a time of day. */
export function dateFormat(code: string): boolean {
  // quoted text, escapes and colours say nothing; [h] counts hours, a duration
  if (/\[(h+|m+|s+)\]/i.test(code)) return false;
  return /[dmyhs]/i.test(code.replace(/"[^"]*"|\\.|_.|\*.|\[[^\]]*\]/g, "").replace(/general/gi, ""));
}

const two = (n: number) => String(n).padStart(2, "0");

/** An Excel day number as the desktop app writes it. */
export function excelDate(serial: number, from1904: boolean): string {
  // 1900 is counted as a leap year: days before March 1900 are one later
  const days = from1904 ? serial + 1462 : serial < 60 && serial >= 1 ? serial + 1 : serial;
  const at = new Date(Date.UTC(1899, 11, 30) + Math.round(days * 86_400_000));
  const date = `${String(at.getUTCFullYear()).padStart(4, "0")}-${two(at.getUTCMonth() + 1)}-${two(at.getUTCDate())}`;
  const time = `${two(at.getUTCHours())}:${two(at.getUTCMinutes())}:${two(at.getUTCSeconds())}`;
  return serial < 1 ? time : Number.isInteger(serial) ? date : `${date} ${time}`;
}

/** The text of a shared or inline string, without the phonetic guides. */
const rich = (node: Node): string =>
  elements(node)
    .map((e) => (e.tag === "t" ? textOf(e) : e.tag === "r" ? rich(e) : ""))
    .join("");

async function xlsx(files: Map<string, () => Promise<string>>, wanted: string): Promise<Sheet> {
  const part = async (name: string) => {
    const file = files.get(name);
    return file ? tree(await file()) : undefined;
  };
  const book = await part("xl/workbook.xml");
  if (!book) throw new Error("the workbook is missing");
  const listed = all(book, "sheet");
  const names = listed.map((s) => s.at.name ?? "");
  const index = choose(wanted, names);
  const from1904 = ["1", "true"].includes(all(book, "workbookPr")[0]?.at.date1904 ?? "");
  const relations = await part("xl/_rels/workbook.xml.rels");
  const id = listed[index].at["r:id"] ?? listed[index].at.id;
  const target = relations && all(relations, "Relationship").find((r) => r.at.Id === id)?.at.Target;
  const path = !target ? `xl/worksheets/sheet${index + 1}.xml` : target.startsWith("/") ? target.slice(1) : `xl/${target}`;
  const sheet = await part(path);
  if (!sheet) throw new Error(`sheet '${names[index]}' is missing`);
  const stringsPart = await part("xl/sharedStrings.xml");
  const strings = stringsPart ? all(stringsPart, "si").map(rich) : [];
  const styles = await part("xl/styles.xml");
  const codes = new Map((styles ? all(styles, "numFmt") : []).map((f) => [Number(f.at.numFmtId), f.at.formatCode ?? ""]));
  const formats = styles ? child(child(styles, "styleSheet"), "cellXfs") : undefined;
  const dates = (formats ? elements(formats) : []).map((x) => {
    const n = Number(x.at.numFmtId);
    return codes.has(n) ? dateFormat(codes.get(n)!) : BUILT_IN_DATES(n);
  });
  const cells = new Cells();
  let y = -1;
  for (const row of all(sheet, "row")) {
    y = row.at.r ? Number(row.at.r) - 1 : y + 1;
    let x = -1;
    for (const c of elements(row).filter((e) => e.tag === "c")) {
      const letters = /^[A-Z]+/.exec(c.at.r ?? "")?.[0];
      x = letters ? [...letters].reduce((n, l) => n * 26 + l.charCodeAt(0) - 64, 0) - 1 : x + 1;
      const kind = c.at.t ?? "n";
      const raw = child(c, "v");
      const v = raw ? textOf(raw) : undefined;
      let value: unknown = null;
      if (kind === "inlineStr") value = child(c, "is") ? rich(child(c, "is")!) : null;
      else if (v === undefined) value = null;
      else if (kind === "s") value = strings[Number(v)] ?? null;
      else if (kind === "b") value = v === "1";
      else if (kind !== "n") value = v;
      else if (v !== "" && Number.isFinite(Number(v))) value = dates[Number(c.at.s ?? 0)] ? excelDate(Number(v), from1904) : Number(v);
      cells.put(y, x, value);
    }
  }
  return { grid: cells.grid(), sheet: names[index], sheets: names, format: "xlsx", truncated: cells.truncated };
}

// ---------------------------------------------------------------- ods

/** The text of a cell: its paragraphs, with the spaces and tabs written out. */
function said(node: Node): string {
  return node.kids
    .map((k) => {
      if (typeof k === "string") return k;
      if (k.tag === "s") return " ".repeat(Math.min(1000, Number(k.at.c ?? 1)));
      if (k.tag === "tab") return "\t";
      if (k.tag === "line-break") return "\n";
      return said(k);
    })
    .join("");
}

function odsValue(cell: Node): unknown {
  const kind = cell.at["office:value-type"] ?? cell.at["value-type"];
  if (kind === "float" || kind === "percentage" || kind === "currency") return Number(cell.at["office:value"] ?? cell.at.value);
  if (kind === "boolean") return cell.at["boolean-value"] === "true";
  if (kind === "date") return cell.at["date-value"] ?? null;
  if (kind === "time") return cell.at["time-value"] ?? null;
  return elements(cell).filter((e) => e.tag === "p").map(said).join("\n") || (cell.at["string-value"] ?? null);
}

async function ods(files: Map<string, () => Promise<string>>, wanted: string): Promise<Sheet> {
  const content = tree(await files.get("content.xml")!());
  const spreadsheet = all(content, "spreadsheet")[0];
  const tables = spreadsheet ? elements(spreadsheet).filter((e) => e.tag === "table") : [];
  const names = tables.map((t) => t.at["table:name"] ?? t.at.name ?? "");
  const index = choose(wanted, names);
  const cells = new Cells();
  let y = 0;
  const rows = (node: Node) => {
    for (const e of elements(node)) {
      if (e.tag !== "table-row") {
        // rows also come in groups
        if (/^table-(header-rows|row-group|rows)$/.test(e.tag)) rows(e);
        continue;
      }
      const values: Array<[number, unknown]> = [];
      let x = 0;
      for (const c of elements(e)) {
        if (c.tag !== "table-cell" && c.tag !== "covered-table-cell") continue;
        const times = Math.max(1, Number(c.at["number-columns-repeated"] ?? 1));
        const value = odsValue(c);
        if (value !== null) for (let i = 0; i < Math.min(times, MAX_COLUMNS + 1); i++) values.push([x + i, value]);
        x += times;
      }
      const times = Math.max(1, Number(e.at["number-rows-repeated"] ?? 1));
      // empty rows repeat up to the end of the sheet: only counted
      if (values.length) {
        for (let i = 0; i < Math.min(times, MAX_ROWS + 2); i++) for (const [at, v] of values) cells.put(y + i, at, v);
      }
      y += times;
    }
  };
  rows(tables[index]);
  return { grid: cells.grid(), sheet: names[index], sheets: names, format: "ods", truncated: cells.truncated };
}

export async function workbook(bytes: Uint8Array, wanted: string): Promise<Sheet> {
  if (bytes[0] === 0xd0 && bytes[1] === 0xcf) throw new Error("the web app cannot read old Excel files (xls): save it as xlsx or ods");
  try {
    const files = unzip(bytes);
    if (files.has("content.xml")) return await ods(files, wanted);
    return await xlsx(files, wanted);
  } catch (e) {
    const message = (e as Error).message;
    throw new Error(/^(no sheet|there is no)/.test(message) ? message : `not a readable xlsx or ods file: ${message}`);
  }
}
