//! H2 (Java DB) over the PostgreSQL wire protocol — TASKS 9.6.
//!
//! H2 has no Rust driver, but its server can run in **PostgreSQL server
//! mode** (`org.h2.tools.Server -pg -pgPort 9092` or
//! `jdbc:h2:~/test;MODE=PostgreSQL`), speaking the PostgreSQL wire protocol.
//! We reuse the sqlx Postgres driver unchanged — the H2 variant exists so
//! connection definitions and the UI can name the engine correctly (and get
//! the 9092 default port, see [`crate::DbDriver::default_port`]).
//!
//! **Documented limitations** (PG-compat mode only):
//! - Only features the H2 PostgreSQL gateway implements: simple queries,
//!   positional `$1…` params, standard types. Exotic PG types (arrays beyond
//!   the basics, ranges, custom types) are not available.
//! - Server must be started in PostgreSQL mode with
//!   `MODE=PostgreSQL;DATABASE_TO_LOWER=TRUE` semantics on the Java side.
//! - Catalog/schema naming differs from real PostgreSQL (H2 databases map to
//!   PG "databases" loosely); system catalogs are H2's, not `pg_catalog`.
//! - Transactions/extended-protocol edge cases may behave differently —
//!   FireCanvas only issues stateless single statements today.
//!
//! If H2 support ever outgrows this, the fallback plan is the official H2
//! JDBC bridge via a small Java sidecar (same shape as the Bun sidecar).

use async_trait::async_trait;
use serde_json::Value;

use crate::db::Db;
use crate::def::ConnectionDef;
use crate::error::DbResult;
use crate::result::{ExecResult, QueryResult};
use crate::secret::SecretResolver;
use crate::drivers::postgres::PostgresDriver;

/// H2 via PostgreSQL wire — a thin delegate over [`PostgresDriver`].
#[derive(Debug, Clone, Copy, Default)]
pub struct H2Driver;

#[async_trait]
impl Db for H2Driver {
    async fn query(
        &self,
        def: &ConnectionDef,
        sql: &str,
        params: &[Value],
        secrets: &dyn SecretResolver,
    ) -> DbResult<QueryResult> {
        // Same wire protocol, same params, same `$1…` placeholders.
        PostgresDriver.query(def, sql, params, secrets).await
    }

    async fn exec(
        &self,
        def: &ConnectionDef,
        sql: &str,
        params: &[Value],
        secrets: &dyn SecretResolver,
    ) -> DbResult<ExecResult> {
        PostgresDriver.exec(def, sql, params, secrets).await
    }
}
