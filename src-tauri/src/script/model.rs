//! Model access backend — the Rust side of the script `model.*` API
//! (PROTOCOL.md §2.7.2, DESIGN.md §5.2, DECISIONS.md D-018).
//!
//! A `host_call { capability: "model", method, params, tick }` from the
//! script host lands here. Every op executes against the open `Document`
//! **through the ops layer** ([`crate::ops`]) so mutations are validated and
//! journalled exactly like registry commands. Two notifications fire per
//! applied mutation:
//!
//! 1. the Tauri `document-changed` event (UI) — payload carries the
//!    `origin = { worker, tick }` change-origin tag;
//! 2. the RPC `document_changed { origin }` message to the host (PROTOCOL
//!    §2.11) — supplied by the caller through the `notify` callback; the host
//!    owns all re-entrancy/suppression logic, the backend just tags+emits.
//!
//! Wire shapes per §2.7.2 (binding): `kind` is the core `EntityKind` **variant
//! name** (`"Rect" | "Ellipse" | …`), `within` is a core `Rect` serde object
//! `{ origin: {x,y}, size: {width,height} }`, `model.create` resolves to the
//! bare new `EntityId`, and `style` is the core `Style` serde shape (partial
//! merge accepted on update). One rename vs. core: `rotation_deg` is
//! projected as `rotation`.
//!
//! The re-entrancy guard (same-tick self-suppression + cascade depth cap 3)
//! is **host-side** — the backend always emits (§2.11). `model.*` is
//! deliberately NOT in the command registry (§8.1) — it is a script-bridge
//! capability.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use firecanvas_core::{EntityKind, Point, Rect, Size, Style};

use crate::ops;
use crate::script::env::HostEnv;
use crate::script::protocol::ChangeOrigin;

/// Event name emitted after a model mutation (same channel as commands).
pub const CHANGED_EVENT: &str = "document-changed";

/// Callback that forwards a `document_changed { origin }` RPC message to the
/// script host (wired by the supervisor). One call per applied mutation.
pub type NotifyHost<'a> = &'a mut dyn FnMut(&ChangeOrigin);

/// The script-visible projection of a core `Entity` (DESIGN §5.2, §2.7.2).
/// Field shapes match core serde exactly; `rotation_deg` → `rotation`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EntityView {
    pub id: u64,
    /// Core `EntityKind` variant name (`"Rect" | … | "Scripted"`).
    pub kind: String,
    /// Core `Point` serde: `{ x, y }`.
    pub anchor: Point,
    /// Core `Size` serde: `{ width, height }`.
    pub size: Size,
    /// Core `rotation_deg`, renamed per §2.7.2.
    pub rotation: f32,
    /// Core `Style` serde (fill/stroke/stroke_width/opacity/fonts/text_color).
    pub style: Style,
    /// Per-kind JSON payload (`null` when absent).
    pub data: Value,
}

impl EntityView {
    pub fn from_entity(e: &firecanvas_core::Entity) -> Self {
        Self {
            id: e.id,
            kind: entity_kind_variant_name(e.kind),
            anchor: e.anchor,
            size: e.size,
            rotation: e.rotation_deg,
            style: e.style.clone(),
            data: e.data.clone(),
        }
    }
}

/// The core `EntityKind` variant name (its serde serialization).
pub fn entity_kind_variant_name(kind: EntityKind) -> String {
    serde_json::to_value(kind)
        .ok()
        .and_then(|v| v.as_str().map(str::to_string))
        .unwrap_or_else(|| format!("{kind:?}"))
}

/// Parse a wire kind (variant name, case-sensitive per §2.7.2).
fn parse_variant_kind(kind: &str) -> Result<EntityKind, String> {
    serde_json::from_value::<EntityKind>(json!(kind))
        .map_err(|_| format!("unsupported entity kind: '{kind}' (expected the EntityKind variant name, e.g. \"Rect\")"))
}

/// Wire shape of `model.query`'s filter — the subset DESIGN §5.2 allows.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct ModelQuery {
    /// Restrict to one entity kind (variant name, e.g. `"Rect"`).
    pub kind: Option<String>,
    /// World-space rect filter — core `Rect` serde
    /// `{ origin: {x,y}, size: {width,height} }` (intersect test).
    pub within: Option<Rect>,
    /// Entities whose bounds contain this world point.
    pub contains: Option<[f32; 2]>,
    /// Max results (default: no limit).
    pub limit: Option<u64>,
}

