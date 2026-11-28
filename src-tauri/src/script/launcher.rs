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

/// Root of the cached copies: `<cacheDir>/firecanvas/host`
/// (`FC_HOST_CACHE_DIR` overrides it in tests).
fn cache_root() -> Option<PathBuf> {
    match std::env::var_os("FC_HOST_CACHE_DIR") {
        Some(dir) if !dir.is_empty() => Some(PathBuf::from(dir)),
        _ => Some(dirs::cache_dir()?.join("firecanvas").join("host")),
    }
}

/// Resolve the packaged flavor from the **bundle resource** dist: materialize
/// it into the user cache (see [`materialize_dist`]) and spawn from there.
/// Returns `None` when no bundled dist exists (dev checkout).
fn bundled_resource_command() -> Option<HostCommand> {
    let src = bundled_dist_dir()?;
    let dst = match materialize_dist(&src, &cache_root()?) {
        Ok(dst) => dst,
        Err(e) => {
            eprintln!("[firecanvas:launcher] dist materialization failed: {e}");
            return None;
        }
    };
    Some(HostCommand {
        program: dst.join(host_bin_name()).display().to_string(),
        args: vec![],
        cwd: dst, // PROTOCOL.md §8: workers + hot-load dir resolve from here
        flavor: "packaged-cache",
    })
}

/// Cached copies unused for this long are removed.
const KEEP: std::time::Duration = std::time::Duration::from_secs(30 * 24 * 3600);

/// Copy the dist tree `src` into `root/<build>` unless that build is already
/// there, and return the directory. Each build has its own directory, put in
/// place by a rename: a running copy of the app is never overwritten and never
/// sees a half-written tree.
fn materialize_dist(src: &Path, root: &Path) -> Result<PathBuf, String> {
    let bin = src.join(host_bin_name());
    let meta = std::fs::metadata(&bin).map_err(|e| format!("cannot read {}: {e}", bin.display()))?;
    let built = meta
        .modified()
        .ok()
        .and_then(|m| m.duration_since(std::time::UNIX_EPOCH).ok())
        .unwrap_or_default();
    let dst = root.join(format!("{}-{}", built.as_nanos(), meta.len()));
    let ready = |dir: &Path| dir.join(host_bin_name()).is_file();
    if !ready(&dst) {
        static ATTEMPT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let attempt = ATTEMPT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let staging = root.join(format!(".staging-{}-{attempt}", std::process::id()));
        let _ = std::fs::remove_dir_all(&staging);
        copy_tree(src, &staging)?;
        if let Err(e) = std::fs::rename(&staging, &dst) {
            let _ = std::fs::remove_dir_all(&staging);
            // another process finished the same build first
            if !ready(&dst) {
                return Err(format!("cannot place {}: {e}", dst.display()));
            }
        }
    }
    remove_old_builds(root, &dst);
    Ok(dst)
}

/// Mark `current` as used and drop builds nobody started for [`KEEP`].
fn remove_old_builds(root: &Path, current: &Path) {
    let used = current.join(".used");
    let _ = std::fs::write(&used, b"");
    let Ok(entries) = std::fs::read_dir(root) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        if path == current || !path.is_dir() {
            continue;
        }
        let last = std::fs::metadata(path.join(".used"))
            .or_else(|_| std::fs::metadata(&path))
            .and_then(|m| m.modified());
        if last.is_ok_and(|at| at.elapsed().is_ok_and(|age| age > KEEP)) {
            let _ = std::fs::remove_dir_all(path);
        }
    }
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
    fn materialize_gives_each_build_its_own_directory() {
        let tmp = std::env::temp_dir().join(format!("fc-launcher-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let src = tmp.join("src-dist");
        let root = tmp.join("cache");
        let bin = src.join(host_bin_name());
        std::fs::create_dir_all(src.join("node_modules/x")).unwrap();
        std::fs::write(&bin, "#!/bin/sh\n").unwrap();
        std::fs::write(src.join("node_modules/x/index.ts"), "export {};\n").unwrap();
        let first = materialize_dist(&src, &root).unwrap();
        assert!(first.join(host_bin_name()).is_file());
        assert!(first.join("node_modules/x/index.ts").is_file());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(first.join(host_bin_name())).unwrap().permissions().mode();
            assert!(mode & 0o111 != 0, "exec bit not preserved");
        }
        // the same build is reused untouched
        std::fs::write(first.join("node_modules/x/index.ts"), "RUNNING").unwrap();
        assert_eq!(materialize_dist(&src, &root).unwrap(), first);
        // a newer build goes elsewhere and leaves the running one alone
        std::thread::sleep(std::time::Duration::from_millis(20));
        let f = std::fs::File::options().append(true).open(&bin).unwrap();
        f.set_modified(std::time::SystemTime::now()).unwrap();
        drop(f);
        let second = materialize_dist(&src, &root).unwrap();
        assert_ne!(second, first);
        assert_eq!(std::fs::read_to_string(first.join("node_modules/x/index.ts")).unwrap(), "RUNNING");
        // builds unused for a long time are removed
        let long_ago = std::time::SystemTime::now() - KEEP - std::time::Duration::from_secs(60);
        let used = std::fs::File::options().write(true).open(first.join(".used")).unwrap();
        used.set_modified(long_ago).unwrap();
        materialize_dist(&src, &root).unwrap();
        assert!(!first.exists() && second.exists());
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
        let cache = std::env::temp_dir().join(format!("fc-host-cache-{}", std::process::id()));
        std::env::set_var("FC_HOST_CACHE_DIR", &cache);
        std::env::set_var("FC_BUNDLED_DIST_DIR", workspace_root().join("script-runtime/dist"));
        let cmd = resolve_host_command().expect("packaged-cache flavor resolves");
        assert_eq!(cmd.flavor, "packaged-cache");
        // Materialized into the cache, with the dist tree beside the binary
        // (worker/shim resolution depends on it, PROTOCOL §8).
        assert!(Path::new(&cmd.program).starts_with(&cache));
        assert!(cmd.cwd.join("src/worker.ts").is_file(), "worker sources beside binary");
        assert!(cmd.cwd.join("node_modules/firecanvas").is_dir(), "shim beside binary");
        std::env::remove_var("FC_BUNDLED_DIST_DIR");
        std::env::remove_var("FC_HOST_CACHE_DIR");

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
        std::fs::remove_dir_all(cache).ok();
    }
}
