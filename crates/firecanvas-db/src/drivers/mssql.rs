//! MSSQL driver (`tiberius`) — TASKS 9.5.
//!
//! sqlx dropped Microsoft SQL Server support; tiberius is the maintained
//! TDS driver (DESIGN.md §7). It is not behind sqlx's pool abstractions, so
//! this module wires it into the same [`crate::Db`] trait by hand:
//! TCP connect → `Client::connect` → `client.query/execute`.
//!
//! Notes:
//! - Placeholders are `@P1, @P2, …` (see [`crate::Db`]).
//! - TLS: server-certificate trust is enabled by default
//!   (`trust_cert()`), because typical local/dev SQL Server instances use
//!   self-signed certs and tiberius' rustls path would refuse them. If a
//!   deployment needs verified TLS, this is the knob to revisit.
//! - Auth: SQL Server login (`user` + resolved secret). Windows integrated
//!   auth is out of scope for now (tiberius `winauth`/`sspi-rs` features).

use async_trait::async_trait;
use serde_json::Value;
use std::borrow::Cow;
use tiberius::{AuthMethod, Client, ColumnData, Config};
use tokio::net::TcpStream;
use tokio_util::compat::TokioAsyncWriteCompatExt;

use crate::db::Db;
use crate::def::ConnectionDef;
use crate::error::{DbError, DbResult};
use crate::result::{ExecResult, QueryResult};
use crate::secret::SecretResolver;

/// Stateless MSSQL (TDS) driver.
#[derive(Debug, Clone, Copy, Default)]
pub struct MssqlDriver;

/// Maps a JSON param onto tiberius' wire-level [`ColumnData`].
/// Borrowed strings keep the param slice alive for the duration of the call.
fn to_column_data(v: &Value) -> ColumnData<'_> {
    match v {
        Value::Null => ColumnData::Bit(None),
        Value::Bool(b) => ColumnData::Bit(Some(*b)),
        Value::Number(n) => match (n.as_i64(), n.as_f64()) {
            (Some(i), _) => ColumnData::I64(Some(i)),
            (None, Some(f)) => ColumnData::F64(Some(f)),
            _ => ColumnData::String(Some(Cow::Owned(n.to_string()))),
        },
        Value::String(s) => ColumnData::String(Some(Cow::Borrowed(s.as_str()))),
        // JSON structures as nvarchar text — SQL Server has no implicit
        // JSON parameter type; `JSON_VALUE(@P1, ...)`/`CAST(@P1 AS json)` in SQL.
        Value::Array(_) | Value::Object(_) => {
            ColumnData::String(Some(Cow::Owned(v.to_string())))
        }
    }
}

/// Converts a returned cell to JSON (`None` payload → JSON null).
fn column_data_to_json(c: ColumnData<'_>) -> Value {
    use tiberius::ColumnData as CD;
    match c {
        CD::Bit(b) => b.map(Value::Bool).unwrap_or(Value::Null),
        CD::U8(v) => v.map(|x| Value::from(x as i64)).unwrap_or(Value::Null),
        CD::I16(v) => v.map(|x| Value::from(x as i64)).unwrap_or(Value::Null),
        CD::I32(v) => v.map(|x| Value::from(x as i64)).unwrap_or(Value::Null),
        CD::I64(v) => v.map(Value::from).unwrap_or(Value::Null),
        CD::F32(v) => v.map(|x| Value::from(x as f64)).unwrap_or(Value::Null),
        CD::F64(v) => v.map(Value::from).unwrap_or(Value::Null),
        CD::String(Some(s)) => Value::String(s.into_owned()),
        CD::Guid(Some(u)) => Value::String(u.to_string()),
        CD::Numeric(Some(n)) => Value::String(format_numeric(n)),
        CD::Binary(Some(b)) => Value::String(crate::drivers::common::hex_encode(&b)),
        CD::DateTime(Some(dt)) => Value::String(format_datetime(dt.days(), dt.seconds_fragments(), 300, 1)),
        CD::SmallDateTime(Some(dt)) => Value::String(format_datetime(
            dt.days() as i32,
            dt.seconds_fragments() as u32,
            300,
            60,
        )),
        CD::Date(Some(d)) => {
            // TDS date epoch: 0001-01-01.
            let date = chrono::NaiveDate::from_ymd_opt(1, 1, 1)
                .and_then(|base| base.checked_add_signed(chrono::Duration::days(d.days() as i64)));
            date.map(|d| Value::String(d.to_string())).unwrap_or(Value::Null)
        }
        CD::Time(Some(t)) => {
            let nanos = t.increments() as f64 * (1_000_000_000f64 / 10f64.powi(t.scale() as i32));
            let secs = (nanos / 1_000_000_000.0).floor() as u32;
            let nano_rem = (nanos % 1_000_000_000.0) as u32;
            chrono::NaiveTime::from_num_seconds_from_midnight_opt(secs, nano_rem)
                .map(|t| Value::String(t.to_string()))
                .unwrap_or(Value::Null)
        }
        CD::DateTime2(Some(dt2)) => Value::String(format!(
            "{} {}",
            column_data_to_json(CD::Date(Some(dt2.date()))),
            column_data_to_json(CD::Time(Some(dt2.time())))
        )),
        CD::DateTimeOffset(Some(dto)) => {
            let offset_min = dto.offset();
            let sign = if offset_min < 0 { '-' } else { '+' };
            Value::String(format!(
                "{}{}{:02}:{:02}",
                column_data_to_json(CD::DateTime2(Some(dto.datetime2()))),
                sign,
                offset_min.abs() / 60,
                offset_min.abs() % 60
            ))
        }
        // XML and every None variant land here.
        _ => Value::Null,
    }
}