/// Execute one `model` op (PROTOCOL §2.7.2). `method` is the op name,
/// `params` the typed arguments. Returns the JSON value sent back to the
/// script as `host_call_result.result`, or an error string (→ `ok: false`).
pub fn execute(
    method: &str,
    params: &Value,
    origin: &ChangeOrigin,
    env: &dyn HostEnv,
    notify: NotifyHost<'_>,
) -> Result<Value, String> {
    match method {
        "get" => op_get(params, env),
        "query" => op_query(params, env),
        "selection" => op_selection(env),
        "update" => op_update(params, origin, env, notify),
        "create" => op_create(params, origin, env, notify),
        "delete" => op_delete(params, origin, env, notify),
        "set_hotspot" => op_set_hotspot(params, origin, env, notify),
        other => Err(format!("unknown model op: '{other}'")),
    }
}

// ------------------------------------------------------------------ reads

fn op_get(params: &Value, env: &dyn HostEnv) -> Result<Value, String> {
    let args: ModelIdArgs = parse(params)?;
    let mut found: Option<EntityView> = None;
    env.with_app_state(&mut |state| {
        if let Some(e) = state.doc.lock().expect("document mutex poisoned").get(args.id) {
            found = Some(EntityView::from_entity(e));
        }
    });
    Ok(match found {
        Some(v) => serde_json::to_value(v).expect("EntityView serializes"),
        None => Value::Null,
    })
}

fn op_query(params: &Value, env: &dyn HostEnv) -> Result<Value, String> {
    let q: ModelQuery = parse(params)?;
    let kind_filter: Option<EntityKind> = match &q.kind {
        Some(k) => Some(parse_variant_kind(k)?),
        None => None,
    };
    let within: Option<Rect> = q.within;
    let contains: Option<[f32; 2]> = q.contains;

    let mut out: Vec<EntityView> = Vec::new();
    env.with_app_state(&mut |state| {
        let doc = state.doc.lock().expect("document mutex poisoned");
        for e in &doc.entities {
            if let Some(k) = kind_filter {
                if e.kind != k {
                    continue;
                }
            }
            let bounds = e.bounds();
            if let Some(r) = within {
                if !r.intersects(&bounds) {
                    continue;
                }
            }
            if let Some(p) = contains {
                if !bounds.contains(Point::new(p[0], p[1])) {
                    continue;
                }
            }
            out.push(EntityView::from_entity(e));
            if let Some(limit) = q.limit {
                if out.len() as u64 >= limit {
                    break;
                }
            }
        }
    });
    Ok(serde_json::to_value(out).expect("EntityView[] serializes"))
}

fn op_selection(env: &dyn HostEnv) -> Result<Value, String> {
    // §2.7.2 binding kept: model.selection returns the selected **entity ids**
    // (instance placements are not entities — M16; a placement-aware script
    // API is a protocol-lane question, noted in the M16.2 report).
    let mut ids: Vec<u64> = Vec::new();
    env.with_app_state(&mut |state| {
        ids = state
            .selection
            .lock()
            .expect("selection mutex poisoned")
            .iter()
            .filter_map(|t| match t {
                firecanvas_core::SelectionTarget::Entity { id } => Some(*id),
                _ => None,
            })
            .collect();
    });
    Ok(json!(ids))
}

// -------------------------------------------------------------- mutations
//
// Every applied mutation notifies twice (§2.7.2/§2.11): the Tauri
// `document-changed` event with the origin payload (UI re-fetches the
// snapshot) and the RPC `document_changed { origin }` to the host (re-dispatch
// under the host's re-entrancy guard). Reads never notify.

fn op_update(
    params: &Value,
    origin: &ChangeOrigin,
    env: &dyn HostEnv,
    notify: NotifyHost<'_>,
) -> Result<Value, String> {
    let args: ModelUpdateArgs = parse(params)?;
    let mut result: Result<(), String> = Ok(());
    env.with_app_state(&mut |state| {
        result = ops::apply_model_patch(state, args.id, &args.patch);
    });
    if result.is_err() {
        return result.map(|_| Value::Null);
    }
    notify_mutation("model.update", origin, env, notify);
    Ok(Value::Null)
}

