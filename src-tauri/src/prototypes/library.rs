//! Built-in prototype library (D-026): read-only definitions that are COPIED
//! into the document on demand (`prototype.library.import`). The copy is a
//! normal prototype — editable, scriptable, saved inside the `.fcx`.
//!
//! Every built-in is a *scripted* prototype declaring its interface with the
//! `$…` API (D-028), so a copy of its source carries its properties, handles
//! and slots with it. The same table seeds the prototype, so the interface is
//! known before the script first runs (click construction needs it).

use std::sync::OnceLock;

use firecanvas_core::{
    Construction, ConstructionBase, HotspotDef, HotspotMode, HotspotShape, PropKind, PropertyScope,
    Prototype, PrototypeId, PrototypeProperty, SlotDef, SlotDirection,
};
use serde::Serialize;
use serde_json::{json, Value};

use crate::state::AppState;

/// A declared property: key, label, default.
#[derive(Clone, Copy)]
enum Prop {
    Number(&'static str, &'static str, f64),
    Text(&'static str, &'static str, &'static str),
    /// The name of a stored entry (`$REFERENCE`): key, target, label.
    Reference(&'static str, &'static str, &'static str),
    /// A file to read (`$PATH`): key, label, extensions offered.
    File(&'static str, &'static str, &'static [&'static str]),
    /// A button; its value is when it was last pressed.
    Button(&'static str, &'static str),
    /// A place picked on a map; unset at first.
    Place(&'static str, &'static str),
    /// Text of several lines.
    Lines(&'static str, &'static str, &'static str),
    Color(&'static str, &'static str, &'static str),
    /// Several lines with an editor in the app: key, label, default, editor.
    Edited(&'static str, &'static str, &'static str, &'static str),
    /// The first choice is the default.
    Choice(&'static str, &'static str, &'static [&'static str]),
    Check(&'static str, &'static str, bool),
}

const TABLE_FILES: &[&str] = &["csv", "tsv", "txt", "xlsx", "xls", "ods", "html", "htm"];

/// A drag handle, measured from `anchor` (fraction of width / height).
#[derive(Clone, Copy)]
struct Spot {
    key: &'static str,
    label: &'static str,
    anchor: [f32; 2],
    at: [f32; 2],
}

/// One library definition.
struct Builtin {
    key: &'static str,
    name: &'static str,
    category: &'static str,
    /// Default width / height.
    size: (u32, u32),
    /// How clicks construct it; the hotspot is the step that follows.
    base: ConstructionBase,
    /// Properties besides the standard size and style ones.
    properties: &'static [Prop],
    hotspot: Option<Spot>,
    /// Slots: key, label.
    inputs: &'static [(&'static str, &'static str)],
    outputs: &'static [(&'static str, &'static str)],
    refresh_ms: Option<u32>,
    /// Top-level helpers the body uses.
    helpers: &'static str,
    /// Body of `draw(args)`; sees `w`, `h`, `style`, `num(key, default)`,
    /// `handle(key)`. A body that awaits makes `draw` async.
    body: &'static str,
}

/// `prototype.library.list` item.
#[derive(Debug, Clone, Serialize)]
pub struct LibraryEntry {
    pub key: &'static str,
    pub name: &'static str,
    pub category: &'static str,
}

const SHAPES: &str = "Shapes";
const ARROWS: &str = "Arrows";
const DIAGRAM: &str = "Diagram";
const DASHBOARD: &str = "Dashboard";
const INPUTS: &str = "Inputs";
const DATA: &str = "Data";
// the ribbon has a tab for these
const TABLES: &str = "Tables";
// the ribbon's Streams tab takes the categories starting with "Stream"
const SOURCES: &str = "Stream sources";
const OPERATORS: &str = "Stream operators";
const COMBINE: &str = "Stream combine";


/// `numbers(source, field)`: a list, comma separated text or rows → numbers.
const SERIES: &str = r##"const list = (source) => Array.isArray(source) ? source
  : Array.isArray(source?.rows) ? source.rows
  : typeof source === "string" ? source.split(",") : [];
const numberOf = (item, field) => {
  if (item === null || typeof item !== "object") return Number(item);
  if (field) return Number(item[field]);
  return Number(Object.values(item).find((v) => typeof v === "number"));
};
const numbers = (source, field) => list(source).map((v) => numberOf(v, field)).filter(Number.isFinite);
const label = (x, y, content, size = 12, color = "#0f172aff", weight = 400) =>
  canvas.text(x, y, String(content), { size, color, weight });"##;

/// A card showing a JSON value.
const JSON_CARD: &str = r##"function jsonCard(args, w, h, style, value, note, error, warning = "") {
  const fit = Math.max(8, Math.floor((w - 20) / 6.4));
  const cut = (s) => (s.length > fit ? s.slice(0, fit - 1) + "…" : s);
  const rows = Math.max(0, Math.floor((h - (warning ? 52 : 36)) / 14));
  const text = value === undefined || value === null ? "—" : JSON.stringify(value, null, 2);
  const lines = error
    ? Array.from({ length: Math.ceil(error.length / fit) }, (_, i) => error.slice(i * fit, (i + 1) * fit))
    : text.split("\n");
  const shown = lines.length > rows ? [...lines.slice(0, Math.max(0, rows - 1)), "…"] : lines;
  return [
    canvas.rect(0, 0, w, h, { fill: "#ffffffff", stroke: error ? "#dc2626ff" : style.color, strokeWidth: style.width, radius: 6 }),
    canvas.text(8, 18, cut(String(args.properties.title)), { size: 13, color: "#0f172aff", weight: 700 }),
    canvas.text(Math.max(8, w - 8 - note.length * 5.8), 17, note, { size: 10, color: "#64748bff" }),
    ...shown.map((line, i) => canvas.text(10, 36 + i * 14, cut(line), { size: 11, color: error ? "#b91c1cff" : "#0f172aff" })),
    ...(warning ? [canvas.text(8, h - 8, cut(warning), { size: 11, color: "#b45309ff" })] : []),
  ];
}"##;

/// The table boxes: a card with a title, a note and the first rows; a mistake
/// in the properties shows on the card.
const TABLE: &str = r##"const cache = new Map();
const reading = (args) => ({
  format: args.properties.format,
  sheet: String(args.properties.sheet ?? "").trim(),
  header: !!args.properties.header,
  delimiter: String(args.properties.delimiter ?? ""),
});
const clip = (text, width) => {
  const fit = Math.max(1, Math.floor((width - 8) / 6.6));
  const s = String(text);
  return s.length > fit ? s.slice(0, Math.max(0, fit - 1)) + "…" : s;
};
const cell = (v) => (v === null || v === undefined ? "" : typeof v === "object" ? JSON.stringify(v) : String(v));
/// Columns as wide as their contents ask for, sharing the width of the card.
function grid(args, data, first, w, h, head) {
  const names = args.table.columns(data);
  const room = Math.max(1, Math.floor((w - 12) / 48));
  const shown = names.length > room ? names.slice(0, room) : names;
  const body = data.slice(first - 1, first - 1 + Math.max(0, Math.floor((h - 50) / 18)));
  const asked = shown.map((n) => Math.max(5, Math.min(30, Math.max(n.length, ...body.map((r) => cell(r[n]).length)))));
  const total = asked.reduce((a, b) => a + b, 0);
  let x = 6;
  const places = asked.map((a) => {
    const width = ((w - 12) * a) / Math.max(1, total);
    x += width;
    return [x - width, width];
  });
  const text = (px, py, content, weight = 400) => canvas.text(px, py, content, { size: 11, color: "#0f172aff", weight });
  return [
    ...(shown.length ? [canvas.rect(1, 26, w - 2, 19, { fill: head })] : []),
    ...shown.map((n, i) => text(places[i][0] + 2, 40, clip(n, places[i][1]), 700)),
    ...body.flatMap((row, y) => [
      ...(y % 2 ? [canvas.rect(1, 46 + y * 18, w - 2, 18, { fill: "#f1f5f9ff" })] : []),
      ...shown.map((n, i) => text(places[i][0] + 2, 59 + y * 18, clip(cell(row[n]), places[i][1]))),
    ]),
    ...(names.length > shown.length ? [canvas.text(w - 70, h - 6, `+${names.length - shown.length} columns`, { size: 9, color: "#64748bff" })] : []),
  ];
}
/// Text broken into lines of at most `fit` characters, at spaces.
const folded = (text, fit) => String(text).split("\n").flatMap((raw) => {
  const lines = [];
  let rest = raw.trim();
  while (rest.length > fit) {
    const space = rest.lastIndexOf(" ", fit);
    const cut = space > 0 ? space : fit;
    lines.push(rest.slice(0, cut));
    rest = rest.slice(cut).trimStart();
  }
  return [...lines, rest];
});
/// A card that shows whole cells: rows grow to hold their text, and the card
/// grows to hold the rows.
function tall(args, data, first, w, h, style, note, source) {
  const names = args.table.columns(data);
  const shown = names.slice(0, Math.max(1, Math.floor((w - 12) / 48)));
  const body = data.slice(first - 1, first - 1 + 200);
  // wide enough for the longest word, so that words are not cut
  const word = (n) => Math.max(...[n, ...body.map((r) => cell(r[n]))].map((t) => Math.max(...String(t).split(/\s+/).map((w) => w.length))));
  const asked = shown.map((n) => Math.max(Math.min(18, word(n) + 3), Math.min(26, Math.max(n.length, ...body.map((r) => cell(r[n]).length)))));
  const total = asked.reduce((a, b) => a + b, 0);
  let x = 6;
  const places = asked.map((a) => {
    const width = ((w - 12) * a) / Math.max(1, total);
    x += width;
    return [x - width, width];
  });
  const fit = (i) => Math.max(3, Math.floor((places[i][1] - 8) / 6.3));
  const text = (px, py, content, weight = 400) => canvas.text(px, py, content, { size: 11, color: "#0f172aff", weight });
  const out = [];
  let y = 26;
  const line = (cells, weight, fill) => {
    const lines = cells.map((c, i) => folded(c, fit(i)));
    const height = Math.max(1, ...lines.map((l) => l.length)) * 14 + 6;
    if (fill) out.push(canvas.rect(1, y, w - 2, height, { fill }));
    lines.forEach((l, i) => l.forEach((content, n) => content && out.push(text(places[i][0] + 2, y + 14 + n * 14, content, weight))));
    y += height;
  };
  if (shown.length) line(shown, 700, style.fill);
  body.forEach((row, i) => line(shown.map((n) => cell(row[n])), 400, i % 2 ? "#f1f5f9ff" : null));
  if (names.length > shown.length) out.push(canvas.text(w - 70, y + 10, `+${names.length - shown.length} columns`, { size: 9, color: "#64748bff" }));
  const height = Math.max(h, y + (source ? 22 : 10));
  const title = clip(args.properties.title, w * 0.5);
  return [
    canvas.rect(0, 0, w, height, { fill: "#ffffffff", stroke: style.color, strokeWidth: style.width, radius: 6 }),
    canvas.text(8, 18, title, { size: 13, color: "#0f172aff", weight: 700 }),
    canvas.text(Math.max(8, w - 8 - clip(note, w * 0.5).length * 5.8), 17, clip(note, w * 0.5), { size: 10, color: "#64748bff" }),
    ...out,
    ...(source ? [canvas.text(8, height - 6, source, { size: 12, color: "#5e5e5eff" })] : []),
  ];
}
function card(args, w, h, style, note, error, data = [], first = 1, source = "") {
  const title = clip(args.properties.title, w * 0.5);
  const wrapped = error ? Array.from({ length: 4 }, (_, i) => {
    const fit = Math.max(8, Math.floor((w - 20) / 6.4));
    return error.slice(i * fit, (i + 1) * fit);
  }).filter(Boolean) : [];
  return [
    canvas.rect(0, 0, w, h, { fill: "#ffffffff", stroke: error ? "#dc2626ff" : style.color, strokeWidth: style.width, radius: 6 }),
    canvas.text(8, 18, title, { size: 13, color: "#0f172aff", weight: 700 }),
    canvas.text(Math.max(8, w - 8 - clip(note, w * 0.5).length * 5.8), 17, clip(note, w * 0.5), { size: 10, color: "#64748bff" }),
    ...(error
      ? wrapped.map((line, i) => canvas.text(10, 44 + i * 15, line, { size: 11, color: "#b91c1cff" }))
      : grid(args, data, first, w, source ? h - 18 : h, style.fill)),
    ...(source ? [canvas.text(8, h - 6, source, { size: 12, color: "#5e5e5eff" })] : []),
  ];
}
/// A box computed from its inputs.
function framed(args, w, h, style, work) {
  try {
    const { data, note, first, source, wrap } = work();
    if (wrap) return tall(args, data, first, w, h, style, note, source);
    return card(args, w, h, style, note, "", data, first, source);
  } catch (e) {
    args.outputs.rows = [];
    return card(args, w, h, style, "", String(e.message ?? e));
  }
}
/// A table in the other shapes (#145): the row objects, the rows as lists of
/// values in column order (an empty cell is null) and the column names.
const shapes = (args, table) => {
  const columns = table?.columns ?? [];
  const rows = table?.rows ?? [];
  args.outputs.json = rows;
  args.outputs.lists = rows.map((row) => columns.map((name) => row[name] ?? null));
  args.outputs.headers = columns;
};
/// Writing what arrives on `records` into the file (D-060). What was last
/// written is kept with the object, so that opening the document again, or the
/// same value arriving again, writes nothing.
const mark = (value) => {
  const text = JSON.stringify(value);
  let h = 0x811c9dc5;
  for (let i = 0; i < text.length; i++) h = Math.imul(h ^ text.charCodeAt(i), 0x01000193) >>> 0;
  return h.toString(16) + ":" + text.length;
};
const writes = new Map();
async function upsert(args, file, options, every) {
  let s = writes.get(args.id);
  if (!s) {
    s = { pending: [], at: 0, error: "", note: "", first: true };
    writes.set(args.id, s);
    s.loading = args.memory.load();
  }
  const memory = await s.loading;
  const key = String(args.properties.key ?? "").trim();
  const target = JSON.stringify([file, options.sheet, options.header, options.delimiter]);
  if (s.target !== target) {
    s.target = target;
    s.last = memory?.target === target ? memory.mark : undefined;
    s.first = true;
  }
  // a changed setting is worth another try at once
  const settings = JSON.stringify([target, options.format, key]);
  if (s.settings !== settings) {
    s.settings = settings;
    s.at = 0;
  }
  let arrived = args.receive("records")
    .filter((v) => v !== null && v !== undefined && !(Array.isArray(v) && !v.length))
    .map((value) => ({ value, mark: mark(value) }));
  if (arrived.length) {
    // after opening: what was written before arrives again
    if (s.first) arrived = arrived.slice(arrived.map((a) => a.mark).lastIndexOf(s.last) + 1);
    s.first = false;
    // a newer value replaces one the file refused
    if (arrived.length && s.error && !s.error.startsWith("permission required")) {
      s.pending = [];
      s.error = "";
      s.at = 0;
    }
    for (const a of arrived) {
      if (a.mark !== (s.pending.length ? s.pending[s.pending.length - 1].mark : s.last)) s.pending.push(a);
    }
    if (s.pending.length > 1000) s.pending = s.pending.slice(-1000);
  }
  const wait = !s.error ? 0 : s.error.startsWith("permission required") ? 3000 : every;
  if (s.pending.length && !s.busy && Date.now() - s.at >= wait) {
    s.busy = true;
    s.at = Date.now();
    const batch = s.pending.slice();
    try {
      const done = await args.table.upsert(file, batch.flatMap((b) => b.value), { ...options, key });
      s.pending = s.pending.slice(batch.length);
      s.last = batch[batch.length - 1].mark;
      s.error = "";
      s.note = `wrote ${done.inserted} new, ${done.updated} changed`;
      await args.memory.save({ target, mark: s.last });
      s.loading = Promise.resolve({ target, mark: s.last });
      // show what the file holds now
      if (done.written) cache.delete(args.id);
    } catch (e) {
      s.error = String(e.message ?? e);
    } finally {
      s.busy = false;
    }
  }
  return s;
}
/// A box that loads a table: again when `key` changes or `every` has passed.
async function source(args, key, every, load, hint, w, h, style, written) {
  let last = cache.get(args.id);
  // after a refused permission, try again soon
  const wait = last?.error?.startsWith("permission required") ? 3000 : every;
  if (key && (!last || last.key !== key || Date.now() - last.at >= wait)) {
    last = { key, at: Date.now(), table: last?.key === key ? last.table : undefined, error: "" };
    try {
      last.table = await load();
    } catch (e) {
      last.error = String(e.message ?? e);
    }
    cache.set(args.id, last);
  }
  const table = key ? last?.table : undefined;
  args.outputs.rows = table?.rows ?? [];
  if (!key) return card(args, w, h, style, "", "", []).concat(canvas.text(10, 44, clip(hint, w - 10), { size: 11, color: "#64748bff" }));
  const note = table
    ? [written?.note, table.sheet, `${table.rows.length} rows${table.truncated ? " (cut off)" : ""}`].filter(Boolean).join(" · ")
    : "";
  return card(args, w, h, style, note, written?.error || last?.error || "", table?.rows ?? []);
}"##;

/// The `run` input of the boxes that have a run button: any change of its
/// value is one press (the first value seen only sets the starting point, so
/// opening a document never presses). Returns the time of the last press.
macro_rules! run_signal {
    () => {
        r##"
const runSignal = (s, args, last) => {
  let v = args.inputs.run;
  if (v && v.$stream) v = v.packets.at(-1)?.[1];
  const key = v === undefined || v === null ? undefined : JSON.stringify(v);
  if (key !== undefined) {
    if (s.runIn !== undefined && key !== s.runIn) s.runAt = Math.max(Date.now(), (s.runAt ?? 0) + 1, last + 1);
    s.runIn = key;
  }
  return s.runAt ?? 0;
};"##
    };
}

/// A toggle input (D-065): true is on, false is off, and while it is fed it
/// rules over the property. `pending` (linked, nothing yet) is off.
macro_rules! switched {
    () => {
        r##"
const switched = (v, set) => {
  if (v === "pending" || v === false || v === 0 || v === "false") return false;
  if (v === true || v === 1 || v === "true") return true;
  return set;
};
"##
    };
}

/// A count property as the app reads it (`series_count`): at least one.
macro_rules! counted {
    () => {
        r##"
const counted = (v) => {
  const n = Number(v);
  return Number.isFinite(n) ? Math.min(10000, Math.max(1, Math.round(n))) : 1;
};
/// The height one row of a box with many buttons or switches takes.
const ROW = 28;
"##
    };
}

/// Fuel prices of the stations a search found, cheapest first. Nothing is
/// kept in the document: the provider's terms do not allow storing them.
const FUEL: &str = concat!(r##"const states = new Map();
const fuelState = (args) => {
  if (!states.has(args.id)) states.set(args.id, { at: 0, query: "", pressed: 0, rows: [], stations: 0, median: 0, error: "" });
  return states.get(args.id);
};
/// "Gasoline" is whichever everyday grade a station reports.
const GASOLINE = ["REGULAR_UNLEADED", "SP95_E10", "SP95", "SP92"];
const kilometres = (a, b) => {
  const rad = Math.PI / 180;
  const h = Math.sin(((b.lat - a.lat) * rad) / 2) ** 2
    + Math.cos(a.lat * rad) * Math.cos(b.lat * rad) * Math.sin(((b.lon - a.lon) * rad) / 2) ** 2;
  return 12742 * Math.asin(Math.sqrt(h));
};
function priced(places, fuel, from) {
  const wanted = fuel === "GASOLINE" ? GASOLINE : [fuel];
  const all = places.flatMap((p) => {
    const prices = p.fuelOptions?.fuelPrices ?? [];
    const found = wanted.map((type) => prices.find((f) => f.type === type)).find(Boolean);
    const price = found ? Number(found.price?.units ?? 0) + Number(found.price?.nanos ?? 0) / 1e9 : 0;
    if (!(price > 0)) return [];
    const at = p.location ? { lat: p.location.latitude, lon: p.location.longitude } : null;
    return [{
      station: p.displayName?.text ?? "station",
      price: Math.round(price * 1000) / 1000,
      currency: found.price?.currencyCode ?? "",
      fuel: found.type,
      km: at ? Math.round(kilometres(from, at) * 10) / 10 : null,
      updated: String(found.updateTime ?? "").slice(0, 10),
      address: p.shortFormattedAddress ?? "",
    }];
  });
  // across a border: compare only the most common currency
  const count = (c) => all.filter((r) => r.currency === c).length;
  const currency = [...new Set(all.map((r) => r.currency))].sort((a, b) => count(b) - count(a))[0];
  const rows = all.filter((r) => r.currency === currency).sort((a, b) => a.price - b.price);
  const mid = (rows.length - 1) / 2;
  const median = rows.length ? Math.round(((rows[Math.floor(mid)].price + rows[Math.ceil(mid)].price) / 2) * 1000) / 1000 : 0;
  return { rows, median };
}"##, run_signal!());

/// Data sources: `refresh(args, key, load)` reloads when the inputs of the
/// load change or the interval passed, keeps the last good data, publishes it
/// and draws a status card.
const SOURCE: &str = r##"const cache = new Map();
const pick = (data, path) => String(path ?? "").split(".").filter(Boolean)
  .reduce((value, key) => value?.[key], data);
const parse = (format, content) =>
  format === "json" ? JSON.parse(content)
  : format === "xml" ? xml.parse(content)
  : format === "lines" ? content.split("\n").filter(Boolean)
  : content;
async function refresh(args, key, load, w, h, style) {
  const every = Math.max(1, Number(args.properties.interval) || 30) * 1000;
  let last = cache.get(args.id);
  if (key && (!last || last.key !== key || Date.now() - last.at >= every)) {
    last = { key, at: Date.now(), data: last?.key === key ? last.data : undefined, error: null };
    try {
      last.data = await load();
    } catch (e) {
      last.error = String(e.message ?? e);
    }
    cache.set(args.id, last);
  }
  const selected = pick(last?.data, args.properties.path);
  args.outputs.data = selected === undefined ? null : selected;
  const size = Array.isArray(selected) ? `${selected.length} items` : selected === undefined ? "no data" : "ready";
  const status = !key ? "set it up in Properties" : last?.error ?? `${size} · ${new Date(last.at).toLocaleTimeString()}`;
  const fit = Math.max(8, Math.floor((w - 24) / 6.5));
  return [
    canvas.rect(0, 0, w, h, { fill: style.fill, stroke: last?.error ? "#dc2626ff" : style.color, strokeWidth: style.width, radius: 8 }),
    canvas.text(12, 22, String(args.properties.title), { size: 13, color: "#0f172aff", weight: 700 }),
    ...[0, 1, 2].map((i) => status.slice(i * fit, (i + 1) * fit)).filter(Boolean).map((line, i) =>
      canvas.text(12, 42 + i * 15, line, { size: 11, color: last?.error ? "#b91c1cff" : "#475569ff" })),
  ];
}"##;

/// Shared by the stream operators (ReactiveX names and behaviour).
const STREAM: &str = r##"const states = new Map();
const state = (args, init) => {
  if (!states.has(args.id)) states.set(args.id, init());
  return states.get(args.id);
};
const expression = (source, ...names) => {
  try {
    return new Function(...names, `return (${source});`);
  } catch (e) {
    throw new Error(`expression '${source}': ${e.message}`);
  }
};
const PORTS = ["a", "b", "c", "d"];
/** The first `count` of the ports a to d. */
const ports = (args) => PORTS.slice(0, Math.max(1, Math.min(4, Math.round(Number(args.properties.count) || 2))));
const shown = (value, fit) => {
  const text = value === undefined ? "—" : JSON.stringify(value);
  return text.length > fit ? `${text.slice(0, fit - 1)}…` : text;
};
function card(w, h, style, title, detail, last) {
  const fit = Math.max(4, Math.floor((w - 20) / 6.6));
  return [
    canvas.rect(0, 0, w, h, { fill: style.fill, stroke: style.color, strokeWidth: style.width, radius: 8 }),
    canvas.text(10, 20, title, { size: 13, color: "#0f172aff", weight: 700 }),
    canvas.text(10, 38, String(detail).slice(0, fit), { size: 11, color: "#334155ff" }),
    canvas.text(10, 56, shown(last, fit), { size: 11, color: "#1e3a8aff" }),
  ];
}
/** Pass the packets of `in` through `step(value, send, s)` and draw the card. */
function operate(args, w, h, style, title, detail, step, init = () => ({})) {
  const s = state(args, init);
  const send = (value) => {
    s.last = value;
    args.emit("out", value);
  };
  for (const value of args.receive("in")) step(value, send, s);
  return card(w, h, style, title, typeof detail === "function" ? detail(s) : detail, s.last);
}"##;

/// The AI agent box keeps what it is waiting for and what it was told.
const AGENT: &str = concat!(r##"const agents = new Map();
const agent = (args) => {
  if (!agents.has(args.id)) agents.set(args.id, { sentAt: 0, status: "waiting for input", answer: "" });
  return agents.get(args.id);
};
/// FNV-1a: tells inputs apart without keeping them.
const hash = (text) => {
  let h = 0x811c9dc5;
  for (let i = 0; i < text.length; i++) h = Math.imul(h ^ text.charCodeAt(i), 0x01000193) >>> 0;
  return h.toString(16) + ":" + text.length;
};"##, switched!(), run_signal!());

/// The sending box: what it is doing, and a short mark of what it sent.
const OUTBOX: &str = concat!(r##"const outboxes = new Map();
const outbox = (args) => {
  if (!outboxes.has(args.id)) outboxes.set(args.id, { at: 0, since: 0, error: "" });
  return outboxes.get(args.id);
};
const fingerprint = (text) => {
  let h = 0x811c9dc5;
  for (let i = 0; i < text.length; i++) h = Math.imul(h ^ text.charCodeAt(i), 0x01000193) >>> 0;
  return h.toString(16) + ":" + text.length;
};"##, switched!(), run_signal!());

/// The email box keeps the last set it read.
const MAILBOX: &str = r##"const boxes = new Map();
const mailbox = (args) => {
  if (!boxes.has(args.id)) boxes.set(args.id, { at: 0, messages: [], status: "not checked yet" });
  return boxes.get(args.id);
};"##;

const BUILTINS: &[Builtin] = &[
    Builtin {
        key: "rounded-rect",
        name: "Rounded rectangle",
        category: SHAPES,
        size: (160, 100),
        base: ConstructionBase::Box,
        properties: &[],
        hotspot: Some(Spot { key: "radius", label: "Corner radius", anchor: [0.0, 0.0], at: [16.0, 0.0] }),
        inputs: &[],
        outputs: &[],
        refresh_ms: None,
        helpers: "",
        body: r#"return canvas.rect(0, 0, w, h, { fill: style.fill, stroke: style.color, strokeWidth: style.width, radius: Math.max(0, Math.min(w / 2, h / 2, handle("radius")[0])) });"#,
    },
    Builtin {
        key: "ellipse",
        name: "Ellipse",
        category: SHAPES,
        size: (140, 100),
        base: ConstructionBase::Box,
        properties: &[],
        hotspot: None,
        inputs: &[],
        outputs: &[],
        refresh_ms: None,
        helpers: "",
        body: r#"return poly(ring(64, w / 2, h / 2, w / 2, h / 2));"#,
    },
    Builtin {
        key: "triangle",
        name: "Triangle",
        category: SHAPES,
        size: (120, 104),
        base: ConstructionBase::Box,
        properties: &[],
        hotspot: None,
        inputs: &[],
        outputs: &[],
        refresh_ms: None,
        helpers: "",
        body: r#"return poly([[w / 2, 0], [w, h], [0, h]]);"#,
    },
    Builtin {
        key: "right-triangle",
        name: "Right triangle",
        category: SHAPES,
        size: (120, 100),
        base: ConstructionBase::Box,
        properties: &[],
        hotspot: None,
        inputs: &[],
        outputs: &[],
        refresh_ms: None,
        helpers: "",
        body: r#"return poly([[0, 0], [w, h], [0, h]]);"#,
    },
    Builtin {
        key: "polygon",
        name: "Regular polygon",
        category: SHAPES,
        size: (120, 120),
        base: ConstructionBase::Circle,
        properties: &[Prop::Number("sides", "Sides", 6.0)],
        hotspot: None,
        inputs: &[],
        outputs: &[],
        refresh_ms: None,
        helpers: "",
        body: r#"const n = Math.max(3, Math.min(64, Math.round(num("sides", 6))));
  return poly(ring(n, w / 2, h / 2, w / 2, h / 2));"#,
    },
    Builtin {
        key: "star",
        name: "Star",
        category: SHAPES,
        size: (120, 120),
        base: ConstructionBase::Circle,
        properties: &[Prop::Number("points", "Points", 5.0)],
        hotspot: Some(Spot { key: "inner", label: "Inner radius", anchor: [0.5, 0.5], at: [15.9, -21.8] }),
        inputs: &[],
        outputs: &[],
        refresh_ms: None,
        helpers: "",
        body: r#"const n = Math.max(3, Math.min(64, Math.round(num("points", 5))));
  const [ix, iy] = handle("inner");
  const k = Math.max(0.05, Math.min(1, Math.hypot((ix - w / 2) / (w / 2 || 1), (iy - h / 2) / (h / 2 || 1))));
  const pts = [];
  for (let i = 0; i < n * 2; i++) {
    const a = -Math.PI / 2 + (i * Math.PI) / n;
    const r = i % 2 ? k : 1;
    pts.push([w / 2 + Math.cos(a) * (w / 2) * r, h / 2 + Math.sin(a) * (h / 2) * r]);
  }
  return poly(pts);"#,
    },
    Builtin {
        key: "cross",
        name: "Cross",
        category: SHAPES,
        size: (120, 120),
        base: ConstructionBase::Box,
        properties: &[],
        hotspot: Some(Spot { key: "arm", label: "Arm width", anchor: [0.0, 0.0], at: [40.0, 0.0] }),
        inputs: &[],
        outputs: &[],
        refresh_ms: None,
        helpers: "",
        body: r#"const x1 = Math.max(0, Math.min(w * 0.475, handle("arm")[0])), x2 = w - x1, y1 = (x1 * h) / (w || 1), y2 = h - y1;
  return poly([[x1, 0], [x2, 0], [x2, y1], [w, y1], [w, y2], [x2, y2], [x2, h], [x1, h], [x1, y2], [0, y2], [0, y1], [x1, y1]]);"#,
    },
    Builtin {
        key: "arrow",
        name: "Block arrow",
        category: ARROWS,
        size: (160, 90),
        base: ConstructionBase::Segment,
        properties: &[],
        hotspot: Some(Spot { key: "head", label: "Head length", anchor: [1.0, 0.0], at: [-56.0, 0.0] }),
        inputs: &[],
        outputs: &[],
        refresh_ms: None,
        helpers: "",
        body: r#"const d = Math.max(0, Math.min(w, w - handle("head")[0]));
  return poly([[0, h * 0.28], [w - d, h * 0.28], [w - d, 0], [w, h / 2], [w - d, h], [w - d, h * 0.72], [0, h * 0.72]]);"#,
    },
    Builtin {
        key: "double-arrow",
        name: "Double arrow",
        category: ARROWS,
        size: (180, 80),
        base: ConstructionBase::Segment,
        properties: &[],
        hotspot: Some(Spot { key: "head", label: "Head length", anchor: [0.0, 0.0], at: [44.0, 0.0] }),
        inputs: &[],
        outputs: &[],
        refresh_ms: None,
        helpers: "",
        body: r#"const d = Math.max(0, Math.min(w / 2, handle("head")[0]));
  return poly([[0, h / 2], [d, 0], [d, h * 0.28], [w - d, h * 0.28], [w - d, 0], [w, h / 2], [w - d, h], [w - d, h * 0.72], [d, h * 0.72], [d, h]]);"#,
    },
    Builtin {
        key: "chevron",
        name: "Chevron",
        category: ARROWS,
        size: (150, 80),
        base: ConstructionBase::Segment,
        properties: &[],
        hotspot: Some(Spot { key: "depth", label: "Depth", anchor: [1.0, 0.0], at: [-36.0, 0.0] }),
        inputs: &[],
        outputs: &[],
        refresh_ms: None,
        helpers: "",
        body: r#"const d = Math.max(0, Math.min(w / 2, w - handle("depth")[0]));
  return poly([[0, 0], [w - d, 0], [w, h / 2], [w - d, h], [0, h], [d, h / 2]]);"#,
    },
    Builtin {
        key: "diamond",
        name: "Decision diamond",
        category: DIAGRAM,
        size: (140, 100),
        base: ConstructionBase::Box,
        properties: &[],
        hotspot: None,
        inputs: &[],
        outputs: &[],
        refresh_ms: None,
        helpers: "",
        body: r#"return poly([[w / 2, 0], [w, h / 2], [w / 2, h], [0, h / 2]]);"#,
    },
    Builtin {
        key: "parallelogram",
        name: "Parallelogram",
        category: DIAGRAM,
        size: (160, 90),
        base: ConstructionBase::Box,
        properties: &[],
        hotspot: Some(Spot { key: "skew", label: "Skew", anchor: [0.0, 0.0], at: [32.0, 0.0] }),
        inputs: &[],
        outputs: &[],
        refresh_ms: None,
        helpers: "",
        body: r#"const d = Math.max(0, Math.min(w, handle("skew")[0]));
  return poly([[d, 0], [w, 0], [w - d, h], [0, h]]);"#,
    },
    Builtin {
        key: "trapezoid",
        name: "Trapezoid",
        category: DIAGRAM,
        size: (160, 90),
        base: ConstructionBase::Box,
        properties: &[],
        hotspot: Some(Spot { key: "inset", label: "Top inset", anchor: [0.0, 0.0], at: [32.0, 0.0] }),
        inputs: &[],
        outputs: &[],
        refresh_ms: None,
        helpers: "",
        body: r#"const d = Math.max(0, Math.min(w / 2, handle("inset")[0]));
  return poly([[d, 0], [w - d, 0], [w, h], [0, h]]);"#,
    },
    Builtin {
        key: "callout",
        name: "Callout bubble",
        category: DIAGRAM,
        size: (180, 120),
        base: ConstructionBase::Box,
        properties: &[],
        hotspot: Some(Spot { key: "tail", label: "Tail tip", anchor: [0.0, 1.0], at: [32.0, 0.0] }),
        inputs: &[],
        outputs: &[],
        refresh_ms: None,
        helpers: "",
        body: r#"const b = h * 0.77;
  const [tx, ty] = handle("tail");
  return poly([[0, 0], [w, 0], [w, b], [w * 0.4, b], [tx, ty], [w * 0.22, b], [0, b]]);"#,
    },
    Builtin {
        key: "cylinder",
        name: "Database cylinder",
        category: DIAGRAM,
        size: (110, 130),
        base: ConstructionBase::Box,
        properties: &[],
        hotspot: None,
        inputs: &[],
        outputs: &[],
        refresh_ms: None,
        helpers: "",
        body: r#"const ry = Math.min(h / 4, w / 5);
  const arc = (cy, from, to) => Array.from({ length: 25 }, (_, i) => {
    const a = from + ((to - from) * i) / 24;
    return [w / 2 + Math.cos(a) * (w / 2), cy + Math.sin(a) * ry];
  });
  return [
    poly([...arc(ry, Math.PI, Math.PI * 2), ...arc(h - ry, 0, Math.PI)]),
    poly(ring(48, w / 2, ry, w / 2, ry)),
  ];"#,
    },
    Builtin {
        key: "stat-card",
        name: "Stat card",
        category: DASHBOARD,
        size: (220, 120),
        base: ConstructionBase::Box,
        properties: &[Prop::Number("value", "Value", 42198.0), Prop::Number("delta", "Delta %", 12.4), Prop::Text("title", "Title", "Revenue")],
        hotspot: None,
        inputs: &[("value", "Value")],
        outputs: &[],
        refresh_ms: None,
        helpers: "",
        body: r##"const fed = Number(args.inputs.value ?? NaN);
  const value = Number.isFinite(fed) ? fed : num("value", 0), delta = num("delta", 0);
  return [
    canvas.rect(0, 0, w, h, { fill: style.fill, stroke: style.color, strokeWidth: style.width, radius: 10 }),
    canvas.text(16, 28, String(args.properties?.title ?? "Revenue"), { size: 13, color: "#475569ff", weight: 600 }),
    canvas.text(16, 74, value.toLocaleString("en-US"), { size: 32, color: "#0f172aff", weight: 700 }),
    canvas.text(16, h - 16, (delta < 0 ? "▼ " : "▲ ") + Math.abs(delta).toFixed(1) + "%", { size: 13, color: delta < 0 ? "#dc2626ff" : "#16a34aff" }),
  ];"##,
    },
    Builtin {
        key: "bar-chart",
        name: "Bar chart",
        category: DASHBOARD,
        size: (260, 160),
        base: ConstructionBase::Box,
        properties: &[Prop::Text("values", "Values (comma separated)", "4,8,6,11,9"), Prop::Text("field", "Field of each row", ""), Prop::Text("name", "Name field of each row (bars with names)", ""), Prop::Check("median", "Show the median", false), Prop::Text("note", "Source note", "")],
        hotspot: None,
        inputs: &[("values", "Values")],
        outputs: &[],
        refresh_ms: None,
        helpers: SERIES,
        body: r##"const source = args.inputs.values ?? args.properties.values ?? "";
  const nameField = String(args.properties.name ?? "").trim();
  const items = list(source)
    .map((r, i) => ({ value: numberOf(r, args.properties.field), name: String(r?.[nameField] ?? "#" + (i + 1)) }))
    .filter((s) => Number.isFinite(s.value));
  const data = items.map((s) => s.value);
  const sorted = [...data].sort((a, b) => a - b);
  const median = sorted.length ? (sorted[(sorted.length - 1) >> 1] + sorted[sorted.length >> 1]) / 2 : null;
  const marked = args.properties.median && median !== null;
  const note = String(args.properties.note ?? "").trim();
  const show = (v) => String(Math.round(v * 1000) / 1000);
  const max = Math.max(1e-9, ...data), gap = 8;
  const foot = (note ? 18 : 0) + (marked ? 16 : 0);
  // bars with names lie flat and the card grows to hold them
  const rows = nameField ? items.slice(0, 60) : [];
  const height = nameField ? Math.max(h, gap * 2 + rows.length * 18 + foot) : h;
  const left = Math.min(190, w * 0.42), room = Math.max(10, w - left - 56);
  const clip = (t, n) => (t.length > n ? t.slice(0, n - 1) + "…" : t);
  const plot = Math.max(10, height - gap * 2 - foot), bw = (w - gap * (data.length + 1)) / Math.max(1, data.length);
  const bars = nameField
    ? rows.flatMap((s, i) => [
        label(gap, gap + 12 + i * 18, clip(s.name, Math.floor((left - 16) / 6.2)), 10),
        canvas.rect(left, gap + 2 + i * 18, (Math.max(0, s.value) / max) * room, 13, { fill: style.fill }),
        label(left + (Math.max(0, s.value) / max) * room + 4, gap + 12 + i * 18, show(s.value), 10),
      ])
    : data.map((v, i) => {
        const bh = (Math.max(0, v) / max) * plot;
        return canvas.rect(gap + i * (bw + gap), gap + plot - bh, bw, bh, { fill: style.fill });
      });
  const at = marked ? Math.max(0, median) / max : 0;
  return [
    canvas.rect(0, 0, w, height, { fill: "#ffffffff", stroke: style.color, strokeWidth: style.width, radius: 8 }),
    ...bars,
    ...(marked ? [
      nameField
        ? canvas.line(left + at * room, gap, left + at * room, gap + rows.length * 18, { color: "#dc2626ff", width: 2 })
        : canvas.line(gap, gap + plot - at * plot, w - gap, gap + plot - at * plot, { color: "#dc2626ff", width: 2 }),
      label(gap, height - (note ? 22 : 8), "median " + show(median), 11, "#b91c1cff", 700),
    ] : []),
    ...(note ? [label(gap, height - 6, note, 12, "#5e5e5eff")] : []),
  ];"##,
    },
    Builtin {
        key: "readout",
        name: "Value display",
        category: DASHBOARD,
        size: (200, 80),
        base: ConstructionBase::Box,
        properties: &[Prop::Text("title", "Title", "Value")],
        hotspot: None,
        inputs: &[("value", "Value")],
        outputs: &[],
        refresh_ms: None,
        helpers: "",
        body: r##"const value = args.inputs.value;
  const shown = value === null || value === undefined ? "—" : typeof value === "object" ? JSON.stringify(value) : String(value);
  return [
    canvas.rect(0, 0, w, h, { fill: style.fill, stroke: style.color, strokeWidth: style.width, radius: 8 }),
    canvas.text(12, 22, String(args.properties.title), { size: 12, color: "#475569ff", weight: 600 }),
    canvas.text(12, h - 18, shown.slice(0, 64), { size: 22, color: "#0f172aff", weight: 700 }),
  ];"##,
    },
    Builtin {
        key: "clock",
        name: "Clock",
        category: DASHBOARD,
        size: (260, 70),
        base: ConstructionBase::Box,
        properties: &[Prop::Choice("format", "Format", &["time", "date", "iso"])],
        hotspot: None,
        inputs: &[],
        outputs: &[],
        refresh_ms: Some(1000),
        helpers: "",
        body: r##"const now = new Date();
  const shown = { time: now.toLocaleTimeString(), date: now.toLocaleDateString(), iso: now.toISOString() };
  return [
    canvas.rect(0, 0, w, h, { fill: style.fill, stroke: style.color, strokeWidth: style.width, radius: 10 }),
    canvas.text(16, h / 2 + 8, shown[args.properties.format] ?? shown.time, { size: 24, color: "#0f172aff", weight: 700 }),
  ];"##,
    },
    Builtin {
        key: "slider",
        name: "Slider",
        category: INPUTS,
        size: (220, 44),
        base: ConstructionBase::Box,
        properties: &[Prop::Text("title", "Title", "Level"), Prop::Number("min", "Minimum", 0.0), Prop::Number("max", "Maximum", 100.0)],
        hotspot: Some(Spot { key: "knob", label: "Value knob", anchor: [0.0, 0.5], at: [110.0, 0.0] }),
        inputs: &[],
        outputs: &[("value", "Value")],
        refresh_ms: None,
        helpers: "",
        body: r##"const min = num("min", 0), max = num("max", 100);
  const t = Math.max(0, Math.min(1, (handle("knob")[0] - 10) / Math.max(1, w - 20)));
  const value = Math.round(min + t * (max - min));
  args.outputs.value = value;
  const x = 10 + t * (w - 20);
  return [
    canvas.rect(0, h / 2 - 3, w, 6, { fill: "#cbd5e1ff", radius: 3 }),
    canvas.rect(0, h / 2 - 3, x, 6, { fill: style.fill, radius: 3 }),
    canvas.circle(x, h / 2, 9, { fill: "#ffffffff", stroke: style.color, strokeWidth: style.width }),
    canvas.text(0, h / 2 - 14, `${args.properties.title}: ${value}`, { size: 13, color: "#0f172aff" }),
  ];"##,
    },
    Builtin {
        key: "location",
        name: "Location",
        category: INPUTS,
        size: (260, 76),
        base: ConstructionBase::Box,
        properties: &[Prop::Place("location", "Place")],
        hotspot: None,
        inputs: &[],
        outputs: &[("location", "Location")],
        refresh_ms: None,
        helpers: "",
        body: r##"const p = args.properties.location;
  const set = !!p && Number.isFinite(p.lat) && Number.isFinite(p.lon);
  args.outputs.location = set ? { name: p.name ?? "", lat: p.lat, lon: p.lon } : null;
  const fit = Math.max(6, Math.floor((w - 52) / 6.8));
  const clip = (t) => (t.length > fit ? t.slice(0, fit - 1) + "…" : t);
  // "street, town, region, country": the first parts, then the rest
  const parts = set ? String(p.name ?? "").split(",").map((s) => s.trim()).filter(Boolean) : [];
  const title = parts.slice(0, 2).join(", ") || (set ? "Chosen place" : "No place yet");
  const detail = set ? parts.slice(2).join(", ") : "Pick it on the map in Properties";
  return [
    canvas.rect(0, 0, w, h, { fill: "#ffffffff", stroke: style.color, strokeWidth: style.width, radius: 8 }),
    canvas.path([[22, h / 2 + 14], [13, h / 2 - 2], [31, h / 2 - 2]], { fill: "#dc2626ff", closed: true }),
    canvas.circle(22, h / 2 - 8, 11, { fill: "#dc2626ff" }),
    canvas.circle(22, h / 2 - 8, 4, { fill: "#ffffffff" }),
    canvas.text(44, 24, clip(title), { size: 13, color: "#0f172aff", weight: 700 }),
    canvas.text(44, 43, clip(detail), { size: 10, color: "#475569ff" }),
    canvas.text(44, 61, set ? `${p.lat.toFixed(4)}, ${p.lon.toFixed(4)}` : "", { size: 10, color: "#64748bff" }),
  ];"##,
    },
    Builtin {
        key: "text-panel",
        name: "Text panel",
        category: DASHBOARD,
        size: (380, 220),
        base: ConstructionBase::Box,
        properties: &[Prop::Text("title", "Title", "Text"), Prop::Lines("text", "Text (used while nothing is linked)", "")],
        hotspot: None,
        inputs: &[("text", "Text")],
        outputs: &[],
        refresh_ms: None,
        helpers: "",
        body: r##"const value = args.inputs.text ?? args.properties.text;
  // a linked stream delivers its newest value
  const newest = value && value.$stream ? value.packets.at(-1)?.[1] : value;
  const source = typeof newest === "string" ? newest : newest === null || newest === undefined ? "" : JSON.stringify(newest, null, 2);
  const lines = [];
  for (const raw of source.split("\n")) {
    if (lines.length >= 600) break;
    // the usual marks of a model's answer: headings, bullets, emphasis
    const heading = /^\s*#{1,6}\s+/.test(raw);
    const text = raw.replace(/^\s*#{1,6}\s+/, "").replace(/\*\*|__|`/g, "").replace(/^(\s*)[-*]\s+/, "$1• ").trimEnd();
    if (!text) {
      lines.push({ text: "", heading: false });
      continue;
    }
    const size = heading ? 13 : 11;
    const fit = Math.max(8, Math.floor((w - 24) / (size * 0.58)));
    let rest = text;
    while (rest.length > fit) {
      const space = rest.lastIndexOf(" ", fit);
      const cut = space > fit / 2 ? space : fit;
      lines.push({ text: rest.slice(0, cut), heading });
      rest = "   " + rest.slice(cut).trimStart();
    }
    lines.push({ text: rest, heading });
  }
  // the card grows with its text
  const height = Math.max(h, 44 + lines.length * 16);
  return [
    canvas.rect(0, 0, w, height, { fill: "#ffffffff", stroke: style.color, strokeWidth: style.width, radius: 8 }),
    canvas.text(12, 22, String(args.properties.title), { size: 14, color: "#0f172aff", weight: 700 }),
    ...(source ? [] : [canvas.text(12, 46, "nothing to show yet", { size: 11, color: "#64748bff" })]),
    ...lines.flatMap((l, i) => (l.text ? [canvas.text(12, 46 + i * 16, l.text, { size: l.heading ? 13 : 11, color: "#0f172aff", weight: l.heading ? 700 : 400 })] : [])),
  ];"##,
    },
    Builtin {
        key: "line-chart",
        name: "Line chart",
        category: DASHBOARD,
        size: (280, 160),
        base: ConstructionBase::Box,
        properties: &[Prop::Text("title", "Title", "Trend"), Prop::Text("values", "Values (comma separated)", "3,5,4,8,7,10"), Prop::Text("field", "Field of each row", "")],
        hotspot: None,
        inputs: &[("values", "Values")],
        outputs: &[],
        refresh_ms: None,
        helpers: SERIES,
        body: r##"const data = numbers(args.inputs.values ?? args.properties.values, args.properties.field);
  const low = Math.min(0, ...data), high = Math.max(low + 1, ...data);
  const x = (i) => 12 + (i * (w - 24)) / Math.max(1, data.length - 1);
  const y = (v) => h - 12 - ((v - low) / (high - low)) * (h - 40);
  return [
    canvas.rect(0, 0, w, h, { fill: "#ffffffff", stroke: style.color, strokeWidth: style.width, radius: 8 }),
    label(10, 18, args.properties.title, 13, "#0f172aff", 700),
    label(w - 70, 18, data.length ? data[data.length - 1] : "no data", 13),
    canvas.line(12, y(0), w - 12, y(0), { color: "#cbd5e1ff", width: 1 }),
    ...(data.length > 1 ? [canvas.path(data.map((v, i) => [x(i), y(v)]), { color: style.color, width: Math.max(1, style.width) })] : []),
    ...data.map((v, i) => canvas.circle(x(i), y(v), 2.5, { fill: style.color })),
  ];"##,
    },
    Builtin {
        key: "pie-chart",
        name: "Pie chart",
        category: DASHBOARD,
        size: (260, 180),
        base: ConstructionBase::Box,
        properties: &[Prop::Text("title", "Title", "Share"), Prop::Text("values", "Values (comma separated)", "5,3,2"), Prop::Text("field", "Value field of each row", ""), Prop::Text("name", "Name field of each row", "")],
        hotspot: None,
        inputs: &[("values", "Values")],
        outputs: &[],
        refresh_ms: None,
        helpers: SERIES,
        body: r##"const source = args.inputs.values ?? args.properties.values;
  const items = list(source).map((r, i) => ({ value: numberOf(r, args.properties.field), name: String(r?.[args.properties.name] ?? `#${i + 1}`) }))
    .filter((s) => Number.isFinite(s.value) && s.value > 0);
  const total = items.reduce((sum, s) => sum + s.value, 0);
  const colors = ["#2563ebff", "#16a34aff", "#f59e0bff", "#dc2626ff", "#7c3aedff", "#0891b2ff", "#db2777ff", "#65a30dff"];
  const r = Math.max(10, Math.min((h - 40) / 2, w / 4)), cx = r + 12, cy = 28 + r;
  let angle = -Math.PI / 2;
  const slices = items.map((s, i) => {
    const to = angle + (s.value / total) * Math.PI * 2;
    const steps = Math.max(2, Math.ceil((to - angle) * 20));
    const arc = Array.from({ length: steps + 1 }, (_, k) => {
      const a = angle + ((to - angle) * k) / steps;
      return [cx + Math.cos(a) * r, cy + Math.sin(a) * r];
    });
    angle = to;
    return canvas.path([[cx, cy], ...arc], { close: true, fill: colors[i % colors.length], color: "#ffffffff", width: 1 });
  });
  return [
    canvas.rect(0, 0, w, h, { fill: "#ffffffff", stroke: style.color, strokeWidth: style.width, radius: 8 }),
    label(10, 18, args.properties.title, 13, "#0f172aff", 700),
    ...slices,
    ...items.slice(0, Math.floor((h - 30) / 16)).flatMap((s, i) => [
      canvas.rect(cx + r + 14, 30 + i * 16, 9, 9, { fill: colors[i % colors.length] }),
      label(cx + r + 28, 39 + i * 16, `${s.name} ${Math.round((100 * s.value) / total)}%`, 11),
    ]),
  ];"##,
    },
    Builtin {
        key: "gauge",
        name: "Gauge",
        category: DASHBOARD,
        size: (200, 130),
        base: ConstructionBase::Box,
        properties: &[Prop::Text("title", "Title", "Load"), Prop::Number("value", "Value", 40.0), Prop::Number("min", "Minimum", 0.0), Prop::Number("max", "Maximum", 100.0)],
        hotspot: None,
        inputs: &[("value", "Value")],
        outputs: &[],
        refresh_ms: None,
        helpers: SERIES,
        body: r##"const fed = Number(args.inputs.value ?? NaN);
  const value = Number.isFinite(fed) ? fed : num("value", 0);
  const min = num("min", 0), max = num("max", 100);
  const t = Math.max(0, Math.min(1, (value - min) / (max - min || 1)));
  const r = Math.max(10, Math.min(w / 2 - 14, h - 52)), cx = w / 2, cy = h - 24;
  const arc = (to) => Array.from({ length: 41 }, (_, i) => {
    const a = Math.PI + (Math.PI * to * i) / 40;
    return [cx + Math.cos(a) * r, cy + Math.sin(a) * r];
  });
  return [
    canvas.rect(0, 0, w, h, { fill: "#ffffffff", stroke: style.color, strokeWidth: style.width, radius: 8 }),
    label(10, 18, args.properties.title, 13, "#0f172aff", 700),
    canvas.path(arc(1), { color: "#e2e8f0ff", width: 10 }),
    ...(t > 0 ? [canvas.path(arc(t), { color: style.color, width: 10 })] : []),
    label(cx - 14, cy, Math.round(value * 100) / 100, 20, "#0f172aff", 700),
  ];"##,
    },
    Builtin {
        key: "http-source",
        name: "Web data",
        category: DATA,
        size: (240, 90),
        base: ConstructionBase::Box,
        properties: &[Prop::Text("title", "Title", "Web data"), Prop::Text("url", "URL", ""), Prop::Choice("format", "Format", &["json", "xml", "text", "lines", "base64"]), Prop::Text("path", "Select (e.g. items.0.price)", ""), Prop::Number("interval", "Refresh every (s)", 30.0)],
        hotspot: None,
        inputs: &[],
        outputs: &[("data", "Data")],
        refresh_ms: Some(1000),
        helpers: SOURCE,
        body: r##"const url = String(args.properties.url ?? "").trim();
  const format = args.properties.format;
  return await refresh(args, url && `${format}\n${url}`, async () => {
    const response = await args.http.fetch(url, format === "base64" ? { encoding: "base64" } : {});
    if (!response.ok) throw new Error(`HTTP ${response.status} ${response.statusText}`);
    return parse(format, await response.text());
  }, w, h, style);"##,
    },
    Builtin {
        key: "file-source",
        name: "File data",
        category: DATA,
        size: (240, 90),
        base: ConstructionBase::Box,
        properties: &[Prop::Text("title", "Title", "File data"), Prop::File("file", "File path", &[]), Prop::Choice("format", "Format", &["json", "xml", "text", "lines", "base64"]), Prop::Text("path", "Select (e.g. items.0.price)", ""), Prop::Number("interval", "Refresh every (s)", 30.0)],
        hotspot: None,
        inputs: &[],
        outputs: &[("data", "Data")],
        refresh_ms: Some(1000),
        helpers: SOURCE,
        body: r##"const file = String(args.properties.file ?? "").trim();
  const format = args.properties.format;
  return await refresh(args, file && `${format}\n${file}`, async () => parse(format, await args.fs.readFile(file, format === "base64" ? "base64" : "utf8")), w, h, style);"##,
    },
    Builtin {
        key: "fuel-prices",
        name: "Fuel prices",
        category: DATA,
        size: (320, 150),
        base: ConstructionBase::Box,
        properties: &[Prop::Choice("fuel", "Fuel", &["GASOLINE", "REGULAR_UNLEADED", "MIDGRADE", "PREMIUM", "SP95", "SP95_E10", "SP98", "DIESEL", "LPG"]), Prop::Number("radius", "Within (km, at most 50)", 5.0), Prop::Number("hours", "Look again every (hours)", 12.0), Prop::Button("run", "Look now"), Prop::Reference("key", "apikey", "API key name (Data ▸ API keys)"), Prop::Text("service", "Service address", "https://places.googleapis.com/v1/places:searchNearby")],
        hotspot: None,
        inputs: &[("location", "Location"), ("run", "Run")],
        outputs: &[("rows", "Rows")],
        refresh_ms: Some(1000),
        helpers: FUEL,
        body: r##"const s = fuelState(args);
  const place = args.inputs.location;
  const fuel = args.properties.fuel;
  const radius = Math.max(0.1, Math.min(50, num("radius", 5)));
  const every = Math.max(1, num("hours", 12)) * 3600000;
  const pressed = Math.max(Number(args.properties.run) || 0, runSignal(s, args, s.pressed));
  const service = String(args.properties.service).trim();
  const key = String(args.properties.key ?? "").trim();
  const query = place ? JSON.stringify([place.lat, place.lon, radius, fuel, service, key]) : "";
  // refused or not set up yet: nothing was asked, so try again soon
  const wait = s.blocked ? 3000 : s.error ? Math.min(every, 900000) : every;
  if (query && !s.busy && (query !== s.query || pressed > s.pressed || Date.now() - s.at >= wait)) {
    s.busy = true;
    s.query = query;
    s.at = Date.now();
    s.pressed = pressed;
    try {
      const response = await args.http.fetch(service, {
        method: "POST",
        apiKey: key,
        headers: {
          "content-type": "application/json",
          "x-goog-fieldmask": "places.id,places.displayName,places.shortFormattedAddress,places.location,places.fuelOptions",
        },
        body: JSON.stringify({
          includedTypes: ["gas_station"],
          maxResultCount: 20,
          rankPreference: "DISTANCE",
          locationRestriction: { circle: { center: { latitude: place.lat, longitude: place.lon }, radius: radius * 1000 } },
        }),
      });
      const body = JSON.parse((await response.text()) || "{}");
      if (!response.ok) throw new Error("the service answered " + response.status + ": " + (body.error?.message ?? "no details"));
      const found = body.places ?? [];
      Object.assign(s, priced(found, fuel, place), { stations: found.length, error: "", blocked: false });
    } catch (e) {
      s.error = String(e.message ?? e);
      s.blocked = /permission required|no API key|name an API key/.test(s.error);
      s.rows = [];
      s.stations = 0;
    } finally {
      s.busy = false;
    }
  }
  args.outputs.rows = query ? s.rows : [];
  const fit = Math.max(8, Math.floor((w - 24) / 6.4));
  const status = !query ? "link a Location with a chosen place"
    : s.busy ? "looking…"
    : s.error ? s.error
    : s.rows.length ? s.rows.length + " of " + s.stations + " stations have a price · median " + s.median + " " + s.rows[0].currency
    : s.stations ? "no prices for this fuel at the " + s.stations + " stations found" : "no stations found";
  const lines = status.match(new RegExp(".{1," + fit + "}(\\s|$)|.{1," + fit + "}", "g"))?.slice(0, 3) ?? [];
  return [
    canvas.rect(0, 0, w, h, { fill: style.fill, stroke: s.error ? "#dc2626ff" : style.color, strokeWidth: style.width, radius: 10 }),
    canvas.text(12, 22, "Fuel prices", { size: 14, color: "#0f172aff", weight: 700 }),
    ...lines.map((line, i) => canvas.text(12, 42 + i * 14, line, { size: 11, color: s.error ? "#b91c1cff" : "#334155ff" })),
    ...(query && !s.error ? s.rows.slice(0, 3) : []).map((r, i) =>
      canvas.text(12, 88 + i * 15, (r.price + " " + r.currency + "  " + r.station).slice(0, fit), { size: 11, color: "#0f172aff" })),
    canvas.text(12, h - 8, "Google Maps", { size: 12, color: "#1f1f1fff" }),
  ];"##,
    },
    Builtin {
        key: "sql-source",
        name: "Database query",
        category: DATA,
        size: (240, 90),
        base: ConstructionBase::Box,
        properties: &[Prop::Text("title", "Title", "Database query"), Prop::Reference("connection", "db-connection", "Connection name"), Prop::Lines("sql", "SQL query", ""), Prop::Text("path", "Select (e.g. items.0.price)", ""), Prop::Number("interval", "Refresh every (s)", 30.0)],
        hotspot: None,
        inputs: &[],
        outputs: &[("data", "Data")],
        refresh_ms: Some(1000),
        helpers: SOURCE,
        body: r##"const connection = String(args.properties.connection ?? "").trim();
  const sql = String(args.properties.sql ?? "").trim();
  return await refresh(args, connection && sql && `${connection}\n${sql}`, async () => (await args.db.query(connection, sql)).rows, w, h, style);"##,
    },
    Builtin {
        key: "table-file",
        name: "Table file",
        category: TABLES,
        size: (320, 150),
        base: ConstructionBase::Box,
        properties: &[Prop::Text("title", "Title", "Table file"), Prop::File("file", "File path (csv, xlsx, xls, ods, html)", TABLE_FILES), Prop::Choice("format", "Format", &["auto", "csv", "tsv", "xlsx", "xls", "ods", "html"]), Prop::Text("sheet", "Sheet or table (name or number)", ""), Prop::Check("header", "First row names the columns", true), Prop::Text("delimiter", "CSV delimiter (empty: guessed)", ""), Prop::Number("interval", "Refresh every (s)", 30.0), Prop::Reference("key", "column", "Primary key columns (empty: always add)")],
        hotspot: None,
        inputs: &[("records", "Records to write")],
        outputs: &[("rows", "Rows"), ("json", "JSON (objects)"), ("lists", "Rows as lists"), ("headers", "Headers")],
        refresh_ms: Some(1000),
        helpers: TABLE,
        body: r##"const file = String(args.properties.file ?? "").trim();
  const every = Math.max(1, num("interval", 30)) * 1000;
  const options = reading(args);
  // nothing is written until something is linked and the file is named
  const linked = args.inputs.records !== undefined && args.inputs.records !== null;
  const written = file && linked ? await upsert(args, file, options, every) : undefined;
  const drawn = await source(args, file && JSON.stringify([file, options]), every, () => args.table.read(file, options), "set the file in Properties", w, h, style, written);
  shapes(args, file ? cache.get(args.id)?.table : undefined);
  return drawn;"##,
    },
    Builtin {
        key: "table-parse",
        name: "Table from content",
        category: TABLES,
        size: (320, 150),
        base: ConstructionBase::Box,
        properties: &[Prop::Text("title", "Title", "Table from content"), Prop::Lines("content", "Content (CSV, TSV or HTML; used while nothing is linked)", "item,qty,price\nDesk,2,129.5\nChair,8,40\nLamp,5,22"), Prop::Choice("format", "Format", &["auto", "csv", "tsv", "xlsx", "xls", "ods", "html"]), Prop::Text("sheet", "Sheet or table (name or number)", ""), Prop::Check("header", "First row names the columns", true), Prop::Text("delimiter", "CSV delimiter (empty: guessed)", "")],
        hotspot: None,
        inputs: &[("data", "Text or binary")],
        outputs: &[("rows", "Rows")],
        refresh_ms: None,
        helpers: TABLE,
        body: r##"const linked = args.inputs.data;
  const data = linked === undefined || linked === null ? String(args.properties.content ?? "") : linked;
  const options = reading(args);
  const empty = typeof data === "string" && !data.trim();
  return await source(args, empty ? "" : JSON.stringify([data, options]), Infinity, () => args.table.parse(data, options), "paste content in Properties or link it", w, h, style);"##,
    },
    Builtin {
        key: "csv-json",
        name: "CSV to JSON",
        category: TABLES,
        size: (320, 150),
        base: ConstructionBase::Box,
        properties: &[Prop::Text("title", "Title", "CSV to JSON"), Prop::Lines("content", "CSV text (used while nothing is linked)", "item,qty,price\nbread,2,3.5\nmilk,6,1.2"), Prop::Check("header", "First row names the columns", true), Prop::Text("delimiter", "Delimiter (empty: guessed; or tab)", "")],
        hotspot: None,
        inputs: &[("text", "CSV text")],
        outputs: &[("json", "JSON (objects)"), ("lists", "Rows as lists"), ("headers", "Headers")],
        refresh_ms: None,
        helpers: TABLE,
        body: r##"const linked = args.inputs.text;
  const data = linked === undefined || linked === null ? String(args.properties.content ?? "") : linked;
  const options = { format: "csv", header: !!args.properties.header, delimiter: String(args.properties.delimiter ?? "") };
  const key = typeof data === "string" && !data.trim() ? "" : JSON.stringify([data, options]);
  const drawn = await source(args, key, Infinity, () => args.table.parse(data, options), "paste CSV in Properties or link it", w, h, style);
  delete args.outputs.rows;
  shapes(args, key ? cache.get(args.id)?.table : undefined);
  return drawn;"##,
    },
    Builtin {
        key: "json-table",
        name: "JSON to table",
        category: TABLES,
        size: (380, 190),
        base: ConstructionBase::Box,
        properties: &[Prop::Text("title", "Title", "JSON to table"), Prop::Lines("content", "JSON (used while nothing is linked)", "{\"shop\": \"Corner\", \"orders\": [{\"id\": 1, \"customer\": {\"name\": \"Ana\"}, \"total\": 12.5}, {\"id\": 2, \"customer\": {\"name\": \"Dan\"}, \"total\": 7}]}"), Prop::Text("rows", "Rows are the items at (path; empty: the top)", "orders"), Prop::Edited("columns", "Columns (title = path; empty: all)", "", "json-columns"), Prop::Text("delimiter", "CSV delimiter (empty: comma; or tab)", "")],
        hotspot: None,
        inputs: &[("json", "JSON")],
        outputs: &[("rows", "Rows"), ("csv", "CSV text"), ("headers", "Headers")],
        refresh_ms: None,
        helpers: TABLE,
        body: r##"const linked = args.inputs.json;
  const data = linked === undefined || linked === null ? String(args.properties.content ?? "") : linked;
  try {
    const source = args.json.read(data);
    if (typeof source === "string" && source.trim()) throw new Error("this is text, not JSON");
    const path = String(args.properties.rows ?? "").trim();
    const mapped = args.json.map(source === "" ? null : source, path, args.properties.columns);
    if (mapped.noRows) throw new Error(`nothing at the rows path '${path}'`);
    const headers = mapped.columns.map((c) => c.title);
    args.outputs.rows = mapped.rows;
    args.outputs.headers = headers;
    args.outputs.csv = args.json.csv(mapped.rows, headers, String(args.properties.delimiter ?? ""));
    const gone = mapped.columns.filter((c) => c.missing).map((c) => (c.missing === mapped.rows.length ? c.title : `${c.title} (${c.missing} rows)`));
    const note = `${mapped.total} rows${mapped.total > mapped.rows.length ? ", cut" : ""}`;
    return card(args, w, h, style, note, "", mapped.rows, 1, gone.length ? clip(`missing: ${gone.join(", ")}`, w) : "");
  } catch (e) {
    args.outputs.rows = [];
    args.outputs.headers = [];
    args.outputs.csv = "";
    return card(args, w, h, style, "", String(e.message ?? e));
  }"##,
    },
    Builtin {
        key: "table",
        name: "Table",
        category: TABLES,
        size: (420, 220),
        base: ConstructionBase::Box,
        properties: &[Prop::Text("title", "Title", "Table"), Prop::Lines("columns", "Columns (*, name, name as Title, -name)", "*"), Prop::Number("first", "First row shown", 1.0), Prop::Check("wrap", "Wrap long text (rows and card grow)", false), Prop::Text("note", "Source note", "")],
        hotspot: None,
        inputs: &[("rows", "Rows")],
        outputs: &[],
        refresh_ms: None,
        helpers: TABLE,
        body: r##"return framed(args, w, h, style, () => {
    const data = args.table.select(args.inputs.rows, args.properties.columns);
    const first = Math.max(1, Math.min(data.length, Math.round(num("first", 1))));
    const note = String(args.properties.note ?? "").trim();
    const shown = Math.max(0, Math.floor((h - 50 - (note ? 18 : 0)) / 18));
    const last = Math.min(data.length, first - 1 + shown);
    if (args.properties.wrap) return { data, first, source: note, wrap: true, note: `${data.length} rows` };
    return { data, first, source: note, note: data.length > last - first + 1 ? `rows ${first}-${last} of ${data.length}` : `${data.length} rows` };
  });"##,
    },
    Builtin {
        key: "table-select",
        name: "Select columns",
        category: TABLES,
        size: (300, 150),
        base: ConstructionBase::Box,
        properties: &[Prop::Text("title", "Title", "Select columns"), Prop::Lines("columns", "Columns (*, name, name as Title, -name; one per line)", "*")],
        hotspot: None,
        inputs: &[("rows", "Rows")],
        outputs: &[("rows", "Rows")],
        refresh_ms: None,
        helpers: TABLE,
        body: r##"return framed(args, w, h, style, () => {
    const data = args.table.select(args.inputs.rows, args.properties.columns);
    args.outputs.rows = data;
    return { data, note: `${data.length} rows · ${args.table.columns(data).length} columns` };
  });"##,
    },
    Builtin {
        key: "table-filter",
        name: "Filter rows",
        category: TABLES,
        size: (300, 150),
        base: ConstructionBase::Box,
        properties: &[Prop::Text("title", "Title", "Filter rows"), Prop::Lines("conditions", "Conditions, one per line (price > 10, name contains an, note is empty)", ""), Prop::Choice("match", "A row must satisfy", &["all", "any"])],
        hotspot: None,
        inputs: &[("rows", "Rows")],
        outputs: &[("rows", "Rows")],
        refresh_ms: None,
        helpers: TABLE,
        body: r##"return framed(args, w, h, style, () => {
    const all = args.table.rows(args.inputs.rows);
    const data = args.table.filter(all, args.properties.conditions, args.properties.match);
    args.outputs.rows = data;
    return { data, note: `${data.length} of ${all.length} rows` };
  });"##,
    },
    Builtin {
        key: "table-join",
        name: "Join tables",
        category: TABLES,
        size: (340, 160),
        base: ConstructionBase::Box,
        properties: &[Prop::Text("title", "Title", "Join tables"), Prop::Lines("on", "Join on (left column = right column, one per line)", ""), Prop::Choice("type", "Join", &["inner", "left", "right", "full", "semi", "anti"])],
        hotspot: None,
        inputs: &[("left", "Left"), ("right", "Right")],
        outputs: &[("rows", "Rows")],
        refresh_ms: None,
        helpers: TABLE,
        body: r##"return framed(args, w, h, style, () => {
    const left = args.table.rows(args.inputs.left), right = args.table.rows(args.inputs.right);
    const on = String(args.properties.on ?? "").trim();
    // without a choice: the columns both sides have
    const shared = args.table.columns(left).filter((c) => args.table.columns(right).includes(c));
    if (left.length && right.length && !on && !shared.length) throw new Error("name the columns to join on in Properties");
    const data = args.table.join(left, right, on || shared.slice(0, 1), args.properties.type);
    args.outputs.rows = data;
    return { data, note: `${left.length} + ${right.length} → ${data.length} rows` };
  });"##,
    },
    Builtin {
        key: "interval",
        name: "Interval",
        category: SOURCES,
        size: (150, 70),
        base: ConstructionBase::Point,
        properties: &[Prop::Number("every", "Every (ms)", 1000.0), Prop::Check("running", "Running", true)],
        hotspot: None,
        inputs: &[("running", "Running (on/off)")],
        outputs: &[("out", "Out")],
        refresh_ms: Some(100),
        helpers: STREAM,
        body: concat!(switched!(), r##"const every = Math.max(100, num("every", 1000));
  const running = switched(args.inputs.running, !!args.properties.running);
  const s = state(args, () => ({ n: 0, due: Date.now() + every }));
  if (!running) s.due = Date.now() + every;
  else if (Date.now() >= s.due) {
    s.last = s.n++;
    args.emit("out", s.last);
    s.due = Math.max(s.due + every, Date.now());
  }
  return card(w, h, style, "interval", `every ${every} ms${running ? "" : " · stopped"}`, s.last);"##),
    },
    Builtin {
        key: "switch",
        name: "Switches",
        category: SOURCES,
        size: (150, 70),
        base: ConstructionBase::Point,
        properties: &[Prop::Number("count", "Switches", 2.0), Prop::Check("a", "Switch A", false), Prop::Check("b", "Switch B", false), Prop::Check("c", "Switch C", false), Prop::Check("d", "Switch D", false), Prop::Text("more", "Others that are on (e, f, …)", "")],
        hotspot: None,
        inputs: &[("set_a", "Set")],
        outputs: &[("a", "")],
        refresh_ms: None,
        helpers: STREAM,
        body: concat!(switched!(), counted!(), r##"const s = state(args, () => ({}));
  const count = counted(args.properties.count);
  const lettered = (n) => {
    let out = "";
    for (; n > 0; n = Math.floor(n / 26)) out = String.fromCharCode(97 + (--n % 26)) + out;
    return out;
  };
  const more = new Set(String(args.properties.more ?? "").split(",").map((k) => k.trim().toLowerCase()));
  const height = Math.max(h, (count + 1) * ROW);
  const rows = [];
  for (let i = 0; i < count; i++) {
    const key = lettered(i + 1);
    const set = i < 4 ? !!args.properties[key] : more.has(key);
    const fed = args.inputs["set_" + key];
    const on = switched(fed, set);
    const locked = switched(fed, null) !== null;
    // a linked switch says nothing until its source has
    if (fed !== "pending" && s[key] !== on) args.emit(key, (s[key] = on));
    const y = (height * (i + 1)) / (count + 1);
    rows.push(
      canvas.rect(12, y - 8, 30, 16, { fill: on ? (locked ? "#86efacff" : "#16a34aff") : "#cbd5e1ff", stroke: "#475569ff", strokeWidth: 1, radius: 8 }),
      canvas.circle(on ? 34 : 20, y, 6, { fill: "#ffffffff", stroke: "#475569ff", strokeWidth: 1 }),
      canvas.text(50, y + 4, key.toUpperCase() + (on ? " on" : " off") + (locked ? " (input)" : ""), { size: 11, color: "#334155ff" }),
    );
  }
  return [canvas.rect(0, 0, w, height, { fill: style.fill, stroke: style.color, strokeWidth: style.width, radius: 8 }), ...rows];"##),
    },
    Builtin {
        key: "push-button",
        name: "Push button",
        category: SOURCES,
        size: (110, 110),
        base: ConstructionBase::Point,
        properties: &[Prop::Text("label", "Label", "Push"), Prop::Button("press", "Push"), Prop::Check("down", "Held down", false), Prop::Number("count", "Buttons", 1.0), Prop::Number("which", "Button pushed last", 1.0)],
        hotspot: None,
        inputs: &[],
        outputs: &[("pulse", "Pulse (counts the pushes)"), ("down", "Held down")],
        refresh_ms: None,
        helpers: STREAM,
        body: concat!(counted!(), r##"const s = state(args, () => ({ counts: [] }));
  const count = counted(args.properties.count);
  const press = Number(args.properties.press) || 0;
  const down = !!args.properties.down;
  const which = Math.min(count, counted(args.properties.which));
  const port = (i) => (i ? "pulse" + (i + 1) : "pulse");
  for (let i = 0; i < count; i++) if (s.counts[i] === undefined) args.emit(port(i), (s.counts[i] = 0));
  // what was pressed before this run (or before the document opened) is not a push
  if (s.seen === undefined) s.seen = press;
  else if (press !== s.seen) {
    s.seen = press;
    args.emit(port(which - 1), ++s.counts[which - 1]);
  }
  if (s.down !== down) args.emit("down", (s.down = down));
  const label = String(args.properties.label ?? "").slice(0, Math.max(3, Math.floor((w - 20) / 7)));
  const button = (x, y, r, held) => [
    canvas.circle(x, y, r + (count > 1 ? 2 : 5), { fill: "#cbd5e1ff", stroke: "#94a3b8ff", strokeWidth: 1.5 }),
    canvas.circle(x, y + (held ? 2 : 0), r, { fill: held ? "#b91c1cff" : "#dc2626ff", stroke: "#7f1d1dff", strokeWidth: 1.5 }),
  ];
  const card = (height) => canvas.rect(0, 0, w, height, { fill: style.fill, stroke: style.color, strokeWidth: style.width, radius: 10 });
  if (count === 1) {
    return [
      card(h),
      ...button(w / 2, h / 2 - 8, Math.max(8, Math.min(w, h) * 0.32), down),
      canvas.text(10, h - 10, label + " · " + s.counts[0], { size: 11, color: "#334155ff" }),
    ];
  }
  // one row per button, level with its output; the last output is "held"
  const height = Math.max(h, (count + 2) * ROW);
  const rows = [];
  for (let i = 0; i < count; i++) {
    const y = (height * (i + 1)) / (count + 2);
    // the label gives way, never the number and the count
    const tail = " " + (i + 1) + " · " + s.counts[i];
    const room = Math.max(1, Math.floor((w - 42) / 6) - tail.length);
    rows.push(
      ...button(22, y, 9, down && which === i + 1),
      canvas.text(40, y + 4, String(args.properties.label ?? "").slice(0, room) + tail, { size: 11, color: "#334155ff" }),
    );
  }
  return [card(height), ...rows];"##),
    },
    Builtin {
        key: "map",
        name: "Map",
        category: OPERATORS,
        size: (150, 70),
        base: ConstructionBase::Point,
        properties: &[Prop::Text("expression", "Expression of value, index", "value")],
        hotspot: None,
        inputs: &[("in", "In")],
        outputs: &[("out", "Out")],
        refresh_ms: None,
        helpers: STREAM,
        body: r##"const source = String(args.properties.expression);
  const f = expression(source, "value", "index");
  return operate(args, w, h, style, "map", source, (v, send, s) => send(f(v, (s.index = (s.index ?? -1) + 1))));"##,
    },
    Builtin {
        key: "flat-map",
        name: "Flat map",
        category: OPERATORS,
        size: (150, 70),
        base: ConstructionBase::Point,
        properties: &[Prop::Text("expression", "List from value, index", "value")],
        hotspot: None,
        inputs: &[("in", "In")],
        outputs: &[("out", "Out")],
        refresh_ms: None,
        helpers: STREAM,
        body: r##"const source = String(args.properties.expression);
  const f = expression(source, "value", "index");
  // a list goes out element by element (one level), anything else as it is
  return operate(args, w, h, style, "flatMap", source, (v, send, s) => [f(v, (s.index = (s.index ?? -1) + 1))].flat().forEach(send));"##,
    },
    Builtin {
        key: "filter",
        name: "Filter",
        category: OPERATORS,
        size: (150, 70),
        base: ConstructionBase::Point,
        properties: &[Prop::Text("expression", "Keep when (value, index)", "true")],
        hotspot: None,
        inputs: &[("in", "In")],
        outputs: &[("out", "Out")],
        refresh_ms: None,
        helpers: STREAM,
        body: r##"const source = String(args.properties.expression);
  const f = expression(source, "value", "index");
  return operate(args, w, h, style, "filter", source, (v, send, s) => f(v, (s.index = (s.index ?? -1) + 1)) && send(v));"##,
    },
    Builtin {
        key: "scan",
        name: "Scan",
        category: OPERATORS,
        size: (150, 70),
        base: ConstructionBase::Point,
        properties: &[Prop::Text("expression", "Next from acc, value", "acc + value"), Prop::Text("seed", "Start (JSON)", "0")],
        hotspot: None,
        inputs: &[("in", "In")],
        outputs: &[("out", "Out")],
        refresh_ms: None,
        helpers: STREAM,
        body: r##"const source = String(args.properties.expression);
  const f = expression(source, "acc", "value");
  return operate(args, w, h, style, "scan", source, (v, send, s) => send((s.acc = f(s.acc, v))), () => ({ acc: JSON.parse(String(args.properties.seed)) }));"##,
    },
    Builtin {
        key: "take",
        name: "Take",
        category: OPERATORS,
        size: (150, 70),
        base: ConstructionBase::Point,
        properties: &[Prop::Number("amount", "Packets", 5.0)],
        hotspot: None,
        inputs: &[("in", "In")],
        outputs: &[("out", "Out")],
        refresh_ms: None,
        helpers: STREAM,
        body: r##"const n = num("amount", 5);
  return operate(args, w, h, style, "take", `first ${n}`, (v, send, s) => (s.seen = (s.seen ?? 0) + 1) <= n && send(v));"##,
    },
    Builtin {
        key: "skip",
        name: "Skip",
        category: OPERATORS,
        size: (150, 70),
        base: ConstructionBase::Point,
        properties: &[Prop::Number("amount", "Packets", 1.0)],
        hotspot: None,
        inputs: &[("in", "In")],
        outputs: &[("out", "Out")],
        refresh_ms: None,
        helpers: STREAM,
        body: r##"const n = num("amount", 1);
  return operate(args, w, h, style, "skip", `first ${n}`, (v, send, s) => (s.seen = (s.seen ?? 0) + 1) > n && send(v));"##,
    },
    Builtin {
        key: "distinct",
        name: "Distinct until changed",
        category: OPERATORS,
        size: (150, 70),
        base: ConstructionBase::Point,
        properties: &[],
        hotspot: None,
        inputs: &[("in", "In")],
        outputs: &[("out", "Out")],
        refresh_ms: None,
        helpers: STREAM,
        body: r##"return operate(args, w, h, style, "distinct", "until changed", (v, send, s) => {
    const text = JSON.stringify(v);
    if (text !== s.previous) send(v);
    s.previous = text;
  });"##,
    },
    Builtin {
        key: "pairwise",
        name: "Pairwise",
        category: OPERATORS,
        size: (150, 70),
        base: ConstructionBase::Point,
        properties: &[],
        hotspot: None,
        inputs: &[("in", "In")],
        outputs: &[("out", "Out")],
        refresh_ms: None,
        helpers: STREAM,
        body: r##"return operate(args, w, h, style, "pairwise", "previous, current", (v, send, s) => {
    if ("previous" in s) send([s.previous, v]);
    s.previous = v;
  });"##,
    },
    Builtin {
        key: "buffer",
        name: "Buffer",
        category: OPERATORS,
        size: (150, 70),
        base: ConstructionBase::Point,
        properties: &[Prop::Number("amount", "Packets per group", 3.0)],
        hotspot: None,
        inputs: &[("in", "In")],
        outputs: &[("out", "Out")],
        refresh_ms: None,
        helpers: STREAM,
        body: r##"const n = Math.max(1, num("amount", 3));
  return operate(args, w, h, style, "buffer", (s) => `${s.held.length} of ${n}`, (v, send, s) => {
    s.held.push(v);
    if (s.held.length >= n) send(s.held.splice(0));
  }, () => ({ held: [] }));"##,
    },
    Builtin {
        key: "delay",
        name: "Delay",
        category: OPERATORS,
        size: (150, 70),
        base: ConstructionBase::Point,
        properties: &[Prop::Number("ms", "Delay (ms)", 1000.0)],
        hotspot: None,
        inputs: &[("in", "In")],
        outputs: &[("out", "Out")],
        refresh_ms: Some(100),
        helpers: STREAM,
        body: r##"const ms = Math.max(0, num("ms", 1000));
  const s = state(args, () => ({ held: [] }));
  for (const value of args.receive("in")) s.held.push({ at: Date.now() + ms, value });
  while (s.held.length > 0 && s.held[0].at <= Date.now()) args.emit("out", (s.last = s.held.shift().value));
  return card(w, h, style, "delay", `${ms} ms · ${s.held.length} waiting`, s.last);"##,
    },
    Builtin {
        key: "debounce",
        name: "Debounce",
        category: OPERATORS,
        size: (150, 70),
        base: ConstructionBase::Point,
        properties: &[Prop::Number("ms", "Quiet time (ms)", 500.0)],
        hotspot: None,
        inputs: &[("in", "In")],
        outputs: &[("out", "Out")],
        refresh_ms: Some(100),
        helpers: STREAM,
        body: r##"const ms = Math.max(0, num("ms", 500));
  const s = state(args, () => ({}));
  for (const value of args.receive("in")) s.pending = { at: Date.now() + ms, value };
  if (s.pending && s.pending.at <= Date.now()) {
    args.emit("out", (s.last = s.pending.value));
    s.pending = null;
  }
  return card(w, h, style, "debounce", `after ${ms} ms of quiet`, s.last);"##,
    },
    Builtin {
        key: "throttle",
        name: "Throttle",
        category: OPERATORS,
        size: (150, 70),
        base: ConstructionBase::Point,
        properties: &[Prop::Number("ms", "Window (ms)", 1000.0)],
        hotspot: None,
        inputs: &[("in", "In")],
        outputs: &[("out", "Out")],
        refresh_ms: None,
        helpers: STREAM,
        body: r##"const ms = Math.max(0, num("ms", 1000));
  return operate(args, w, h, style, "throttle", `one per ${ms} ms`, (v, send, s) => {
    if (Date.now() < (s.open ?? 0)) return;
    s.open = Date.now() + ms;
    send(v);
  });"##,
    },
    Builtin {
        key: "duplicate",
        name: "Duplicate",
        category: OPERATORS,
        size: (150, 70),
        base: ConstructionBase::Point,
        properties: &[Prop::Number("count", "Outputs (1-4)", 2.0)],
        hotspot: None,
        inputs: &[("in", "In")],
        outputs: &[("a", "A"), ("b", "B"), ("c", "C"), ("d", "D")],
        refresh_ms: None,
        helpers: STREAM,
        body: r##"const used = ports(args);
  const s = state(args, () => ({}));
  for (const value of args.receive("in")) {
    s.last = value;
    for (const key of used) args.emit(key, value);
  }
  return card(w, h, style, "duplicate", `to ${used.join(", ").toUpperCase()}`, s.last);"##,
    },
    Builtin {
        key: "log",
        name: "Log",
        category: OPERATORS,
        size: (150, 120),
        base: ConstructionBase::Point,
        properties: &[Prop::Number("amount", "Packets shown", 5.0)],
        hotspot: None,
        inputs: &[("in", "In")],
        outputs: &[("out", "Out")],
        refresh_ms: None,
        helpers: STREAM,
        body: r##"const s = state(args, () => ({ seen: [], total: 0 }));
  for (const value of args.receive("in")) {
    s.total += 1;
    s.seen.push(value);
    args.emit("out", value);
  }
  s.seen = s.seen.slice(-Math.max(1, num("amount", 5)));
  const fit = Math.max(4, Math.floor((w - 20) / 6.6));
  return [
    canvas.rect(0, 0, w, h, { fill: style.fill, stroke: style.color, strokeWidth: style.width, radius: 8 }),
    canvas.text(10, 20, `log · ${s.total}`, { size: 13, color: "#0f172aff", weight: 700 }),
    ...s.seen.slice().reverse().slice(0, Math.floor((h - 28) / 15)).map((v, i) =>
      canvas.text(10, 38 + i * 15, shown(v, fit), { size: 11, color: "#1e3a8aff" })),
  ];"##,
    },
    Builtin {
        key: "merge",
        name: "Merge",
        category: COMBINE,
        size: (150, 70),
        base: ConstructionBase::Point,
        properties: &[],
        hotspot: None,
        inputs: &[("a", "A"), ("b", "B"), ("c", "C"), ("d", "D")],
        outputs: &[("out", "Out")],
        refresh_ms: None,
        helpers: STREAM,
        body: r##"const s = state(args, () => ({}));
  for (const key of PORTS) for (const value of args.receive(key)) args.emit("out", (s.last = value));
  return card(w, h, style, "merge", "any input", s.last);"##,
    },
    Builtin {
        key: "zip",
        name: "Zip",
        category: COMBINE,
        size: (150, 70),
        base: ConstructionBase::Point,
        properties: &[Prop::Number("count", "Inputs (1-4)", 2.0)],
        hotspot: None,
        inputs: &[("a", "A"), ("b", "B"), ("c", "C"), ("d", "D")],
        outputs: &[("out", "Out")],
        refresh_ms: None,
        helpers: STREAM,
        body: r##"const used = ports(args);
  const s = state(args, () => ({ queues: { a: [], b: [], c: [], d: [] } }));
  for (const key of used) s.queues[key].push(...args.receive(key));
  // one packet from every input, in the order they came
  while (used.every((key) => s.queues[key].length > 0)) args.emit("out", (s.last = used.map((key) => s.queues[key].shift())));
  return card(w, h, style, "zip", used.map((k) => `${k.toUpperCase()} ${s.queues[k].length}`).join("  "), s.last);"##,
    },
    Builtin {
        key: "combine-latest",
        name: "Combine latest",
        category: COMBINE,
        size: (150, 70),
        base: ConstructionBase::Point,
        properties: &[Prop::Number("count", "Inputs (1-4)", 2.0)],
        hotspot: None,
        inputs: &[("a", "A"), ("b", "B"), ("c", "C"), ("d", "D")],
        outputs: &[("out", "Out")],
        refresh_ms: None,
        helpers: STREAM,
        body: r##"const used = ports(args);
  const s = state(args, () => ({ newest: {} }));
  for (const key of used) {
    for (const value of args.receive(key)) {
      s.newest[key] = value;
      if (used.every((k) => k in s.newest)) args.emit("out", (s.last = used.map((k) => s.newest[k])));
    }
  }
  return card(w, h, style, "combineLatest", `newest of ${used.join(", ").toUpperCase()}`, s.last);"##,
    },
    Builtin {
        key: "json-compose",
        name: "JSON composer",
        category: DATA,
        size: (300, 220),
        base: ConstructionBase::Box,
        properties: &[Prop::Text("title", "Title", "JSON composer"), Prop::Edited("places", "Places (target = input.path, one per line)", "", "json-places")],
        hotspot: None,
        inputs: &[("a", "A"), ("b", "B"), ("c", "C"), ("d", "D"), ("e", "E"), ("f", "F"), ("g", "G"), ("h", "H")],
        outputs: &[("json", "JSON")],
        refresh_ms: None,
        helpers: JSON_CARD,
        body: r##"const ports = ["a", "b", "c", "d", "e", "f", "g", "h"];
  const linked = ports.filter((p) => args.inputs[p] !== undefined && args.inputs[p] !== null);
  try {
    // without a choice: every input under its own letter
    const spec = String(args.properties.places ?? "").trim() || linked.map((p) => `${p} = ${p}`).join("\n");
    const made = args.json.compose(spec, args.inputs, ports);
    args.outputs.json = made.value;
    const missing = made.missing.length ? `missing: ${made.missing.map((m) => m.target).join(", ")}` : "";
    return jsonCard(args, w, h, style, made.value, `${linked.length} inputs`, "", missing);
  } catch (e) {
    args.outputs.json = null;
    return jsonCard(args, w, h, style, null, "", String(e.message ?? e));
  }"##,
    },
    Builtin {
        key: "json-wrap",
        name: "JSON wrapper",
        category: DATA,
        size: (300, 170),
        base: ConstructionBase::Box,
        properties: &[Prop::Text("title", "Title", "JSON wrapper"), Prop::Edited("template", "Template (JSON with \"{{input}}\")", "{\n  \"data\": \"{{input}}\"\n}", "json-template")],
        hotspot: None,
        inputs: &[("in", "In")],
        outputs: &[("json", "JSON")],
        refresh_ms: None,
        helpers: JSON_CARD,
        body: r##"try {
    const made = args.json.wrap(args.properties.template, args.inputs.in);
    const waiting = args.inputs.in === undefined || args.inputs.in === null;
    args.outputs.json = made.value;
    const missing = made.missing.length ? `missing: ${made.missing.join(", ")}` : "";
    return jsonCard(args, w, h, style, made.value, waiting ? "link an input" : "", "", missing);
  } catch (e) {
    args.outputs.json = null;
    return jsonCard(args, w, h, style, null, "", String(e.message ?? e));
  }"##,
    },
    Builtin {
        key: "make-record",
        name: "Make record",
        category: DATA,
        size: (300, 150),
        base: ConstructionBase::Box,
        properties: &[Prop::Text("title", "Title", "Make record")],
        hotspot: None,
        inputs: &[("keys", "Keys"), ("values", "Values")],
        outputs: &[("record", "Record")],
        refresh_ms: None,
        helpers: JSON_CARD,
        body: r##"const { keys, values } = args.inputs;
  const absent = (v) => v === undefined || v === null;
  if (absent(keys) || absent(values) || !Array.isArray(keys) || !Array.isArray(values)) {
    args.outputs.record = null;
    const wrong = [["keys", keys], ["values", values]].filter(([, v]) => !absent(v) && !Array.isArray(v)).map(([n]) => n);
    return jsonCard(args, w, h, style, null, wrong.length ? "" : "link two lists", wrong.length ? `not a list: ${wrong.join(", ")}` : "");
  }
  // as far as the shorter list; a repeated key keeps its last value
  const n = Math.min(keys.length, values.length);
  const record = Object.fromEntries(keys.slice(0, n).map((k, i) => [typeof k === "object" ? JSON.stringify(k) : String(k), values[i]]));
  args.outputs.record = record;
  const left = keys.length === values.length ? "" : `unpaired: ${keys.length - n} keys, ${values.length - n} values`;
  return jsonCard(args, w, h, style, record, `${n} pairs`, "", left);"##,
    },
    Builtin {
        key: "report",
        name: "Report",
        category: DATA,
        size: (300, 130),
        base: ConstructionBase::Box,
        properties: &[Prop::Text("title", "Title", "Report"), Prop::Choice("format", "Format", &["pdf", "png", "md"]), Prop::Button("run", "Make report"), Prop::Check("auto", "Make again when the linked objects change", true), Prop::Check("upstream", "Include what feeds the linked objects", true)],
        hotspot: None,
        inputs: &[("a", "Part 1"), ("b", "Part 2"), ("c", "Part 3"), ("d", "Part 4"), ("run", "Run"), ("auto", "Automatic (on/off)")],
        outputs: &[("file", "Report file")],
        refresh_ms: Some(1000),
        helpers: OUTBOX,
        body: r##"const s = outbox(args);
  if (!s.loaded) {
    s.loaded = true;
    s.memory = await args.memory.load();
  }
  const parts = ["a", "b", "c", "d"].map((k) => args.inputs[k]).filter((v) => v !== undefined && v !== null);
  const title = String(args.properties.title);
  const format = args.properties.format;
  const upstream = !!args.properties.upstream;
  const key = parts.length ? fingerprint(JSON.stringify([title, format, upstream, parts])) : "";
  if (key !== s.content) {
    s.content = key;
    s.since = Date.now();
  }
  const pressed = Math.max(Number(args.properties.run) || 0, runSignal(s, args, s.pressed ?? s.memory?.run ?? 0));
  if (pressed > (s.pressed ?? s.memory?.run ?? 0)) {
    s.pressed = pressed;
    s.wanted = true;
  }
  // by itself only once the linked objects have settled
  const auto = switched(args.inputs.auto, !!args.properties.auto);
  const due = auto && key && key !== s.memory?.key && key !== s.failed && Date.now() - s.since >= 4000;
  if (!s.busy && (s.wanted || due)) {
    s.busy = true;
    s.wanted = false;
    const run = s.pressed ?? s.memory?.run ?? 0;
    try {
      const file = await args.report.make({ format, title, upstream });
      args.outputs.file = file;
      s.memory = { key, run, at: Date.now(), name: file.name, size: Math.round((file.base64.length * 3) / 4 / 1024) };
      await args.memory.save(s.memory);
      s.error = "";
    } catch (e) {
      s.error = String(e.message ?? e);
      s.failed = key;
    } finally {
      s.busy = false;
    }
  }
  const status = s.busy ? "making the report…"
    : s.error ? s.error
    : s.memory?.name ? s.memory.name + " · " + s.memory.size + " KB · " + new Date(s.memory.at).toLocaleString()
    : parts.length ? "about to make it"
    : "link objects to its inputs, or press Make report for the whole drawing";
  const fit = Math.max(8, Math.floor((w - 24) / 6.4));
  const lines = status.match(new RegExp(".{1," + fit + "}(\\s|$)|.{1," + fit + "}", "g"))?.slice(0, 4) ?? [];
  return [
    canvas.rect(0, 0, w, h, { fill: style.fill, stroke: s.error ? "#dc2626ff" : style.color, strokeWidth: style.width, radius: 10 }),
    canvas.text(12, 22, title.slice(0, fit), { size: 14, color: "#0f172aff", weight: 700 }),
    canvas.text(12, 40, "Report · " + format.toUpperCase(), { size: 10, color: "#475569ff" }),
    ...lines.map((line, i) => canvas.text(12, 60 + i * 14, line, { size: 11, color: s.error ? "#b91c1cff" : "#334155ff" })),
  ];"##,
    },
    Builtin {
        key: "send-email",
        name: "Send email",
        category: DATA,
        size: (320, 120),
        base: ConstructionBase::Box,
        properties: &[Prop::Text("to", "To (addresses, separated by commas)", ""), Prop::Text("subject", "Subject", "From FireCanvas"), Prop::Button("run", "Send now"), Prop::Check("auto", "Send by itself when the content changes", false), Prop::Reference("account", "mail-account", "Mail account (Objects ▸ Mail accounts)"), Prop::Text("file", "Calendar file name", "calendar.ics")],
        hotspot: None,
        inputs: &[("text", "Text"), ("events", "Calendar events"), ("files", "Attachments"), ("run", "Run"), ("auto", "Automatic (on/off)")],
        outputs: &[],
        refresh_ms: Some(1000),
        helpers: OUTBOX,
        body: r##"const s = outbox(args);
  // what was already sent is remembered in the document
  if (!s.loaded) {
    s.loaded = true;
    s.memory = await args.memory.load();
  }
  const newest = (v) => (v && v.$stream ? v.packets.at(-1)?.[1] : v);
  const given = newest(args.inputs.text);
  const text = given === undefined || given === null ? "" : typeof given === "string" ? given : JSON.stringify(given, null, 2);
  const listed = newest(args.inputs.events);
  const events = listed ? args.table.rows(listed) : [];
  const to = String(args.properties.to).trim();
  const subject = String(args.properties.subject);
  // files, such as a report: one or a list
  const files = [newest(args.inputs.files)].flat().filter((f) => f && typeof f.base64 === "string" && f.name);
  const content = text || events.length || files.length
    ? fingerprint(JSON.stringify([to, subject, text, events, files.map((f) => [f.name, fingerprint(f.base64)])]))
    : "";
  if (content !== s.content) {
    s.content = content;
    s.since = Date.now();
  }
  const pressed = Math.max(Number(args.properties.run) || 0, runSignal(s, args, s.pressed ?? s.memory?.run ?? 0));
  if (pressed > (s.pressed ?? s.memory?.run ?? 0)) {
    s.pressed = pressed;
    s.wanted = true;
    s.blocked = false;
    s.error = "";
  }
  // up to v0.19 the mark left the attached files out (D-064): such a mark
  // still means "sent", or an upgraded box would send again
  const before = files.length ? "" : fingerprint(JSON.stringify([to, subject, text, events]));
  const unsent = content && content !== s.memory?.content && before !== s.memory?.content;
  // by itself only once the inputs have settled
  const automatic = switched(args.inputs.auto, !!args.properties.auto);
  const auto = automatic && unsent && content !== s.failed && Date.now() - s.since >= 3000;
  if (s.blocked && Date.now() - s.at > 3000) s.blocked = false;
  if (to && content && !s.busy && !s.blocked && (s.wanted || auto)) {
    s.busy = true;
    s.at = Date.now();
    const run = s.pressed ?? s.memory?.run ?? 0;
    try {
      const attachments = [
        ...(events.length ? [{ name: String(args.properties.file).trim() || "calendar.ics", type: "text/calendar; charset=utf-8", content: args.calendar.ics(events) }] : []),
        ...files.map((f) => ({ name: f.name, type: f.type, base64: f.base64 })),
      ];
      const sent = await args.mail.send({
        account: String(args.properties.account).trim(),
        to,
        subject,
        text: text || (attachments.length === 1 ? attachments[0].name + " is attached." : attachments.length + " files are attached."),
        attachments,
      });
      s.memory = { content, run, at: Date.now(), to: sent.to };
      await args.memory.save(s.memory);
      s.wanted = false;
      s.error = "";
    } catch (e) {
      s.error = String(e.message ?? e);
      // waiting for the user: nothing has left, so try again
      s.blocked = /^(permission required|name a mail account|no mail account|sign in to)|sender address|sign in again/.test(s.error);
      if (!s.blocked) {
        s.wanted = false;
        s.failed = content;
      }
    } finally {
      s.busy = false;
    }
  }
  const status = !to ? "enter who it is for in Properties"
    : !content ? "waiting for something to send"
    : s.busy ? "sending…"
    : s.error ? s.error
    : !unsent ? "sent to " + s.memory.to.join(", ") + " · " + new Date(s.memory.at).toLocaleString()
    : s.memory ? "changed since it was sent: press Send now"
    : automatic ? "about to send" : "ready: press Send now in Properties";
  const fit = Math.max(8, Math.floor((w - 24) / 6.4));
  const lines = status.match(new RegExp(".{1," + fit + "}(\\s|$)|.{1," + fit + "}", "g"))?.slice(0, 4) ?? [];
  return [
    canvas.rect(0, 0, w, h, { fill: style.fill, stroke: s.error ? "#dc2626ff" : style.color, strokeWidth: style.width, radius: 10 }),
    canvas.text(12, 22, "Send email", { size: 14, color: "#0f172aff", weight: 700 }),
    canvas.text(12, 40, (subject + (events.length ? " · " + events.length + " calendar entries" : "") + (files.length ? " · " + files.map((f) => f.name).join(", ") : "")).slice(0, fit), { size: 11, color: "#334155ff" }),
    ...lines.map((line, i) => canvas.text(12, 60 + i * 14, line, { size: 11, color: s.error ? "#b91c1cff" : "#475569ff" })),
  ];"##,
    },
    Builtin {
        key: "ai-agent",
        name: "AI agent",
        category: DATA,
        size: (320, 170),
        base: ConstructionBase::Point,
        properties: &[Prop::Lines("task", "Task (what to do with each input)", "Summarize the input in one sentence."), Prop::Reference("account", "ai-account", "AI account (Data ▸ AI accounts)"), Prop::Text("model", "Model (blank: the provider's default, Claude only)", ""), Prop::Number("every", "Ask again every (days; 0: for each new input)", 0.0), Prop::Button("run", "Run now"), Prop::Check("search", "Search the web (Claude accounts)", false), Prop::Number("perMinute", "At most requests per minute", 6.0), Prop::Check("enabled", "Enabled", true)],
        hotspot: None,
        inputs: &[("in", "In"), ("run", "Run"), ("enabled", "Enabled (on/off)")],
        outputs: &[("out", "Out")],
        refresh_ms: Some(1000),
        helpers: AGENT,
        body: r##"const s = agent(args);
  // the answer kept in the document comes back without asking again
  if (!s.loaded) {
    s.loaded = true;
    s.memory = await args.memory.load();
    if (s.memory?.answer) {
      s.answer = s.memory.answer;
      s.status = "saved answer of " + new Date(s.memory.at).toLocaleString();
      args.emit("out", s.answer);
    }
  }
  const every = Math.max(0, num("every", 0)) * 86400000;
  const task = String(args.properties.task);
  const search = !!args.properties.search;
  const keyOf = (value) => hash(JSON.stringify([task, String(args.properties.model), search, value]));
  // the newest input waits; older ones not yet sent are dropped
  for (const value of args.receive("in")) {
    // after reopening, the input already answered is not sent again
    const known = !s.latest && s.memory?.key === keyOf(value);
    s.latest = { value };
    if (every === 0 && !known) {
      s.wanted = true;
      s.hold = 0;
    }
  }
  const pressed = Math.max(Number(args.properties.run) || 0, runSignal(s, args, s.pressed ?? s.memory?.run ?? 0));
  if (pressed > (s.pressed ?? s.memory?.run ?? 0)) {
    s.pressed = pressed;
    s.wanted = true;
    s.hold = 0;
    s.blocked = false;
  }
  // on a schedule: when there is no answer yet or it is too old
  const due = every > 0 && (!s.memory || Date.now() - s.memory.at >= every);
  const spacing = 60000 / Math.max(1, num("perMinute", 6));
  if (s.blocked && Date.now() - s.sentAt > 3000) s.blocked = false;
  const send = s.latest && (s.wanted || (due && Date.now() >= (s.hold ?? 0)));
  const enabled = switched(args.inputs.enabled, !!args.properties.enabled);
  if (enabled && send && !s.blocked && !s.busy && Date.now() - s.sentAt >= spacing) {
    const { value } = s.latest;
    const run = s.pressed ?? s.memory?.run ?? 0;
    s.wanted = false;
    s.busy = true;
    s.sentAt = Date.now();
    try {
      const reply = await args.ai.complete({
        account: String(args.properties.account).trim(),
        model: String(args.properties.model).trim(),
        system: task,
        prompt: typeof value === "string" ? value : JSON.stringify(value),
        search,
      });
      s.answer = reply.text;
      s.status = "answered by " + reply.model + (reply.stopReason === "max_tokens" ? " (cut off)" : "");
      s.failed = false;
      s.memory = { key: keyOf(value), answer: reply.text, at: Date.now(), run };
      await args.memory.save(s.memory);
      args.emit("out", reply.text);
    } catch (e) {
      s.status = String(e.message ?? e);
      s.failed = true;
      // waiting for the user's permission or account (nothing was sent): keep
      // the input and try again
      if (/^(permission required|name an AI account|no AI account)/.test(s.status)) {
        s.wanted = true;
        s.blocked = true;
      } else {
        // a schedule tries again in an hour, not every second
        s.hold = Date.now() + 3600000;
      }
    } finally {
      s.busy = false;
    }
  }
  const fit = Math.max(8, Math.floor((w - 24) / 6.4));
  const lines = (text, count) => String(text).replace(/\s+/g, " ").match(new RegExp(".{1," + fit + "}(\\s|$)|.{1," + fit + "}", "g"))?.slice(0, count) ?? [];
  const changed = every > 0 && s.memory && s.latest && s.memory.key !== keyOf(s.latest.value);
  const status = !enabled ? "disabled"
    : s.busy ? "asking…"
    : s.wanted && !s.blocked ? (s.latest ? "input waiting" : "waiting for input")
    : changed && !s.failed ? "the input changed: press Run now in Properties"
    : s.status;
  const schedule = every > 0 ? "every " + num("every", 0) + " days and on Run now" : "";
  return [
    canvas.rect(0, 0, w, h, { fill: style.fill, stroke: s.failed ? "#dc2626ff" : style.color, strokeWidth: style.width, radius: 10 }),
    canvas.text(12, 22, "AI agent", { size: 14, color: "#0f172aff", weight: 700 }),
    canvas.text(80, 22, [search ? "web search" : "", schedule].filter(Boolean).join(" · "), { size: 10, color: "#475569ff" }),
    ...lines(task, 2).map((line, i) => canvas.text(12, 42 + i * 14, line, { size: 11, color: "#334155ff" })),
    ...lines(status, 2).map((line, i) => canvas.text(12, 76 + i * 14, line, { size: 10, color: s.failed ? "#b91c1cff" : "#64748bff" })),
    ...lines(s.answer, Math.max(0, Math.floor((h - 112) / 15))).map((line, i) =>
      canvas.text(12, 112 + i * 15, line, { size: 12, color: "#0f172aff" })),
  ];"##,
    },
    Builtin {
        key: "email",
        name: "Email",
        category: DATA,
        size: (360, 190),
        base: ConstructionBase::Point,
        properties: &[Prop::Reference("account", "mail-account", "Mail account (Objects ▸ Mail accounts)"), Prop::Text("folder", "Folder", "INBOX"), Prop::Text("from", "From contains", ""), Prop::Text("subject", "Subject contains", ""), Prop::Text("contains", "Text contains", ""), Prop::Check("unread", "Unread only", true), Prop::Number("days", "Of the last days (0: all)", 7.0), Prop::Number("limit", "At most messages (1-50)", 10.0), Prop::Number("minutes", "Check every (minutes)", 5.0)],
        hotspot: None,
        inputs: &[],
        outputs: &[("messages", "Messages")],
        refresh_ms: Some(2000),
        helpers: MAILBOX,
        body: r##"const s = mailbox(args);
  const filter = {
    account: String(args.properties.account).trim(),
    folder: String(args.properties.folder).trim(),
    from: String(args.properties.from).trim(),
    subject: String(args.properties.subject).trim(),
    contains: String(args.properties.contains).trim(),
    unread: !!args.properties.unread,
    days: Math.max(0, Math.round(num("days", 7))),
    limit: Math.max(1, Math.min(50, Math.round(num("limit", 10)))),
  };
  const key = JSON.stringify(filter);
  const every = Math.max(1, num("minutes", 5)) * 60000;
  // after an error wait, except for the user's permission
  const wait = s.blocked ? 3000 : every;
  if (!s.busy && (key !== s.key || Date.now() - s.at >= wait)) {
    s.busy = true;
    s.key = key;
    s.at = Date.now();
    try {
      const { messages } = await args.mail.search(filter);
      const set = JSON.stringify([key, messages.map((m) => [m.uid, m.unread])]);
      // the whole set goes out when it differs from the last one
      if (set !== s.set) {
        s.set = set;
        args.emit("messages", messages);
      }
      s.messages = messages;
      s.status = messages.length + (messages.length === 1 ? " message" : " messages") + " · checked " + new Date().toLocaleTimeString();
      s.failed = false;
      s.blocked = false;
    } catch (e) {
      s.status = String(e.message ?? e);
      s.failed = true;
      s.blocked = /^(permission required|sign in to)|sign in again/.test(s.status);
    } finally {
      s.busy = false;
    }
  }
  const fit = Math.max(8, Math.floor((w - 24) / 6.4));
  const short = (t, n) => (String(t).length > n ? String(t).slice(0, n - 1) + "…" : String(t));
  return [
    canvas.rect(0, 0, w, h, { fill: style.fill, stroke: s.failed ? "#dc2626ff" : style.color, strokeWidth: style.width, radius: 10 }),
    canvas.text(12, 22, "Email", { size: 14, color: "#0f172aff", weight: 700 }),
    canvas.text(12, 40, short(s.status, fit), { size: 10, color: s.failed ? "#b91c1cff" : "#475569ff" }),
    ...s.messages.slice(0, Math.max(0, Math.floor((h - 52) / 30))).flatMap((m, i) => [
      canvas.text(12, 62 + i * 30, short(m.subject || "(no subject)", fit), { size: 12, color: "#0f172aff", weight: m.unread ? 700 : 400 }),
      canvas.text(12, 75 + i * 30, short(m.from, fit), { size: 10, color: "#64748bff" }),
    ]),
  ];"##,
    },
];

