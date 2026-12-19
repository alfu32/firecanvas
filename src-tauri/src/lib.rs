//! FireCanvas backend library: Tauri commands, command registry, app state,
//! script-host supervision (M6).
//!
//! Architecture (DESIGN.md §2): the UI talks to the backend only through
//! Tauri commands and events; all document mutations go through
//! `firecanvas-core` operations ([`ops`]), keeping core headless-testable.
//! The Bun script sidecar ([`script::supervisor`]) is spawned per open
//! document and talks JSON-lines RPC over stdio.

mod capabilities;
mod commands;
mod headless;
mod history;
mod ops;
mod capture;
mod map;
mod prototypes;
mod registry;
mod script;
mod state;
mod validate;
mod unsaved;

use tauri::RunEvent;

/// Handle a command-line or MCP invocation (M13). `None`: none of those —
/// start the application with [`run`]. `Some`: the process exit code.
pub fn headless(args: &[String]) -> Option<i32> {
    headless::cli(args)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(state::AppState::new())
        .manage(script::supervisor::ScriptSupervisor::new())
        .setup(|app| {
            // grants persist in the app's configuration directory (D-029)
            if let Some(config) = dirs::config_dir() {
                use tauri::Manager;
                let state = app.state::<state::AppState>();
                let mut permissions = state.permissions.lock().expect("permissions mutex poisoned");
                permissions.store = Some(config.join("firecanvas").join("permissions.json"));
                state.ai.lock().expect("ai mutex poisoned").store =
                    Some(config.join("firecanvas").join("ai-accounts.json"));
                state.mail.lock().expect("mail mutex poisoned").store =
                    Some(config.join("firecanvas").join("mail-accounts.json"));
                state.keys.lock().expect("keys mutex poisoned").store =
                    Some(config.join("firecanvas").join("api-keys.json"));
            }
            // One document is open from the start (M5 single-document model)
            // → spawn its sidecar now; scripted entities dispatch on `ready`.
            use tauri::Manager;
            app.state::<script::supervisor::ScriptSupervisor>()
                .start(app.handle().clone());
            Ok(())
        })
        .manage(map::Searches::default())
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
            commands::script_ui_event,
            commands::script_timer_fire,
            // Object prototypes (M14, DESIGN §5.3) + instance tree (M16, §5.4)
            commands::prototype_list,
            commands::prototype_tree,
            commands::prototype_create_from_selection,
            commands::prototype_update,
            commands::prototype_delete,
            commands::prototype_instantiate,
            commands::prototype_property_set,
            commands::prototype_hotspot_set,
            commands::instance_transform,
            commands::instance_delete,
            commands::instance_add_child,
            commands::prototype_edit_enter,
            commands::prototype_edit_exit,
            commands::prototype_explode,
            // the location picker's map (D-041)
            capture::capture_windows,
            capture::capture_thumbnail,
            capture::capture_window,
            capture::capture_system,
            map::map_tile,
            commands::open_sign_in,
            commands::open_coffee_page,
            capabilities::report::report_answer,
            map::map_search,
            map::map_reverse,
        ])
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                use tauri::Manager;
                if !unsaved::may_close(window.app_handle()) {
                    api.prevent_close();
                }
            }
        })
        .build(tauri::generate_context!())
        .expect("error while building FireCanvas")
        .run(|app, event| {
            if let RunEvent::ExitRequested { api, .. } = event {
                // quitting the application (⌘Q) does not close the window first
                if !unsaved::may_close(app) {
                    api.prevent_exit();
                    return;
                }
                // Kill-on-exit: graceful sidecar shutdown (no restart, since
                // the supervisor is retired first — DESIGN §5 lifecycle).
                use tauri::Manager;
                app.state::<script::supervisor::ScriptSupervisor>()
                    .shutdown();
            }
        });
}
