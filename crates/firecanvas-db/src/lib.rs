//! # firecanvas-db
//!
//! FireCanvas's database connector layer: a unified call-site API over the
//! supported engines, plus the connection registry and secret resolution.
//! Implements DESIGN.md §7 (M9, TASKS 9.1–9.7).
//!
//! ## Layout
//!
//! | Module | Contents |
//! |---|---|
//! | [`def`] | [`ConnectionDef`] (stored in documents, **no secrets**) and [`DbDriver`] |
//! | [`db`] | the [`Db`] trait, [`driver_for`] dispatch and the [`DbClient`] facade |
//! | [`registry`] | name-keyed in-memory [`ConnectionRegistry`] (the authoritative copy lives in the `.fcx` document) |
//! | [`secret`] | [`SecretResolver`] + `env:`/`file:` resolvers (OS keyring is a TODO, M8.3) |
//! | [`result`] | columnar JSON [`QueryResult`] / [`ExecResult`] (DESIGN.md §7) |
//! | [`embedded`] | databases kept inside a document: SQLite on an in-memory image |
//! | [`drivers`] | one module per engine: `postgres`, `mysql` (+MariaDB), `sqlite`, `mssql` (tiberius), `h2` (PG-wire), `oracle` (stub) |
//!
//! ## Driver matrix
//!
//! | Driver | Backing | Placeholder | Notes |
//! |---|---|---|---|
//! | Postgres | `sqlx` | `$1…` | |
//! | MySQL / MariaDB | `sqlx` (mysql protocol) | `?` | one protocol, two [`DbDriver`] variants |
//! | SQLite | `sqlx` | `?` | `database` field = file path |
//! | MSSQL | `tiberius` | `@P1…` | sqlx dropped MSSQL; tiberius is maintained |
//! | H2 | PostgreSQL wire (server mode) | `$1…` | delegates to the Postgres driver; documented limitations in [`drivers::h2`] |
//! | Oracle | `oracle` crate + OCI (planned) | — | stub returning `NotImplemented` (TASKS 9.7) |
//!
//! ## Example
//!
//! ```no_run
//! use firecanvas_db::{ConnectionDef, DbClient, DbDriver, EnvSecretResolver};
//! use std::sync::Arc;
//!
//! # async fn demo() -> firecanvas_db::DbResult<()> {
//! let def = ConnectionDef {
//!     name: "sales".into(),
//!     driver: DbDriver::Sqlite,
//!     host: String::new(),
//!     port: None,
//!     database: "/data/sales.sqlite".into(), // SQLite: file path
//!     user: String::new(),
//!     secret_ref: "env:FC_SALES_PW".into(),  // ignored for SQLite
//! };
//!
//! let client = DbClient::new(Arc::new(EnvSecretResolver));
//! let result = client
//!     .query(&def, "SELECT region, amount FROM orders WHERE amount > ?", &[1_000.0.into()])
//!     .await?;
//! // result.columns: ["region", "amount"], result.rows: [["EU", 4200.0], …]
//! # Ok(())
//! # }
//! ```
//!
//! ## What this crate deliberately does *not* do
//!
//! - **No refresh scheduling** — scripts self-schedule refreshes via timers
//!   (decision D-006); the DB layer is an imperative API.
//! - **No secret storage** — secrets resolve at query time via
//!   [`SecretResolver`] and are never persisted.
//! - **No SQL translation** — engine-native placeholders pass through;
//!   see [`db::Db`] docs.
//!
//! No GPUI/tauri/UI dependencies by design: the backend depends on this
//! crate, never the other way around (DESIGN.md §2 dependency rule).

pub mod db;
pub mod def;
pub mod drivers;
pub mod embedded;
pub mod error;
pub mod registry;
pub mod result;
pub mod secret;

pub use db::{driver_for, Db, DbClient, Params};
pub use def::{ConnectionDef, DbDriver};
pub use error::{DbError, DbResult};
pub use registry::ConnectionRegistry;
pub use result::{ExecResult, QueryResult};
pub use secret::{ChainResolver, EnvSecretResolver, FileSecretResolver, SecretResolver};