fn default_fill(category: &str) -> &'static str {
    if [DASHBOARD, INPUTS, DATA, TABLES, SOURCES, OPERATORS, COMBINE].contains(&category) {
        "#bfdbfeff"
    } else {
        "#93c5fdff"
    }
}

/// Size, then style, then the shape's own properties.
fn all_properties(
    (width, height): (u32, u32),
    fill: &'static str,
    own: &[Prop],
) -> Vec<Prop> {
    let mut out = vec![
        Prop::Number("width", "Width", f64::from(width)),
        Prop::Number("height", "Height", f64::from(height)),
        Prop::Color("fill", "Fill", fill),
        Prop::Color("stroke", "Stroke", "#1e3a8aff"),
        Prop::Number("strokeWidth", "Stroke width", 2.0),
    ];
    out.extend_from_slice(own);
    out
}

/// A string literal usable in both JavaScript and the generated source.
fn js(s: &str) -> String {
    Value::from(s).to_string()
}

/// A number as JSON sees it from a script: integers without a fraction.
fn number(n: f64) -> Value {
    if n.fract() == 0.0 {
        json!(n as i64)
    } else {
        json!(n)
    }
}

fn declaration(prop: &Prop) -> String {
    match *prop {
        Prop::Number(k, l, d) => format!("$NUMBER({}, {}, {});", js(k), js(l), number(d)),
        Prop::Text(k, l, d) => format!("$TEXT({}, {}, {});", js(k), js(l), js(d)),
        Prop::Lines(k, l, d) => format!("$TEXTAREA({}, {}, {});", js(k), js(l), js(d)),
        Prop::Reference(k, t, l) => format!("$REFERENCE({}, {}, {});", js(k), js(t), js(l)),
        Prop::File(k, l, extensions) => {
            let list: Vec<String> = extensions.iter().map(|e| js(e)).collect();
            format!("$PATH({}, \"file\", {}, [{}]);", js(k), js(l), list.join(", "))
        }
        Prop::Button(k, l) => format!("$BUTTON({}, {});", js(k), js(l)),
        Prop::Place(k, l) => format!("$LOCATION({}, {});", js(k), js(l)),
        Prop::Edited(k, l, d, e) => format!("$TEXTAREA({}, {}, {}, {});", js(k), js(l), js(d), js(e)),
        Prop::Color(k, l, d) => format!("$COLOR({}, {}, {});", js(k), js(l), js(d)),
        Prop::Choice(k, l, choices) => {
            let list: Vec<String> = choices.iter().map(|c| js(c)).collect();
            format!("$LIST({}, [{}], {});", js(k), list.join(", "), js(l))
        }
        Prop::Check(k, l, d) => format!("$CHECKBOX({}, {}, {d});", js(k), js(l)),
    }
}