/// Numeric: exact decimal (i128 value + scale) — render as string to avoid
/// float round-trips on money-ish columns.
fn format_numeric(n: tiberius::numeric::Numeric) -> String {
    let scale = n.scale() as usize;
    let raw = n.value();
    let sign = if raw < 0 { "-" } else { "" };
    let abs = raw.unsigned_abs();
    if scale == 0 {
        return format!("{sign}{abs}");
    }
    let div = 10u128.pow(scale as u32);
    format!("{sign}{}.{:0width$}", abs / div, abs % div, width = scale)
}

/// TDS datetime → ISO string. `frag_per_sec` converts TDS time fragments
/// (1/300 s for datetime; SmallDateTime counts minutes: frag_per_sec 60).
fn format_datetime(days: i32, fragments: u32, frag_per_sec: u32, granularity_div: u32) -> String {
    let date = chrono::NaiveDate::from_ymd_opt(1900, 1, 1)
        .and_then(|base| base.checked_add_signed(chrono::Duration::days(days as i64)));
    let total_secs = (fragments / frag_per_sec) / granularity_div;
    let time = chrono::NaiveTime::from_num_seconds_from_midnight_opt(total_secs, 0);
    match (date, time) {
        (Some(d), Some(t)) => format!("{d} {t}"),
        _ => "invalid-datetime".to_owned(),
    }
}

impl MssqlDriver {
    async fn connect(
        &self,
        def: &ConnectionDef,
        secrets: &dyn SecretResolver,
    ) -> DbResult<Client<tokio_util::compat::Compat<TcpStream>>> {
        let password = secrets.resolve(&def.secret_ref)?;
        let port = def.effective_port().unwrap_or(1433);
        let mut config = Config::new();
        config.host(&def.host);
        config.port(port);
        config.database(&def.database);
        // SQL Server login; integrated Windows auth intentionally out of scope.
        config.authentication(AuthMethod::sql_server(
            &def.user,
            password.as_deref().unwrap_or(""),
        ));
        // Local/dev SQL Server instances present self-signed certificates.
        config.trust_cert();

        let tcp = TcpStream::connect((def.host.as_str(), port))
            .await
            .map_err(|e| DbError::Connection {
                driver: "mssql",
                host: def.host.clone(),
                port,
                message: e.to_string(),
            })?;
        Client::connect(config, tcp.compat_write())
            .await
            .map_err(|e| DbError::Connection {
                driver: "mssql",
                host: def.host.clone(),
                port,
                message: e.to_string(),
            })
    }

    fn build_params(params: &[Value]) -> Vec<ColumnData<'_>> {
        params.iter().map(to_column_data).collect()
    }
}

#[async_trait]
impl Db for MssqlDriver {
    async fn query(
        &self,
        def: &ConnectionDef,
        sql: &str,
        params: &[Value],
        secrets: &dyn SecretResolver,
    ) -> DbResult<QueryResult> {
        let mut client = self.connect(def, secrets).await?;
        let cd = Self::build_params(params);
        let refs: Vec<&dyn tiberius::ToSql> = cd.iter().map(|c| c as &dyn tiberius::ToSql).collect();

        let stream = client
            .query(sql, &refs)
            .await
            .map_err(|e| DbError::Query { message: e.to_string() })?;
        // A batch may return multiple result sets; concatenate them.
        let batches = stream
            .into_results()
            .await
            .map_err(|e| DbError::Query { message: e.to_string() })?;

        let mut columns: Vec<String> = Vec::new();
        let mut rows: Vec<Value> = Vec::new();
        for batch in batches {
            for row in batch {
                if columns.is_empty() {
                    columns = row.columns().iter().map(|c| c.name().to_owned()).collect();
                }
                let mut arr = Vec::with_capacity(row.columns().len());
                for i in 0..row.columns().len() {
                    let cell = row
                        .try_get::<ColumnData, usize>(i)
                        .map_err(|e| DbError::Query { message: e.to_string() })?;
                    arr.push(match cell {
                        Some(c) => column_data_to_json(c),
                        None => Value::Null,
                    });
                }
                rows.push(Value::Array(arr));
            }
        }
        Ok(QueryResult { columns, rows })
    }

    async fn exec(
        &self,
        def: &ConnectionDef,
        sql: &str,
        params: &[Value],
        secrets: &dyn SecretResolver,
    ) -> DbResult<ExecResult> {
        let mut client = self.connect(def, secrets).await?;
        let cd = Self::build_params(params);
        let refs: Vec<&dyn tiberius::ToSql> = cd.iter().map(|c| c as &dyn tiberius::ToSql).collect();

        let result = client
            .execute(sql, &refs)
            .await
            .map_err(|e| DbError::Query { message: e.to_string() })?;
        // ExecuteResult reports one count per statement in the batch.
        let rows_affected = result.rows_affected().iter().sum();
        Ok(ExecResult { rows_affected })
    }
}
