//! Oracle driver — TASKS 9.7 (stub only for now).
//!
//! ## Plan (do not implement until 9.7 is scheduled)
//!
//! Oracle support needs the `oracle` crate, which links against **OCI client
//! libraries** (Instant Client) at build/runtime — the heaviest dependency in
//! the matrix (DESIGN.md §7). When scheduled:
//!
//! 1. Require `libclntsh` (Oracle Instant Client) present; document the
//!    `LD_LIBRARY_PATH` setup in AGENTS.md build quirks.
//! 2. `oracle::Connection::connect(user, password, connect_string)` with
//!    connect string `//host:port/service` (default port 1521,
//!    [`crate::DbDriver::Oracle`]).
//! 3. Bind JSON params via `oracle::sql_type::*` (Oracle types from
//!    `serde_json::Value`: number/string/timestamp), fetch rows column-wise
//!    and map into [`crate::QueryResult`] like the other drivers (dates →
//!    strings, NUMBER → number-or-string for huge precisions).
//! 4. Keep `?`-style? No — Oracle uses `:1, :2` bind names; translate the
//!    positional `Params` order onto `:N` markers (document in
//!    [`crate::Db`] then).
//! 5. Feature-gate the dependency (`firecanvas-db/oracle`) so builds without
//!    OCI libs keep working; the driver returns `NotImplemented` when the
//!    feature is off.
//!
//! Until then, every call returns a clear [`crate::DbError::NotImplemented`].

use async_trait::async_trait;
use serde_json::Value;

use crate::db::Db;
use crate::def::ConnectionDef;
use crate::error::{DbError, DbResult};
use crate::result::{ExecResult, QueryResult};
use crate::secret::SecretResolver;

/// Oracle driver placeholder (TASKS 9.7) — all calls error.
#[derive(Debug, Clone, Copy, Default)]
pub struct OracleDriver;

const NOT_IMPLEMENTED: &str =
    "Oracle support is not implemented yet (TASKS 9.7): it requires the `oracle` \
     crate plus OCI client libraries (Oracle Instant Client) at build/runtime — \
     the heaviest dependency in the matrix, scheduled last. See \
     crates/firecanvas-db/src/drivers/oracle.rs for the implementation plan.";

#[async_trait]
impl Db for OracleDriver {
    async fn query(
        &self,
        _def: &ConnectionDef,
        _sql: &str,
        _params: &[Value],
        _secrets: &dyn SecretResolver,
    ) -> DbResult<QueryResult> {
        Err(DbError::NotImplemented(NOT_IMPLEMENTED))
    }

    async fn exec(
        &self,
        _def: &ConnectionDef,
        _sql: &str,
        _params: &[Value],
        _secrets: &dyn SecretResolver,
    ) -> DbResult<ExecResult> {
        Err(DbError::NotImplemented(NOT_IMPLEMENTED))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::secret::EnvSecretResolver;

    #[tokio::test]
    async fn oracle_calls_return_a_clear_not_implemented_error() {
        let def = ConnectionDef::new(
            "ora",
            crate::def::DbDriver::Oracle,
            "db.local",
            "ORCL",
            "system",
        );
        let err = OracleDriver
            .query(&def, "SELECT 1 FROM DUAL", &[], &EnvSecretResolver)
            .await
            .unwrap_err();
        assert!(matches!(err, DbError::NotImplemented(_)));
        assert!(err.to_string().contains("TASKS 9.7"));
    }
}