fn definition_property(prop: &Prop) -> PrototypeProperty {
    let reference = match *prop {
        Prop::Reference(_, target, _) => Some(target.to_string()),
        Prop::File(..) => Some("file".to_string()),
        Prop::Edited(.., editor) => Some(editor.to_string()),
        _ => None,
    };
    let extensions = match *prop {
        Prop::File(_, _, list) => list.iter().map(|e| e.to_string()).collect(),
        _ => Vec::new(),
    };
    let (key, label, kind, default) = match *prop {
        Prop::Number(k, l, d) => (k, l, PropKind::Number, number(d)),
        Prop::Text(k, l, d) => (k, l, PropKind::Text, json!(d)),
        Prop::Lines(k, l, d) | Prop::Edited(k, l, d, _) => (k, l, PropKind::Multiline, json!(d)),
        Prop::Reference(k, _, l) => (k, l, PropKind::Text, json!("")),
        Prop::File(k, l, _) => (k, l, PropKind::Text, json!("")),
        Prop::Place(k, l) => (k, l, PropKind::Location, Value::Null),
        Prop::Button(k, l) => (k, l, PropKind::Button, json!(0)),
        Prop::Color(k, l, d) => (k, l, PropKind::Color, json!(d)),
        Prop::Choice(k, l, c) => {
            let options = c.iter().map(|s| s.to_string()).collect();
            (k, l, PropKind::Enum { options }, json!(c[0]))
        }
        Prop::Check(k, l, d) => (k, l, PropKind::Boolean, json!(d)),
    };
    PrototypeProperty {
        key: key.to_string(),
        label: label.to_string(),
        kind,
        reference,
        extensions,
        script_default: Some(default.clone()),
        default,
        scope: PropertyScope::Instance,
        declared: true,
    }
}

