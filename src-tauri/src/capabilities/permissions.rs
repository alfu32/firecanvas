//! Per-document permission grants (D-029). Scripts travel inside `.fcx`
//! files, so nothing they ask for is allowed until the user says so. Grants
//! live in the app's configuration directory, keyed by the document's path —
//! never inside the document.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// One thing a document's scripts may do.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Grant {
    /// HTTP(S) requests to one `host:port`.
    Net { host: String },
    /// Reading files below a folder.
    Read { folder: String },
    /// Writing files below a folder.
    Write { folder: String },
    /// Using a connection exactly as it is defined now (`definition` is its
    /// serialized form: editing the connection asks again).
    Database { name: String, definition: String },
    /// Spending one of the user's AI accounts, at the address it has now.
    Ai { account: String, endpoint: String },
    /// Reading one of the user's mailboxes, as it is set up now.
    Mail { account: String, server: String },
    /// Sending one of the user's API keys to the host it is for.
    Key { name: String, host: String },
    /// Sending mail from an account to these recipients.
    Send { account: String, server: String, to: String },
}

/// A grant a script asked for and did not have.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Request {
    pub grant: Grant,
    /// What the user is asked to allow, in words.
    pub label: String,
}

#[derive(Debug, Default)]
pub struct Permissions {
    /// Where grants persist; `None` = this session only (tests).
    pub store: Option<PathBuf>,
    granted: Vec<Grant>,
    denied: Vec<Grant>,
    pending: Vec<Request>,
}

/// What the UI shows.
#[derive(Debug, Clone, Serialize)]
pub struct PermissionList {
    pub granted: Vec<Grant>,
    pub pending: Vec<Request>,
}

type Stored = BTreeMap<String, Vec<Grant>>;

impl Permissions {
    pub fn list(&self) -> PermissionList {
        PermissionList { granted: self.granted.clone(), pending: self.pending.clone() }
    }

    /// Folder grants of one kind (a file access is allowed below any of them).
    pub fn folders(&self, write: bool) -> impl Iterator<Item = &str> {
        self.granted.iter().filter_map(move |g| match g {
            Grant::Read { folder } if !write => Some(folder.as_str()),
            Grant::Write { folder } if write => Some(folder.as_str()),
            _ => None,
        })
    }

    pub fn allows(&self, grant: &Grant) -> bool {
        self.granted.contains(grant)
    }

    /// Record a refused attempt. Returns the error the script receives and
    /// whether this is a new question for the user.
    pub fn refuse(&mut self, grant: Grant, label: String) -> (String, bool) {
        if self.denied.contains(&grant) {
            return (format!("permission denied: {label}"), false);
        }
        let message = format!("permission required: {label} (allow it in the Permissions bar)");
        if self.pending.iter().any(|r| r.grant == grant) {
            return (message, false);
        }
        self.pending.push(Request { grant, label });
        (message, true)
    }

    pub fn grant(&mut self, grant: Grant, document: Option<&Path>) -> Result<(), String> {
        self.pending.retain(|r| r.grant != grant);
        self.denied.retain(|g| *g != grant);
        if !self.granted.contains(&grant) {
            self.granted.push(grant);
        }
        self.persist(document)
    }

    /// Refuse for the rest of the session.
    pub fn deny(&mut self, grant: Grant) {
        self.pending.retain(|r| r.grant != grant);
        if !self.denied.contains(&grant) {
            self.denied.push(grant);
        }
    }

    pub fn revoke(&mut self, grant: &Grant, document: Option<&Path>) -> Result<(), String> {
        self.granted.retain(|g| g != grant);
        self.persist(document)
    }

    /// Switch to another document: forget everything, load its grants.
    pub fn open(&mut self, document: Option<&Path>) {
        self.denied.clear();
        self.pending.clear();
        self.granted = match document {
            Some(path) => self.read_store().remove(&key(path)).unwrap_or_default(),
            None => Vec::new(),
        };
    }

    /// Write the current grants under the document's path (also used when an
    /// unsaved document gets one).
    pub fn persist(&self, document: Option<&Path>) -> Result<(), String> {
        let (Some(store), Some(document)) = (&self.store, document) else { return Ok(()) };
        let mut all = self.read_store();
        if self.granted.is_empty() {
            all.remove(&key(document));
        } else {
            all.insert(key(document), self.granted.clone());
        }
        let text = serde_json::to_string_pretty(&all).expect("grants serialize");
        if let Some(dir) = store.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
        }
        std::fs::write(store, text).map_err(|e| format!("cannot save permissions: {e}"))
    }

    fn read_store(&self) -> Stored {
        self.store
            .as_ref()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default()
    }
}

fn key(path: &Path) -> String {
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf()).display().to_string()
}
