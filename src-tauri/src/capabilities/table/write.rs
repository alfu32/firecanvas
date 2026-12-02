//! `table.upsert` (D-060): insert or update records in a CSV / TSV file.
//!
//! Only delimited text is written. The readers for xlsx, xls, ods and HTML give
//! cell values only, so writing one of those back would drop formatting,
//! formulas and other sheets: they are refused.
//!
//! Nothing that is not changed is rewritten: a row that stays as it was keeps
//! its bytes (quoting, number spelling), as do the byte order mark, the line
//! ends and blank lines. The result is parsed again before it replaces the file,
//! and replaces it atomically.

use std::collections::HashMap;
use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

use serde_json::{json, Map, Value};

use super::{column_names, sniff, typed, Options, MAX_COLUMNS};
use crate::capabilities::files;
use crate::script::env::HostEnv;

const MAX_FILE: usize = 10 * 1024 * 1024;

/// One writer at a time: two objects may name the same file.
static WRITING: Mutex<()> = Mutex::new(());

pub fn execute(env: &dyn HostEnv, params: &Value) -> Result<Value, String> {
    let raw = params.get("path").and_then(Value::as_str).ok_or("path must be a string")?;
    let options = Options::from(params.get("options"))?;
    let keys = params.get("options").and_then(|o| o.get("key"));
    let records = records(params.get("records").ok_or("there are no records to write")?)?;
    let _writing = WRITING.lock().unwrap_or_else(|e| e.into_inner());
    let (path, bytes) = files::read_bytes(env, raw)?;
    files::authorize(env, raw, true, false)?;
    let fail = |e: String| format!("{}: {e}", path.display());
    let extension = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase();
    let delimiter = delimiter_for(&bytes, &options, &extension).map_err(fail)?;
    let outcome = apply(&bytes, delimiter, options.header, keys, &records).map_err(fail)?;
    if let Some(content) = &outcome.content {
        replace(&path, &bytes, content).map_err(fail)?;
    }
    Ok(json!({
        "inserted": outcome.inserted,
        "updated": outcome.updated,
        "unchanged": outcome.unchanged,
        "written": outcome.content.is_some(),
    }))
}

/// One record or a list of them.
fn records(value: &Value) -> Result<Vec<&Map<String, Value>>, String> {
    let list: Vec<&Value> = match value {
        Value::Array(items) => items.iter().collect(),
        other => vec![other],
    };
    list.into_iter()
        .map(|v| v.as_object().ok_or_else(|| "a record is an object of column names and values".to_string()))
        .collect()
}

/// The delimiter of a file that may be written.
fn delimiter_for(bytes: &[u8], options: &Options, extension: &str) -> Result<u8, String> {
    let refuse = |format: &str| {
        Err(format!(
            "{format} files are read only: writing one would lose formatting, formulas or other content; write to a CSV or TSV file"
        ))
    };
    if let format @ ("xlsx" | "xls" | "ods" | "html") = options.format.as_str() {
        return refuse(format);
    }
    if let format @ ("xlsx" | "xlsm" | "xlsb" | "xls" | "ods" | "html" | "htm") = extension {
        return refuse(format);
    }
    if bytes.starts_with(b"PK\x03\x04") || bytes.starts_with(&[0xd0, 0xcf, 0x11, 0xe0]) {
        return refuse("spreadsheet");
    }
    if options.format.is_empty() && super::looks_like_html(bytes) {
        return refuse("html");
    }
    let text = std::str::from_utf8(bytes)
        .ok()
        .filter(|t| !t.contains('\0'))
        .ok_or("only UTF-8 text is written; save this file as UTF-8 first")?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let tabbed = options.format == "tsv" || (options.format.is_empty() && extension == "tsv");
    Ok(options
        .delimiter
        .or(tabbed.then_some(b'\t'))
        .unwrap_or_else(|| sniff(text.trim_start_matches(['\r', '\n']))))
}

struct Outcome {
    /// The new file, when anything differs.
    content: Option<Vec<u8>>,
    inserted: usize,
    updated: usize,
    unchanged: usize,
}

struct Row {
    fields: Vec<String>,
    /// Its bytes in the file; `None` for a row to be added.
    span: Option<(usize, usize)>,
    changed: bool,
}

fn parse_rows(text: &str, delimiter: u8) -> Result<Vec<Row>, String> {
    let mut reader = csv::ReaderBuilder::new()
        .has_headers(false)
        .flexible(true)
        .delimiter(delimiter)
        .from_reader(text.as_bytes());
    let mut rows: Vec<Row> = Vec::new();
    for record in reader.records() {
        let record = record.map_err(|e| format!("invalid CSV: {e}"))?;
        let start = record.position().map_or(0, |p| p.byte() as usize);
        if let Some(span) = rows.last_mut().and_then(|r| r.span.as_mut()) {
            span.1 = start;
        }
        rows.push(Row { fields: record.iter().map(str::to_string).collect(), span: Some((start, text.len())), changed: false });
    }
    Ok(rows)
}

