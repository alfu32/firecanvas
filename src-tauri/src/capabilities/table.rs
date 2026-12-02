//! `table.*`: rows and columns out of CSV / TSV, Excel (xlsx, xls),
//! OpenDocument (ods) and HTML tables. `read` takes a file (read permission as
//! for `fs`), `parse` takes content a script already has, `upsert` writes
//! records into a CSV or TSV file (write permission, `table/write.rs`).

use std::io::Cursor;

use base64::{engine::general_purpose::STANDARD, Engine};
use calamine::{Data, Reader, Sheets};
use scraper::{ElementRef, Html, Selector};
use serde_json::{json, Map, Number, Value};

use super::files;
use crate::script::env::HostEnv;

mod write;

const MAX_ROWS: usize = 10_000;
const MAX_COLUMNS: usize = 256;

pub fn execute(env: &dyn HostEnv, method: &str, params: &Value) -> Result<Value, String> {
    let options = Options::from(params.get("options"))?;
    match method {
        "read" => {
            let path = params.get("path").and_then(Value::as_str).ok_or("path must be a string")?;
            let (path, bytes) = files::read_bytes(env, path)?;
            let extension = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase();
            parse(&bytes, &options, &extension).map_err(|e| format!("{}: {e}", path.display()))
        }
        "upsert" => write::execute(env, params),
        "parse" => {
            let data = params.get("data").ok_or("there is nothing to parse")?;
            parse(&content(data)?, &options, "")
        }
        other => Err(format!("unknown call table.{other}")),
    }
}

#[derive(Default)]
struct Options {
    /// `auto` (empty), csv, tsv, xlsx, xls, ods, html.
    format: String,
    /// Sheet or HTML table: a name, or a number from 1.
    sheet: String,
    /// The first row names the columns.
    header: bool,
    delimiter: Option<u8>,
}

impl Options {
    fn from(value: Option<&Value>) -> Result<Self, String> {
        let get = |key: &str| value.and_then(|v| v.get(key));
        let word = |key: &str| match get(key) {
            Some(Value::String(s)) => s.trim().to_string(),
            Some(Value::Number(n)) => n.to_string(),
            _ => String::new(),
        };
        let delimiter = match get("delimiter").and_then(Value::as_str).unwrap_or("") {
            "" | "auto" => None,
            "tab" | "\\t" | "\t" => Some(b'\t'),
            d if d.len() == 1 && d.is_ascii() => Some(d.as_bytes()[0]),
            d => return Err(format!("the delimiter must be one character or 'tab', not '{d}'")),
        };
        let format = word("format").to_lowercase();
        Ok(Self {
            format: if format == "auto" { String::new() } else { format },
            sheet: word("sheet"),
            header: get("header").and_then(Value::as_bool).unwrap_or(true),
            delimiter,
        })
    }
}

/// Content given by a script: text, a base64 `data:` URL, `{ base64 }`, a list
/// of bytes, or base64 text that holds a spreadsheet.
fn content(data: &Value) -> Result<Vec<u8>, String> {
    let decode = |s: &str| {
        let compact: String = s.chars().filter(|c| !c.is_ascii_whitespace()).collect();
        STANDARD.decode(compact).map_err(|e| format!("invalid base64: {e}"))
    };
    match data {
        Value::String(s) => {
            if let Some(rest) = s.strip_prefix("data:") {
                let (head, body) = rest.split_once(',').ok_or("invalid data: URL")?;
                return if head.ends_with(";base64") { decode(body) } else { Ok(body.as_bytes().to_vec()) };
            }
            // "PK.." (zip) and the OLE signature, as base64
            if s.starts_with("UEsDB") || s.starts_with("0M8R4KGx") {
                return decode(s);
            }
            Ok(s.as_bytes().to_vec())
        }
        Value::Object(o) => match o.get("base64").and_then(Value::as_str) {
            Some(s) => decode(s),
            None => Err("an object to parse needs a 'base64' field".into()),
        },
        Value::Array(items) => items
            .iter()
            .map(|v| v.as_u64().and_then(|n| u8::try_from(n).ok()).ok_or("a list to parse holds bytes (0-255)".into()))
            .collect(),
        _ => Err("only text, base64 or bytes can be parsed".into()),
    }
}

/// Cells of one sheet before headers are applied.
struct Grid {
    rows: Vec<Vec<Value>>,
    sheet: String,
    sheets: Vec<String>,
    truncated: bool,
}

