//! Build script: ensures the embedded frontend and the bundled script host are
//! current, then runs tauri-build.
//!
//! `script-runtime/dist/` ships as a resource and the app prefers it over the
//! TypeScript sources, so it is rebuilt whenever those sources are newer.
//!
//! The `custom-protocol` feature (DEFAULT) embeds `../ui/dist` into the
//! binary — the executable is fully self-contained. If `ui/dist` is missing
//! or older than `ui/src`, this script builds it with bun automatically, so
//! a plain `cargo build` yields a complete binary with everything built in.
//! (If bun is unavailable it fails with explicit instructions instead of
//! silently embedding a stale or missing UI.)

use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    if custom_protocol_enabled() {
        // Cargo must re-run this script (and thus re-embed the UI) whenever
        // any frontend source or config changes — otherwise the binary would
        // silently keep a stale embedded UI.
        for p in [
            "../ui/src",
            "../ui/index.html",
            "../ui/package.json",
            "../ui/vite.config.ts",
            "../ui/tsconfig.json",
            "../ui/tsconfig.app.json",
            "../ui/components.json",
        ] {
            println!("cargo:rerun-if-changed={p}");
        }
        ensure_frontend();
    }
    for p in ["../script-runtime/src", "../script-runtime/templates", "../script-runtime/build.sh"] {
        println!("cargo:rerun-if-changed={p}");
    }
    ensure_script_host();
    tauri_build::build();
}

fn ensure_script_host() {
    let runtime = Path::new(env!("CARGO_MANIFEST_DIR")).join("../script-runtime");
    let binary = if cfg!(windows) { "firecanvas-script-host.exe" } else { "firecanvas-script-host" };
    let built = std::fs::metadata(runtime.join("dist").join(binary)).and_then(|m| m.modified());
    let stale = match built {
        Ok(at) => ["src", "templates"]
            .iter()
            .any(|dir| newer_than_dist(&runtime.join(dir), at)),
        Err(_) => true,
    };
    if !stale {
        return;
    }
    let out = Command::new("bash").arg("build.sh").current_dir(&runtime).output();
    let failure = match out {
        Ok(o) if o.status.success() => return,
        Ok(o) => String::from_utf8_lossy(&o.stderr).into_owned(),
        Err(e) => e.to_string(),
    };
    panic!(
        "script-runtime/dist is missing or stale and `bash build.sh` failed: {failure}\n\
         Fix manually: cd script-runtime && ./build.sh"
    );
}

fn custom_protocol_enabled() -> bool {
    // tauri-build itself keys the dev/prod split on the same env var.
    std::env::var_os("CARGO_FEATURE_CUSTOM_PROTOCOL").is_some()
}

fn ui_dist() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../ui/dist")
}

fn newer_than_dist(dir: &Path, dist_mtime: std::time::SystemTime) -> bool {
    let mut newer = false;
    if let Ok(entries) = std::fs::read_dir(dir) {
        for e in entries.flatten() {
            let p = e.path();
            if p.file_name().is_some_and(|n| n == "node_modules" || n == "dist") {
                continue;
            }
            if p.is_dir() {
                newer |= newer_than_dist(&p, dist_mtime);
            } else if let Ok(m) = e.metadata().and_then(|m| m.modified()) {
                newer |= m > dist_mtime;
            }
        }
    }
    newer
}

fn ensure_frontend() {
    let dist = ui_dist();
    let index = dist.join("index.html");

    let needs_build = match std::fs::metadata(&index).and_then(|m| m.modified()) {
        Ok(dist_mtime) => {
            // Rebuild when any ui source/config file is newer than dist.
            let ui = dist.parent().expect("dist has a parent");
            newer_than_dist(ui, dist_mtime)
        }
        Err(_) => true, // no dist at all
    };
    if !needs_build {
        return;
    }

    let ui_dir = dist.parent().expect("dist has a parent").to_path_buf();
    let run = |args: &[&str]| -> Result<(), String> {
        let out = Command::new("bun")
            .args(args)
            .current_dir(&ui_dir)
            .output()
            .map_err(|e| format!("bun spawn failed: {e}"))?;
        if !out.status.success() {
            return Err(format!(
                "bun {} failed (exit {:?}): {}{}",
                args.join(" "),
                out.status.code(),
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            ));
        }
        Ok(())
    };

    if !ui_dir.join("node_modules").exists() {
        if let Err(e) = run(&["install"]) {
            panic!(
                "the standalone build embeds ../ui/dist, which is missing/stale, \
                 and the automatic `bun install` in ui/ failed: {e}\n\
                 Fix manually: cd ui && bun install && bun run build"
            );
        }
    }
    if let Err(e) = run(&["run", "build"]) {
        panic!(
            "the standalone build embeds ../ui/dist, which is missing/stale, \
             and the automatic `bun run build` in ui/ failed: {e}\n\
             Fix manually: cd ui && bun run build"
        );
    }
}