/// The text of a value in a cell.
fn render(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

/// Whether a cell already says this: the same text, or the same number or
/// boolean spelled differently (`2.50` and `2.5`).
fn same(cell: &str, new: &str) -> bool {
    cell == new
        || match (typed(cell), typed(new)) {
            (Value::Number(a), Value::Number(b)) => a.as_f64() == b.as_f64(),
            (Value::Bool(a), Value::Bool(b)) => a == b,
            _ => false,
        }
}

/// A cell as part of a key.
fn key_part(cell: &str) -> String {
    match typed(cell) {
        Value::Number(n) => n.as_f64().map_or_else(|| n.to_string(), |f| f.to_string()),
        Value::Bool(b) => b.to_string(),
        _ => cell.trim().to_string(),
    }
}

/// The column named: exactly, else the only one equal but for case.
fn find(name: &str, columns: &[String]) -> Result<usize, String> {
    let name = name.trim();
    if let Some(i) = columns.iter().position(|c| c == name) {
        return Ok(i);
    }
    let lower = name.to_lowercase();
    let mut near = columns.iter().enumerate().filter(|(_, c)| c.to_lowercase() == lower);
    match (near.next(), near.next()) {
        (Some((i, _)), None) => Ok(i),
        _ => Err(format!("no column '{name}'; there are: {}", columns.join(", "))),
    }
}

/// The key columns: a list, or names separated by commas or lines (quoted when
/// a name holds a comma).
fn key_columns(spec: Option<&Value>, columns: &[String]) -> Result<Vec<usize>, String> {
    let names: Vec<String> = match spec {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(items)) => items.iter().map(render).collect(),
        Some(Value::String(s)) if columns.contains(&s.trim().to_string()) => vec![s.trim().to_string()],
        Some(Value::String(s)) => {
            let mut reader = csv::ReaderBuilder::new()
                .has_headers(false)
                .flexible(true)
                .trim(csv::Trim::All)
                .from_reader(s.as_bytes());
            let mut names = Vec::new();
            for record in reader.records() {
                let record = record.map_err(|e| format!("invalid key columns: {e}"))?;
                names.extend(record.iter().map(str::to_string));
            }
            names
        }
        Some(_) => return Err("the primary key is one or more column names".into()),
    };
    names.iter().filter(|n| !n.trim().is_empty()).map(|n| find(n, columns)).collect()
}

