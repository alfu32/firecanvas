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

use firecanvas_core::{Camera, EntityId, EntityKind, ScriptData};

use crate::ops;
use crate::registry::{
    self, registry, ComponentCreateArgs, EntityCreateArgs, EntityIdArgs, PathArgs, SelectionSetArgs,
};
use crate::script::supervisor::ScriptSupervisor;
use crate::script::templates;
use crate::state::{AppState, DocumentSnapshot, EntityPatch, ViewportSize};
use crate::validate::validate;

/// Event name the front-end listens on after any document mutation.
pub const CHANGED_EVENT: &str = "document-changed";

fn emit_changed(app: &AppHandle, reason: &str) {
    // Front-end re-fetches the snapshot; payload is informational.
    let _ = app.emit(CHANGED_EVENT, json!({ "reason": reason }));
}

/// Like [`emit_changed`], plus the RPC `document_changed { origin }` message
/// to the script host (PROTOCOL.md §2.11): non-script document changes are
/// tagged `worker: "external"`, `tick: 0` so watching components can track
/// user-driven moves. Used for user edits that mutate document content.
fn emit_changed_and_notify(app: &AppHandle, supervisor: &ScriptSupervisor, reason: &str) {
    emit_changed(app, reason);
    supervisor.with(|s| {
        if let Some(s) = s {
            s.document_changed_external();
        }
    });
}

/// After a scripted entity is created/updated, (re-)dispatch its script to
/// the sidecar (`onCreate` on first send, `onUpdate` on repeats). Also
/// re-dispatches on every `entity.update` so geometry/data changes reach the
/// script (DESIGN §5: "onUpdate on data change").
fn notify_scripted(supervisor: &ScriptSupervisor, state: &AppState, id: EntityId) {
    let is_scripted = {
        let doc = state.doc.lock().expect("document mutex poisoned");
        doc.get(id).map(|e| e.kind == EntityKind::Scripted).unwrap_or(false)
    };
    if !is_scripted {
        return;
    }
    supervisor.with(|s| {
        if let Some(s) = s {
            if let Err(e) = s.run_entity(id) {
                eprintln!("[firecanvas:script-host] script.run for entity {id}: {e}");
            }
        }
    });
}

/// After a scripted entity is deleted, drop its host instance + frames.
/// (`stop_script` for an id the host never saw is a no-op — PROTOCOL §2.3.)
fn notify_scripted_removed(supervisor: &ScriptSupervisor, id: EntityId) {
    supervisor.with(|s| {
        if let Some(s) = s {
            let _ = s.stop_entity(id);
        }
    });
}

// ---------------------------------------------------------------- documents

#[tauri::command]
pub fn document_new(
    state: State<AppState>,
    app: AppHandle,
    supervisor: State<ScriptSupervisor>,
) -> Result<(), String> {
    ops::new_document(&state);
    // Fresh document → fresh host (per-document sidecar lifecycle, DESIGN §5).
    supervisor.with(|s| {
        if let Some(s) = s {
            s.restart_for_document();
        }
    });
    emit_changed(&app, "document.new");
    Ok(())
}

