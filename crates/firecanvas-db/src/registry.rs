//! The in-backend connection registry.
//!
//! DESIGN.md §7: "connections stored by name in the document". The
//! authoritative registry lives inside the `.fcx` document (owned by
//! `firecanvas-core`/the Tauri backend); this in-memory registry is what the
//! backend populates on document load so `DbClient` and future script-bridge
//! capability checks (grant per connection, D-006/M9.8) can look connections
//! up by the name a script passes to `db.query("my_conn", ...)`.

use std::collections::BTreeMap;

use crate::def::ConnectionDef;
use crate::error::{DbError, DbResult};

/// Name-keyed store of [`ConnectionDef`]s. Names are unique; iteration is
/// sorted by name (stable UI ordering for free).
#[derive(Debug, Clone, Default)]
pub struct ConnectionRegistry {
    connections: BTreeMap<String, ConnectionDef>,
}

impl ConnectionRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers a connection. Fails on a duplicate name — the connection
    /// manager UI deletes + re-registers to rename/redefine.
    pub fn register(&mut self, def: ConnectionDef) -> DbResult<()> {
        if self.connections.contains_key(&def.name) {
            return Err(DbError::DuplicateConnection(def.name));
        }
        self.connections.insert(def.name.clone(), def);
        Ok(())
    }

    /// Removes a connection, returning it (`None` if absent).
    pub fn remove(&mut self, name: &str) -> Option<ConnectionDef> {
        self.connections.remove(name)
    }

    /// Look-up by the name scripts use in `db.query(name, …)`.
    pub fn get(&self, name: &str) -> Option<&ConnectionDef> {
        self.connections.get(name)
    }

    /// All connections, sorted by name.
    pub fn list(&self) -> Vec<&ConnectionDef> {
        self.connections.values().collect()
    }

    pub fn len(&self) -> usize {
        self.connections.len()
    }

    pub fn is_empty(&self) -> bool {
        self.connections.is_empty()
    }

    /// True when `name` is registered.
    pub fn contains(&self, name: &str) -> bool {
        self.connections.contains_key(name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::def::DbDriver;

    fn def(name: &str) -> ConnectionDef {
        ConnectionDef::new(name, DbDriver::Postgres, "db.local", "app", "app")
    }

    #[test]
    fn register_get_and_uniqueness() {
        let mut reg = ConnectionRegistry::new();
        assert!(reg.is_empty());

        reg.register(def("sales")).unwrap();
        assert!(reg.contains("sales"));
        assert_eq!(reg.get("sales").unwrap().driver, DbDriver::Postgres);

        // Duplicate names are rejected — names are registry keys.
        assert!(matches!(
            reg.register(def("sales")),
            Err(DbError::DuplicateConnection(n)) if n == "sales"
        ));
    }

    #[test]
    fn remove_and_list_are_sorted() {
        let mut reg = ConnectionRegistry::new();
        for name in ["zeta", "alpha", "mid"] {
            reg.register(def(name)).unwrap();
        }
        let names: Vec<&str> = reg.list().iter().map(|d| d.name.as_str()).collect();
        assert_eq!(names, ["alpha", "mid", "zeta"]);

        let removed = reg.remove("mid").unwrap();
        assert_eq!(removed.name, "mid");
        assert_eq!(reg.len(), 2);
        assert!(reg.remove("mid").is_none());
    }
}
