//! Host calls bridged for object scripts (DESIGN §5.6, D-029): `http`, `fs`
//! and `db`. Each checks the document's grants before acting.
//!
//! The grants gate these APIs. They do not sandbox the script process: Bun's
//! own file and process APIs remain reachable from a script.

pub mod ai;
mod database;
mod files;
pub mod keys;
pub mod mail;
pub mod memory;
mod http;
pub mod permissions;
mod table;
pub mod send;
pub mod report;
mod cloud_mail;
pub mod oauth;

use std::path::PathBuf;

use serde_json::{json, Value};

use crate::script::env::HostEnv;
use crate::state::AppState;
pub use permissions::Grant;

/// Folder relative paths resolve against.
fn document_dir(state: &AppState) -> Option<PathBuf> {
    let path = state.file_path.lock().expect("path mutex poisoned").clone()?;
    path.parent().map(PathBuf::from)
}

/// Succeed when granted; otherwise ask the user (once) and fail the call.
fn require(env: &dyn HostEnv, grant: Grant, label: String) -> Result<(), String> {
    let mut outcome = Ok(());
    let mut asked = false;
    env.with_app_state(&mut |state| {
        let mut permissions = state.permissions.lock().expect("permissions mutex poisoned");
        if !permissions.allows(&grant) {
            let (message, new) = permissions.refuse(grant.clone(), label.clone());
            outcome = Err(message);
            asked = new;
        }
    });
    if asked {
        env.emit("permissions-changed", json!({}));
    }
    outcome
}

fn text<'a>(params: &'a Value, key: &str) -> Result<&'a str, String> {
    params
        .get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| format!("'{key}' must be a string"))
}

/// `connection.test`: a trivial query, run because the user asked for it.
pub fn test_connection(state: &AppState, name: &str) -> Result<(), String> {
    let def = state
        .doc
        .lock()
        .expect("document mutex poisoned")
        .connections
        .iter()
        .find(|c| c.name == name)
        .cloned()
        .ok_or_else(|| format!("no connection named '{name}'"))?;
    database::test(def, document_dir(state))
}

/// Run one `http` / `fs` / `db` host call. Blocking: callers use a thread.
pub fn execute(env: &dyn HostEnv, capability: &str, method: &str, params: &Value) -> Result<Value, String> {
    match capability {
        "http" if method == "fetch" => http::fetch(env, params),
        "fs" => files::execute(env, method, params),
        "table" => table::execute(env, method, params),
        "db" => database::execute(env, method, params),
        "ai" if method == "complete" => ai::complete(env, params),
        "mail" if method == "search" => mail::search(env, params),
        "mail" if method == "send" => send::send(env, params),
        _ => Err(format!("unknown call {capability}.{method}")),
    }
}

/// Run a statement on a definition directly (test fixtures).
#[cfg(test)]
pub fn run_for_test(def: firecanvas_core::ConnectionDef, sql: &str) {
    database::run(def, "exec", sql, &[]).expect("fixture statement runs");
}

#[cfg(test)]
mod tests;