const HANDLE_COLOR: [u8; 4] = [255, 140, 0, 255];

/// The script of a built-in: declarations + shared prelude + the shape body.
fn script(b: &Builtin) -> String {
    let fill = default_fill(b.category);
    let (width, height) = b.size;
    let mut top = vec![];
    if let Some(ms) = b.refresh_ms {
        top.push(format!("$REFRESH({ms}); // call onUpdate periodically"));
    }
    let base = format!("{:?}", b.base).to_lowercase();
    let steps = b.hotspot.map(|s| format!(", {}", js(s.key))).unwrap_or_default();
    top.push(format!("$CONSTRUCTION({}{steps}); // clicks that place a new one", js(&base)));
    // the provider's terms do not allow keeping these results
    if volatile(b) {
        top.push("$NOCACHE(); // results are not saved in the document".to_string());
    }
    if !b.helpers.is_empty() {
        top.push(format!("\n{}", b.helpers));
    }
    let draw = if b.body.contains("await ") { "async function" } else { "function" };

    let mut declared: Vec<String> =
        all_properties(b.size, fill, b.properties).iter().map(declaration).collect();
    if let Some(s) = b.hotspot {
        declared.push(format!(
            "$HOTSPOT([{}, {}], {}, {}, $HOTSPOT_SHAPE_DIAMOND, \"#ff8c00ff\", {{ anchor: [{}, {}] }});",
            number(s.at[0].into()), number(s.at[1].into()), js(s.key), js(s.label),
            number(s.anchor[0].into()), number(s.anchor[1].into()),
        ));
    }
    for (call, direction, list) in [("$INPUT", SlotDirection::Input, b.inputs), ("$OUTPUT", SlotDirection::Output, b.outputs)] {
        declared.extend(list.iter().map(|(k, l)| {
            let (each, level) = slot_options(b.key, direction, k);
            let mut options = Vec::new();
            options.extend(each.map(|e| format!("each: {}", js(e))));
            options.extend(level.then(|| "level: true".to_string()));
            match options.is_empty() {
                true => format!("{call}({}, {});", js(k), js(l)),
                false => format!("{call}({}, {}, null, {{ {} }});", js(k), js(l), options.join(", ")),
            }
        }));
    }

    format!(
        r##"// Object script. Declare the interface with $TEXT, $NUMBER, $CHECKBOX,
// $COLOR, $LIST, $HOTSPOT, $INPUT and $OUTPUT: at the top level a value is
// shared by every instance, inside onCreate each instance has its own.
// Return the drawables, in local coordinates (0,0 = the instance origin).
// Typing a hook's argument as HookArgs gives completion (Ctrl+Space or
// Ctrl+Enter).
import {{ canvas }} from "firecanvas";

{top}

{draw} draw(args: HookArgs) {{
  const num = (key, fallback) => {{
    const v = Number(args.properties[key] ?? fallback);
    return Number.isFinite(v) ? v : fallback;
  }};
  const handle = (key) => args.hotspots[key].current;
  const w = num("width", {width}), h = num("height", {height});
  const style = {{
    fill: args.properties.fill,
    color: args.properties.stroke,
    width: num("strokeWidth", 2),
  }};
  const poly = (points) => canvas.path(points, {{ ...style, close: true }});
  const ring = (n, cx, cy, rx, ry) => Array.from({{ length: n }}, (_, i) => {{
    const a = -Math.PI / 2 + (i * 2 * Math.PI) / n;
    return [cx + Math.cos(a) * rx, cy + Math.sin(a) * ry];
  }});
  {body}
}}

export function onCreate(args: HookArgs) {{
  {declared}
  return draw(args);
}}

export function onUpdate(args: HookArgs) {{
  return draw(args);
}}
"##,
        top = top.join("\n"),
        body = b.body,
        declared = declared.join("\n  "),
    )
}

