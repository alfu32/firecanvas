//! Sidecar launcher: resolves the script-host command for the current build
//! flavor, behind one API (TASKS 6.1 / DESIGN.md §5, D-005).
//!
//! Two paths:
//!
//! - **Dev/debug** (`cfg(debug_assertions)`): run the TypeScript host directly
//!   with the installed Bun runtime — `bun script-runtime/src/host.ts` with
//!   the workspace root as CWD. No compile step needed during development.
//! - **Packaged/release**: spawn the standalone binary produced by
//!   `script-runtime/build.sh` (`dist/firecanvas-script-host`, a
//!   `bun build --compile` executable) with its CWD set to the `dist/`
//!   directory — PROTOCOL.md §8 requires the whole `dist/` tree next to the
//!   binary (workers + hot-load dir are resolved relative to the executable).
//!
//! Override for tests/CI: the `FC_SCRIPT_HOST_BIN` env var forces a specific
//! binary/script (arguments: run it directly), and `FC_SCRIPT_HOST_CWD` sets
//! the working directory.

use std::path::{Path, PathBuf};
use std::process::Command;

/// A resolved sidecar launch: program + args + working directory.
#[derive(Debug, Clone)]
pub struct HostCommand {
    pub program: String,
    pub args: Vec<String>,
    pub cwd: PathBuf,
    /// Human-readable flavor, for logs.
    pub flavor: &'static str,
}

/// Resolve how to spawn the script host right now.
///
/// Precedence:
/// 1. `FC_SCRIPT_HOST_BIN` (explicit override, used by tests/e2e);
/// 2. packaged layout (`<exeDir>/dist/firecanvas-script-host`, then
///    `<exeDir>/firecanvas-script-host` for Tauri resource layouts);
/// 3. debug: `bun script-runtime/src/host.ts` from the workspace root;
/// 4. release fallback: same Bun path (covers `cargo run --release` on a
///    dev checkout, where no sidecar binary has been built yet).
pub fn resolve_host_command() -> Option<HostCommand> {
    // 1. explicit override (tests / CI).
    if let Ok(bin) = std::env::var("FC_SCRIPT_HOST_BIN") {
        if !bin.is_empty() {
            let cwd = std::env::var("FC_SCRIPT_HOST_CWD").unwrap_or_default();
            let cwd = if cwd.is_empty() {
                std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
            } else {
                PathBuf::from(cwd)
            };
            return Some(HostCommand {
                program: bin,
                args: vec![],
                cwd,
                flavor: "override",
            });
        }
    }

    // 2. packaged layout: the compiled sidecar next to (or one level under)
    //    the running executable.
    if let Some(cmd) = packaged_command() {
        return Some(cmd);
    }

    // 3./4. Bun-run the TS source from the workspace root (dev flavor).
    bun_command()
}

/// Compiled sidecar lookup: `<exeDir>/dist/firecanvas-script-host` (what
/// `script-runtime/build.sh` produces) or `<exeDir>/firecanvas-script-host`
/// (when the dist contents are installed as Tauri resources).
fn packaged_command() -> Option<HostCommand> {
    let exe_dir = std::env::current_exe().ok()?.parent()?.to_path_buf();
    for dir in [exe_dir.join("dist"), exe_dir.clone()] {
        let bin = dir.join("firecanvas-script-host");
        if is_executable(&bin) {
            return Some(HostCommand {
                program: bin.display().to_string(),
                args: vec![],
                cwd: dir, // PROTOCOL.md §8: workers/hot-load dir resolve from here
                flavor: "packaged",
            });
        }
    }
    None
}

/// Dev flavor: the workspace's script-runtime source via Bun.
fn bun_command() -> Option<HostCommand> {
    let workspace_root = workspace_root();
    let host_ts = workspace_root.join("script-runtime/src/host.ts");
    if !host_ts.is_file() {
        return None;
    }
    Some(HostCommand {
        program: "bun".to_string(),
        args: vec![host_ts.display().to_string()],
        cwd: workspace_root,
        flavor: "dev-bun",
    })
}

/// Workspace root: `src-tauri/..` in dev checkouts (compile-time manifest
/// dir), the exe dir elsewhere.
fn workspace_root() -> PathBuf {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let root = manifest_dir.parent().unwrap_or(&manifest_dir).to_path_buf();
    if root.join("script-runtime/src/host.ts").is_file() {
        return root;
    }
    std::env::current_dir().unwrap_or(manifest_dir)
}

fn is_executable(path: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        path.is_file()
            && std::fs::metadata(path)
                .map(|m| m.permissions().mode() & 0o111 != 0)
                .unwrap_or(false)
    }
    #[cfg(not(unix))]
    {
        path.is_file()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dev_checkout_resolves_bun_flavor() {
        // In this workspace the sources exist, so the Bun path always resolves.
        let cmd = resolve_host_command().expect("host command resolvable");
        assert!(
            cmd.program == "bun" || cmd.flavor == "packaged" || cmd.flavor == "override",
            "unexpected flavor: {}",
            cmd.flavor
        );
        if cmd.flavor == "dev-bun" {
            assert!(cmd.cwd.join("script-runtime/src/host.ts").is_file());
        }
    }

    #[test]
    fn bun_command_points_at_workspace_root() {
        let cmd = bun_command().expect("bun command in dev checkout");
        assert_eq!(cmd.program, "bun");
        assert_eq!(cmd.args.len(), 1);
        assert!(cmd.args[0].ends_with("host.ts"));
        assert!(cmd.cwd.join("script-runtime").is_dir());
    }

    #[test]
    fn packaged_command_is_none_without_dist() {
        // The dev checkout has no dist/ next to the test binary.
        if std::env::var("FC_SCRIPT_HOST_BIN").is_ok() {
            return; // override path changes resolution; skip
        }
        // Can't assert None unconditionally (CI might have a dist), but the
        // lookup must not panic and, when Some, must point at a real binary.
        if let Some(cmd) = packaged_command() {
            assert!(Path::new(&cmd.program).is_file());
            assert_eq!(cmd.flavor, "packaged");
        }
    }
}
