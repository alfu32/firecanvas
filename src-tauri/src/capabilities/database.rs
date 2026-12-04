//! `db.query` / `db.exec` through `firecanvas-db`, on connections defined in
//! the document. A grant covers one exact definition. Databases kept inside
//! the document (#141) need none: their statements reach nothing else.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use firecanvas_core::{ConnectionDef, DbDriver};
use firecanvas_db::secret::DbSecrets;
use firecanvas_db::{embedded, DbClient};
use base64::{engine::general_purpose::STANDARD, Engine as _};
use serde_json::{json, Value};

use super::{document_dir, require, text, Grant};
use crate::script::env::HostEnv;

const TIMEOUT: Duration = Duration::from_secs(25);

fn runtime() -> &'static tokio::runtime::Runtime {
    static RUNTIME: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
    RUNTIME.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("database runtime starts")
    })
}

/// What the user is asked to allow: where it connects and which secret it uses.
pub fn describe(def: &ConnectionDef) -> String {
    if def.driver == DbDriver::Sqlite {
        return format!("database '{}' (SQLite file {})", def.name, def.database);
    }
    let secret = if def.secret_ref.is_empty() {
        "no password".to_string()
    } else {
        format!("password from {}", def.secret_ref)
    };
    format!(
        "database '{}' ({} {}@{}:{}/{}, {secret})",
        def.name,
        def.driver,
        def.user,
        def.host,
        def.effective_port().unwrap_or(0),
        def.database,
    )
}

/// Run `query` / `exec` on a definition (also the connection test).
pub fn run(def: ConnectionDef, method: &str, sql: &str, params: &[Value]) -> Result<Value, String> {
    let client = DbClient::new(Arc::new(DbSecrets));
    runtime().block_on(async {
        let work = async {
            match method {
                "query" => client.query(&def, sql, params).await.map(|r| {
                    json!({ "columns": r.columns, "rows": r.rows_as_objects() })
                }),
                _ => client.exec(&def, sql, params).await.map(|r| json!({ "affected": r.rows_affected })),
            }
        };
        match tokio::time::timeout(TIMEOUT, work).await {
            Ok(result) => result.map_err(|e| e.to_string()),
            Err(_) => Err(format!("database '{}' did not answer in time", def.name)),
        }
    })
}

/// A relative SQLite file lives next to the document.
fn located(mut def: ConnectionDef, folder: Option<PathBuf>) -> Result<ConnectionDef, String> {
    if def.driver == DbDriver::Sqlite && Path::new(&def.database).is_relative() {
        let folder = folder.ok_or("save the document first: relative database paths start at its folder")?;
        def.database = folder.join(&def.database).display().to_string();
    }
    Ok(def)
}

pub fn test(def: ConnectionDef, folder: Option<PathBuf>) -> Result<(), String> {
    run(located(def, folder)?, "query", "SELECT 1", &[]).map(|_| ())
}

/// One statement on a database kept in the document. What it changes goes
/// into the document, to be written by the next save; it makes no undo step.
fn inside(env: &dyn HostEnv, name: &str, method: &str, sql: &str, params: &[Value]) -> Result<Value, String> {
    // each statement starts from what the one before left
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    let _turn = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let mut found = None;
    env.with_app_state(&mut |state| {
        let doc = state.doc.lock().expect("document mutex poisoned");
        found = doc.databases.iter().find(|d| d.name == name).map(|d| d.image.clone());
    });
    let before = found.ok_or_else(|| format!("the document has no database or connection named '{name}'"))?;
    let image = STANDARD.decode(before.as_bytes()).map_err(|_| format!("database '{name}' is damaged"))?;
    let outcome = embedded::run(&image, sql, params).map_err(|e| e.to_string())?;
    if let Some(next) = outcome.image {
        let next: Arc<str> = STANDARD.encode(next).into();
        let mut kept = false;
        env.with_app_state(&mut |state| {
            let mut doc = state.doc.lock().expect("document mutex poisoned");
            // not if another document was opened, or this database replaced
            let same = doc.databases.iter_mut().find(|d| d.name == name && Arc::ptr_eq(&d.image, &before));
            if let Some(database) = same {
                database.image = next.clone();
                state.history.lock().expect("history mutex poisoned").touch();
                kept = true;
            }
        });
        if !kept {
            return Err(format!("database '{name}' was removed or replaced meanwhile: nothing was written"));
        }
        env.emit("document-changed", json!({ "reason": "database.write" }));
    }
    Ok(match method {
        "query" => json!({ "columns": outcome.result.columns, "rows": outcome.result.rows_as_objects() }),
        _ => json!({ "affected": outcome.exec.rows_affected }),
    })
}

pub fn execute(env: &dyn HostEnv, method: &str, params: &Value) -> Result<Value, String> {
    if !matches!(method, "query" | "exec") {
        return Err(format!("unknown call db.{method}"));
    }
    let name = text(params, "connection")?;
    let sql = text(params, "sql")?;
    let values = params.get("params").and_then(Value::as_array).cloned().unwrap_or_default();
    let mut found = None;
    let mut folder = None;
    env.with_app_state(&mut |state| {
        let doc = state.doc.lock().expect("document mutex poisoned");
        found = doc.connections.iter().find(|c| c.name == name).cloned();
        drop(doc);
        folder = document_dir(state);
    });
    let Some(def) = found else { return inside(env, name, method, sql, &values) };
    let def = located(def, folder)?;
    let definition = serde_json::to_string(&def).expect("definitions serialize");
    require(env, Grant::Database { name: def.name.clone(), definition }, describe(&def))?;
    run(def, method, sql, &values)
}