/// What is special about a built-in's slot: the count property of the series
/// it starts, and whether it is a toggle input read by level.
fn slot_options(key: &str, direction: SlotDirection, slot: &str) -> (Option<&'static str>, bool) {
    use SlotDirection::{Input, Output};
    match (key, direction, slot) {
        ("interval", Input, "running") | ("ai-agent", Input, "enabled") => (None, true),
        ("report" | "send-email", Input, "auto") => (None, true),
        ("switch", Input, "set_a") => (Some("count"), true),
        ("switch", Output, "a") | ("push-button", Output, "pulse") => (Some("count"), false),
        _ => (None, false),
    }
}

/// Built-ins whose results may not be stored (the provider's terms).
fn volatile(b: &Builtin) -> bool {
    b.key == "fuel-prices"
}

fn definition(b: &Builtin) -> Prototype {
    let fill = default_fill(b.category);
    let hotspots = b
        .hotspot
        .iter()
        .map(|s| HotspotDef {
            key: s.key.to_string(),
            label: s.label.to_string(),
            reference: s.at,
            anchor: s.anchor,
            mode: HotspotMode::Instance,
            shape: HotspotShape::Diamond,
            color: HANDLE_COLOR,
            declared: true,
            ..Default::default()
        })
        .collect();
    let slot = |direction: SlotDirection| {
        let builtin = b.key;
        move |(key, label): &(&str, &str)| SlotDef {
            key: key.to_string(),
            label: label.to_string(),
            direction,
            declared: true,
            script_default: Some(Value::Null),
            each: slot_options(builtin, direction, key).0.map(str::to_string),
            level: slot_options(builtin, direction, key).1,
            ..Default::default()
        }
    };
    Prototype {
        name: b.name.to_string(),
        source: script(b),
        properties: all_properties(b.size, fill, b.properties)
            .iter()
            .map(definition_property)
            .collect(),
        hotspots,
        slots: b
            .inputs
            .iter()
            .map(slot(SlotDirection::Input))
            .chain(b.outputs.iter().map(slot(SlotDirection::Output)))
            .collect(),
        volatile: volatile(b),
        construction: Some(Construction {
            base: b.base,
            steps: b.hotspot.iter().map(|s| s.key.to_string()).collect(),
        }),
        ..Default::default()
    }
}