fn parse(bytes: &[u8], options: &Options, extension: &str) -> Result<Value, String> {
    let zip = bytes.starts_with(b"PK\x03\x04");
    let ole = bytes.starts_with(&[0xd0, 0xcf, 0x11, 0xe0]);
    let format = match options.format.as_str() {
        "" if zip || ole => "workbook",
        "" if matches!(extension, "html" | "htm") || looks_like_html(bytes) => "html",
        "" if extension == "tsv" => "tsv",
        "" => "csv",
        "xlsx" | "xls" | "ods" => "workbook",
        known @ ("csv" | "tsv" | "html") => known,
        other => return Err(format!("unknown table format '{other}'")),
    };
    let (grid, name) = match format {
        "workbook" => workbook(bytes, options)?,
        "html" => (html(&decode_text(bytes), options)?, "html"),
        other => {
            let delimiter = options.delimiter.or((other == "tsv").then_some(b'\t'));
            (delimited(&decode_text(bytes), delimiter)?, other)
        }
    };
    Ok(shape(grid, options.header, name))
}

/// Name the columns and turn each row into an object, in column order.
fn shape(mut grid: Grid, header: bool, format: &str) -> Value {
    while grid.rows.last().is_some_and(|r| r.iter().all(Value::is_null)) {
        grid.rows.pop();
    }
    let width = grid.rows.iter().map(Vec::len).max().unwrap_or(0);
    let mut rows = grid.rows.into_iter();
    let first = if header { rows.next().unwrap_or_default() } else { Vec::new() };
    let columns = column_names(&first, width);
    grid.truncated |= rows.len() > MAX_ROWS;
    let rows: Vec<Value> = rows
        .take(MAX_ROWS)
        .map(|row| {
            let mut cells = row.into_iter();
            let object: Map<String, Value> =
                columns.iter().map(|c| (c.clone(), cells.next().unwrap_or(Value::Null))).collect();
            Value::Object(object)
        })
        .collect();
    json!({
        "columns": columns,
        "rows": rows,
        "format": format,
        "sheet": grid.sheet,
        "sheets": grid.sheets,
        "truncated": grid.truncated,
    })
}

/// The names of `width` columns from the cells of the header row.
fn column_names(first: &[Value], width: usize) -> Vec<String> {
    let mut columns: Vec<String> = Vec::with_capacity(width);
    for i in 0..width {
        let base = match first.get(i) {
            Some(Value::String(s)) if !s.trim().is_empty() => s.trim().to_string(),
            Some(Value::Null) | Some(Value::String(_)) | None => format!("column {}", i + 1),
            Some(other) => other.to_string(),
        };
        let mut name = base.clone();
        let mut n = 2;
        while columns.contains(&name) {
            name = format!("{base} {n}");
            n += 1;
        }
        columns.push(name);
    }
    columns
}

/// The index of the sheet / table the user asked for.
fn choose(wanted: &str, names: &[String], what: &str) -> Result<usize, String> {
    if names.is_empty() {
        return Err(format!("there is no {what}"));
    }
    if wanted.is_empty() {
        return Ok(0);
    }
    names
        .iter()
        .position(|n| n.eq_ignore_ascii_case(wanted))
        .or_else(|| wanted.parse::<usize>().ok().filter(|n| (1..=names.len()).contains(n)).map(|n| n - 1))
        .ok_or_else(|| format!("no {what} '{wanted}'; there are: {}", names.join(", ")))
}

/// UTF-8 or UTF-16 with a byte order mark; anything else is read as Latin-1,
/// which is what older spreadsheet exports use.
fn decode_text(bytes: &[u8]) -> String {
    let utf16 = |body: &[u8], big: bool| {
        let units: Vec<u16> = body
            .chunks_exact(2)
            .map(|p| if big { u16::from_be_bytes([p[0], p[1]]) } else { u16::from_le_bytes([p[0], p[1]]) })
            .collect();
        String::from_utf16_lossy(&units)
    };
    match bytes {
        [0xff, 0xfe, rest @ ..] => utf16(rest, false),
        [0xfe, 0xff, rest @ ..] => utf16(rest, true),
        _ => {
            let body = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(bytes);
            match std::str::from_utf8(body) {
                Ok(s) => s.to_string(),
                Err(_) => body.iter().map(|&b| b as char).collect(),
            }
        }
    }
}

/// A cell of text as a number, boolean or text. Codes such as `007` and long
/// digit strings stay text.
fn typed(text: &str) -> Value {
    let s = text.trim();
    if s.is_empty() {
        return Value::Null;
    }
    if s.eq_ignore_ascii_case("true") {
        return Value::Bool(true);
    }
    if s.eq_ignore_ascii_case("false") {
        return Value::Bool(false);
    }
    let digits = s.strip_prefix('-').unwrap_or(s);
    let leading_zero = digits.len() > 1 && digits.starts_with('0') && !digits[1..].starts_with(['.', 'e', 'E']);
    let numeric = digits.starts_with(|c: char| c.is_ascii_digit())
        && digits.chars().all(|c| c.is_ascii_digit() || matches!(c, '.' | 'e' | 'E' | '+' | '-'))
        && !digits.ends_with('.');
    let significant = digits.split(['e', 'E']).next().unwrap_or("").chars().filter(char::is_ascii_digit).count();
    if numeric && !leading_zero && significant <= 15 {
        if let Ok(n) = s.parse::<i64>() {
            return json!(n);
        }
        if let Some(n) = s.parse::<f64>().ok().and_then(Number::from_f64) {
            return Value::Number(n);
        }
    }
    Value::String(text.to_string())
}