#[tauri::command]
pub fn document_open(
    state: State<AppState>,
    app: AppHandle,
    supervisor: State<ScriptSupervisor>,
    path: Option<String>,
) -> Result<(), String> {
    let path = path.ok_or_else(|| {
        "document.open requires a path (the UI asks for one via the dialog plugin first)".to_string()
    })?;
    ops::open_document(&state, std::path::Path::new(&path))?;
    // Fresh document → fresh host; its scripted entities re-run on `ready`.
    supervisor.with(|s| {
        if let Some(s) = s {
            s.restart_for_document();
        }
    });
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

/// Full snapshot for painting: document + selection + file path + latest
/// scripted-entity frames/errors (`script_frames` — M6 pipeline).
#[tauri::command]
pub fn document_get(state: State<AppState>) -> DocumentSnapshot {
    let mut frames: Vec<_> = state
        .script_frames
        .lock()
        .expect("frames mutex poisoned")
        .values()
        .cloned()
        .collect();
    // Stable order for front-end diffs: by entity id, unknown ids last.
    frames.sort_by_key(|f| (f.entity_id.unwrap_or(u64::MAX), f.script_id.clone()));
    DocumentSnapshot {
        document: state.doc.lock().expect("document mutex poisoned").clone(),
        selection: state.selection.lock().expect("selection mutex poisoned").clone(),
        path: state
            .file_path
            .lock()
            .expect("path mutex poisoned")
            .as_ref()
            .map(|p| p.display().to_string()),
        script_frames: frames,
    }
}

// ----------------------------------------------------------------- entities

#[tauri::command]
pub fn entity_create(
    state: State<AppState>,
    app: AppHandle,
    supervisor: State<ScriptSupervisor>,
    kind: String,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    text: Option<String>,
    points: Option<Vec<[f32; 2]>>,
) -> Result<EntityId, String> {
    let id = ops::create_entity(&state, &kind, x, y, w, h, text, points)?;
    emit_changed_and_notify(&app, &supervisor, "entity.create");
    Ok(id)
}

#[tauri::command]
pub fn entity_update(
    state: State<AppState>,
    app: AppHandle,
    supervisor: State<ScriptSupervisor>,
    id: EntityId,
    patch: EntityPatch,
) -> Result<(), String> {
    ops::update_entity(&state, id, &patch)?;
    // Scripted entities re-dispatch their script (host runs `onUpdate`).
    notify_scripted(&supervisor, &state, id);
    emit_changed_and_notify(&app, &supervisor, "entity.update");
    Ok(())
}

#[tauri::command]
pub fn entity_delete(
    state: State<AppState>,
    app: AppHandle,
    supervisor: State<ScriptSupervisor>,
    id: EntityId,
) -> Result<bool, String> {
    let removed = ops::delete_entity(&state, id)?;
    if removed {
        // Drop the host instance + stored frames with the entity.
        notify_scripted_removed(&supervisor, id);
        emit_changed_and_notify(&app, &supervisor, "entity.delete");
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

// ------------------------------------------------------------- script host

/// Forward a component-UI control event to the script host (PROTOCOL §2.9).
/// The ui-parity lane's ComponentRegistry calls this when a control changes;
/// the host dispatches `onUiChanged`. (Not a registry command — it is the
/// transport for the `UiEvent` round-trip, not a user action.)
#[tauri::command]
pub fn script_ui_event(
    supervisor: State<ScriptSupervisor>,
    script_id: String,
    key: String,
    component: String,
    value: Value,
    ui: Option<Value>,
) -> Result<(), String> {
    let s = supervisor
        .with(|s| s.cloned())
        .ok_or_else(|| "script host not started".to_string())?;
    s.ui_event(&script_id, &key, &component, value, ui)
}

/// Host-driven timer tick (PROTOCOL §2.8) — headless/testing parity; the
/// backend never schedules scripts itself (D-006).
#[tauri::command]
pub fn script_timer_fire(
    supervisor: State<ScriptSupervisor>,
    script_id: String,
    timer_id: String,
) -> Result<(), String> {
    let s = supervisor
        .with(|s| s.cloned())
        .ok_or_else(|| "script host not started".to_string())?;
    s.timer_fire(&script_id, &timer_id)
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
    supervisor: State<ScriptSupervisor>,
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
            supervisor.with(|s| {
                if let Some(s) = s {
                    s.restart_for_document();
                }
            });
            emit_changed(&app, &id);
            Ok(Value::Null)
        }
        "document.open" => {
            let a: PathArgs = from_args(args, &id)?;
            let path = a
                .path
                .ok_or_else(|| format!("command '{id}' requires args.path"))?;
            ops::open_document(&state, std::path::Path::new(&path))?;
            supervisor.with(|s| {
                if let Some(s) = s {
                    s.restart_for_document();
                }
            });
            emit_changed(&app, &id);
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
        // Registered placeholders (TASKS 14.9) — the real undo stack is a
        // later milestone; fail with a clear typed error, never silently.
        "document.undo" => Err(format!(
            "command '{id}': NotImplemented — the undo stack arrives in a later milestone"
        )),
        "document.redo" => Err(format!(
            "command '{id}': NotImplemented — the undo stack arrives in a later milestone"
        )),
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
            emit_changed_and_notify(&app, &supervisor, &id);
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
            notify_scripted(&supervisor, &state, a.id);
            emit_changed_and_notify(&app, &supervisor, &id);
            Ok(Value::Null)
        }
        "entity.delete" => {
            let a: EntityIdArgs = from_args(args, &id)?;
            let removed = ops::delete_entity(&state, a.id)?;
            if removed {
                notify_scripted_removed(&supervisor, a.id);
                emit_changed_and_notify(&app, &supervisor, &id);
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
        // ---- script host (M6) ---------------------------------------------
        "script.run" => {
            let a: EntityIdArgs = from_args(args, &id)?;
            let s = supervisor
                .with(|s| s.cloned())
                .ok_or_else(|| "script host not started".to_string())?;
            s.run_entity(a.id)?;
            Ok(Value::Null)
        }
        "script.stop" => {
            let a: EntityIdArgs = from_args(args, &id)?;
            let s = supervisor
                .with(|s| s.cloned())
                .ok_or_else(|| "script host not started".to_string())?;
            s.stop_entity(a.id)?;
            Ok(Value::Null)
        }
        "component.create" => {
            let a: ComponentCreateArgs = from_args(args, &id)?;
            let source = templates::load_template(&a.template_id)?;
            let script = ScriptData {
                source,
                class_name: a.template_id.clone(),
            };
            let w = a.w.unwrap_or(300.0);
            let h = a.h.unwrap_or(200.0);
            let created = ops::create_scripted_entity(&state, a.x, a.y, w, h, script)?;
            // Place → onCreate: dispatch to the sidecar immediately.
            supervisor.with(|s| {
                if let Some(s) = s {
                    if let Err(e) = s.run_entity(created) {
                        eprintln!("[firecanvas:script-host] dispatch of new component: {e}");
                    }
                }
            });
            emit_changed_and_notify(&app, &supervisor, &id);
            Ok(json!({ "id": created }))
        }
        "component.templates" => {
            Ok(serde_json::to_value(templates::list_templates()).expect("templates serialize"))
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
        let _state = AppState::new(); // kept: shows commands need state in prod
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