/// All built-ins, in display order.
pub fn list() -> Vec<LibraryEntry> {
    BUILTINS
        .iter()
        .map(|b| LibraryEntry { key: b.key, name: b.name, category: b.category })
        .collect()
}

/// The current definition of every built-in, by key.
pub(super) fn current() -> &'static [(&'static str, &'static str, Prototype)] {
    static CURRENT: OnceLock<Vec<(&str, &str, Prototype)>> = OnceLock::new();
    CURRENT.get_or_init(|| BUILTINS.iter().map(|b| (b.key, b.name, definition(b))).collect())
}

/// Whether `name` is `base`, or `base` with a number added by [`import`].
pub(super) fn is_named(name: &str, base: &str) -> bool {
    name == base
        || name
            .strip_prefix(base)
            .and_then(|rest| rest.strip_prefix(' '))
            .is_some_and(|n| !n.is_empty() && n.bytes().all(|c| c.is_ascii_digit()))
}

/// Copy built-in `key` into the document. A copy that already has the current
/// script under the built-in's name is reused (so repeated inserts share one
/// definition); an older or edited one is left alone and the new copy gets a
/// number (D-064).
pub fn import(state: &AppState, key: &str) -> Result<PrototypeId, String> {
    let builtin = BUILTINS
        .iter()
        .find(|b| b.key == key)
        .ok_or_else(|| format!("no built-in prototype '{key}'"))?;
    let mut doc = state.doc.lock().expect("document mutex poisoned");
    let mut prototype = definition(builtin);
    if let Some(existing) = doc
        .prototypes
        .iter()
        .find(|p| p.source == prototype.source && is_named(&p.name, builtin.name))
    {
        return Ok(existing.id);
    }
    let mut n = 1;
    while doc.prototypes.iter().any(|p| p.name == prototype.name) {
        n += 1;
        prototype.name = format!("{} {n}", builtin.name);
    }
    Ok(doc.add_prototype(prototype))
}