fn op_create(
    params: &Value,
    origin: &ChangeOrigin,
    env: &dyn HostEnv,
    notify: NotifyHost<'_>,
) -> Result<Value, String> {
    let args: ModelCreateArgs = parse(params)?;
    let style: Option<Style> = match &args.style {
        Some(v) => Some(
            serde_json::from_value::<Style>(v.clone())
                .map_err(|e| format!("model.create: invalid style: {e}"))?,
        ),
        None => None,
    };
    let mut result: Result<u64, String> = Ok(0);
    env.with_app_state(&mut |state| {
        result = ops::create_entity_full(
            state,
            &args.kind,
            args.anchor,
            Size::new(
                args.size.as_ref().map(|s| s.width).unwrap_or(100.0).max(1.0),
                args.size.as_ref().map(|s| s.height).unwrap_or(100.0).max(1.0),
            ),
            style.clone(),
            args.data.clone().unwrap_or(Value::Null),
            // §2.7.2: scripts must not create Scripted entities *with source* —
            // classes are placed through run_script by the backend.
            None,
        );
    });
    let id = result?;
    notify_mutation("model.create", origin, env, notify);
    Ok(json!(id))
}

fn op_delete(
    params: &Value,
    origin: &ChangeOrigin,
    env: &dyn HostEnv,
    notify: NotifyHost<'_>,
) -> Result<Value, String> {
    let args: ModelIdArgs = parse(params)?;
    let mut result: Result<(), String> = Ok(());
    env.with_app_state(&mut |state| {
        match ops::delete_entity(state, args.id) {
            Ok(true) => result = Ok(()),
            Ok(false) => result = Err(format!("model.delete: no entity with id {}", args.id)),
            Err(e) => result = Err(e),
        }
    });
    result?;
    notify_mutation("model.delete", origin, env, notify);
    Ok(Value::Null)
}

/// Emit both notifications for one applied mutation.
fn notify_mutation(reason: &str, origin: &ChangeOrigin, env: &dyn HostEnv, notify: NotifyHost<'_>) {
    env.with_app_state(&mut |state| state.history.lock().expect("history mutex poisoned").touch());
    env.emit(
        CHANGED_EVENT,
        json!({ "reason": reason, "origin": origin }),
    );
    notify(origin);
}

/// `model.set_hotspot` (DESIGN §5.3 / PROTOCOL §2.12): script-initiated move
/// of an instance-mode hotspot's current point on a **target placement** —
/// wire `params = { id, key, current: [x, y] }` (tuple = the core
/// `hotspot_values` serde shape), result `null`. `id` addresses an
/// `InstanceId` (M16 — was an entity id). Delegates to the ops layer
/// ([`crate::prototypes::hotspot_set`], instance path), so the same
/// validation applies: `id` must be a placement whose prototype declares
/// `key` with `HotspotMode::Instance`.
///
/// The changed-trigger re-dispatch (`args.changed = { hotspot: key }`) for a
/// *cross-entity* move is issued by the supervisor after the host_call
/// replies (see `execute_host_call`) — a script moving **its own** hotspot
/// already knows and gets no re-dispatch (same-tick self-echo is suppressed
/// host-side anyway).
fn op_set_hotspot(
    params: &Value,
    origin: &ChangeOrigin,
    env: &dyn HostEnv,
    notify: NotifyHost<'_>,
) -> Result<Value, String> {
    let args: ModelSetHotspotArgs = parse(params)?;
    let mut result: Result<(), String> = Ok(());
    env.with_app_state(&mut |state| {
        result = crate::prototypes::hotspot_set(
            state,
            Some(args.id),
            None,
            &args.key,
            args.current,
        )
        .map(|_| ());
    });
    result?;
    notify_mutation("model.set_hotspot", origin, env, notify);
    Ok(Value::Null)
}

// ------------------------------------------------------------------ args

fn parse<T: serde::de::DeserializeOwned>(params: &Value) -> Result<T, String> {
    serde_json::from_value(params.clone())
        .map_err(|e| format!("model op params invalid: {e}"))
}

#[derive(Debug, Deserialize)]
struct ModelIdArgs {
    id: u64,
}

#[derive(Debug, Deserialize)]
struct ModelUpdateArgs {
    id: u64,
    /// §2.7.2: `params = { id, patch }` — the patch is a nested object.
    patch: ops::ModelPatch,
}

