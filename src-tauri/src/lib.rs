//! FireCanvas backend library: Tauri commands, command registry, app state.
//!
//! Architecture (DESIGN.md §2): the UI talks to the backend only through
//! Tauri commands and events; all document mutations go through
//! `firecanvas-core` operations ([`ops`]), keeping core headless-testable.

mod commands;
mod ops;
mod registry;
mod state;
mod validate;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(state::AppState::new())
        .invoke_handler(tauri::generate_handler![
            commands::document_new,
            commands::document_open,
            commands::document_save,
            commands::document_get,
            commands::entity_create,
            commands::entity_update,
            commands::entity_delete,
            commands::selection_set,
            commands::camera_set,
            commands::commands_list,
            commands::commands_run,
        ])
        .run(tauri::generate_context!())
        .expect("error while running FireCanvas");
}
