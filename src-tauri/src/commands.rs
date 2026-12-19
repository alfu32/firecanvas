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

use firecanvas_core::{Camera, EntityId, InstanceId, ScriptData, SelectionTarget};

use crate::ops;
use crate::prototypes::{
    self, HotspotSetOutcome, PropertySetOutcome, PrototypeUpdatePatch,
};
use crate::registry::{
    self, registry, ComponentCreateArgs, EntityCreateArgs, EntityIdArgs, HotspotSetArgs,
    InstanceAddChildArgs, LibraryImportArgs, InstanceDeleteArgs, InstanceTransformArgs, PathArgs,
    PropertySetArgs, PrototypeCreateArgs, PrototypeEditEnterArgs, PrototypeExplodeArgs,
    PrototypeInstantiateArgs, SelectionSetArgsCompat, InstanceConfigureArgs, LinkCreateArgs,
    LinkDeleteArgs, SlotSetArgs, ConnectionNameArgs, PathCreateArgs, AiAccountArgs, AiAccountNameArgs, MailAccountArgs, ApiKeyArgs, PictureArgs, WebAppArgs, ReportArgs};
use crate::capabilities;
use crate::history;
use crate::script::protocol::ChangedTrigger;
use crate::script::supervisor::{DispatchTarget, ScriptSupervisor};
use crate::script::templates;
use crate::state::{AppState, DatabaseInfo, DocumentSnapshot, EntityPatch, ViewportSize};
use crate::validate::validate;

/// Event name the front-end listens on after any document mutation.
pub const CHANGED_EVENT: &str = "document-changed";

/// Where "the document changed" goes: the webview, or nowhere when headless.
pub trait Events {
    fn changed(&self, reason: &str);
}

impl Events for AppHandle {
    fn changed(&self, reason: &str) {
        // Front-end re-fetches the snapshot; payload is informational.
        let _ = self.emit(CHANGED_EVENT, json!({ "reason": reason }));
    }
}

impl<T: Events + ?Sized> Events for &T {
    fn changed(&self, reason: &str) {
        (**self).changed(reason)
    }
}

fn emit_changed<E: Events + ?Sized>(app: &E, reason: &str) {
    app.changed(reason);
}

/// Like [`emit_changed`], plus the RPC `document_changed { origin }` message
/// to the script host (PROTOCOL.md §2.11): non-script document changes are
/// tagged `worker: "external"`, `tick: 0` so watching components can track
/// user-driven moves. Used for user edits that mutate document content.
fn emit_changed_and_notify<E: Events + ?Sized>(app: &E, supervisor: &ScriptSupervisor, reason: &str) {
    emit_changed(app, reason);
    let dispatched: Vec<String> = DISPATCHED.with(|d| d.borrow_mut().drain(..).collect());
    supervisor.with(|s| {
        if let Some(s) = s {
            s.document_changed_external(dispatched);
        }
    });
}