/// The most frequent candidate on the first line, outside quotes.
fn sniff(text: &str) -> u8 {
    let mut counts = [(b',', 0), (b';', 0), (b'\t', 0), (b'|', 0)];
    let mut quoted = false;
    for b in text.bytes() {
        match b {
            b'"' => quoted = !quoted,
            b'\n' if !quoted => break,
            _ if !quoted => counts.iter_mut().filter(|c| c.0 == b).for_each(|c| c.1 += 1),
            _ => {}
        }
    }
    // the earlier candidate wins a tie
    counts.iter().rev().max_by_key(|c| c.1).filter(|c| c.1 > 0).map_or(b',', |c| c.0)
}

fn delimited(text: &str, delimiter: Option<u8>) -> Result<Grid, String> {
    let text = text.trim_start_matches(['\r', '\n']);
    let mut reader = csv::ReaderBuilder::new()
        .has_headers(false)
        .flexible(true)
        .delimiter(delimiter.unwrap_or_else(|| sniff(text)))
        .from_reader(text.as_bytes());
    let mut rows = Vec::new();
    let mut truncated = false;
    for record in reader.records() {
        let record = record.map_err(|e| format!("invalid CSV: {e}"))?;
        // one more than the limit: the header
        if rows.len() > MAX_ROWS {
            truncated = true;
            break;
        }
        truncated |= record.len() > MAX_COLUMNS;
        rows.push(record.iter().take(MAX_COLUMNS).map(typed).collect());
    }
    Ok(Grid { rows, sheet: String::new(), sheets: Vec::new(), truncated })
}

fn looks_like_html(bytes: &[u8]) -> bool {
    let text = decode_text(&bytes[..bytes.len().min(64 * 1024)]);
    let text = text.trim_start();
    text.starts_with('<') && {
        let lower = text.to_ascii_lowercase();
        ["<table", "<!doctype html", "<html"].iter().any(|t| lower.contains(t))
    }
}

fn html(source: &str, options: &Options) -> Result<Grid, String> {
    let document = Html::parse_document(source);
    let selector = |s: &str| Selector::parse(s).expect("a constant selector");
    let tables: Vec<ElementRef> = document.select(&selector("table")).collect();
    let caption = selector("caption");
    let names: Vec<String> = tables
        .iter()
        .enumerate()
        .map(|(i, t)| {
            t.select(&caption)
                .next()
                .map(|c| squash(c))
                .filter(|c| !c.is_empty())
                .or_else(|| t.value().attr("id").map(str::to_string))
                .unwrap_or_else(|| format!("table {}", i + 1))
        })
        .collect();
    let index = choose(&options.sheet, &names, "table")?;
    let table = tables[index];
    let rows_selector = selector("tr");
    // rows of this table, not of tables nested inside its cells
    let own = |row: &ElementRef| {
        row.ancestors()
            .filter_map(ElementRef::wrap)
            .find(|a| a.value().name() == "table")
            .is_some_and(|a| a.id() == table.id())
    };
    let mut grid: Vec<Vec<Option<Value>>> = Vec::new();
    let mut truncated = false;
    for (y, row) in table.select(&rows_selector).filter(own).enumerate() {
        if y > MAX_ROWS {
            truncated = true;
            break;
        }
        if grid.len() <= y {
            grid.resize(y + 1, Vec::new());
        }
        let mut x = 0;
        for cell in row.children().filter_map(ElementRef::wrap) {
            if !matches!(cell.value().name(), "td" | "th") {
                continue;
            }
            // skip places taken by a cell spanning down from above
            while grid[y].get(x).is_some_and(Option::is_some) {
                x += 1;
            }
            let span = |name: &str| {
                cell.value().attr(name).and_then(|v| v.trim().parse::<usize>().ok()).unwrap_or(1).clamp(1, MAX_COLUMNS)
            };
            let (across, down) = (span("colspan"), span("rowspan"));
            let value = typed(&squash(cell));
            for dy in 0..down.min(MAX_ROWS + 1 - y) {
                if grid.len() <= y + dy {
                    grid.resize(y + dy + 1, Vec::new());
                }
                for dx in 0..across {
                    if x + dx >= MAX_COLUMNS {
                        truncated = true;
                        break;
                    }
                    let line = &mut grid[y + dy];
                    if line.len() <= x + dx {
                        line.resize(x + dx + 1, None);
                    }
                    // a spanned value shows once, in its first place
                    line[x + dx] = Some(if dx == 0 && dy == 0 { value.clone() } else { Value::Null });
                }
            }
            x += across;
        }
    }
    grid.truncate(MAX_ROWS + 1);
    let rows = grid.into_iter().map(|r| r.into_iter().map(|c| c.unwrap_or(Value::Null)).collect()).collect();
    Ok(Grid { rows, sheet: names[index].clone(), sheets: names, truncated })
}

