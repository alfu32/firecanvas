//! Tauri commands — thin wrappers over [`crate::ops`].
//!
//! Two surfaces share the same `ops` layer:
//! 1. Typed Tauri commands (`document_open`, `entity_create`, …) — used by
//!    the front-end where typed ergonomics matter (canvas painting, direct
//!    state reads).
//! 2. The registry (`commands_list` / `commands_run`) — the only path buttons
//!    and future keybindings/palette/MCP dispatch through (DESIGN.md §8.1).
//!
//! Every mutation emits `document-changed` so the front-end re-fetches and
//! repaints.

use tauri::{AppHandle, Emitter, State};

use serde_json::{json, Value};

use firecanvas_core::{Camera, EntityId};

use crate::ops;
use crate::registry::{self, registry, EntityCreateArgs, EntityIdArgs, PathArgs, SelectionSetArgs};
use crate::state::{AppState, DocumentSnapshot, EntityPatch, ViewportSize};
use crate::validate::validate;

/// Event name the front-end listens on after any document mutation.
pub const CHANGED_EVENT: &str = "document-changed";

fn emit_changed(app: &AppHandle, reason: &str) {
    // Front-end re-fetches the snapshot; payload is informational.
    let _ = app.emit(CHANGED_EVENT, json!({ "reason": reason }));
}

// ---------------------------------------------------------------- documents

#[tauri::command]
pub fn document_new(state: State<AppState>, app: AppHandle) -> Result<(), String> {
    ops::new_document(&state);
    emit_changed(&app, "document.new");
    Ok(())
}

#[tauri::command]
pub fn document_open(
    state: State<AppState>,
    app: AppHandle,
    path: Option<String>,
) -> Result<(), String> {
    let path = path.ok_or_else(|| {
        "document.open requires a path (the UI asks for one via the dialog plugin first)".to_string()
    })?;
    ops::open_document(&state, std::path::Path::new(&path))?;
    emit_changed(&app, "document.open");
    Ok(())
}

#[tauri::command]
pub fn document_save(
    state: State<AppState>,
    app: AppHandle,
    path: Option<String>,
) -> Result<String, String> {
    let saved = ops::save_document(&state, path.as_deref().map(std::path::Path::new))?;
    emit_changed(&app, "document.save");
    Ok(saved)
}

/// Full snapshot for painting: document + selection + file path.
#[tauri::command]
pub fn document_get(state: State<AppState>) -> DocumentSnapshot {
    DocumentSnapshot {
        document: state.doc.lock().expect("document mutex poisoned").clone(),
        selection: state.selection.lock().expect("selection mutex poisoned").clone(),
        path: state
            .file_path
            .lock()
            .expect("path mutex poisoned")
            .as_ref()
            .map(|p| p.display().to_string()),
    }
}

// ----------------------------------------------------------------- entities

#[tauri::command]
pub fn entity_create(
    state: State<AppState>,
    app: AppHandle,
    kind: String,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    text: Option<String>,
    points: Option<Vec<[f32; 2]>>,
) -> Result<EntityId, String> {
    let id = ops::create_entity(&state, &kind, x, y, w, h, text, points)?;
    emit_changed(&app, "entity.create");
    Ok(id)
}

#[tauri::command]
pub fn entity_update(
    state: State<AppState>,
    app: AppHandle,
    id: EntityId,
    patch: EntityPatch,
) -> Result<(), String> {
    ops::update_entity(&state, id, &patch)?;
    emit_changed(&app, "entity.update");
    Ok(())
}

#[tauri::command]
pub fn entity_delete(
    state: State<AppState>,
    app: AppHandle,
    id: EntityId,
) -> Result<bool, String> {
    let removed = ops::delete_entity(&state, id)?;
    if removed {
        emit_changed(&app, "entity.delete");
    }
    Ok(removed)
}

// ---------------------------------------------------------------- selection

#[tauri::command]
pub fn selection_set(
    state: State<AppState>,
    app: AppHandle,
    ids: Vec<EntityId>,
) -> Result<(), String> {
    ops::set_selection(&state, ids);
    emit_changed(&app, "selection.set");
    Ok(())
}

// ------------------------------------------------------------------ camera

/// Front-end pushes its local camera after pan/zoom gestures (optimistic:
/// the front-end already repainted; this just syncs backend state so
/// `zoom.*` commands and future autosave see the same camera).
#[tauri::command]
pub fn camera_set(
    state: State<AppState>,
    camera: Camera,
    viewport: Option<ViewportSize>,
) -> Result<(), String> {
    ops::set_camera(&state, camera, viewport);
    Ok(())
}

// ------------------------------------------------------------- the registry

/// List all registered commands (id, title, icon, args schema, category).
#[tauri::command]
pub fn commands_list() -> Vec<registry::Command> {
    registry().to_vec()
}

