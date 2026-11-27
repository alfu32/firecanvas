//! The unified call-site API (DESIGN.md §7): one `Db` trait regardless of
//! engine, and a `DbClient` facade the Tauri backend / script bridge talks to.

use std::sync::Arc;

use async_trait::async_trait;

use crate::def::{ConnectionDef, DbDriver};
use crate::error::DbResult;
use crate::result::{ExecResult, QueryResult};
use crate::secret::SecretResolver;

/// Positional query parameters, JSON-typed (they cross the script bridge as
/// JSON, DESIGN.md §5). JSON mapping to native bind values per driver:
/// `null` → NULL, bool → bool, integer → 64-bit int, other numbers → f64,
/// string → text, array/object → JSON text (cast in SQL when a JSON column
/// type is targeted).
pub type Params = Vec<serde_json::Value>;

/// One driver implementation, exposed at a single call-site regardless of
/// engine (DESIGN.md §7). Implementations are stateless zero-sized types;
/// connections are opened per call (see `DbClient` notes on pooling).
///
/// Placeholder syntax is the engine's native one — this is a thin pass-through
/// of author-supplied SQL, not a dialect translator:
/// - Postgres / H2: `$1, $2, …`
/// - MySQL / MariaDB / SQLite: `?`
/// - MSSQL: `@P1, @P2, …`
/// - Oracle: not implemented (TASKS 9.7)
///
/// Credentials are resolved through the [`SecretResolver`] passed to each
/// call — drivers never hold secrets.
#[async_trait]
pub trait Db: Send + Sync {
    /// Runs a read query and returns columnar JSON (DESIGN.md §7).
    async fn query(
        &self,
        def: &ConnectionDef,
        sql: &str,
        params: &[serde_json::Value],
        secrets: &dyn SecretResolver,
    ) -> DbResult<QueryResult>;

    /// Runs a statement (INSERT/UPDATE/DELETE/DDL) and reports rows affected.
    async fn exec(
        &self,
        def: &ConnectionDef,
        sql: &str,
        params: &[serde_json::Value],
        secrets: &dyn SecretResolver,
    ) -> DbResult<ExecResult>;
}

/// Maps a [`DbDriver`] to its stateless driver implementation.
///
/// - `Postgres`/`H2` → `drivers::postgres::PostgresDriver` (H2 speaks the
///   PostgreSQL wire protocol in server mode — `drivers::h2`).
/// - `Mysql`/`Mariadb` → `drivers::mysql::MysqlDriver` (same protocol).
/// - `Mssql` → `drivers::mssql::MssqlDriver` (tiberius).
/// - `Oracle` → `drivers::oracle::OracleDriver` (errors `NotImplemented`).
pub fn driver_for(driver: DbDriver) -> Box<dyn Db> {
    use crate::drivers::{h2::H2Driver, mssql::MssqlDriver, mysql::MysqlDriver, oracle::OracleDriver, postgres::PostgresDriver};
    match driver {
        DbDriver::Postgres => Box::new(PostgresDriver),
        DbDriver::H2 => Box::new(H2Driver),
        DbDriver::Mysql | DbDriver::Mariadb => Box::new(MysqlDriver),
        DbDriver::Sqlite => Box::new(crate::drivers::sqlite::SqliteDriver),
        DbDriver::Mssql => Box::new(MssqlDriver),
        DbDriver::Oracle => Box::new(OracleDriver),
    }
}

/// The facade the Tauri backend (and, through the RPC bridge, scripts)
/// call into. Holds the active [`SecretResolver`]; dispatches on the
/// [`ConnectionDef`]'s driver.
///
/// Connections are opened per call — stateless and crash-safe. Per-connection
/// pooling is a follow-up optimization (tracked with TASKS 9.8, the script
/// bridge): the bridge needs capability-grant checks around each call anyway.
pub struct DbClient {
    secrets: Arc<dyn SecretResolver>,
}

impl DbClient {
    /// Creates a client resolving secrets through `resolver`.
    pub fn new(resolver: Arc<dyn SecretResolver>) -> Self {
        Self { secrets: resolver }
    }

    /// Runs a read query against the connection named by `def`.
    pub async fn query(
        &self,
        def: &ConnectionDef,
        sql: &str,
        params: &[serde_json::Value],
    ) -> DbResult<QueryResult> {
        driver_for(def.driver)
            .query(def, sql, params, self.secrets.as_ref())
            .await
    }

    /// Runs a statement against the connection named by `def`.
    pub async fn exec(
        &self,
        def: &ConnectionDef,
        sql: &str,
        params: &[serde_json::Value],
    ) -> DbResult<ExecResult> {
        driver_for(def.driver)
            .exec(def, sql, params, self.secrets.as_ref())
            .await
    }
}
