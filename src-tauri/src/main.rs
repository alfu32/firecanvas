//! FireCanvas Tauri backend entry point (desktop).

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    firecanvas_lib::run()
}
