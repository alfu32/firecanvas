//! SQLite on a database image held in memory (#141): the databases that live
//! inside a document. A call loads the image, runs one statement and gives the
//! new image back; nothing is read from or written to disk, and the statement
//! cannot reach anything but this database.

use std::time::{Duration, Instant};

use rusqlite::config::DbConfig;
use rusqlite::hooks::{AuthAction, AuthContext, Authorization};
use rusqlite::limits::Limit;
use rusqlite::types::{Value as Sql, ValueRef};
use rusqlite::{params_from_iter, Connection, MAIN_DB};
use serde_json::Value;

use crate::error::{DbError, DbResult};
use crate::result::{ExecResult, QueryResult};

/// Largest database a document keeps.
pub const MAX_IMAGE_BYTES: usize = 4 * 1024 * 1024;
/// Most rows one query returns.
pub const MAX_ROWS: usize = 10_000;
const TIMEOUT: Duration = Duration::from_secs(10);

/// What a statement produced.
#[derive(Debug)]
pub struct Outcome {
    pub result: QueryResult,
    pub exec: ExecResult,
    /// The database after the statement, when it differs from before.
    pub image: Option<Vec<u8>>,
}

fn failed(e: rusqlite::Error) -> DbError {
    let mut message = e.to_string();
    if message.contains("database or disk is full") {
        message = format!("the document database is full (limit {} MB)", MAX_IMAGE_BYTES >> 20);
    } else if message.contains("not authorized") || message.contains("too many attached") {
        message = format!("not allowed in a document database: {message}");
    }
    DbError::Query { message }
}

fn refused(message: impl Into<String>) -> DbError {
    DbError::Query { message: message.into() }
}

/// No other files, no extensions, no settings.
fn authorize(context: AuthContext<'_>) -> Authorization {
    match context.action {
        AuthAction::Attach { .. } | AuthAction::Detach { .. } | AuthAction::Unknown { .. } => Authorization::Deny,
        AuthAction::Function { function_name } if function_name.eq_ignore_ascii_case("load_extension") => {
            Authorization::Deny
        }
        AuthAction::Pragma { pragma_name, .. } => {
            // these describe the schema (and FTS asks for data_version)
            const READING: [&str; 9] = [
                "table_info", "table_xinfo", "table_list", "index_list", "index_info",
                "index_xinfo", "foreign_key_list", "user_version", "data_version",
            ];
            if READING.iter().any(|p| pragma_name.eq_ignore_ascii_case(p)) {
                Authorization::Allow
            } else {
                Authorization::Deny
            }
        }
        _ => Authorization::Allow,
    }
}

fn open(image: &[u8]) -> rusqlite::Result<Connection> {
    let mut db = Connection::open_in_memory()?;
    if !image.is_empty() {
        db.deserialize_read_exact(MAIN_DB, image, image.len(), false)?;
    }
    // the file may come from anyone: its schema gets no special trust
    db.set_db_config(DbConfig::SQLITE_DBCONFIG_DEFENSIVE, true)?;
    db.execute_batch("PRAGMA trusted_schema = OFF; PRAGMA temp_store = MEMORY;")?;
    let page: i64 = db.query_row("PRAGMA page_size", [], |r| r.get(0))?;
    let pages = MAX_IMAGE_BYTES as i64 / page.max(512);
    db.execute_batch(&format!("PRAGMA max_page_count = {pages}; PRAGMA temp.max_page_count = {pages};"))?;
    db.set_limit(Limit::SQLITE_LIMIT_ATTACHED, 0)?;
    db.set_limit(Limit::SQLITE_LIMIT_LENGTH, MAX_IMAGE_BYTES as i32)?;
    let deadline = Instant::now() + TIMEOUT;
    db.progress_handler(1000, Some(move || Instant::now() > deadline))?;
    db.authorizer(Some(authorize))?;
    Ok(db)
}

fn bind(v: &Value) -> Sql {
    match v {
        Value::Null => Sql::Null,
        Value::Bool(b) => Sql::Integer(*b as i64),
        Value::Number(n) => match (n.as_i64(), n.as_f64()) {
            (Some(i), _) => Sql::Integer(i),
            (None, Some(f)) => Sql::Real(f),
            _ => Sql::Text(n.to_string()),
        },
        Value::String(s) => Sql::Text(s.clone()),
        Value::Array(_) | Value::Object(_) => Sql::Text(v.to_string()),
    }
}

fn cell(v: ValueRef<'_>) -> (Value, usize) {
    match v {
        ValueRef::Null => (Value::Null, 4),
        ValueRef::Integer(i) => (Value::from(i), 8),
        ValueRef::Real(f) => (Value::from(f), 8),
        ValueRef::Text(t) => (Value::String(String::from_utf8_lossy(t).into_owned()), t.len()),
        ValueRef::Blob(b) => (Value::String(crate::drivers::common::hex_encode(b)), b.len() * 2),
    }
}

