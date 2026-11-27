//! SQLite driver (`sqlx`). TASKS 9.2.
//!
//! The only embedded engine: [`crate::ConnectionDef::database`] holds the
//! **file path**; host/port/user/secret_ref are ignored (SQLite auth is
//! file-level). The file is created on first connect
//! (`create_if_missing(true)`) — matches the "point FireCanvas at a local
//! db" workflow; a typo'd path yields an empty db, not an error.

use async_trait::async_trait;
use serde_json::Value;
use sqlx::query::Query;
use sqlx::sqlite::{SqliteArguments, SqliteConnectOptions, SqlitePoolOptions, SqliteRow};
use sqlx::{Column, Decode, Row, Sqlite, TypeInfo, ValueRef};

use crate::db::Db;
use crate::def::ConnectionDef;
use crate::error::{DbError, DbResult};
use crate::result::{ExecResult, QueryResult};
use crate::secret::SecretResolver;

/// Stateless SQLite driver.
#[derive(Debug, Clone, Copy, Default)]
pub struct SqliteDriver;

async fn connect(def: &ConnectionDef) -> DbResult<sqlx::SqlitePool> {
    let opts = SqliteConnectOptions::new()
        .filename(&def.database)
        .create_if_missing(true);
    SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(opts)
        .await
        .map_err(|e| DbError::Connection {
            driver: "sqlite",
            host: def.database.clone(),
            port: 0,
            message: e.to_string(),
        })
}

fn bind_sqlite<'q>(
    q: Query<'q, Sqlite, SqliteArguments>,
    v: &Value,
) -> Query<'q, Sqlite, SqliteArguments> {
    match v {
        Value::Null => q.bind(None::<String>),
        Value::Bool(b) => q.bind(*b),
        Value::Number(n) => match (n.as_i64(), n.as_f64()) {
            (Some(i), _) => q.bind(i),
            (None, Some(f)) => q.bind(f),
            _ => q.bind(n.to_string()),
        },
        Value::String(s) => q.bind(s.clone()),
        Value::Array(_) | Value::Object(_) => q.bind(v.to_string()),
    }
}

/// Converts one cell to JSON. SQLite is dynamically typed; sqlx names the
/// storage class ("INTEGER", "REAL", "TEXT", "BLOB", "NULL").
fn sqlite_cell(row: &SqliteRow, i: usize) -> DbResult<Value> {
    let raw = row.try_get_raw(i)?;
    if raw.is_null() {
        return Ok(Value::Null);
    }
    let ty = raw.type_info().name().to_owned();
    let v = match ty.as_str() {
        "INTEGER" => Value::from(row.try_get::<i64, _>(i)?),
        "REAL" => Value::from(row.try_get::<f64, _>(i)?),
        "TEXT" => Value::String(row.try_get::<String, _>(i)?),
        // Binary blobs come back as `\x`-hex (consistent with the other
        // drivers) — decoding them as text would silently corrupt data.
        "BLOB" => {
            let bytes: Vec<u8> = row.try_get(i)?;
            Value::String(crate::drivers::common::hex_encode(&bytes))
        }
        _ => match <String as Decode<Sqlite>>::decode(raw) {
            Ok(s) => Value::String(s),
            Err(_) => return Err(DbError::UnsupportedType(ty)),
        },
    };
    Ok(v)
}

fn sqlite_row(row: &SqliteRow) -> DbResult<Value> {
    let cells = row.columns().len();
    let mut arr = Vec::with_capacity(cells);
    for i in 0..cells {
        arr.push(sqlite_cell(row, i)?);
    }
    Ok(Value::Array(arr))
}

#[async_trait]
impl Db for SqliteDriver {
    async fn query(
        &self,
        def: &ConnectionDef,
        sql: &str,
        params: &[Value],
        _secrets: &dyn SecretResolver,
    ) -> DbResult<QueryResult> {
        let pool = connect(def).await?;
        let mut q = sqlx::query(sqlx::AssertSqlSafe(sql));
        for p in params {
            q = bind_sqlite(q, p);
        }
        let rows = q
            .fetch_all(&pool)
            .await
            .map_err(|e| DbError::Query { message: e.to_string() })?;

        let columns = rows
            .first()
            .map(|r: &SqliteRow| r.columns().iter().map(|c| c.name().to_owned()).collect())
            .unwrap_or_default();
        let mut out = Vec::with_capacity(rows.len());
        for row in &rows {
            out.push(sqlite_row(row)?);
        }
        Ok(QueryResult { columns, rows: out })
    }

    async fn exec(
        &self,
        def: &ConnectionDef,
        sql: &str,
        params: &[Value],
        _secrets: &dyn SecretResolver,
    ) -> DbResult<ExecResult> {
        let pool = connect(def).await?;
        let mut q = sqlx::query(sqlx::AssertSqlSafe(sql));
        for p in params {
            q = bind_sqlite(q, p);
        }
        let res = q
            .execute(&pool)
            .await
            .map_err(|e| DbError::Query { message: e.to_string() })?;
        Ok(ExecResult { rows_affected: res.rows_affected() })
    }
}