#[derive(Debug, Deserialize)]
struct ModelCreateArgs {
    /// EntityKind variant name (`"Rect"`, …) per §2.7.2.
    kind: String,
    /// Core `Point` serde `{ x, y }` (DESIGN §5.2 shows `anchor` as a point).
    anchor: Point,
    /// Core `Size` serde `{ width, height }`; default 100 × 100.
    size: Option<Size>,
    /// Full-or-partial core `Style` (serde-defaulted fields fill in).
    style: Option<Value>,
    /// Per-kind payload.
    data: Option<Value>,
}

/// Wire args of `model.set_hotspot` (PROTOCOL §2.7.2 / §2.12). `pub` — the
/// supervisor re-parses them after a successful call to build the
/// changed-trigger re-dispatch.
#[derive(Debug, Clone, Deserialize)]
pub struct ModelSetHotspotArgs {
    /// Target prototype placement (`InstanceId` — M16).
    pub id: u64,
    /// Hotspot key declared by the placement's prototype (`mode: Instance`).
    pub key: String,
    /// New current point — `[f32; 2]` tuple, the core
    /// `hotspot_values: HashMap<String, [f32; 2]>` serde shape.
    pub current: [f32; 2],
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::script::env::test_env::TestEnv;
    use serde_json::json;
    use std::sync::Mutex;

    fn origin() -> ChangeOrigin {
        ChangeOrigin { worker: "entity-42".into(), tick: 17 }
    }