/// Validate `args` against the command's JSON Schema, then dispatch.
/// This is the single entry point for buttons, keybindings, the command
/// palette, MCP tools and headless invocation.
#[tauri::command]
pub fn commands_run(
    state: State<AppState>,
    app: AppHandle,
    id: String,
    args: Option<Value>,
) -> Result<Value, String> {
    let cmd = registry()
        .iter()
        .find(|c| c.id == id)
        .ok_or_else(|| format!("unknown command: '{id}'"))?;

    // Schema validation (§8.1: agents/CLI get identical semantics).
    if let Some(args) = &args {
        validate(args, &cmd.args, "args")
            .map_err(|e| format!("command '{id}' args invalid: {e}"))?;
    }

    match id.as_str() {
        "document.new" => {
            ops::new_document(&state);
            emit_changed(&app, "document.new");
            Ok(Value::Null)
        }
        "document.open" => {
            let a: PathArgs = from_args(args, &id)?;
            let path = a
                .path
                .ok_or_else(|| format!("command '{id}' requires args.path"))?;
            ops::open_document(&state, std::path::Path::new(&path))?;
            emit_changed(&app, "document.open");
            Ok(Value::Null)
        }
        "document.save" => {
            let a: PathArgs = from_args(args, &id)?;
            let saved = ops::save_document(
                &state,
                a.path.as_deref().map(std::path::Path::new),
            )?;
            emit_changed(&app, "document.save");
            Ok(json!({ "path": saved }))
        }
        "entity.create.rect" | "entity.create.ellipse" | "entity.create.line"
        | "entity.create.ink" | "entity.create.text" => {
            let a: EntityCreateArgs = from_args(args, &id)?;
            let kind = id.trim_start_matches("entity.create.");
            let id_out = ops::create_entity(
                &state,
                kind,
                a.x,
                a.y,
                a.w,
                a.h,
                a.text.clone(),
                a.points.clone(),
            )?;
            emit_changed(&app, &id);
            Ok(json!({ "id": id_out }))
        }
        "entity.update" => {
            #[derive(serde::Deserialize)]
            struct UpdateArgs {
                id: EntityId,
                #[serde(flatten)]
                patch: EntityPatch,
            }
            let a: UpdateArgs =
                serde_json::from_value(args.unwrap_or(Value::Null))
                    .map_err(|e| format!("command '{id}': {e}"))?;
            ops::update_entity(&state, a.id, &a.patch)?;
            emit_changed(&app, &id);
            Ok(Value::Null)
        }
        "entity.delete" => {
            let a: EntityIdArgs = from_args(args, &id)?;
            let removed = ops::delete_entity(&state, a.id)?;
            if removed {
                emit_changed(&app, &id);
            }
            Ok(json!({ "deleted": removed }))
        }
        "selection.set" => {
            let a: SelectionSetArgs = from_args(args, &id)?;
            ops::set_selection(&state, a.ids);
            emit_changed(&app, &id);
            Ok(Value::Null)
        }
        "zoom.in" => Ok(json!({ "zoom": ops::zoom_by(&state, 1.25) })),
        "zoom.out" => Ok(json!({ "zoom": ops::zoom_by(&state, 0.8) })),
        "zoom.reset" => {
            ops::zoom_reset(&state);
            emit_changed(&app, &id);
            Ok(json!({ "zoom": state.camera().zoom }))
        }
        other => Err(format!("command '{other}' is registered but has no handler")),
    }
}

/// Deserialize command args into the typed struct; `None`/null become the
/// default (all-optional) args.
fn from_args<T: serde::de::DeserializeOwned>(args: Option<Value>, id: &str) -> Result<T, String> {
    let value = args.unwrap_or(json!({}));
    serde_json::from_value(value).map_err(|e| format!("command '{id}': {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::registry::registry;

    #[test]
    fn run_rejects_unknown_command_and_bad_args() {
        let state = AppState::new();
        // Unknown command — needs no AppHandle since dispatch errors first.
        // (We cannot construct an AppHandle in tests; exercise the parts.)
        assert!(registry().iter().find(|c| c.id == "nope").is_none());

        // Schema validation rejects bad args without touching the AppHandle.
        let cmd = registry().iter().find(|c| c.id == "entity.delete").unwrap();
        let err = validate(&json!({ "id": "not-a-number" }), &cmd.args, "args");
        assert!(err.is_err());
    }

    #[test]
    fn entity_create_args_schema_requires_geometry() {
        let cmd = registry()
            .iter()
            .find(|c| c.id == "entity.create.rect")
            .unwrap();
        assert!(validate(&json!({ "x": 0, "y": 0, "w": 10, "h": 10 }), &cmd.args, "args").is_ok());
        assert!(validate(&json!({ "x": 0, "y": 0 }), &cmd.args, "args").is_err());
    }
}
