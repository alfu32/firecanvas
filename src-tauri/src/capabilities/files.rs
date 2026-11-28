//! `fs.*`: text files below folders the user granted, judged by their real
//! location (symbolic links followed). Relative paths start at the document's
//! folder.

use std::path::{Component, Path, PathBuf};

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
fn authorize(env: &dyn HostEnv, raw: &str, write: bool, is_dir: bool) -> Result<PathBuf, String> {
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

pub fn execute(env: &dyn HostEnv, method: &str, params: &Value) -> Result<Value, String> {
    let raw = text(params, "path")?;
    let fail = |path: &Path, e: std::io::Error| format!("{}: {e}", path.display());
    match method {
        "readFile" => {
            let path = authorize(env, raw, false, false)?;
            let meta = std::fs::metadata(&path).map_err(|e| fail(&path, e))?;
            if !meta.is_file() || meta.len() > MAX_FILE {
                return Err(format!("{}: not a file of at most 10 MB", path.display()));
            }
            Ok(json!(std::fs::read_to_string(&path).map_err(|e| fail(&path, e))?))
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