/// Run one statement against `image` (empty: a new database).
pub fn run(image: &[u8], sql: &str, params: &[Value]) -> DbResult<Outcome> {
    if image.len() > MAX_IMAGE_BYTES {
        return Err(refused(format!("the document database is larger than {} MB", MAX_IMAGE_BYTES >> 20)));
    }
    let mut db = open(image).map_err(failed)?;
    let mut result = QueryResult::default();
    let affected;
    {
        let before = db.total_changes();
        let mut statement = db.prepare(sql).map_err(failed)?;
        let columns: Vec<String> = statement.column_names().map(str::to_owned).collect();
        let mut rows = statement.query(params_from_iter(params.iter().map(bind))).map_err(failed)?;
        let mut size = 0;
        while let Some(row) = rows.next().map_err(failed)? {
            if result.rows.len() >= MAX_ROWS {
                return Err(refused(format!("more than {MAX_ROWS} rows: add a LIMIT")));
            }
            let mut cells = Vec::with_capacity(columns.len());
            for i in 0..columns.len() {
                let (value, bytes) = cell(row.get_ref(i).map_err(failed)?);
                size += bytes;
                cells.push(value);
            }
            if size > MAX_IMAGE_BYTES {
                return Err(refused("the result is too large: select less"));
            }
            result.rows.push(Value::Array(cells));
        }
        result.columns = columns;
        drop(rows);
        drop(statement);
        // `changes` keeps the last count after statements that change nothing
        affected = if db.total_changes() == before { 0 } else { db.changes() };
    }
    db.authorizer(None::<fn(AuthContext<'_>) -> Authorization>).map_err(failed)?;
    if !db.is_autocommit() {
        return Err(refused("each call is one statement: transactions cannot be left open"));
    }
    let pages: i64 = db.query_row("PRAGMA page_count", [], |r| r.get(0)).map_err(failed)?;
    let after = if pages == 0 { Vec::new() } else { db.serialize(MAIN_DB).map_err(failed)?.to_vec() };
    if after.len() > MAX_IMAGE_BYTES {
        return Err(refused(format!("the document database is full (limit {} MB)", MAX_IMAGE_BYTES >> 20)));
    }
    Ok(Outcome { result, exec: ExecResult { rows_affected: affected }, image: (after != image).then_some(after) })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn apply(image: &mut Vec<u8>, sql: &str, params: &[Value]) -> DbResult<Outcome> {
        let mut outcome = run(image, sql, params)?;
        if let Some(next) = outcome.image.take() {
            *image = next;
        }
        Ok(outcome)
    }

    #[test]
    fn data_stays_in_the_image() {
        let mut image = Vec::new();
        assert!(run(&image, "select 1", &[]).unwrap().image.is_none(), "reading writes nothing");
        apply(&mut image, "create table t (region text, amount integer)", &[]).unwrap();
        let added = apply(&mut image, "insert into t values (?, ?)", &[json!("EU"), json!(5)]).unwrap();
        assert_eq!(added.exec.rows_affected, 1);
        let read = run(&image, "select * from t", &[]).unwrap();
        assert!(read.image.is_none());
        assert_eq!(read.result.rows_as_objects(), vec![json!({ "region": "EU", "amount": 5 })]);
        assert_eq!(run(&image, "create table if not exists t (x)", &[]).unwrap().exec.rows_affected, 0);
        apply(&mut image, "alter table t rename column amount to total", &[]).unwrap();
        apply(&mut image, "alter table t add column note text", &[]).unwrap();
        apply(&mut image, "drop table t", &[]).unwrap();
        run(&image, "select * from pragma_table_info('sqlite_schema')", &[]).unwrap();
    }

    #[test]
    fn nothing_outside_the_database_can_be_reached() {
        let dir = tempfile::tempdir().unwrap();
        let other = dir.path().join("other.sqlite");
        let mut image = Vec::new();
        apply(&mut image, "create table t (x)", &[]).unwrap();
        let path = other.display();
        for sql in [
            format!("attach database '{path}' as o"),
            format!("attach database 'file:{path}' as o"),
            format!("vacuum into '{path}'"),
            "detach database main".into(),
            "select load_extension('x')".into(),
            format!("pragma temp_store_directory = '{}'", dir.path().display()),
            "pragma max_page_count = 100000000".into(),
            "pragma writable_schema = on".into(),
            "pragma journal_mode = wal".into(),
            "begin".into(),
            "create table a (x); create table b (x)".into(),
        ] {
            assert!(run(&image, &sql, &[]).is_err(), "{sql}");
        }
        assert!(run(&image, "vacuum into ?", &[json!(path.to_string())]).is_err());
        assert!(!other.exists());
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[test]
    fn size_rows_and_broken_images_are_limited() {
        let mut image = Vec::new();
        apply(&mut image, "create table t (x blob)", &[]).unwrap();
        let before = image.clone();
        let full = apply(&mut image, "insert into t values (zeroblob(4194000))", &[]).unwrap_err();
        assert!(full.to_string().contains("full"), "{full}");
        assert_eq!(image, before);
        let many = "with recursive n(i) as (select 1 union all select i + 1 from n) select i from n";
        assert!(run(&image, many, &[]).unwrap_err().to_string().contains("rows"));
        assert!(run(b"not a database at all", "select * from t", &[]).is_err());
        assert!(run(&vec![0; MAX_IMAGE_BYTES + 1], "select 1", &[]).is_err());
    }
}