    /// Records notifications as (worker, tick) pairs.
    struct Notifier(Mutex<Vec<(String, u64)>>);
    impl Notifier {
        fn new() -> Self {
            Self(Mutex::new(Vec::new()))
        }
        fn as_fn(&self) -> impl FnMut(&ChangeOrigin) + '_ {
            |o: &ChangeOrigin| self.0.lock().unwrap().push((o.worker.clone(), o.tick))
        }
        fn calls(&self) -> Vec<(String, u64)> {
            self.0.lock().unwrap().clone()
        }
    }

    fn seed_rect(env: &TestEnv, id: u64, x: f32, y: f32, w: f32, h: f32) {
        // Document::add allocates ids itself — pin the id via next_id so the
        // tests can address entities by the ids they asked for.
        let mut e = firecanvas_core::Entity::new(
            0,
            EntityKind::Rect,
            Point::new(x, y),
            Size::new(w, h),
        );
        e.data = json!({ "tag": id });
        let mut doc = env.state.doc.lock().unwrap();
        doc.next_id = id;
        let assigned = doc.add(e);
        assert_eq!(assigned, id);
    }

    #[test]
    fn get_returns_view_or_null() {
        let env = TestEnv::new();
        seed_rect(&env, 5, 10.0, 20.0, 100.0, 50.0);
        let n = Notifier::new();

        let v = execute("get", &json!({ "id": 5 }), &origin(), &env, &mut n.as_fn()).unwrap();
        // §2.7.2 example shape: variant-name kind, core serde points/sizes.
        assert_eq!(v["id"], 5);
        assert_eq!(v["kind"], "Rect");
        assert_eq!(v["anchor"], json!({ "x": 10.0, "y": 20.0 }));
        assert_eq!(v["size"], json!({ "width": 100.0, "height": 50.0 }));
        assert_eq!(v["rotation"], 0.0);
        assert_eq!(v["style"]["stroke_width"], 2.0);
        assert_eq!(v["data"]["tag"], 5);

        let v = execute("get", &json!({ "id": 999 }), &origin(), &env, &mut n.as_fn()).unwrap();
        assert_eq!(v, Value::Null);
        // Reads never emit document_changed.
        assert!(n.calls().is_empty());
        assert!(env.events().is_empty());
    }

    #[test]
    fn query_filters_by_kind_rect_and_contains() {
        let env = TestEnv::new();
        seed_rect(&env, 1, 0.0, 0.0, 100.0, 100.0);
        seed_rect(&env, 2, 500.0, 500.0, 100.0, 100.0);
        let mut e = firecanvas_core::Entity::new(
            3,
            EntityKind::Ellipse,
            Point::new(10.0, 10.0),
            Size::new(20.0, 20.0),
        );
        e.data = json!({});
        env.state.doc.lock().unwrap().add(e);
        let n = Notifier::new();

        // `within` uses the core Rect serde shape (§2.7.2).
        let v = execute(
            "query",
            &json!({ "within": { "origin": { "x": 0, "y": 0 },
                                 "size": { "width": 200, "height": 200 } } }),
            &origin(),
            &env,
            &mut n.as_fn(),
        )
        .unwrap();
        let ids: Vec<u64> = v.as_array().unwrap().iter().map(|e| e["id"].as_u64().unwrap()).collect();
        assert_eq!(ids, vec![1, 3]);

        // `kind` uses the EntityKind variant name (§2.7.2 example).
        let v = execute("query", &json!({ "kind": "Rect" }), &origin(), &env, &mut n.as_fn()).unwrap();
        assert_eq!(v.as_array().unwrap().len(), 2);

        // contains
        let v = execute(
            "query",
            &json!({ "contains": [15.0, 15.0] }),
            &origin(),
            &env,
            &mut n.as_fn(),
        )
        .unwrap();
        let ids: Vec<u64> = v.as_array().unwrap().iter().map(|e| e["id"].as_u64().unwrap()).collect();
        assert_eq!(ids, vec![1, 3]);

        // limit
        let v = execute("query", &json!({ "limit": 1 }), &origin(), &env, &mut n.as_fn()).unwrap();
        assert_eq!(v.as_array().unwrap().len(), 1);

        // unknown / lowercase kind is a clear error (variant names are binding)
        assert!(execute("query", &json!({ "kind": "Nope" }), &origin(), &env, &mut n.as_fn()).is_err());
    }

    #[test]
    fn selection_returns_current_selection() {
        let env = TestEnv::new();
        seed_rect(&env, 1, 0.0, 0.0, 10.0, 10.0);
        seed_rect(&env, 2, 0.0, 0.0, 10.0, 10.0);
        ops::set_selection(
            &env.state,
            vec![2, 1].into_iter().map(|id| firecanvas_core::SelectionTarget::Entity { id }).collect(),
        );
        let n = Notifier::new();

        let v = execute("selection", &json!({}), &origin(), &env, &mut n.as_fn()).unwrap();
        assert_eq!(v, json!([2, 1]));
        assert!(n.calls().is_empty());
    }

    #[test]
    fn update_patches_geometry_style_and_data_and_emits_origin() {
        let env = TestEnv::new();
        seed_rect(&env, 5, 10.0, 20.0, 100.0, 50.0);
        let n = Notifier::new();

        let patch = json!({
            "anchor": { "x": 0.0, "y": 0.0 },
            "size": { "width": 42.0, "height": 24.0 },
            "rotation": 90.0,
            "style": { "fill": [255, 0, 0, 255], "stroke_width": 4.0 },
            "data": { "note": "patched" }
        });
        let v = execute(
            "update",
            &json!({ "id": 5, "patch": patch }),
            &origin(),
            &env,
            &mut n.as_fn(),
        )
        .unwrap();
        assert_eq!(v, Value::Null);

        let doc = env.state.doc.lock().unwrap();
        let e = doc.get(5).unwrap();
        assert_eq!(e.anchor, Point::new(0.0, 0.0));
        assert_eq!(e.size, Size::new(42.0, 24.0));
        assert_eq!(e.rotation_deg, 90.0);
        assert_eq!(e.style.fill, Some([255, 0, 0, 255]));
        assert_eq!(e.style.stroke_width, 4.0);
        // untouched style fields survive the partial merge
        assert_eq!(e.style.opacity, 1.0);
        assert_eq!(e.data, json!({ "note": "patched" }));
        drop(doc);

        // exactly one Tauri event + one host notification, origin-tagged
        let events = env.events();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].0, "document-changed");
        assert_eq!(events[0].1["origin"], json!({ "worker": "entity-42", "tick": 17 }));
        assert_eq!(n.calls(), vec![("entity-42".to_string(), 17)]);
    }

    #[test]
    fn update_never_changes_kind_and_rejects_unknown_ids() {
        let env = TestEnv::new();
        seed_rect(&env, 5, 0.0, 0.0, 10.0, 10.0);
        let n = Notifier::new();

        // "kind" in the patch is ignored (DESIGN §5.2: never kind).
        execute(
            "update",
            &json!({ "id": 5, "patch": { "kind": "Ellipse", "anchor": { "x": 1.0, "y": 1.0 } } }),
            &origin(),
            &env,
            &mut n.as_fn(),
        )
        .unwrap();
        assert_eq!(env.state.doc.lock().unwrap().get(5).unwrap().kind, EntityKind::Rect);
        assert_eq!(n.calls().len(), 1); // the successful update notified once

        assert!(execute(
            "update",
            &json!({ "id": 999, "patch": { "anchor": { "x": 0.0, "y": 0.0 } } }),
            &origin(),
            &env,
            &mut n.as_fn(),
        )
        .is_err());
        assert_eq!(n.calls().len(), 1); // failed mutation → no event
    }

    #[test]
    fn create_returns_bare_entity_id_and_emits_origin() {
        let env = TestEnv::new();
        let n = Notifier::new();
        let v = execute(
            "create",
            &json!({
                "kind": "Rect",
                "anchor": { "x": 30.0, "y": 40.0 },
                "size": { "width": 80.0, "height": 60.0 },
                "style": { "fill": [0, 128, 255, 255] }
            }),
            &origin(),
            &env,
            &mut n.as_fn(),
        )
        .unwrap();
        // §2.7.2: result is the EntityId (bare JSON number).
        assert!(v.is_u64(), "model.create must return the bare entity id, got {v}");
        let id = v.as_u64().unwrap();

        let doc = env.state.doc.lock().unwrap();
        let e = doc.get(id).unwrap();
        assert_eq!(e.kind, EntityKind::Rect);
        assert_eq!(e.anchor, Point::new(30.0, 40.0));
        assert_eq!(e.size, Size::new(80.0, 60.0));
        assert_eq!(e.style.fill, Some([0, 128, 255, 255]));
        drop(doc);

        let events = env.events();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].1["origin"]["worker"], "entity-42");
        assert_eq!(n.calls(), vec![("entity-42".to_string(), 17)]);
    }

    #[test]
    fn create_supports_kinds_but_never_scripted_with_source() {
        let env = TestEnv::new();
        let n = Notifier::new();
        for kind in ["Rect", "Ellipse", "Line", "Ink", "Text", "Image", "Table", "Screenshot", "Scripted", "Path"] {
            let v = execute(
                "create",
                &json!({ "kind": kind, "anchor": { "x": 0.0, "y": 0.0 } }),
                &origin(),
                &env,
                &mut n.as_fn(),
            )
            .unwrap_or_else(|e| panic!("{kind}: {e}"));
            assert!(v.is_u64());
        }
        let doc = env.state.doc.lock().unwrap();
        assert_eq!(doc.entities.len(), 10);
        assert_eq!(doc.entities[8].kind, EntityKind::Scripted);
        // Scripted entities created via model.create carry NO source (§2.7.2).
        assert!(doc.entities[8].script.is_none());
    }

    #[test]
    fn delete_removes_and_emits_origin() {
        let env = TestEnv::new();
        seed_rect(&env, 5, 0.0, 0.0, 10.0, 10.0);
        ops::set_selection(&env.state, vec![firecanvas_core::SelectionTarget::Entity { id: 5 }]);
        let n = Notifier::new();

        let v = execute("delete", &json!({ "id": 5 }), &origin(), &env, &mut n.as_fn()).unwrap();
        assert_eq!(v, Value::Null);
        assert!(env.state.doc.lock().unwrap().get(5).is_none());
        // selection is pruned by the ops layer
        assert!(env.state.selection.lock().unwrap().is_empty());

        let events = env.events();
        assert_eq!(events[0].1["origin"]["tick"], 17);
        assert_eq!(n.calls(), vec![("entity-42".to_string(), 17)]);

        // deleting a missing id errors and emits nothing
        assert!(execute("delete", &json!({ "id": 5 }), &origin(), &env, &mut n.as_fn()).is_err());
        assert_eq!(n.calls().len(), 1);
    }

    #[test]
    fn unknown_op_and_bad_params_error_clearly() {
        let env = TestEnv::new();
        let n = Notifier::new();
        let err = execute("dance", &json!({}), &origin(), &env, &mut n.as_fn()).unwrap_err();
        assert!(err.contains("unknown model op"));
        assert!(execute("get", &json!({ "id": "not-a-number" }), &origin(), &env, &mut n.as_fn()).is_err());
        // External origin (user edits) also works — tick 0.
        let ext = ChangeOrigin { worker: "external".into(), tick: 0 };
        seed_rect(&env, 5, 0.0, 0.0, 10.0, 10.0);
        execute("delete", &json!({ "id": 5 }), &ext, &env, &mut n.as_fn()).unwrap();
        assert_eq!(n.calls(), vec![("external".to_string(), 0)]);
    }

    // ------------------------------------------------------- set_hotspot (M14)

    /// Prototype + one root instance with an Instance-mode hotspot `pointer`
    /// (reference [5, 0]) and a Prototype-mode hotspot `shared`.
    fn seed_prototype_instance(env: &TestEnv) -> (u64, u64) {
        use firecanvas_core::{HotspotDef, HotspotMode, Prototype};
        let mut doc = env.state.doc.lock().unwrap();
        let proto = Prototype {
            id: 0,
            name: "gauge".into(),
            source: "class Gauge {}".into(),
            drawing: vec![],
            properties: vec![],
            hotspots: vec![
                HotspotDef {
                    key: "pointer".into(),
                    label: "Pointer".into(),
                    reference: [5.0, 0.0],
                    mode: HotspotMode::Instance,
                    ..Default::default()
                },
                HotspotDef {
                    key: "shared".into(),
                    label: "Shared".into(),
                    reference: [1.0, 1.0],
                    mode: HotspotMode::Prototype,
                    ..Default::default()
                },
            ],
            children: Vec::new(),
            ..Default::default()
        };
        let proto_id = doc.add_prototype(proto);
        let inst = doc.add_root_instance(proto_id, [0.0, 0.0]);
        (proto_id, inst)
    }

    #[test]
    fn set_hotspot_writes_instance_current_and_notifies() {
        let env = TestEnv::new();
        let (_, inst) = seed_prototype_instance(&env);
        let n = Notifier::new();

        let v = execute(
            "set_hotspot",
            &json!({ "id": inst, "key": "pointer", "current": [7.0, 3.0] }),
            &origin(),
            &env,
            &mut n.as_fn(),
        )
        .unwrap();
        assert_eq!(v, Value::Null);
        let doc = env.state.doc.lock().unwrap();
        assert_eq!(
            doc.find_instance(inst).unwrap().hotspot_values.get("pointer"),
            Some(&[7.0f32, 3.0])
        );
        assert_eq!(n.calls(), vec![("entity-42".to_string(), 17)]);
    }

    #[test]
    fn set_hotspot_moves_shared_points_and_rejects_unknown_key_and_missing_entity() {
        let env = TestEnv::new();
        let (_, inst) = seed_prototype_instance(&env);
        let n = Notifier::new();

        // Prototype-mode hotspot: the shared point moves.
        execute(
            "set_hotspot",
            &json!({ "id": inst, "key": "shared", "current": [2.0, 2.0] }),
            &origin(),
            &env,
            &mut n.as_fn(),
        )
        .unwrap();
        // Unknown hotspot key.
        assert!(execute(
            "set_hotspot",
            &json!({ "id": inst, "key": "nope", "current": [2.0, 2.0] }),
            &origin(),
            &env,
            &mut n.as_fn()
        )
        .is_err());
        // Missing entity.
        assert!(execute(
            "set_hotspot",
            &json!({ "id": 999, "key": "pointer", "current": [2.0, 2.0] }),
            &origin(),
            &env,
            &mut n.as_fn()
        )
        .is_err());
        // Only the shared move was applied and notified; no instance value.
        let doc = env.state.doc.lock().unwrap();
        assert!(doc.find_instance(inst).unwrap().hotspot_values.is_empty());
        assert_eq!(n.calls().len(), 1);
    }

    #[test]
    fn set_hotspot_rejects_non_instance_entities() {
        let env = TestEnv::new();
        seed_rect(&env, 9, 0.0, 0.0, 10.0, 10.0);
        let n = Notifier::new();
        let err = execute(
            "set_hotspot",
            &json!({ "id": 9, "key": "pointer", "current": [2.0, 2.0] }),
            &origin(),
            &env,
            &mut n.as_fn(),
        )
        .unwrap_err();
        // A plain rect is not a placement — addressed by instance id.
        assert!(err.contains("no instance with id"), "{err}");
        assert!(n.calls().is_empty());
    }
}