/// The text of an element with runs of white space made one.
fn squash(element: ElementRef) -> String {
    element.text().collect::<Vec<_>>().join(" ").split_whitespace().collect::<Vec<_>>().join(" ")
}

fn cell_value(cell: &Data) -> Value {
    match cell {
        Data::Int(n) => json!(n),
        // spreadsheets store whole numbers as floats
        Data::Float(f) if f.fract() == 0.0 && f.abs() < 9e15 => json!(*f as i64),
        Data::Float(f) => Number::from_f64(*f).map_or(Value::Null, Value::Number),
        Data::String(s) if s.is_empty() => Value::Null,
        Data::String(s) => json!(s),
        Data::Bool(b) => json!(b),
        Data::DateTime(d) if d.is_duration() => json!(d.as_f64()),
        Data::DateTime(d) => {
            let (year, month, day, hour, minute, second, _) = d.to_ymd_hms_milli();
            let date = format!("{year:04}-{month:02}-{day:02}");
            let time = format!("{hour:02}:{minute:02}:{second:02}");
            match d.as_f64() {
                v if v < 1.0 => json!(time),
                v if v.fract() == 0.0 => json!(date),
                _ => json!(format!("{date} {time}")),
            }
        }
        Data::DateTimeIso(s) | Data::DurationIso(s) => json!(s),
        Data::Error(e) => json!(e.to_string()),
        Data::Empty => Value::Null,
    }
}

/// Place one cell, ignoring what lies beyond the limits. A sheet may claim
/// cells a million rows apart, so nothing is allocated for the claimed size.
fn place(rows: &mut Vec<Vec<Value>>, truncated: &mut bool, y: usize, x: usize, value: Value) {
    if value.is_null() {
        return;
    }
    if y > MAX_ROWS || x >= MAX_COLUMNS {
        *truncated = true;
        return;
    }
    if rows.len() <= y {
        rows.resize(y + 1, Vec::new());
    }
    if rows[y].len() <= x {
        rows[y].resize(x + 1, Value::Null);
    }
    rows[y][x] = value;
}

/// Drop the empty columns left of the table.
fn trim_left(rows: &mut [Vec<Value>]) {
    let empty = rows
        .iter()
        .filter_map(|r| r.iter().position(|v| !v.is_null()))
        .min()
        .unwrap_or(0);
    for row in rows {
        row.drain(..empty.min(row.len()));
    }
}

fn workbook(bytes: &[u8], options: &Options) -> Result<(Grid, &'static str), String> {
    let fail = |e: calamine::Error| format!("not a readable xlsx, xls or ods file: {e}");
    let mut book = calamine::open_workbook_auto_from_rs(Cursor::new(bytes)).map_err(fail)?;
    let names = book.sheet_names();
    let index = choose(&options.sheet, &names, "sheet")?;
    let sheet = names[index].clone();
    let mut rows = Vec::new();
    let mut truncated = false;
    let unreadable = |e: String| format!("sheet '{sheet}': {e}");
    let format = match &mut book {
        // xlsx is read cell by cell
        Sheets::Xlsx(xlsx) => {
            let mut cells = xlsx.worksheet_cells_reader(&sheet).map_err(|e| unreadable(e.to_string()))?;
            let mut top: Option<u32> = None;
            while let Some(cell) = cells.next_cell().map_err(|e| unreadable(e.to_string()))? {
                let value = cell_value(&Data::from(cell.get_value().clone()));
                if value.is_null() {
                    continue;
                }
                let (y, x) = cell.get_position();
                // rows come in order: the table starts at the first filled one
                let top = *top.get_or_insert(y);
                place(&mut rows, &mut truncated, y.saturating_sub(top) as usize, x as usize, value);
            }
            trim_left(&mut rows);
            "xlsx"
        }
        other => {
            let format = match other {
                Sheets::Ods(_) => "ods",
                _ => "xls",
            };
            let range = other.worksheet_range(&sheet).map_err(|e| unreadable(e.to_string()))?;
            for (y, x, cell) in range.used_cells() {
                place(&mut rows, &mut truncated, y, x, cell_value(cell));
            }
            format
        }
    };
    Ok((Grid { rows, sheet, sheets: names, truncated }, format))
}

#[cfg(test)]
mod tests;
