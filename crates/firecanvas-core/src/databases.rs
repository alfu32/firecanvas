//! Databases kept inside the document (#141). Their data is part of the
//! `.fcx`: whoever gets the file gets it.

use std::sync::Arc;

use serde::{Deserialize, Serialize};

/// A SQLite database that lives in the document.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocumentDatabase {
    /// The name scripts use in `db.query`; unique among these and the
    /// document's connections.
    pub name: String,
    /// The SQLite database file, base64; empty for a database nothing was
    /// written to yet. Shared, so copies of a document stay cheap.
    #[serde(default)]
    pub image: Arc<str>,
}

impl DocumentDatabase {
    /// Size of the stored database in bytes.
    pub fn bytes(&self) -> usize {
        let padding = self.image.bytes().rev().take_while(|b| *b == b'=').count();
        (self.image.len() / 4 * 3).saturating_sub(padding)
    }
}
