//! PostgreSQL driver (`sqlx`).
//!
//! Also the engine behind [`crate::drivers::h2::H2Driver`]: H2's PostgreSQL
//! server mode speaks (a subset of) this wire protocol, see that module.

use std::time::Duration;

use async_trait::async_trait;
use serde_json::Value;
use sqlx::postgres::{PgArguments, PgPoolOptions, PgRow};
use sqlx::query::Query;
use sqlx::{Column, Decode, Postgres, Row, TypeInfo, ValueRef};

use crate::db::Db;
use crate::def::ConnectionDef;
use crate::drivers::common::hex_encode;
use crate::error::{DbError, DbResult};
use crate::result::{ExecResult, QueryResult};
use crate::secret::SecretResolver;

/// Stateless Postgres driver.
#[derive(Debug, Clone, Copy, Default)]
pub struct PostgresDriver;

impl PostgresDriver {
    /// Builds the `postgres://` URL, percent-encoding user and password.
    pub(crate) fn connection_url(def: &ConnectionDef, password: Option<&str>) -> String {
        let user = crate::drivers::common::percent_encode(&def.user);
        let auth = match password {
            Some(pw) => format!("{user}:{}", crate::drivers::common::percent_encode(pw)),
            None => user,
        };
        let port = def.effective_port().unwrap_or(5432);
        format!("postgres://{auth}@{}:{port}/{}", def.host, def.database)
    }

    async fn connect(
        &self,
        def: &ConnectionDef,
        secrets: &dyn SecretResolver,
    ) -> DbResult<sqlx::PgPool> {
        let password = secrets.resolve(&def.secret_ref)?;
        let url = Self::connection_url(def, password.as_deref());
        PgPoolOptions::new()
            .max_connections(2)
            .acquire_timeout(Duration::from_secs(10))
            .connect(&url)
            .await
            .map_err(|e| DbError::Connection {
                driver: "postgres",
                host: def.host.clone(),
                port: def.effective_port().unwrap_or(5432),
                message: e.to_string(),
            })
    }
}

/// Binds one JSON param as a concrete sqlx value (owned — the borrow outlives
/// the query, but binding owned values keeps lifetimes simple).
fn bind_pg<'q>(
    q: Query<'q, Postgres, PgArguments>,
    v: &Value,
) -> Query<'q, Postgres, PgArguments> {
    match v {
        Value::Null => q.bind(None::<String>),
        Value::Bool(b) => q.bind(*b),
        Value::Number(n) => match (n.as_i64(), n.as_f64()) {
            (Some(i), _) => q.bind(i),
            (None, Some(f)) => q.bind(f),
            // u64 beyond i64: rare; send as text rather than truncate.
            _ => q.bind(n.to_string()),
        },
        Value::String(s) => q.bind(s.clone()),
        // Structured params go through as JSON text; cast in SQL
        // (`$1::jsonb`) when targeting a JSON column.
        Value::Array(_) | Value::Object(_) => q.bind(v.to_string()),
    }
}

