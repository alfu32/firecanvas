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

use firecanvas_core::{Camera, EntityId, ScriptData};

use crate::ops;
use crate::prototypes::{self, HotspotSetOutcome, PropertySetOutcome, PrototypeUpdatePatch};
use crate::registry::{
    self, registry, ComponentCreateArgs, EntityCreateArgs, EntityIdArgs, HotspotSetArgs, PathArgs,
    PropertySetArgs, PrototypeCreateArgs, PrototypeInstantiateArgs, SelectionSetArgs,
};
use crate::script::protocol::ChangedTrigger;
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
/// script (DESIGN §5: "onUpdate on data change"). Prototype instances are
/// dispatched through their prototype's source (M14); entities with no
/// source anywhere (e.g. a prototype whose script is not authored yet) are
/// skipped silently.
fn notify_scripted(supervisor: &ScriptSupervisor, state: &AppState, id: EntityId) {
    if !prototypes::dispatchable(state, id) {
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

// ------------------------------------------------- prototypes (M14.2)
//
// Typed Tauri commands over the same [`prototypes`] ops the registry arms
// call — identical semantics, both surfaces (see the module doc). The
// registry ids are `prototype.*`; buttons/palette/MCP dispatch those, the
// typed commands exist for direct `invoke` ergonomics in the ui lane.

/// All prototypes in the open document (also part of `document.get`'s
/// snapshot, inside the `Document`).
#[tauri::command]
pub fn prototype_list(state: State<AppState>) -> Vec<firecanvas_core::Prototype> {
    prototypes::list(&state)
}

/// Selection → prototype (DESIGN §5.3): the selected entities move into the
/// new prototype's base drawing; one instance replaces them.
#[tauri::command]
pub fn prototype_create_from_selection(
    state: State<AppState>,
    app: AppHandle,
    supervisor: State<ScriptSupervisor>,
    name: Option<String>,
) -> Result<serde_json::Value, String> {
    let name = name.as_deref().unwrap_or("Prototype");
    let result = prototypes::create_from_selection(&state, name)?;
    notify_scripted(&supervisor, &state, result.instance_id);
    emit_changed_and_notify(&app, &supervisor, "prototype.create_from_selection");
    Ok(json!({
        "prototypeId": result.prototype_id,
        "instanceId": result.instance_id,
    }))
}

/// Update a prototype (name/source/drawing/properties/hotspots); all its
/// instances re-run their scripts (DESIGN §5.3 "updates propagate").
#[tauri::command]
pub fn prototype_update(
    state: State<AppState>,
    app: AppHandle,
    supervisor: State<ScriptSupervisor>,
    id: u64,
    patch: PrototypeUpdatePatch,
) -> Result<(), String> {
    let affected = prototypes::prototype_update(&state, id, &patch)?;
    for instance in affected {
        notify_scripted(&supervisor, &state, instance);
    }
    emit_changed_and_notify(&app, &supervisor, "prototype.update");
    Ok(())
}

/// Delete a prototype and (binding choice) all of its instances.
#[tauri::command]
pub fn prototype_delete(
    state: State<AppState>,
    app: AppHandle,
    supervisor: State<ScriptSupervisor>,
    id: u64,
) -> Result<serde_json::Value, String> {
    let deleted = prototypes::prototype_delete(&state, id)?;
    for instance in &deleted {
        notify_scripted_removed(&supervisor, *instance);
    }
    emit_changed_and_notify(&app, &supervisor, "prototype.delete");
    Ok(json!({ "deletedInstances": deleted }))
}

/// Place a new instance of a prototype at world (x, y).
#[tauri::command]
pub fn prototype_instantiate(
    state: State<AppState>,
    app: AppHandle,
    supervisor: State<ScriptSupervisor>,
    id: u64,
    x: f32,
    y: f32,
) -> Result<EntityId, String> {
    let created = prototypes::instantiate(&state, id, x, y)?;
    notify_scripted(&supervisor, &state, created);
    emit_changed_and_notify(&app, &supervisor, "prototype.instantiate");
    Ok(created)
}

/// Scope-aware property set (scope comes from the property's declaration).
#[tauri::command]
pub fn prototype_property_set(
    state: State<AppState>,
    app: AppHandle,
    supervisor: State<ScriptSupervisor>,
    instance_id: Option<EntityId>,
    prototype_id: Option<u64>,
    key: String,
    value: Value,
) -> Result<serde_json::Value, String> {
    let outcome =
        prototypes::property_set(&state, instance_id, prototype_id, &key, &value)?;
    dispatch_property_outcome(&supervisor, &outcome, &key);
    emit_changed_and_notify(&app, &supervisor, "prototype.property.set");
    match outcome {
        PropertySetOutcome::Instance(i) => Ok(json!({ "instanceId": i })),
        PropertySetOutcome::Prototype(ids) => Ok(json!({
            "prototypeId": prototype_id,
            "instances": ids,
        })),
    }
}

/// Hotspot position set (instance current point / prototype reference).
#[tauri::command]
pub fn prototype_hotspot_set(
    state: State<AppState>,
    app: AppHandle,
    supervisor: State<ScriptSupervisor>,
    instance_id: Option<EntityId>,
    prototype_id: Option<u64>,
    key: String,
    x: f32,
    y: f32,
) -> Result<serde_json::Value, String> {
    let outcome = prototypes::hotspot_set(&state, instance_id, prototype_id, &key, [x, y])?;
    dispatch_hotspot_outcome(&supervisor, &outcome, &key);
    emit_changed_and_notify(&app, &supervisor, "prototype.hotspot.set");
    match outcome {
        HotspotSetOutcome::Instance(i) => Ok(json!({ "instanceId": i })),
        HotspotSetOutcome::Prototype(ids) => Ok(json!({
            "prototypeId": prototype_id,
            "instances": ids,
        })),
    }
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
        // ---- object prototypes (M14.2, DESIGN §5.3) ------------------------
        //
        // Pipeline contract (documented choice, D-018/D-021 origin tagging):
        // every op mutates the document through `prototypes::*` (ops layer),
        // then (1) re-dispatches `run_script` to the affected instances
        // (`onUpdate`; `changed` trigger on property/hotspot ops so
        // `args.changed` is selective), and (2) emits `document-changed` +
        // the RPC `document_changed { worker: "external", tick: 0 }` — user
        // ops are external/tick 0. The host's re-entrancy guard suppresses
        // self-echoes; the explicit re-dispatch additionally covers source
        // changes (fresh class key → new worker class) and not-yet-live
        // instances, which `document_changed` alone does not re-create.
        "prototype.create_from_selection" => {
            let a: PrototypeCreateArgs = from_args(args, &id)?;
            let name = a.name.as_deref().unwrap_or("Prototype");
            let result = prototypes::create_from_selection(&state, name)?;
            // onCreate for the replacing instance (no-op while the
            // prototype's source is still empty — notify_scripted skips
            // non-dispatchable entities).
            notify_scripted(&supervisor, &state, result.instance_id);
            emit_changed_and_notify(&app, &supervisor, &id);
            Ok(json!({
                "prototypeId": result.prototype_id,
                "instanceId": result.instance_id,
            }))
        }
        "prototype.list" => Ok(serde_json::to_value(prototypes::list(&state))
            .expect("prototypes serialize")),
        "prototype.update" => {
            #[derive(serde::Deserialize)]
            struct UpdateArgs {
                id: u64,
                #[serde(default)]
                patch: PrototypeUpdatePatch,
                // Flat form accepted too: name/source/drawing/… alongside id.
                #[serde(flatten)]
                flat: PrototypeUpdatePatch,
            }
            let a: UpdateArgs = from_args(args, &id)?;
            // Nested `patch` wins over the flat form when both are given;
            // otherwise whichever carries fields.
            let merged = PrototypeUpdatePatch {
                name: a.patch.name.or(a.flat.name),
                source: a.patch.source.or(a.flat.source),
                drawing: a.patch.drawing.or(a.flat.drawing),
                properties: a.patch.properties.or(a.flat.properties),
                hotspots: a.patch.hotspots.or(a.flat.hotspots),
            };
            let affected = prototypes::prototype_update(&state, a.id, &merged)?;
            // Propagate: every instance re-runs its script (source changes
            // get a fresh class key; property/hotspot edits resolve fresh).
            for instance in affected {
                notify_scripted(&supervisor, &state, instance);
            }
            emit_changed_and_notify(&app, &supervisor, &id);
            Ok(Value::Null)
        }
        "prototype.delete" => {
            let a: EntityIdArgs = from_args(args, &id)?;
            // Binding choice (documented in prototypes.rs): the instances are
            // DELETED, not detached — a detached Scripted entity would have
            // no script anywhere.
            let deleted = prototypes::prototype_delete(&state, a.id)?;
            for instance in &deleted {
                notify_scripted_removed(&supervisor, *instance);
            }
            emit_changed_and_notify(&app, &supervisor, &id);
            Ok(json!({ "deletedInstances": deleted }))
        }
        "prototype.instantiate" => {
            let a: PrototypeInstantiateArgs = from_args(args, &id)?;
            let created = prototypes::instantiate(&state, a.id, a.x, a.y)?;
            notify_scripted(&supervisor, &state, created);
            emit_changed_and_notify(&app, &supervisor, &id);
            Ok(json!({ "id": created }))
        }
        "prototype.property.set" => {
            let a: PropertySetArgs = from_args(args, &id)?;
            let outcome =
                prototypes::property_set(&state, a.instance_id, a.prototype_id, &a.key, &a.value)?;
            dispatch_property_outcome(&supervisor, &outcome, &a.key);
            emit_changed_and_notify(&app, &supervisor, &id);
            match outcome {
                PropertySetOutcome::Instance(i) => Ok(json!({ "instanceId": i })),
                PropertySetOutcome::Prototype(ids) => Ok(json!({
                    "prototypeId": a.prototype_id,
                    "instances": ids,
                })),
            }
        }
        "prototype.hotspot.set" => {
            let a: HotspotSetArgs = from_args(args, &id)?;
            let outcome = prototypes::hotspot_set(
                &state,
                a.instance_id,
                a.prototype_id,
                &a.key,
                [a.x, a.y],
            )?;
            dispatch_hotspot_outcome(&supervisor, &outcome, &a.key);
            emit_changed_and_notify(&app, &supervisor, &id);
            match outcome {
                HotspotSetOutcome::Instance(i) => Ok(json!({ "instanceId": i })),
                HotspotSetOutcome::Prototype(ids) => Ok(json!({
                    "prototypeId": a.prototype_id,
                    "instances": ids,
                })),
            }
        }
        other => Err(format!("command '{other}' is registered but has no handler")),
    }
}

/// Re-dispatch the scripts affected by a scoped property set
/// (`args.changed = { property: key }` — PROTOCOL §2.12).
fn dispatch_property_outcome(
    supervisor: &ScriptSupervisor,
    outcome: &PropertySetOutcome,
    key: &str,
) {
    let trigger = ChangedTrigger::Property { property: key.to_string() };
    let ids: Vec<_> = match outcome {
        PropertySetOutcome::Instance(i) => vec![*i],
        PropertySetOutcome::Prototype(ids) => ids.clone(),
    };
    for id in ids {
        supervisor.with(|s| {
            if let Some(s) = s {
                if let Err(e) = s.run_entity_changed(id, Some(trigger.clone())) {
                    eprintln!("[firecanvas:script-host] property.set dispatch for {id}: {e}");
                }
            }
        });
    }
}

/// Re-dispatch the scripts affected by a hotspot move
/// (`args.changed = { hotspot: key }` — PROTOCOL §2.12).
fn dispatch_hotspot_outcome(
    supervisor: &ScriptSupervisor,
    outcome: &HotspotSetOutcome,
    key: &str,
) {
    let trigger = ChangedTrigger::Hotspot { hotspot: key.to_string() };
    let ids: Vec<_> = match outcome {
        HotspotSetOutcome::Instance(i) => vec![*i],
        HotspotSetOutcome::Prototype(ids) => ids.clone(),
    };
    for id in ids {
        supervisor.with(|s| {
            if let Some(s) = s {
                if let Err(e) = s.run_entity_changed(id, Some(trigger.clone())) {
                    eprintln!("[firecanvas:script-host] hotspot.set dispatch for {id}: {e}");
                }
            }
        });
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

    #[test]
    fn prototype_command_schemas_validate() {
        let find = |id: &str| {
            registry()
                .iter()
                .find(|c| c.id == id)
                .unwrap_or_else(|| panic!("'{id}' registered"))
                .clone()
        };

        // create_from_selection: name optional.
        let cmd = find("prototype.create_from_selection");
        assert!(validate(&json!({}), &cmd.args, "args").is_ok());
        assert!(validate(&json!({ "name": "gauge" }), &cmd.args, "args").is_ok());
        assert!(validate(&json!({ "name": 5 }), &cmd.args, "args").is_err());

        // update: id required; flat patch fields; embedded core types are
        // permissive objects (handler serde is the real validation).
        let cmd = find("prototype.update");
        assert!(validate(&json!({ "name": "x" }), &cmd.args, "args").is_err());
        assert!(validate(&json!({ "id": 3, "source": "class X {}" }), &cmd.args, "args").is_ok());
        assert!(validate(&json!({ "id": 3, "drawing": [{ "id": 1 }] }), &cmd.args, "args").is_ok());
        assert!(validate(&json!({ "id": 3, "properties": [] }), &cmd.args, "args").is_ok());

        // delete: same shape as entity.delete (EntityIdArgs).
        let cmd = find("prototype.delete");
        assert!(validate(&json!({ "id": 3 }), &cmd.args, "args").is_ok());
        assert!(validate(&json!({}), &cmd.args, "args").is_err());

        // instantiate: id + position required.
        let cmd = find("prototype.instantiate");
        assert!(validate(&json!({ "id": 3, "x": 1.0, "y": 2.0 }), &cmd.args, "args").is_ok());
        assert!(validate(&json!({ "id": 3, "x": 1.0 }), &cmd.args, "args").is_err());

        // property.set: key + value required; addressing via instance OR
        // prototype (camelCase wire names).
        let cmd = find("prototype.property.set");
        assert!(validate(&json!({ "instanceId": 1 }), &cmd.args, "args").is_err());
        assert!(
            validate(&json!({ "instanceId": 1, "key": "k", "value": 5 }), &cmd.args, "args").is_ok()
        );
        assert!(
            validate(&json!({ "prototypeId": 2, "key": "k", "value": null }), &cmd.args, "args")
                .is_ok()
        );

        // hotspot.set: key + x + y required.
        let cmd = find("prototype.hotspot.set");
        assert!(validate(&json!({ "instanceId": 1, "key": "h" }), &cmd.args, "args").is_err());
        assert!(
            validate(&json!({ "prototypeId": 2, "key": "h", "x": 1.0, "y": 2.0 }), &cmd.args, "args")
                .is_ok()
        );
    }
}
