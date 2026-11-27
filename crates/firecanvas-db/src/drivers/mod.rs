//! Driver implementations, one module per engine. All implement
//! [`crate::Db`] — see that trait for placeholder syntax per engine.

pub(crate) mod common;
pub mod h2;
pub mod mssql;
pub mod mysql;
pub mod oracle;
pub mod postgres;
pub mod sqlite;