/// Converts one cell to JSON. Known types decode natively; anything else is
/// readable when the wire format is text, else an actionable
/// [`DbError::UnsupportedType`] ("cast to text") is returned.
fn pg_cell(row: &PgRow, i: usize) -> DbResult<Value> {
    let raw = row.try_get_raw(i)?;
    if raw.is_null() {
        return Ok(Value::Null);
    }
    let ty = raw.type_info().name().to_owned();
    let v = match ty.as_str() {
        "BOOL" => Value::Bool(row.try_get(i)?),
        "INT2" | "SMALLINT" => json_i64(row.try_get::<i16, _>(i)? as i64),
        "INT4" | "INT" | "INTEGER" | "SERIAL" => json_i64(row.try_get::<i32, _>(i)? as i64),
        "INT8" | "BIGINT" | "BIGSERIAL" => json_i64(row.try_get::<i64, _>(i)?),
        "FLOAT4" | "REAL" => json_f64(row.try_get::<f32, _>(i)? as f64),
        "FLOAT8" | "DOUBLE PRECISION" => json_f64(row.try_get::<f64, _>(i)?),
        "TEXT" | "VARCHAR" | "CHAR" | "BPCHAR" | "NAME" | "CITEXT" | "UNKNOWN" => {
            Value::String(row.try_get::<String, _>(i)?)
        }
        "JSON" | "JSONB" => row.try_get::<Value, _>(i)?,
        "TIMESTAMP" => {
            Value::String(row.try_get::<chrono::NaiveDateTime, _>(i)?.to_string())
        }
        "TIMESTAMPTZ" | "TIMESTAMP WITH TIME ZONE" => Value::String(
            row.try_get::<chrono::DateTime<chrono::Utc>, _>(i)?.to_rfc3339(),
        ),
        "DATE" => Value::String(row.try_get::<chrono::NaiveDate, _>(i)?.to_string()),
        "TIME" => Value::String(row.try_get::<chrono::NaiveTime, _>(i)?.to_string()),
        "BYTEA" => {
            let bytes: Vec<u8> = row.try_get(i)?;
            Value::String(hex_encode(&bytes))
        }
        // NUMERIC/UUID/net types etc. in binary format need extra decoders;
        // text-format values still round-trip via a raw string decode, else a
        // cast hint (`col::text`).
        _ => match <String as Decode<Postgres>>::decode(raw) {
            Ok(s) => Value::String(s),
            Err(_) => {
                return Err(DbError::UnsupportedType(ty));
            }
        },
    };
    Ok(v)
}

fn pg_row(row: &PgRow) -> DbResult<Value> {
    let cells = row.columns().len();
    let mut arr = Vec::with_capacity(cells);
    for i in 0..cells {
        arr.push(pg_cell(row, i)?);
    }
    Ok(Value::Array(arr))
}

fn json_i64(v: i64) -> Value {
    Value::from(v)
}

fn json_f64(v: f64) -> Value {
    Value::from(v)
}

#[async_trait]
impl Db for PostgresDriver {
    async fn query(
        &self,
        def: &ConnectionDef,
        sql: &str,
        params: &[Value],
        secrets: &dyn SecretResolver,
    ) -> DbResult<QueryResult> {
        let pool = self.connect(def, secrets).await?;
        let mut q = sqlx::query(sqlx::AssertSqlSafe(sql));
        for p in params {
            q = bind_pg(q, p);
        }
        let rows = q
            .fetch_all(&pool)
            .await
            .map_err(|e| DbError::Query { message: e.to_string() })?;

        let columns = rows
            .first()
            .map(|r: &PgRow| r.columns().iter().map(|c| c.name().to_owned()).collect())
            .unwrap_or_default();
        let mut out = Vec::with_capacity(rows.len());
        for row in &rows {
            out.push(pg_row(row)?);
        }
        Ok(QueryResult { columns, rows: out })
    }

    async fn exec(
        &self,
        def: &ConnectionDef,
        sql: &str,
        params: &[Value],
        secrets: &dyn SecretResolver,
    ) -> DbResult<ExecResult> {
        let pool = self.connect(def, secrets).await?;
        let mut q = sqlx::query(sqlx::AssertSqlSafe(sql));
        for p in params {
            q = bind_pg(q, p);
        }
        let res = q
            .execute(&pool)
            .await
            .map_err(|e| DbError::Query { message: e.to_string() })?;
        Ok(ExecResult { rows_affected: res.rows_affected() })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::DbDriver;

    #[test]
    fn url_builds_and_percent_encodes_credentials() {
        let mut def = ConnectionDef::new("pg", DbDriver::Postgres, "db.local", "app", "app");
        def.port = Some(6543);
        assert_eq!(
            PostgresDriver::connection_url(&def, Some("p@ss:1")),
            "postgres://app:p%40ss%3A1@db.local:6543/app"
        );
        // No password configured → user only.
        assert_eq!(
            PostgresDriver::connection_url(&def, None),
            "postgres://app@db.local:6543/app"
        );
    }
}