thread_local! {
    /// Script ids the current command re-ran itself. The broadcast that follows
    /// leaves them out, so they run `onUpdate` once per change.
    static DISPATCHED: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

fn dispatched(id: u64) {
    DISPATCHED.with(|d| d.borrow_mut().push(id.to_string()));
}

/// After a scripted target is created/updated, (re-)dispatch its script to
/// the sidecar (`onCreate` on first send, `onUpdate` on repeats). Also
/// re-dispatches on every `entity.update` so geometry/data changes reach the
/// script (DESIGN §5: "onUpdate on data change"). Targets are plain scripted
/// entities **or prototype placements** (M16 — the latter dispatch through
/// their prototype's source); targets with no source anywhere are skipped
/// silently.
fn notify_target(supervisor: &ScriptSupervisor, state: &AppState, target: DispatchTarget) {
    let dispatchable = match target {
        DispatchTarget::Entity(id) => prototypes::dispatchable(state, id),
        DispatchTarget::Instance(id) => prototypes::instance_dispatchable(state, id),
    };
    if !dispatchable {
        return;
    }
    let (DispatchTarget::Entity(id) | DispatchTarget::Instance(id)) = target;
    dispatched(id);
    supervisor.with(|s| {
        if let Some(s) = s {
            if let Err(e) = s.run_target(target, None) {
                eprintln!("[firecanvas:script-host] script.run for {target:?}: {e}");
            }
        }
    });
}

/// After a scripted target is deleted, drop its host instance + frames.
/// (`stop_script` for an id the host never saw is a no-op — PROTOCOL §2.3.)
fn notify_target_removed(supervisor: &ScriptSupervisor, target: DispatchTarget) {
    let id = match target {
        DispatchTarget::Entity(id) | DispatchTarget::Instance(id) => id,
    };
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
    snapshot(&state)
}

pub(crate) fn snapshot(state: &AppState) -> DocumentSnapshot {
    let mut frames: Vec<_> = state
        .script_frames
        .lock()
        .expect("frames mutex poisoned")
        .values()
        .cloned()
        .collect();
    // Stable order for front-end diffs: by entity id, unknown ids last.
    frames.sort_by_key(|f| (f.entity_id.unwrap_or(u64::MAX), f.script_id.clone()));
    let mut document = state.doc.lock().expect("document mutex poisoned").clone();
    // the window gets the names and sizes of the databases, never the data
    let databases = document
        .databases
        .iter_mut()
        .map(|d| {
            let info = DatabaseInfo { name: d.name.clone(), bytes: d.bytes() };
            d.image = "".into();
            info
        })
        .collect();
    let slot_values = prototypes::interface::snapshot_slots(&state, &document);
    let permissions = state.permissions.lock().expect("permissions mutex poisoned").list();
    let (can_undo, can_redo, unsaved) = {
        let history = state.history.lock().expect("history mutex poisoned");
        (history.can_undo(), history.can_redo(), history.unsaved())
    };
    let library = prototypes::upgrade::report(&state.opened.lock().expect("library mutex poisoned"), &document);
    DocumentSnapshot {
        databases,
        library,
        unsaved,
        can_undo,
        can_redo,
        permissions,
        slot_values,
        document,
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
    notify_target(&supervisor, &state, DispatchTarget::Entity(id));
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
        notify_target_removed(&supervisor, DispatchTarget::Entity(id));
        emit_changed_and_notify(&app, &supervisor, "entity.delete");
    }
    Ok(removed)
}

// ---------------------------------------------------------------- selection

#[tauri::command]
pub fn selection_set(
    state: State<AppState>,
    app: AppHandle,
    targets: Vec<SelectionTarget>,
) -> Result<(), String> {
    ops::set_selection(&state, targets);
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
/// snapshot, inside the `Document`). Items carry the recursive occurrence
/// count (`occurrences`) and `external: false` (§5.4 wire).
#[tauri::command]
pub fn prototype_list(state: State<AppState>) -> Vec<prototypes::PrototypeListEntry> {
    prototypes::list(&state)
}

/// The M16 instance tree: root placements + per-prototype definition-owned
/// children (instance inspector / canvas overlay).
#[tauri::command]
pub fn prototype_tree(state: State<AppState>) -> prototypes::InstanceTree {
    prototypes::tree(&state)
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
    notify_target(&supervisor, &state, DispatchTarget::Instance(result.instance_id));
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
        notify_target(&supervisor, &state, DispatchTarget::Instance(instance));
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
        notify_target_removed(&supervisor, DispatchTarget::Instance(*instance));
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
) -> Result<InstanceId, String> {
    let created = prototypes::instantiate(&state, id, x, y)?;
    notify_target(&supervisor, &state, DispatchTarget::Instance(created));
    emit_changed_and_notify(&app, &supervisor, "prototype.instantiate");
    Ok(created)
}

/// Scope-aware property set (scope comes from the property's declaration).
#[tauri::command]
pub fn prototype_property_set(
    state: State<AppState>,
    app: AppHandle,
    supervisor: State<ScriptSupervisor>,
    instance_id: Option<InstanceId>,
    prototype_id: Option<u64>,
    key: String,
    value: Value,
) -> Result<serde_json::Value, String> {
    let outcome =
        prototypes::property_set(&state, instance_id, prototype_id, &key, &value)?;
    dispatch_property_outcome(&supervisor, &outcome, &key);
    if let Some(instance) = instance_id {
        dispatch_slot_changes(&supervisor, prototypes::cache::release(&state, instance, &key));
    }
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
    instance_id: Option<InstanceId>,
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

/// Move / re-transform one placement (M16): origin and/or axes in the parent
/// context's coordinates; absent parts untouched.
#[tauri::command]
pub fn instance_transform(
    state: State<AppState>,
    app: AppHandle,
    supervisor: State<ScriptSupervisor>,
    instance_id: InstanceId,
    origin: Option<[f32; 2]>,
    axis_u: Option<[f32; 2]>,
    axis_v: Option<[f32; 2]>,
) -> Result<(), String> {
    prototypes::instance_transform(&state, instance_id, origin, axis_u, axis_v)?;
    // Placement move → re-dispatch the moved instance's script (plain
    // refresh, no `changed` trigger — geometry, not declared state).
    notify_target(&supervisor, &state, DispatchTarget::Instance(instance_id));
    emit_changed_and_notify(&app, &supervisor, "instance.transform");
    Ok(())
}

/// Delete one placement (M16).
#[tauri::command]
pub fn instance_delete(
    state: State<AppState>,
    app: AppHandle,
    supervisor: State<ScriptSupervisor>,
    instance_id: InstanceId,
) -> Result<bool, String> {
    let removed = prototypes::instance_delete(&state, instance_id)?;
    if removed {
        notify_target_removed(&supervisor, DispatchTarget::Instance(instance_id));
        emit_changed_and_notify(&app, &supervisor, "instance.delete");
    }
    Ok(removed)
}

/// Add a child placement (M16): under `parent_instance_id` or — the in-place
/// edit path — under `prototype_id` (which must be the active edit context
/// when one is set). Bbox-fit at (`x`, `y`); cycle-guarded.
#[tauri::command]
pub fn instance_add_child(
    state: State<AppState>,
    app: AppHandle,
    supervisor: State<ScriptSupervisor>,
    parent_instance_id: Option<InstanceId>,
    prototype_id: Option<u64>,
    child_prototype_id: u64,
    x: f32,
    y: f32,
) -> Result<InstanceId, String> {
    let created = prototypes::instance_add_child(
        &state,
        parent_instance_id,
        prototype_id,
        child_prototype_id,
        x,
        y,
    )?;
    // Definition edits re-dispatch EVERY placement of the owning prototype
    // recursively (D-022 over the tree) — the new child changed the shared
    // definition.
    let owner = state
        .doc
        .lock()
        .expect("document mutex poisoned")
        .find_instance(created)
        .map(|n| n.prototype);
    if let Some(owner) = owner {
        let affected = {
            let doc = state.doc.lock().expect("document mutex poisoned");
            prototypes::all_placements_of(&doc, owner)
        };
        for id in affected {
            notify_target(&supervisor, &state, DispatchTarget::Instance(id));
        }
    }
    emit_changed_and_notify(&app, &supervisor, "instance.add_child");
    Ok(created)
}

/// Enter in-place definition editing (M16).
#[tauri::command]
pub fn prototype_edit_enter(
    state: State<AppState>,
    app: AppHandle,
    supervisor: State<ScriptSupervisor>,
    prototype_id: u64,
) -> Result<(), String> {
    prototypes::edit_enter(&state, prototype_id)?;
    emit_changed_and_notify(&app, &supervisor, "prototype.edit.enter");
    Ok(())
}

/// Exit in-place definition editing (M16).
#[tauri::command]
pub fn prototype_edit_exit(
    state: State<AppState>,
    app: AppHandle,
    supervisor: State<ScriptSupervisor>,
) -> Result<(), String> {
    prototypes::edit_exit(&state);
    emit_changed_and_notify(&app, &supervisor, "prototype.edit.exit");
    Ok(())
}

/// Explode one placement (M16): resolved content baked into the parent
/// context; dropped script drawables reported. Their host instances are
/// stopped and their frames dropped.
#[tauri::command]
pub fn prototype_explode(
    state: State<AppState>,
    app: AppHandle,
    supervisor: State<ScriptSupervisor>,
    instance_id: InstanceId,
) -> Result<serde_json::Value, String> {
    let outcome = prototypes::prototype_explode(&state, instance_id)?;
    for dropped in &outcome.dropped_script_drawables {
        notify_target_removed(&supervisor, DispatchTarget::Instance(dropped.instance));
    }
    // The baked entities are plain geometry — no script dispatch. The
    // exploding placement's own script instance is gone with the placement.
    notify_target_removed(&supervisor, DispatchTarget::Instance(instance_id));
    emit_changed_and_notify(&app, &supervisor, "prototype.explode");
    Ok(json!({
        "entities": outcome.entities.iter().map(|e| e.id).collect::<Vec<_>>(),
        "droppedScriptDrawables": outcome.dropped_script_drawables.iter()
            .map(|d| json!({ "instance": d.instance, "prototype": d.prototype }))
            .collect::<Vec<_>>(),
    }))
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
    run_command(&state, &app, &supervisor, id, args)
}

/// Validate and run one registry command — the single path of the UI, the
/// command line and the MCP server.
pub fn run_command(
    state: &AppState,
    app: &dyn Events,
    supervisor: &ScriptSupervisor,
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

    // every command that changes the document becomes an undo step (D-032)
    DISPATCHED.with(|d| d.borrow_mut().clear());
    let before = records_history(&id).then(|| state.doc.lock().expect("document mutex poisoned").clone());
    let result = dispatch_command(state, app, supervisor, id, args)?;
    // whatever the command removed is no longer selected
    ops::prune_selection(state);
    if let Some(before) = before {
        let doc = state.doc.lock().expect("document mutex poisoned");
        state.history.lock().expect("history mutex poisoned").record(before, &doc);
    }
    Ok(result)
}

/// Commands that open, save or step through documents are not steps; neither
/// is copying a built-in into the document (harmless unused definition).
fn records_history(id: &str) -> bool {
    !(id.starts_with("document.") || id.starts_with("history.") || id == "prototype.library.import")
}

fn dispatch_command(
    state: &AppState,
    app: &dyn Events,
    supervisor: &ScriptSupervisor,
    id: String,
    args: Option<Value>,
) -> Result<Value, String> {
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
        "document.undo" | "document.redo" => {
            if let Some(removed) = history::step(state, id == "document.redo") {
                for target in removed {
                    notify_target_removed(&supervisor, target);
                }
                // everything left re-runs against the restored document
                supervisor.with(|s| {
                    if let Some(s) = s {
                        s.dispatch_all();
                    }
                });
                emit_changed(&app, &id);
            }
            Ok(Value::Null)
        }
        "history.clear" => {
            state.history.lock().expect("history mutex poisoned").clear();
            emit_changed(&app, &id);
            Ok(Value::Null)
        }
        "history.begin" => {
            state.history.lock().expect("history mutex poisoned").begin();
            Ok(Value::Null)
        }
        "history.end" => {
            let doc = state.doc.lock().expect("document mutex poisoned");
            state.history.lock().expect("history mutex poisoned").end(&doc);
            drop(doc);
            emit_changed(&app, &id);
            Ok(Value::Null)
        }
        "report.export" => {
            use base64::{engine::general_purpose::STANDARD, Engine};
            let a: ReportArgs = from_args(args, &id)?;
            let bytes = STANDARD.decode(&a.b64).map_err(|e| format!("invalid report: {e}"))?;
            // each name must hold what it says
            let lower = a.path.to_ascii_lowercase();
            let fits = (lower.ends_with(".pdf") && bytes.starts_with(b"%PDF-"))
                || (lower.ends_with(".png") && bytes.starts_with(b"\x89PNG"))
                || (lower.ends_with(".md") && bytes.starts_with(b"# "));
            if !fits {
                return Err("a report is a .pdf, .png or .md file".into());
            }
            std::fs::write(&a.path, bytes).map_err(|e| format!("cannot write {}: {e}", a.path))?;
            Ok(Value::Null)
        }
        "webapp.export" => {
            let a: WebAppArgs = from_args(args, &id)?;
            // writes this one kind of file, nothing else
            if !a.path.to_ascii_lowercase().ends_with(".html") || !a.html.starts_with("<!doctype html>") {
                return Err("a web app is an .html page".into());
            }
            std::fs::write(&a.path, a.html).map_err(|e| format!("cannot write {}: {e}", a.path))?;
            Ok(Value::Null)
        }
        "capture.insert" => {
            let a: PictureArgs = from_args(args, &id)?;
            let created = ops::insert_picture(&state, &a.name, &a.b64, a.x, a.y)?;
            emit_changed_and_notify(&app, &supervisor, &id);
            Ok(json!({ "id": created }))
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
            emit_changed_and_notify(&app, &supervisor, &id);
            Ok(json!({ "id": id_out }))
        }
        "entity.create.path" => {
            let a: PathCreateArgs = from_args(args, &id)?;
            let created = ops::create_path(state, &a.nodes, a.closed)?;
            emit_changed_and_notify(&app, &supervisor, &id);
            Ok(json!({ "id": created }))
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
            notify_target(&supervisor, &state, DispatchTarget::Entity(a.id));
            emit_changed_and_notify(&app, &supervisor, &id);
            Ok(Value::Null)
        }
        "entity.delete" => {
            let a: EntityIdArgs = from_args(args, &id)?;
            let removed = ops::delete_entity(&state, a.id)?;
            if removed {
                notify_target_removed(&supervisor, DispatchTarget::Entity(a.id));
                emit_changed_and_notify(&app, &supervisor, &id);
            }
            Ok(json!({ "deleted": removed }))
        }
        "selection.duplicate" => {
            let a: SelectionSetArgsCompat = from_args(args, &id)?;
            let created = ops::duplicate(&state, &a.into_targets());
            for target in &created {
                if let firecanvas_core::SelectionTarget::Instance { id } = target {
                    notify_target(&supervisor, &state, DispatchTarget::Instance(*id));
                }
            }
            emit_changed_and_notify(&app, &supervisor, &id);
            Ok(json!({ "targets": created }))
        }
        "selection.bring_to_front" | "selection.send_to_back" => {
            let a: SelectionSetArgsCompat = from_args(args, &id)?;
            ops::reorder(&state, &a.into_targets(), id == "selection.bring_to_front");
            emit_changed_and_notify(&app, &supervisor, &id);
            Ok(Value::Null)
        }
        "selection.set" => {
            let a: SelectionSetArgsCompat = from_args(args, &id)?;
            ops::set_selection(&state, a.into_targets());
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
            // prototype's source is still empty — notify_target skips
            // non-dispatchable entities).
            notify_target(&supervisor, &state, DispatchTarget::Instance(result.instance_id));
            emit_changed_and_notify(&app, &supervisor, &id);
            Ok(json!({
                "prototypeId": result.prototype_id,
                "instanceId": result.instance_id,
            }))
        }
        "prototype.create" => {
            let a: PrototypeCreateArgs = from_args(args, &id)?;
            let name = a.name.as_deref().unwrap_or("Prototype");
            let prototype = prototypes::library::create_blank(&state, name);
            emit_changed_and_notify(&app, &supervisor, &id);
            Ok(json!({ "prototypeId": prototype }))
        }
        "prototype.library.list" => Ok(serde_json::to_value(prototypes::library::list())
            .expect("library serialize")),
        "prototype.library.import" => {
            let a: LibraryImportArgs = from_args(args, &id)?;
            let prototype = prototypes::library::import(&state, &a.key)?;
            emit_changed_and_notify(&app, &supervisor, &id);
            Ok(json!({ "prototypeId": prototype }))
        }
        "prototype.library.update" => {
            let a: EntityIdArgs = from_args(args, &id)?;
            let affected = prototypes::upgrade::update_to_latest(&state, a.id)?;
            for instance in affected {
                notify_target(&supervisor, &state, DispatchTarget::Instance(instance));
            }
            emit_changed_and_notify(&app, &supervisor, &id);
            Ok(Value::Null)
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
            // Nested `patch` wins over the flat form when both are given.
            let merged = a.patch.or(a.flat);
            let affected = prototypes::prototype_update(&state, a.id, &merged)?;
            // Propagate: every instance re-runs its script (source changes
            // get a fresh class key; property/hotspot edits resolve fresh).
            for instance in affected {
                notify_target(&supervisor, &state, DispatchTarget::Instance(instance));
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
                notify_target_removed(&supervisor, DispatchTarget::Instance(*instance));
            }
            emit_changed_and_notify(&app, &supervisor, &id);
            Ok(json!({ "deletedInstances": deleted }))
        }
        "prototype.instantiate" => {
            let a: PrototypeInstantiateArgs = from_args(args, &id)?;
            let created = prototypes::instantiate(&state, a.id, a.x, a.y)?;
            notify_target(&supervisor, &state, DispatchTarget::Instance(created));
            emit_changed_and_notify(&app, &supervisor, &id);
            Ok(json!({ "id": created }))
        }
        // ---- instance tree (M16, DESIGN §5.4 / D-025) ----------------------
        //
        // Same pipeline contract as the prototype ops above: mutate through
        // `prototypes::*`, re-dispatch the affected placements (D-022
        // changed-trigger semantics over the tree), emit `document-changed` +
        // the external `document_changed` RPC.
        "prototype.tree" => {
            Ok(serde_json::to_value(prototypes::tree(&state)).expect("instance tree serializes"))
        }
        "instance.transform" => {
            let a: InstanceTransformArgs = from_args(args, &id)?;
            prototypes::instance_transform(&state, a.instance_id, a.origin, a.axis_u, a.axis_v)?;
            // A placement move is geometry, not declared state → plain
            // refresh re-dispatch (no `changed` trigger).
            notify_target(&supervisor, &state, DispatchTarget::Instance(a.instance_id));
            emit_changed_and_notify(&app, &supervisor, &id);
            Ok(Value::Null)
        }
        "instance.delete" => {
            let a: InstanceDeleteArgs = from_args(args, &id)?;
            let removed = prototypes::instance_delete(&state, a.instance_id)?;
            if removed {
                notify_target_removed(&supervisor, DispatchTarget::Instance(a.instance_id));
                emit_changed_and_notify(&app, &supervisor, &id);
            }
            Ok(json!({ "deleted": removed }))
        }
        "instance.recapture" => {
            let a: InstanceDeleteArgs = from_args(args, &id)?;
            let node = {
                let mut doc = state.doc.lock().expect("document mutex poisoned");
                let node = doc
                    .find_instance_mut(a.instance_id)
                    .ok_or_else(|| format!("no instance with id {}", a.instance_id))?;
                node.captured = None;
                node.id
            };
            // a fresh script instance, so that onCreate runs again
            notify_target_removed(&supervisor, DispatchTarget::Instance(node));
            notify_target(&supervisor, state, DispatchTarget::Instance(node));
            emit_changed(&app, &id);
            Ok(Value::Null)
        }
        "instance.add_child" => {
            let a: InstanceAddChildArgs = from_args(args, &id)?;
            let created = prototypes::instance_add_child(
                &state, a.parent_instance_id, a.prototype_id, a.child_prototype_id, a.x, a.y,
            )?;
            // The new child changed the owning prototype's shared definition
            // → re-dispatch EVERY placement of it, recursively (D-022).
            let owner = state
                .doc
                .lock()
                .expect("document mutex poisoned")
                .find_instance(created)
                .map(|n| n.prototype);
            if let Some(owner) = owner {
                let affected = {
                    let doc = state.doc.lock().expect("document mutex poisoned");
                    prototypes::all_placements_of(&doc, owner)
                };
                for instance in affected {
                    notify_target(&supervisor, &state, DispatchTarget::Instance(instance));
                }
            }
            emit_changed_and_notify(&app, &supervisor, &id);
            Ok(json!({ "id": created }))
        }
        "prototype.edit.enter" => {
            let a: PrototypeEditEnterArgs = from_args(args, &id)?;
            prototypes::edit_enter(&state, a.prototype_id)?;
            emit_changed_and_notify(&app, &supervisor, &id);
            Ok(Value::Null)
        }
        "prototype.edit.exit" => {
            prototypes::edit_exit(&state);
            emit_changed_and_notify(&app, &supervisor, &id);
            Ok(Value::Null)
        }
        "prototype.explode" => {
            let a: PrototypeExplodeArgs = from_args(args, &id)?;
            let outcome = prototypes::prototype_explode(&state, a.instance_id)?;
            // Dropped script drawables (and the exploding placement itself)
            // lose their host instances.
            for dropped in &outcome.dropped_script_drawables {
                notify_target_removed(&supervisor, DispatchTarget::Instance(dropped.instance));
            }
            notify_target_removed(&supervisor, DispatchTarget::Instance(a.instance_id));
            emit_changed_and_notify(&app, &supervisor, &id);
            Ok(json!({
                "entities": outcome.entities.iter().map(|e| e.id).collect::<Vec<_>>(),
                "droppedScriptDrawables": outcome.dropped_script_drawables.iter()
                    .map(|d| json!({ "instance": d.instance, "prototype": d.prototype }))
                    .collect::<Vec<_>>(),
            }))
        }
        "prototype.property.set" => {
            let a: PropertySetArgs = from_args(args, &id)?;
            let outcome =
                prototypes::property_set(&state, a.instance_id, a.prototype_id, &a.key, &a.value)?;
            dispatch_property_outcome(&supervisor, &outcome, &a.key);
            if let Some(instance) = a.instance_id {
                dispatch_slot_changes(&supervisor, prototypes::cache::release(&state, instance, &a.key));
            }
            emit_changed_and_notify(&app, &supervisor, &id);
            match outcome {
                PropertySetOutcome::Instance(i) => Ok(json!({ "instanceId": i })),
                PropertySetOutcome::Prototype(ids) => Ok(json!({
                    "prototypeId": a.prototype_id,
                    "instances": ids,
                })),
            }
        }
        "instance.run_selected" | "instance.run_all" => {
            let selected = id == "instance.run_selected";
            let targets = prototypes::runnable(&state, selected);
            if selected && targets.is_empty() {
                return Err("select an object that has a run button".to_string());
            }
            for instance in &targets {
                let outcome = prototypes::press_run(&state, *instance)?;
                dispatch_property_outcome(&supervisor, &outcome, "run");
                dispatch_slot_changes(&supervisor, prototypes::cache::release(&state, *instance, "run"));
            }
            emit_changed_and_notify(&app, &supervisor, &id);
            Ok(json!({ "pressed": targets }))
        }
        "instance.stop" | "instance.stop_all" => {
            // Abort the calls in flight (#139); finished work and sent mail stay done.
            let ids: Option<Vec<String>> = if id == "instance.stop" {
                let selected = state.selection.lock().expect("selection mutex poisoned").clone();
                let ids: Vec<String> = selected
                    .iter()
                    .filter_map(|t| match t {
                        SelectionTarget::Instance { id } => Some(id.to_string()),
                        SelectionTarget::Entity { id } => Some(id.to_string()),
                    })
                    .collect();
                if ids.is_empty() {
                    return Err("select an object to stop".to_string());
                }
                Some(ids)
            } else {
                None
            };
            let stopped = supervisor.with(|s| s.map(|s| s.abort(ids.as_deref())).unwrap_or_default());
            Ok(json!({ "stopped": stopped }))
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
        "prototype.slot.set" => {
            let a: SlotSetArgs = from_args(args, &id)?;
            let changed = prototypes::interface::slot_set(&state, a.instance_id, &a.key, &a.value)?;
            dispatch_slot_changes(&supervisor, changed);
            dispatch_slot_changes(&supervisor, prototypes::cache::release(&state, a.instance_id, &a.key));
            emit_changed(&app, &id);
            Ok(Value::Null)
        }
        "link.create" => {
            let a: LinkCreateArgs = from_args(args, &id)?;
            let end = |e: crate::registry::SlotEndArgs| firecanvas_core::SlotRef {
                instance: e.instance,
                slot: e.slot,
            };
            let (link, changed) =
                prototypes::interface::link_create(&state, end(a.from), end(a.to))?;
            dispatch_slot_changes(&supervisor, changed);
            emit_changed(&app, &id);
            Ok(json!({ "id": link }))
        }
        "link.delete" => {
            let a: LinkDeleteArgs = from_args(args, &id)?;
            let changed = prototypes::interface::link_delete(&state, a.link_id)?;
            dispatch_slot_changes(&supervisor, changed);
            emit_changed(&app, &id);
            Ok(Value::Null)
        }
        "instance.configure" => {
            let a: InstanceConfigureArgs = from_args(args, &id)?;
            let affected = prototypes::interface::instance_configure(
                &state,
                a.instance_id,
                a.origin,
                a.axis_u,
                a.axis_v,
                &a.properties,
                &a.hotspots,
            )?;
            for instance in affected {
                notify_target(&supervisor, &state, DispatchTarget::Instance(instance));
            }
            // Called on every pointer move: no whole-document re-run.
            emit_changed(&app, &id);
            Ok(Value::Null)
        }
        "document.export" => {
            #[derive(serde::Deserialize)]
            struct ExportArgs {
                path: String,
                image: Option<String>,
            }
            let a: ExportArgs = from_args(args, &id)?;
            ops::export_document(&state, std::path::Path::new(&a.path), a.image.as_deref())?;
            Ok(Value::Null)
        }
        "ai.account.list" => Ok(serde_json::to_value(state.ai.lock().expect("ai mutex poisoned").list())
            .expect("accounts serialize")),
        "ai.account.save" => {
            let a: AiAccountArgs = from_args(args, &id)?;
            let provider = serde_json::from_value(json!(a.provider))
                .map_err(|_| format!("unknown provider '{}'", a.provider))?;
            state.ai.lock().expect("ai mutex poisoned").save(
                &a.name, provider, a.base_url.as_deref().unwrap_or(""), a.key.as_deref(),
            )?;
            // boxes waiting for the account try again
            emit_changed_and_notify(&app, &supervisor, &id);
            Ok(Value::Null)
        }
        "ai.account.delete" => {
            let a: AiAccountNameArgs = from_args(args, &id)?;
            state.ai.lock().expect("ai mutex poisoned").delete(&a.name)?;
            emit_changed(&app, &id);
            Ok(Value::Null)
        }
        "mail.account.list" => Ok(serde_json::to_value(state.mail.lock().expect("mail mutex poisoned").list())
            .expect("accounts serialize")),
        "mail.account.save" => {
            let a: MailAccountArgs = from_args(args, &id)?;
            let provider = serde_json::from_value(json!(a.provider.as_deref().unwrap_or("imap")))
                .map_err(|_| "the provider is imap, google or microsoft".to_string())?;
            if provider != crate::capabilities::mail::Provider::Imap {
                state.mail.lock().expect("mail mutex poisoned").save_signed(
                    &a.name, provider, a.client_id.as_deref().unwrap_or(""), a.client_secret.as_deref(), a.tenant.as_deref().unwrap_or(""),
                )?;
            } else {
                let mut mail = state.mail.lock().expect("mail mutex poisoned");
                mail.save(&a.name, &a.host, a.port, &a.user, a.password.as_deref())?;
                if a.smtp_host.is_some() || a.smtp_port.is_some() || a.address.is_some() {
                    let given = a.password.as_deref().is_some_and(|p| !p.is_empty());
                    mail.set_sending(&a.name, a.smtp_host.as_deref().unwrap_or(""), a.smtp_port, a.address.as_deref().unwrap_or(""), given)?;
                }
            }
            emit_changed_and_notify(&app, &supervisor, &id);
            Ok(Value::Null)
        }
        "mail.account.signin" => {
            let a: AiAccountNameArgs = from_args(args, &id)?;
            let url = crate::capabilities::mail::sign_in(state.mail.clone(), a.name.trim())?;
            Ok(json!({ "url": url }))
        }
        "mail.account.delete" => {
            let a: AiAccountNameArgs = from_args(args, &id)?;
            state.mail.lock().expect("mail mutex poisoned").delete(&a.name)?;
            emit_changed(&app, &id);
            Ok(Value::Null)
        }
        "apikey.list" => Ok(serde_json::to_value(state.keys.lock().expect("keys mutex poisoned").list())
            .expect("keys serialize")),
        "apikey.save" => {
            let a: ApiKeyArgs = from_args(args, &id)?;
            state.keys.lock().expect("keys mutex poisoned").save(&a.name, &a.host, &a.header, a.key.as_deref())?;
            // boxes waiting for the key try again
            emit_changed_and_notify(&app, &supervisor, &id);
            Ok(Value::Null)
        }
        "apikey.delete" => {
            let a: AiAccountNameArgs = from_args(args, &id)?;
            state.keys.lock().expect("keys mutex poisoned").delete(&a.name)?;
            emit_changed(&app, &id);
            Ok(Value::Null)
        }
        "connection.save" => {
            #[derive(serde::Deserialize)]
            struct SaveArgs {
                connection: firecanvas_core::ConnectionDef,
                /// The name being edited, when it is not a new connection.
                replaces: Option<String>,
            }
            let a: SaveArgs = from_args(args, &id)?;
            ops::save_connection(&state, a.connection, a.replaces.as_deref())?;
            emit_changed(&app, &id);
            Ok(Value::Null)
        }
        "database.create" => {
            let a: ConnectionNameArgs = from_args(args, &id)?;
            ops::create_database(&state, &a.name)?;
            // boxes naming it try again
            emit_changed_and_notify(&app, &supervisor, &id);
            Ok(Value::Null)
        }
        "database.delete" => {
            let a: ConnectionNameArgs = from_args(args, &id)?;
            ops::delete_database(&state, &a.name)?;
            emit_changed(&app, &id);
            Ok(Value::Null)
        }
        "connection.delete" => {
            let a: ConnectionNameArgs = from_args(args, &id)?;
            ops::delete_connection(&state, &a.name)?;
            emit_changed(&app, &id);
            Ok(Value::Null)
        }
        "connection.test" => {
            let a: ConnectionNameArgs = from_args(args, &id)?;
            capabilities::test_connection(&state, &a.name)?;
            Ok(Value::Null)
        }
        "permission.grant" | "permission.deny" | "permission.revoke" => {
            #[derive(serde::Deserialize)]
            struct GrantArgs {
                grant: capabilities::Grant,
            }
            let a: GrantArgs = from_args(args, &id)?;
            let path = state.file_path.lock().expect("path mutex poisoned").clone();
            {
                let mut permissions = state.permissions.lock().expect("permissions mutex poisoned");
                match id.as_str() {
                    "permission.grant" => permissions.grant(a.grant, path.as_deref())?,
                    "permission.revoke" => permissions.revoke(&a.grant, path.as_deref())?,
                    _ => permissions.deny(a.grant),
                }
            }
            if id != "permission.deny" {
                // scripts start over, so a call refused in onCreate is retried
                supervisor.with(|s| {
                    if let Some(s) = s {
                        s.restart_for_document();
                    }
                });
            }
            emit_changed(&app, &id);
            Ok(Value::Null)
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
        dispatched(id);
        supervisor.with(|s| {
            if let Some(s) = s {
                if let Err(e) = s.run_instance_changed(id, Some(trigger.clone())) {
                    eprintln!("[firecanvas:script-host] property.set dispatch for {id}: {e}");
                }
            }
        });
    }
}

/// Re-run the instances whose inputs changed.
fn dispatch_slot_changes(supervisor: &ScriptSupervisor, changed: Vec<(u64, String)>) {
    supervisor.with(|s| {
        if let Some(s) = s {
            s.run_changed_inputs(changed);
        }
    });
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
        dispatched(id);
        supervisor.with(|s| {
            if let Some(s) = s {
                if let Err(e) = s.run_instance_changed(id, Some(trigger.clone())) {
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

/// Open a provider's sign-in page in the user's browser; nothing else.
#[tauri::command]
pub fn open_sign_in(url: String) -> Result<(), String> {
    let known = ["https://accounts.google.com/", "https://login.microsoftonline.com/"];
    if !known.iter().any(|k| url.starts_with(k)) {
        return Err("only a provider's sign-in page is opened".into());
    }
    open::that_detached(url).map_err(|e| format!("cannot open the browser: {e}"))
}

/// The one page "Buy me a coffee" opens (#156). No argument, so the webview
/// cannot open anything else with it.
const COFFEE_URL: &str = "https://buymeacoffee.com/alfu32";

#[tauri::command]
pub fn open_coffee_page() -> Result<(), String> {
    open::that_detached(COFFEE_URL).map_err(|e| format!("cannot open the browser: {e}"))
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

    #[test]
    fn instance_command_schemas_validate() {
        let find = |id: &str| {
            registry()
                .iter()
                .find(|c| c.id == id)
                .unwrap_or_else(|| panic!("'{id}' registered"))
                .clone()
        };

        // tree / exit: no-arg commands registered with a permissive empty
        // schema (handler ignores args).
        let cmd = find("prototype.tree");
        assert!(validate(&json!({}), &cmd.args, "args").is_ok());
        let cmd = find("prototype.edit.exit");
        assert!(validate(&json!({}), &cmd.args, "args").is_ok());

        // instance.transform: instanceId required; origin/axisU/axisV optional
        // [x, y] arrays (camelCase wire names).
        let cmd = find("instance.transform");
        assert!(validate(&json!({}), &cmd.args, "args").is_err());
        assert!(validate(&json!({ "instanceId": 3 }), &cmd.args, "args").is_ok());
        assert!(
            validate(
                &json!({ "instanceId": 3, "origin": [1.0, 2.0], "axisU": [1.0, 0.0], "axisV": [0.0, 1.0] }),
                &cmd.args,
                "args"
            )
            .is_ok()
        );
        // array length is handler-serde territory (validator checks types only)
        assert!(validate(&json!({ "instanceId": 3, "origin": "left" }), &cmd.args, "args").is_err());
        assert!(validate(&json!({ "origin": [1.0, 2.0] }), &cmd.args, "args").is_err());

        // instance.delete: instanceId required.
        let cmd = find("instance.delete");
        assert!(validate(&json!({ "instanceId": 3 }), &cmd.args, "args").is_ok());
        assert!(validate(&json!({}), &cmd.args, "args").is_err());

        // instance.add_child: childPrototypeId + x + y required; parent is
        // parentInstanceId OR prototypeId (both optional at the schema level —
        // exactly-one is the handler's job).
        let cmd = find("instance.add_child");
        assert!(
            validate(
                &json!({ "parentInstanceId": 3, "childPrototypeId": 2, "x": 1.0, "y": 2.0 }),
                &cmd.args,
                "args"
            )
            .is_ok()
        );
        assert!(
            validate(
                &json!({ "prototypeId": 1, "childPrototypeId": 2, "x": 1.0, "y": 2.0 }),
                &cmd.args,
                "args"
            )
            .is_ok()
        );
        // parent optional at the schema level (exactly-one is handler-level);
        // x/y are required regardless.
        assert!(
            validate(&json!({ "childPrototypeId": 2, "x": 1.0, "y": 2.0 }), &cmd.args, "args")
                .is_ok()
        );
        assert!(
            validate(&json!({ "parentInstanceId": 3, "childPrototypeId": 2 }), &cmd.args, "args")
                .is_err()
        );

        // prototype.edit.enter: prototypeId required.
        let cmd = find("prototype.edit.enter");
        assert!(validate(&json!({ "prototypeId": 2 }), &cmd.args, "args").is_ok());
        assert!(validate(&json!({}), &cmd.args, "args").is_err());

        // prototype.explode: instanceId required.
        let cmd = find("prototype.explode");
        assert!(validate(&json!({ "instanceId": 3 }), &cmd.args, "args").is_ok());
        assert!(validate(&json!({}), &cmd.args, "args").is_err());
    }

    #[test]
    fn selection_set_schema_validates_targets() {
        let cmd = registry()
            .iter()
            .find(|c| c.id == "selection.set")
            .unwrap_or_else(|| panic!("'selection.set' registered"))
            .clone();
        // Mixed entity + instance targets (permissive item objects).
        assert!(
            validate(
                &json!({ "targets": [ { "type": "entity", "id": 1 }, { "type": "instance", "id": 3 } ] }),
                &cmd.args,
                "args"
            )
            .is_ok()
        );
        assert!(validate(&json!({ "targets": [] }), &cmd.args, "args").is_ok());
        // (`{}` passes the minimal validator, which ignores anyOf; the typed
        // SelectionSetArgsCompat parse rejects it — see registry tests.)
        assert!(validate(&json!({ "targets": 5 }), &cmd.args, "args").is_err());
        // legacy M14 shape still validates; bad ids don't.
        assert!(validate(&json!({ "ids": [1, 2] }), &cmd.args, "args").is_ok());
        assert!(validate(&json!({ "ids": ["a"] }), &cmd.args, "args").is_err());
    }
}
