//! Crate-level docs live in `lib.rs`.

use thiserror::Error;

/// Every error `firecanvas-db` can surface.
///
/// Drivers map their native errors into [`DbError::Connection`] /
/// [`DbError::Query`], preserving the driver message. The Tauri backend and
/// the script bridge surface these as structured RPC errors (DESIGN.md §5:
/// `HostCall` failures → per-entity error badge).
#[derive(Debug, Error)]
pub enum DbError {
    /// Driver exists as a module but is not implemented yet (Oracle —
    /// TASKS 9.7; requires the `oracle` crate + OCI client libs).
    #[error("driver not implemented: {0}")]
    NotImplemented(&'static str),

    /// A column value could not be decoded to JSON. The fix is usually to
    /// cast the column to text in the query (`col::text` on Postgres).
    #[error("cannot decode column type `{0}` as JSON — cast it to text in the query")]
    UnsupportedType(String),

    /// Network connection could not be established or authenticated.
    #[error("connection to {driver} at {host}:{port} failed: {message}")]
    Connection {
        driver: &'static str,
        host: String,
        port: u16,
        message: String,
    },

    /// The statement failed on the server.
    #[error("query failed: {message}")]
    Query { message: String },

    /// The `secret_ref` on a [`crate::ConnectionDef`] could not be resolved
    /// to a password by the active [`crate::SecretResolver`].
    #[error("failed to resolve secret `{secret_ref}`: {message}")]
    Secret { secret_ref: String, message: String },

    /// Registry lookup failure.
    #[error("no connection named `{0}` in the registry")]
    UnknownConnection(String),

    /// Registry invariant: names are unique keys (DESIGN.md §7).
    #[error("a connection named `{0}` is already registered")]
    DuplicateConnection(String),
}

/// Convenience alias used throughout the crate's public API.
pub type DbResult<T> = Result<T, DbError>;

/// sqlx driver failures (row decoding, statement execution, pool acquisition
/// outside `connect()`) surface as [`DbError::Query`]. Connection
/// establishment is wrapped with host/port context at the `connect()` call
/// sites, so everything that reaches here is query-path.
impl From<sqlx::Error> for DbError {
    fn from(e: sqlx::Error) -> Self {
        DbError::Query { message: e.to_string() }
    }
}
