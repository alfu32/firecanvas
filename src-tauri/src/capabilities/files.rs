//! `fs.*`: text files below folders the user granted, judged by their real
//! location (symbolic links followed). Relative paths start at the document's
//! folder.

use std::path::{Component, Path, PathBuf};

use base64::{engine::general_purpose::STANDARD, Engine};
use serde_json::{json, Value};

use super::{document_dir, require, text, Grant};
use crate::script::env::HostEnv;

const MAX_FILE: u64 = 10 * 1024 * 1024;

/// The real location of `path`: the longest existing part canonicalized, the
/// rest appended. `..` in the missing part is refused.
fn real_path(path: &Path) -> Result<PathBuf, String> {
    let mut existing = path;
    let mut missing = Vec::new();
    // symlink_metadata: a dangling link counts as existing and then fails to
    // canonicalize, so it cannot point a write outside the folder
    while existing.symlink_metadata().is_err() {
        let name = existing.components().next_back();
        let Some(Component::Normal(name)) = name else {
            return Err(format!("cannot resolve {}", path.display()));
        };
        missing.push(name.to_owned());
        existing = existing.parent().ok_or_else(|| format!("cannot resolve {}", path.display()))?;
    }
    let mut real = existing
        .canonicalize()
        .map_err(|e| format!("cannot resolve {}: {e}", path.display()))?;
    real.extend(missing.iter().rev());
    Ok(real)
}

/// Resolve a script path and require a grant covering it. `folder` is what the
/// user is asked for when none does.
pub(super) fn authorize(env: &dyn HostEnv, raw: &str, write: bool, is_dir: bool) -> Result<PathBuf, String> {
    let mut path = PathBuf::from(raw);
    if path.is_relative() {
        let mut base = None;
        env.with_app_state(&mut |state| base = document_dir(state));
        path = base
            .ok_or("save the document first: relative paths start at its folder")?
            .join(path);
    }
    let real = real_path(&path)?;
    let mut covered = false;
    env.with_app_state(&mut |state| {
        let permissions = state.permissions.lock().expect("permissions mutex poisoned");
        covered = permissions.folders(write).any(|f| real.starts_with(f));
    });
    if !covered {
        let folder = if is_dir { real.clone() } else { real.parent().unwrap_or(&real).to_path_buf() };
        let folder = folder.display().to_string();
        let (grant, verb) = if write {
            (Grant::Write { folder: folder.clone() }, "write files in")
        } else {
            (Grant::Read { folder: folder.clone() }, "read files in")
        };
        require(env, grant, format!("{verb} {folder}"))?;
    }
    Ok(real)
}

/// A permitted file and its content.
pub fn read_bytes(env: &dyn HostEnv, raw: &str) -> Result<(PathBuf, Vec<u8>), String> {
    let path = authorize(env, raw, false, false)?;
    let fail = |e: std::io::Error| format!("{}: {e}", path.display());
    let meta = std::fs::metadata(&path).map_err(fail)?;
    if !meta.is_file() || meta.len() > MAX_FILE {
        return Err(format!("{}: not a file of at most 10 MB", path.display()));
    }
    let bytes = std::fs::read(&path).map_err(fail)?;
    Ok((path, bytes))
}

pub fn execute(env: &dyn HostEnv, method: &str, params: &Value) -> Result<Value, String> {
    let raw = text(params, "path")?;
    let fail = |path: &Path, e: std::io::Error| format!("{}: {e}", path.display());
    match method {
        "readFile" => {
            let (path, bytes) = read_bytes(env, raw)?;
            // binary files (spreadsheets, images) are asked for as base64
            if params.get("encoding").and_then(Value::as_str) == Some("base64") {
                return Ok(json!(STANDARD.encode(bytes)));
            }
            String::from_utf8(bytes)
                .map(Value::String)
                .map_err(|_| format!("{}: not UTF-8 text; read it with the encoding 'base64'", path.display()))
        }
        "writeFile" => {
            let content = text(params, "content")?;
            let path = authorize(env, raw, true, false)?;
            std::fs::write(&path, content).map_err(|e| fail(&path, e))?;
            Ok(Value::Null)
        }
        "list" => {
            let path = authorize(env, raw, false, true)?;
            let mut names: Vec<String> = std::fs::read_dir(&path)
                .map_err(|e| fail(&path, e))?
                .filter_map(|entry| entry.ok())
                .map(|entry| entry.file_name().to_string_lossy().into_owned())
                .collect();
            names.sort();
            Ok(json!(names))
        }
        "exists" => Ok(json!(authorize(env, raw, false, false)?.exists())),
        other => Err(format!("unknown call fs.{other}")),
    }
}