fn apply(
    bytes: &[u8],
    delimiter: u8,
    header: bool,
    keys: Option<&Value>,
    records: &[&Map<String, Value>],
) -> Result<Outcome, String> {
    let whole = std::str::from_utf8(bytes).map_err(|_| "not UTF-8 text")?;
    let (bom, text) = match whole.strip_prefix('\u{feff}') {
        Some(rest) => ("\u{feff}", rest),
        None => ("", whole),
    };
    let mut rows = parse_rows(text, delimiter)?;
    let first = usize::from(header);
    if rows.len() < first {
        return Err("there is no header line to match the records with".into());
    }
    let width = rows.iter().map(|r| r.fields.len()).max().unwrap_or(0);
    if width > MAX_COLUMNS {
        return Err(format!("more than {MAX_COLUMNS} columns"));
    }
    if width == 0 {
        return Err("the file is empty: there are no columns to match the records with".into());
    }
    let named: Vec<Value> = match header {
        true => rows[0].fields.iter().map(|c| typed(c)).collect(),
        false => Vec::new(),
    };
    let columns = column_names(&named, width);
    let keys = key_columns(keys, &columns)?;
    let names = |indexes: &[usize]| indexes.iter().map(|&i| columns[i].as_str()).collect::<Vec<_>>().join(", ");

    // the key of a row, unless a part of it is empty
    let key_of = |fields: &[String]| -> Option<Vec<String>> {
        keys.iter()
            .map(|&i| fields.get(i).map(|c| key_part(c)).filter(|c| !c.is_empty()))
            .collect()
    };
    let mut index: HashMap<Vec<String>, usize> = HashMap::new();
    if !keys.is_empty() {
        for (at, row) in rows.iter().enumerate().skip(first) {
            let Some(key) = key_of(&row.fields) else { continue };
            if index.insert(key.clone(), at).is_some() {
                return Err(format!(
                    "two rows have the same key ({} = {}); nothing was written",
                    names(&keys),
                    key.join(", ")
                ));
            }
        }
    }

    let (mut inserted, mut updated, mut unchanged) = (0, 0, 0);
    for record in records {
        let mut cells: Vec<(usize, String)> = Vec::with_capacity(record.len());
        for (name, value) in record.iter() {
            let i = find(name, &columns)?;
            if cells.iter().any(|(j, _)| *j == i) {
                return Err(format!("a record names the column '{}' twice", columns[i]));
            }
            cells.push((i, render(value)));
        }
        if cells.iter().all(|(_, v)| v.is_empty()) {
            return Err("a record has no values".into());
        }
        let key = if keys.is_empty() {
            None
        } else {
            let mut given = vec![String::new(); width];
            for (i, v) in &cells {
                given[*i] = v.clone();
            }
            Some(key_of(&given).ok_or_else(|| {
                format!("a record lacks a value for the key ({}); nothing was written", names(&keys))
            })?)
        };
        match key.as_ref().and_then(|k| index.get(k)).copied() {
            Some(at) => {
                let row = &mut rows[at];
                let mut changed = false;
                for (i, value) in cells {
                    // the key matched: its spelling in the file stays
                    if keys.contains(&i) || same(row.fields.get(i).map_or("", String::as_str), &value) {
                        continue;
                    }
                    if row.fields.len() <= i {
                        row.fields.resize(i + 1, String::new());
                    }
                    row.fields[i] = value;
                    changed = true;
                }
                if changed {
                    row.changed = true;
                    updated += 1;
                } else {
                    unchanged += 1;
                }
            }
            None => {
                let mut fields = vec![String::new(); width];
                for (i, value) in cells {
                    fields[i] = value;
                }
                if let Some(key) = key {
                    index.insert(key, rows.len());
                }
                rows.push(Row { fields, span: None, changed: true });
                inserted += 1;
            }
        }
    }
    if !rows.iter().any(|r| r.changed) {
        return Ok(Outcome { content: None, inserted, updated, unchanged });
    }

    let newline = if text.contains("\r\n") {
        "\r\n"
    } else if !text.contains('\n') && text.contains('\r') {
        "\r"
    } else {
        "\n"
    };
    let ended = text.is_empty() || text.ends_with(['\n', '\r']);
    let mut out = String::with_capacity(text.len() + 256);
    out.push_str(bom);
    let start = rows.first().and_then(|r| r.span).map_or(0, |s| s.0);
    out.push_str(&text[..start]);
    let mut added = false;
    for row in &rows {
        match row.span {
            Some((from, to)) if !row.changed => out.push_str(&text[from..to]),
            Some((from, to)) => {
                let original = &text[from..to];
                let body = original.trim_matches(['\r', '\n']);
                let lead = original.len() - original.trim_start_matches(['\r', '\n']).len();
                out.push_str(&original[..lead]);
                out.push_str(&line(&row.fields, delimiter)?);
                out.push_str(&original[lead + body.len()..]);
            }
            None => {
                if !added && !out.ends_with(['\n', '\r']) && out.len() > bom.len() {
                    out.push_str(newline);
                }
                added = true;
                out.push_str(&line(&row.fields, delimiter)?);
                out.push_str(newline);
            }
        }
    }
    if added && !ended {
        out.truncate(out.len() - newline.len());
    }
    if out.len() > MAX_FILE {
        return Err("the file would grow beyond 10 MB".into());
    }

    // a stray quote could make the new text read differently: never write that
    let reread = parse_rows(&out[bom.len()..], delimiter)?;
    if reread.len() != rows.len() || reread.iter().zip(&rows).any(|(a, b)| a.fields != b.fields) {
        return Err("this file cannot be rewritten safely (check its quotes); nothing was written".into());
    }
    Ok(Outcome { content: Some(out.into_bytes()), inserted, updated, unchanged })
}

/// One record as a line, without its end.
fn line(fields: &[String], delimiter: u8) -> Result<String, String> {
    let mut writer = csv::WriterBuilder::new()
        .delimiter(delimiter)
        .terminator(csv::Terminator::Any(b'\n'))
        .from_writer(Vec::new());
    writer.write_record(fields).map_err(|e| e.to_string())?;
    let mut bytes = writer.into_inner().map_err(|e| e.to_string())?;
    bytes.pop();
    String::from_utf8(bytes).map_err(|e| e.to_string())
}

/// Put `content` in place of the file in one step, keeping its permissions,
/// unless it changed meanwhile.
fn replace(path: &Path, expected: &[u8], content: &[u8]) -> Result<(), String> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let fail = |e: std::io::Error| format!("cannot write: {e}");
    let permissions = std::fs::metadata(path).map_err(fail)?.permissions();
    if permissions.readonly() {
        return Err("the file is read only".into());
    }
    let name = path.file_name().ok_or("not a file")?.to_string_lossy();
    let temporary = path.with_file_name(format!(
        ".{name}.{}-{}.tmp",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(&temporary).map_err(fail)?;
    let done = (|| {
        file.write_all(content).map_err(fail)?;
        file.set_permissions(permissions).map_err(fail)?;
        file.sync_all().map_err(fail)?;
        if std::fs::read(path).map_err(fail)? != expected {
            return Err("the file changed while writing; nothing was written".to_string());
        }
        std::fs::rename(&temporary, path).map_err(fail)
    })();
    if done.is_err() {
        std::fs::remove_file(&temporary).ok();
    }
    done
}

#[cfg(test)]
mod tests;
