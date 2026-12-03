#!/usr/bin/env bash
# Build the library of every tagged release from git, and from it
#   src-tauri/src/prototypes/shipped.txt        every script ever shipped
#   src-tauri/src/prototypes/fixtures/*.fcx     documents saved by old releases
# (D-064). Only needed to rebuild those from history: new releases record
# themselves through the test `every_current_script_is_recorded_as_shipped`.
# Usage: tools/library-history/dump.sh <empty work folder>
set -euo pipefail
repo=$(cd "$(dirname "$0")/../.." && pwd)
work=$(mkdir -p "$1" && cd "$1" && pwd)
cd "$repo"
tags=()
for t in $(git tag --sort=v:refname); do
  git cat-file -e "$t:src-tauri/src/prototypes/library.rs" 2>/dev/null || continue
  tags+=("$t")
  d=$work/src/$t
  mkdir -p "$d/src"
  git archive "$t" crates/firecanvas-core | tar -x -C "$d"
  git show "$t:src-tauri/src/prototypes/library.rs" >"$d/src/library.rs"
  cat >>"$d/src/library.rs" <<'EOR'

pub fn dump() -> serde_json::Value {
    serde_json::Value::Array(BUILTINS.iter().map(|b| serde_json::json!({ "key": b.key, "prototype": definition(b) })).collect())
}
EOR
  cat >"$d/src/main.rs" <<'EOR'
#![allow(dead_code)]
mod state {
    pub struct AppState { pub doc: std::sync::Mutex<firecanvas_core::Document> }
    impl AppState { pub fn new() -> Self { Self { doc: Default::default() } } }
}
mod library;
// no arguments: print the library; `<document.json> <out.fcx>`: save as that release did
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let [from, to] = args.as_slice() {
        let doc = serde_json::from_str(&std::fs::read_to_string(from).unwrap()).unwrap();
        firecanvas_core::save_document(&doc, std::path::Path::new(to)).unwrap();
    } else {
        println!("{}", library::dump());
    }
}
EOR
  cat >"$d/Cargo.toml" <<'EOR'
[workspace]
[package]
name = "dump"
version = "0.0.0"
edition = "2021"
[dependencies]
firecanvas-core = { path = "crates/firecanvas-core" }
serde = { version = "1", features = ["derive"] }
serde_json = { version = "1", features = ["preserve_order"] }
EOR
  cp "$repo/Cargo.lock" "$d/"
  # one shared build folder: dependencies compile once
  (cd "$d" && CARGO_TARGET_DIR=$work/target CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0 cargo run -q --offline >"$work/$t.json")
  cp "$work/target/debug/dump" "$work/$t.bin"
  echo "$t"
done
python3 -I "$repo/tools/library-history/build.py" "$work" "$repo/src-tauri/src/prototypes" "${tags[@]}"
