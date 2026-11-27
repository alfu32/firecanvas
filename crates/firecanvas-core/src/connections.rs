//! Connection definitions — the canonical, serialization-side types for the
//! document's `connections[]` registry (DESIGN.md §3, §7; decision D-016:
//! core owns them because `.fcx` documents must serialize connection
//! *definitions*; `firecanvas-db` re-exports and adds the runtime drivers).
//!
//! **Secrets are never stored here**: [`ConnectionDef::secret_ref`] is an
//! indirection (e.g. `env:FC_MY_DB_PW`, `file:/path/to/secret`) resolved
//! through a secret resolver at query time (see `firecanvas-db`).

use std::fmt;
use serde::{Deserialize, Serialize};

/// The database engines FireCanvas can talk to (DESIGN.md §3, §7).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DbDriver {
    /// PostgreSQL via `sqlx`.
    Postgres,
    /// MySQL via `sqlx` (mysql protocol).
    Mysql,
    /// MariaDB — same mysql protocol as [`DbDriver::Mysql`]; a separate
    /// variant so connection definitions, UI pickers and docs can name the
    /// engine the user actually runs (TASKS 9.4).
    Mariadb,
    /// SQLite via `sqlx` — local file paths only.
    Sqlite,
    /// Microsoft SQL Server via `tiberius` (sqlx dropped MSSQL — DESIGN.md §7).
    Mssql,
    /// Oracle — not implemented yet (TASKS 9.7, `oracle` crate + OCI).
    Oracle,
    /// H2 (Java DB) via its **PostgreSQL wire protocol server mode**.
    /// Delegates to the Postgres driver; documented limitations apply
    /// (see `firecanvas-db::drivers::h2`).
    H2,
}

impl DbDriver {
    /// Every driver, in a stable order (UI pickers, tests).
    pub fn all() -> [DbDriver; 7] {
        [
            DbDriver::Postgres,
            DbDriver::Mysql,
            DbDriver::Mariadb,
            DbDriver::Sqlite,
            DbDriver::Mssql,
            DbDriver::Oracle,
            DbDriver::H2,
        ]
    }

    /// Well-known default port, when the engine has one. `None` for engines
    /// without a network port (SQLite).
    pub fn default_port(self) -> Option<u16> {
        match self {
            DbDriver::Postgres => Some(5432),
            // MySQL and MariaDB share the protocol and the port.
            DbDriver::Mysql | DbDriver::Mariadb => Some(3306),
            DbDriver::Sqlite => None,
            DbDriver::Mssql => Some(1433),
            DbDriver::Oracle => Some(1521),
            // H2's PostgreSQL-mode server listens on 9092 by default
            // (`org.h2.tools.Server -pg`), NOT 5432.
            DbDriver::H2 => Some(9092),
        }
    }

    /// True for engines that speak the MySQL client protocol.
    pub fn uses_mysql_protocol(self) -> bool {
        matches!(self, DbDriver::Mysql | DbDriver::Mariadb)
    }

    /// True for engines that speak the PostgreSQL wire protocol (H2 in its
    /// PostgreSQL server mode is wire-compatible enough for basic queries).
    pub fn uses_postgres_wire(self) -> bool {
        matches!(self, DbDriver::Postgres | DbDriver::H2)
    }

    /// True when the driver dials a TCP host (false for embedded engines).
    pub fn is_network(self) -> bool {
        !matches!(self, DbDriver::Sqlite)
    }
}

impl fmt::Display for DbDriver {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = match self {
            DbDriver::Postgres => "postgres",
            DbDriver::Mysql => "mysql",
            DbDriver::Mariadb => "mariadb",
            DbDriver::Sqlite => "sqlite",
            DbDriver::Mssql => "mssql",
            DbDriver::Oracle => "oracle",
            DbDriver::H2 => "h2",
        };
        f.write_str(name)
    }
}

/// A connection definition, as stored in the document's
/// `connections[]` registry (DESIGN.md §1, §7).
///
/// Field semantics per driver:
/// - SQLite: `database` is the **file path**; `host`, `port`, `user` and
///   `secret_ref` are ignored.
/// - Everything else: host/port/database/user identify the server; `port`
///   defaults to [`DbDriver::default_port`] when `None`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConnectionDef {
    /// Unique registry key (also the name scripts reference in `db.query`).
    pub name: String,
    pub driver: DbDriver,
    /// Server host; ignored for SQLite.
    pub host: String,
    /// `None` → [`DbDriver::default_port`].
    pub port: Option<u16>,
    /// Database name, or the **file path** for SQLite.
    pub database: String,
    /// Login user; ignored for SQLite.
    pub user: String,
    /// Indirection to the password, resolved at query time (never stored).
    pub secret_ref: String,
}

impl ConnectionDef {
    /// The port to dial: explicit, else the driver default.
    pub fn effective_port(&self) -> Option<u16> {
        self.port.or_else(|| self.driver.default_port())
    }

    /// Convenience constructor with default port and empty `secret_ref`.
    pub fn new(
        name: impl Into<String>,
        driver: DbDriver,
        host: impl Into<String>,
        database: impl Into<String>,
        user: impl Into<String>,
    ) -> Self {
        Self {
            name: name.into(),
            driver,
            host: host.into(),
            port: None,
            database: database.into(),
            user: user.into(),
            secret_ref: String::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_ports_match_engine_conventions() {
        assert_eq!(DbDriver::Postgres.default_port(), Some(5432));
        assert_eq!(DbDriver::Mysql.default_port(), Some(3306));
        assert_eq!(DbDriver::Mariadb.default_port(), Some(3306));
        assert_eq!(DbDriver::Sqlite.default_port(), None);
        assert_eq!(DbDriver::Mssql.default_port(), Some(1433));
        assert_eq!(DbDriver::Oracle.default_port(), Some(1521));
        // H2's PostgreSQL-mode server, not 5432.
        assert_eq!(DbDriver::H2.default_port(), Some(9092));
    }

    #[test]
    fn protocol_families() {
        assert!(DbDriver::Mariadb.uses_mysql_protocol());
        assert!(DbDriver::H2.uses_postgres_wire());
        assert!(!DbDriver::Sqlite.is_network());
        assert!(DbDriver::Mssql.is_network());
    }

    #[test]
    fn effective_port_falls_back_to_default() {
        let mut def = ConnectionDef::new("pg", DbDriver::Postgres, "db.local", "app", "app");
        assert_eq!(def.effective_port(), Some(5432));
        def.port = Some(6543);
        assert_eq!(def.effective_port(), Some(6543));
    }

    #[test]
    fn display_names_are_lowercase() {
        assert_eq!(DbDriver::Postgres.to_string(), "postgres");
        assert_eq!(DbDriver::H2.to_string(), "h2");
    }

    #[test]
    fn connection_def_round_trips_through_json() {
        let def = ConnectionDef::new("main", DbDriver::Postgres, "db.local", "app", "app");
        let json = serde_json::to_string(&def).unwrap();
        let back: ConnectionDef = serde_json::from_str(&json).unwrap();
        assert_eq!(back, def);
        // Secrets never serialize — the ref is an indirection, not a secret.
        assert!(!json.contains("password"));
    }
}
