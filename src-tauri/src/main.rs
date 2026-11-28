//! FireCanvas Tauri backend entry point (desktop).

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Some(code) = firecanvas_lib::headless(&args) {
        std::process::exit(code);
    }
    firecanvas_lib::run()
}
