//! MySQL / MariaDB driver (`sqlx`, mysql protocol — one protocol covers both
//! engines, DESIGN.md §7; the [`crate::DbDriver`] variant only names the
//! engine for UI/docs and default-port purposes).

use std::time::Duration;

use async_trait::async_trait;
use serde_json::Value;
use sqlx::mysql::{MySqlArguments, MySqlPoolOptions, MySqlRow};
use sqlx::query::Query;
use sqlx::{Column, Decode, MySql, Row, TypeInfo, ValueRef};

use crate::db::Db;
use crate::def::ConnectionDef;
use crate::error::{DbError, DbResult};
use crate::result::{ExecResult, QueryResult};
use crate::secret::SecretResolver;

/// Stateless MySQL/MariaDB driver.
#[derive(Debug, Clone, Copy, Default)]
pub struct MysqlDriver;

impl MysqlDriver {
    /// Builds the `mysql://` URL, percent-encoding user and password.
    pub(crate) fn connection_url(def: &ConnectionDef, password: Option<&str>) -> String {
        let user = crate::drivers::common::percent_encode(&def.user);
        let auth = match password {
            Some(pw) => format!("{user}:{}", crate::drivers::common::percent_encode(pw)),
            None => user,
        };
        let port = def.effective_port().unwrap_or(3306);
        format!("mysql://{auth}@{}:{port}/{}", def.host, def.database)
    }

    async fn connect(
        &self,
        def: &ConnectionDef,
        secrets: &dyn SecretResolver,
    ) -> DbResult<sqlx::MySqlPool> {
        let password = secrets.resolve(&def.secret_ref)?;
        let url = Self::connection_url(def, password.as_deref());
        MySqlPoolOptions::new()
            .max_connections(2)
            .acquire_timeout(Duration::from_secs(10))
            .connect(&url)
            .await
            .map_err(|e| DbError::Connection {
                driver: "mysql",
                host: def.host.clone(),
                port: def.effective_port().unwrap_or(3306),
                message: e.to_string(),
            })
    }
}

fn bind_mysql<'q>(
    q: Query<'q, MySql, MySqlArguments>,
    v: &Value,
) -> Query<'q, MySql, MySqlArguments> {
    match v {
        Value::Null => q.bind(None::<String>),
        Value::Bool(b) => q.bind(*b),
        Value::Number(n) => match (n.as_i64(), n.as_f64()) {
            (Some(i), _) => q.bind(i),
            (None, Some(f)) => q.bind(f),
            _ => q.bind(n.to_string()),
        },
        Value::String(s) => q.bind(s.clone()),
        // MySQL has no positional JSON cast in all versions; send JSON
        // structures as text (`CAST(? AS JSON)` in SQL when needed).
        Value::Array(_) | Value::Object(_) => q.bind(v.to_string()),
    }
}

/// Converts one cell to JSON (see `postgres::pg_cell` for the strategy).
fn mysql_cell(row: &MySqlRow, i: usize) -> DbResult<Value> {
    let raw = row.try_get_raw(i)?;
    if raw.is_null() {
        return Ok(Value::Null);
    }
    let ty = raw.type_info().name().to_owned();
    let v = match ty.as_str() {
        "BOOLEAN" => Value::Bool(row.try_get(i)?),
        "TINYINT" | "SMALLINT" | "MEDIUMINT" | "INT" | "INTEGER" | "BIGINT" | "YEAR" => {
            Value::from(row.try_get::<i64, _>(i)?)
        }
        "FLOAT" => Value::from(row.try_get::<i64, _>(i)?),
        "DOUBLE" => Value::from(row.try_get::<f64, _>(i)?),
        "VARCHAR" | "CHAR" | "TEXT" | "TINYTEXT" | "MEDIUMTEXT" | "LONGTEXT" | "ENUM" | "SET"
        | "STRING" | "VAR_STRING" => Value::String(row.try_get::<String, _>(i)?),
        "JSON" => row.try_get::<Value, _>(i)?,
        "DATE" => Value::String(row.try_get::<chrono::NaiveDate, _>(i)?.to_string()),
        "DATETIME" | "TIMESTAMP" => {
            Value::String(row.try_get::<chrono::NaiveDateTime, _>(i)?.to_string())
        }
        "TIME" => Value::String(row.try_get::<chrono::NaiveTime, _>(i)?.to_string()),
        "BLOB" | "TINYBLOB" | "MEDIUMBLOB" | "LONGBLOB" | "BINARY" | "VARBINARY" | "BIT" => {
            let bytes: Vec<u8> = row.try_get(i)?;
            Value::String(crate::drivers::common::hex_encode(&bytes))
        }
        // DECIMAL/NEWDECIMAL and anything else: raw text decode, else a
        // cast hint (`CAST(col AS CHAR)`).
        _ => match <String as Decode<MySql>>::decode(raw) {
            Ok(s) => Value::String(s),
            Err(_) => return Err(DbError::UnsupportedType(ty)),
        },
    };
    Ok(v)
}

fn mysql_row(row: &MySqlRow) -> DbResult<Value> {
    let cells = row.columns().len();
    let mut arr = Vec::with_capacity(cells);
    for i in 0..cells {
        arr.push(mysql_cell(row, i)?);
    }
    Ok(Value::Array(arr))
}

#[async_trait]
impl Db for MysqlDriver {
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
            q = bind_mysql(q, p);
        }
        let rows = q
            .fetch_all(&pool)
            .await
            .map_err(|e| DbError::Query { message: e.to_string() })?;

        let columns = rows
            .first()
            .map(|r: &MySqlRow| r.columns().iter().map(|c| c.name().to_owned()).collect())
            .unwrap_or_default();
        let mut out = Vec::with_capacity(rows.len());
        for row in &rows {
            out.push(mysql_row(row)?);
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
            q = bind_mysql(q, p);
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
        let mut def = ConnectionDef::new("db", DbDriver::Mariadb, "db.local", "shop", "shop");
        def.port = Some(3307);
        assert_eq!(
            MysqlDriver::connection_url(&def, Some("p/ss")),
            "mysql://shop:p%2Fss@db.local:3307/shop"
        );
    }
}