/// A new, empty-handed prototype: a starter script drawing a rectangle from
/// its width/height/fill properties, ready to be edited.
pub fn create_blank(state: &AppState, name: &str) -> PrototypeId {
    let blank = Builtin {
        key: "blank",
        name: "blank",
        category: SHAPES,
        size: (140, 90),
        base: ConstructionBase::Box,
        properties: &[],
        hotspot: None,
        inputs: &[],
        outputs: &[],
        refresh_ms: None,
        helpers: "",
        body: r#"return poly([[0, 0], [w, 0], [w, h], [0, h]]);"#,
    };
    let prototype = Prototype { name: name.to_string(), ..definition(&blank) };
    state
        .doc
        .lock()
        .expect("document mutex poisoned")
        .add_prototype(prototype)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_and_names_are_unique() {
        let mut keys: Vec<_> = BUILTINS.iter().map(|b| b.key).collect();
        let mut names: Vec<_> = BUILTINS.iter().map(|b| b.name).collect();
        keys.sort();
        keys.dedup();
        names.sort();
        names.dedup();
        assert_eq!(keys.len(), BUILTINS.len());
        assert_eq!(names.len(), BUILTINS.len());
    }

    #[test]
    fn built_ins_that_name_stored_entries_declare_what_they_name() {
        let mut found: Vec<String> = BUILTINS
            .iter()
            .flat_map(|b| {
                let source = script(b);
                definition(b).properties.into_iter().filter_map(move |p| {
                    let target = p.reference.filter(|t| t != "file" && !t.starts_with("json-"))?;
                    assert!(source.contains(&format!("$REFERENCE({}, {}", js(&p.key), js(&target))), "{}", b.key);
                    Some(format!("{}:{}:{target}", b.key, p.key))
                })
            })
            .collect();
        found.sort();
        for target in ["apikey", "ai-account", "mail-account", "db-connection", "column"] {
            assert!(found.iter().any(|f| f.ends_with(target)), "{target}: {found:?}");
        }
        assert_eq!(found.len(), 6, "{found:?}");
    }

    #[test]
    fn built_ins_that_read_a_file_declare_it() {
        for key in ["file-source", "table-file"] {
            let b = BUILTINS.iter().find(|b| b.key == key).unwrap();
            let file = definition(b).properties.into_iter().find(|p| p.key == "file").unwrap();
            assert_eq!(file.reference.as_deref(), Some("file"), "{key}");
            assert_eq!(file.extensions.contains(&"csv".to_string()), key == "table-file");
            assert!(script(b).contains("$PATH(\"file\", \"file\", "), "{key}");
        }
    }

    #[test]
    fn import_copies_once_and_stays_editable() {
        let state = AppState::new();
        let a = import(&state, "star").unwrap();
        assert_eq!(import(&state, "star").unwrap(), a);
        let doc = state.doc.lock().unwrap();
        let p = doc.prototype(a).unwrap();
        assert!(p.property("points").is_some() && p.property("width").is_some());
        assert!(p.source.contains("onCreate"));
        assert_eq!(doc.prototypes.len(), 1);
    }

    #[test]
    fn run_buttons_go_with_a_run_input_and_the_push_button_pulses() {
        let state = AppState::new();
        for key in ["ai-agent", "send-email", "report", "fuel-prices"] {
            let id = import(&state, key).unwrap();
            let doc = state.doc.lock().unwrap();
            let p = doc.prototype(id).unwrap();
            assert!(matches!(p.property("run").unwrap().kind, PropKind::Button), "{key}");
            assert!(p.slot("run", SlotDirection::Input).is_some(), "{key} has no run input");
            assert!(p.source.contains("runSignal"), "{key}");
        }
        let id = import(&state, "push-button").unwrap();
        let doc = state.doc.lock().unwrap();
        let p = doc.prototype(id).unwrap();
        assert!(matches!(p.property("press").unwrap().kind, PropKind::Button));
        assert!(p.property("down").is_some() && p.property("run").is_none());
        assert!(p.slot("pulse", SlotDirection::Output).is_some() && p.slot("down", SlotDirection::Output).is_some());
    }

    #[test]
    fn unknown_key_errors() {
        assert!(import(&AppState::new(), "nope").is_err());
    }

    #[test]
    fn blank_prototypes_are_distinct() {
        let state = AppState::new();
        assert_ne!(create_blank(&state, "A"), create_blank(&state, "A"));
    }

    #[test]
    fn exploding_a_script_drawn_object_is_refused() {
        let state = AppState::new();
        let proto = import(&state, "star").unwrap();
        let id = crate::prototypes::instantiate(&state, proto, 0.0, 0.0).unwrap();
        assert!(crate::prototypes::prototype_explode(&state, id).is_err());
        assert!(state.doc.lock().unwrap().find_instance(id).is_some());
    }
}
