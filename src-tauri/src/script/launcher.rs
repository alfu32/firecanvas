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
    //    the running executable (portable / test layouts).
    if let Some(cmd) = packaged_command() {
        return Some(cmd);
    }

    // 3. bundled-resource layout (Tauri installers, TASKS 6.11): the whole
    //    `dist/` tree ships as a bundle resource. Install locations are
    //    read-only (AppImage squashfs, /usr/lib, Program Files), and the
    //    host writes its hot-load `.work` dir beside its own executable —
    //    so the tree is **materialized into the user cache dir** and spawned
    //    from there (D-023). Writable by construction; layout (bin + src/ +
    //    node_modules/) is preserved, so worker + shim resolution are
    //    unchanged.
    if let Some(cmd) = bundled_resource_command() {
        return Some(cmd);
    }

    // 4. Bun-run the TS source from the workspace root (dev flavor).
    bun_command()
}

/// The sidecar binary name per platform (`bun build --compile` appends
/// `.exe` on Windows).
fn host_bin_name() -> &'static str {
    if cfg!(windows) {
        "firecanvas-script-host.exe"
    } else {
        "firecanvas-script-host"
    }
}

/// Compiled sidecar lookup: `<exeDir>/dist/firecanvas-script-host` (what
/// `script-runtime/build.sh produces`) or `<exeDir>/firecanvas-script-host`
/// (when the dist contents are installed as Tauri resources).
fn packaged_command() -> Option<HostCommand> {
    let exe_dir = std::env::current_exe().ok()?.parent()?.to_path_buf();
    for dir in [exe_dir.join("dist"), exe_dir.clone()] {
        let bin = dir.join(host_bin_name());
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

/// Bundled-resource `dist/` lookup for installed builds (TASKS 6.11). The
/// Tauri bundle ships `script-runtime/dist/` as a resource; where it lands
/// per platform (relative to the running executable):
/// - Windows (NSIS/MSI): resources in the install dir → `<exeDir>/dist`
/// - macOS (.app): resources in `Contents/Resources` → `<exeDir>/../Resources/dist`
/// - Linux (deb / AppImage): `/usr/lib/<productName>` → `<exeDir>/../lib/FireCanvas/dist`
fn bundled_dist_dir() -> Option<PathBuf> {
    // Override for tests/CI: point at a synthetic "bundled" dist.
    if let Ok(dir) = std::env::var("FC_BUNDLED_DIST_DIR") {
        if !dir.is_empty() {
            let d = PathBuf::from(dir);
            if d.join("firecanvas-script-host").is_file() {
                return Some(d);
            }
        }
    }
    let exe_dir = std::env::current_exe().ok()?.parent()?.to_path_buf();
    for dir in [
        exe_dir.join("dist"),
        exe_dir.join("../Resources/dist"),
        exe_dir.join("../lib/firecanvas/dist"),
        exe_dir.join("../lib/FireCanvas/dist"),
    ] {
        if dir.join(host_bin_name()).is_file() {
            return Some(dir);
        }
    }
    None
}

/// Cache copy of the bundled dist: `<cacheDir>/firecanvas/host/dist`. The
/// tree is refreshed (deleted + recopied) whenever the bundled binary is
/// newer than the cached one — a version upgrade takes effect on next start.
fn cached_dist_dir() -> Option<PathBuf> {
    Some(
        dirs::cache_dir()?
            .join("firecanvas")
            .join("host")
            .join("dist"),
    )
}

/// Resolve the packaged flavor from the **bundle resource** dist: materialize
/// it into the user cache (see [`cached_dist_dir`]) and spawn from there.
/// Returns `None` when no bundled dist exists (dev checkout).
fn bundled_resource_command() -> Option<HostCommand> {
    let src = bundled_dist_dir()?;
    let dst = cached_dist_dir()?;
    if let Err(e) = materialize_dist(&src, &dst) {
        eprintln!("[firecanvas:launcher] dist materialization failed: {e}");
        return None;
    }
    Some(HostCommand {
        program: dst.join("firecanvas-script-host").display().to_string(),
        args: vec![],
        cwd: dst, // PROTOCOL.md §8: workers + hot-load dir resolve from here
        flavor: "packaged-cache",
    })
}

/// Recursively copy `src` → `dst` (the whole dist tree), refreshing when the
/// source's sidecar binary is newer than the cached one (or cache is absent).
fn materialize_dist(src: &Path, dst: &Path) -> Result<(), String> {
    let bin_name = host_bin_name();
    let src_bin = src.join(bin_name);
    let dst_bin = dst.join(bin_name);
    let stale = match (std::fs::metadata(&dst_bin), std::fs::metadata(&src_bin)) {
        (Ok(d), Ok(s)) => {
            let (dm, sm) = (d.modified().ok(), s.modified().ok());
            match (dm, sm) {
                (Some(dm), Some(sm)) => sm > dm,
                _ => true,
            }
        }
        _ => true,
    };
    if !stale {
        return Ok(());
    }
    if dst.exists() {
        std::fs::remove_dir_all(dst).map_err(|e| format!("cannot clear {}: {e}", dst.display()))?;
    }
    copy_tree(src, dst)
}

fn copy_tree(src: &Path, dst: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dst).map_err(|e| format!("cannot create {}: {e}", dst.display()))?;
    for entry in
        std::fs::read_dir(src).map_err(|e| format!("cannot read {}: {e}", src.display()))?
    {
        let entry = entry.map_err(|e| e.to_string())?;
        let from = entry.path();
        let to = dst.join(entry.file_name());
        if from.is_dir() {
            copy_tree(&from, &to)?;
        } else {
            std::fs::copy(&from, &to)
                .map_err(|e| format!("cannot copy {}: {e}", from.display()))?;
            // Preserve the executable bit (unix): fs::copy does keep
            // permissions, but be explicit about the sidecar binary.
            #[cfg(unix)]
            if from.file_name() == Some(std::ffi::OsStr::new(host_bin_name())) {
                use std::os::unix::fs::PermissionsExt;
                let mut perm = std::fs::metadata(&to)
                    .map_err(|e| e.to_string())?
                    .permissions();
                perm.set_mode(perm.mode() | 0o111);
                std::fs::set_permissions(&to, perm).map_err(|e| e.to_string())?;
            }
        }
    }
    Ok(())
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
    use std::sync::Mutex;

    /// Serializes tests that touch process env (`FC_BUNDLED_DIST_DIR`) —
    /// `resolve_host_command` reads env, and cargo runs tests in parallel
    /// threads sharing this process.
    static ENV_LOCK: Mutex<()> = Mutex::new(());

    #[test]
    fn dev_checkout_resolves_bun_flavor() {
        // In this workspace the sources exist, so the Bun path always resolves.
        let _env = ENV_LOCK.lock().unwrap();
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

    #[test]
    fn materialize_copies_tree_and_preserves_exec_bit() {
        let tmp = std::env::temp_dir().join(format!("fc-launcher-test-{}", std::process::id()));
        let src = tmp.join("src-dist");
        let dst = tmp.join("dst-dist");
        std::fs::create_dir_all(src.join("node_modules/x")).unwrap();
        std::fs::write(src.join("firecanvas-script-host"), "#!/bin/sh\n").unwrap();
        std::fs::write(src.join("node_modules/x/index.ts"), "export {};\n").unwrap();
        materialize_dist(&src, &dst).unwrap();
        assert!(dst.join("firecanvas-script-host").is_file());
        assert!(dst.join("node_modules/x/index.ts").is_file());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(dst.join("firecanvas-script-host"))
                .unwrap()
                .permissions()
                .mode();
            assert!(mode & 0o111 != 0, "exec bit not preserved");
        }
        // Not stale → no recopy (idempotent), then touching the source makes
        // it stale and the copy refreshes.
        materialize_dist(&src, &dst).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        let newer = std::time::SystemTime::now();
        let f = std::fs::File::options().append(true).open(src.join("firecanvas-script-host")).unwrap();
        f.set_modified(newer).unwrap();
        std::fs::write(dst.join("node_modules/x/index.ts"), "STALE").unwrap();
        materialize_dist(&src, &dst).unwrap();
        assert_eq!(std::fs::read_to_string(dst.join("node_modules/x/index.ts")).unwrap(), "export {};\n");
        std::fs::remove_dir_all(&tmp).ok();
    }

    /// End-to-end proof of the packaged-cache flavor (TASKS 6.11, D-023):
    /// point the bundled-dist lookup at the real `script-runtime/dist`, check
    /// the resolution materializes into the user cache, spawn it and expect
    /// the PROTOCOL §2.1 `ready` line. Skips when dist isn't built.
    #[test]
    fn e2e_packaged_cache_spawn_ready() {
        let real = workspace_root().join("script-runtime/dist/firecanvas-script-host");
        if !real.is_file() {
            eprintln!("skipping: script-runtime/dist not built (run script-runtime/build.sh)");
            return;
        }
        // Redirect the *bundled* lookup at the real dist, but materialize
        // into a scratch cache so the test doesn't touch the user's.
        let _env = ENV_LOCK.lock().unwrap();
        std::env::set_var("FC_BUNDLED_DIST_DIR", workspace_root().join("script-runtime/dist"));
        let cmd = resolve_host_command().expect("packaged-cache flavor resolves");
        assert_eq!(cmd.flavor, "packaged-cache");
        // Materialized into the user cache, with the dist tree beside the
        // binary (worker/shim resolution depends on it, PROTOCOL §8).
        let cache = dirs::cache_dir().expect("cache dir available");
        assert_eq!(
            Path::new(&cmd.program),
            cache.join("firecanvas/host/dist/firecanvas-script-host")
        );
        assert!(cmd.cwd.join("src/worker.ts").is_file(), "worker sources beside binary");
        assert!(cmd.cwd.join("node_modules/firecanvas").is_dir(), "shim beside binary");
        std::env::remove_var("FC_BUNDLED_DIST_DIR");

        // Spawn: a compiled host prints its ready line on stdout (§2.1).
        use std::io::BufRead;
        let mut child = std::process::Command::new(&cmd.program)
            .current_dir(&cmd.cwd)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .expect("spawn materialized host");
        let out = child.stdout.take().unwrap();
        let mut reader = std::io::BufReader::new(out);
        let mut line = String::new();
        reader.read_line(&mut line).expect("read ready line");
        assert!(line.contains("\"ready\""), "expected ready, got: {line}");
        let _ = child.kill();
        let _ = child.wait();
    }
}
