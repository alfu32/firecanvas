//! The scripted interface of objects (DESIGN §5.5, D-028): applying what a
//! script declared to its prototype, carrying slot values along links, and
//! the ops behind the link / slot / construction commands.

use std::collections::{BTreeSet, HashMap};

use firecanvas_core::{
    Document, HotspotDef, HotspotMode, InstanceId, PrototypeId, PrototypeProperty,
    PropertyScope, SlotDef, SlotDirection, SlotRef,
};
use serde_json::{Map, Value};

use super::{all_nodes, all_placements_of, prune_instance_leftovers};
use crate::script::protocol::{Declaration, DeclarationsMsg};
use crate::state::{AppState, InstanceSlots, SlotState};

/// Keep a value the user edited; otherwise follow the script's default.
fn merged_default(
    current: &Value,
    last_declared: Option<&Value>,
    declared: &Value,
    compatible: bool,
) -> Value {
    let edited = last_declared != Some(current);
    if edited && compatible {
        current.clone()
    } else {
        declared.clone()
    }
}

fn same_shape(a: &Value, b: &Value) -> bool {
    b.is_null() || std::mem::discriminant(a) == std::mem::discriminant(b)
}

/// Apply a script's declarations to the prototype of the instance that ran
/// it. Declared entries follow the script; hand-added ones are kept. Returns
/// whether the document changed.
pub fn apply_declarations(state: &AppState, msg: &DeclarationsMsg) -> bool {
    let Ok(instance) = msg.script_id.parse::<InstanceId>() else { return false };
    let mut doc = state.doc.lock().expect("document mutex poisoned");
    // A plain scripted entity shares the id namespace and has no prototype.
    if doc.get(instance).is_some_and(|e| e.script.is_some()) {
        return false;
    }
    let Some(owner) = doc.find_instance(instance).map(|n| n.prototype) else { return false };
    let Some(before) = doc.prototype(owner).cloned() else { return false };

    let mut next = before.clone();
    let mut properties: Vec<PrototypeProperty> = Vec::new();
    let mut hotspots: Vec<HotspotDef> = Vec::new();
    let mut slots: Vec<SlotDef> = Vec::new();
    for decl in &msg.declarations {
        match decl {
            Declaration::Property { key, label, scope, kind, default, reference, extensions } => {
                let mut p = PrototypeProperty {
                    key: key.clone(),
                    label: label.clone(),
                    kind: kind.clone(),
                    reference: reference.clone(),
                    extensions: extensions.clone(),
                    default: default.clone(),
                    scope: *scope,
                    declared: true,
                    script_default: Some(default.clone()),
                };
                if let Some(old) = before.property(key) {
                    let compatible = p.validate_value(&old.default).is_ok();
                    p.default = merged_default(&old.default, old.script_default.as_ref(), default, compatible);
                }
                properties.push(p);
            }
            Declaration::Hotspot { key, label, scope, position, shape, color, operation, anchor } => {
                let old = before.hotspot(key);
                let mode = match scope {
                    PropertyScope::Instance => HotspotMode::Instance,
                    PropertyScope::Prototype => HotspotMode::Prototype,
                };
                hotspots.push(HotspotDef {
                    key: key.clone(),
                    label: label.clone(),
                    reference: *position,
                    mode,
                    operation: *operation,
                    shape: *shape,
                    color: *color,
                    attached: old.map(|h| h.attached.clone()).unwrap_or_default(),
                    current: old.filter(|_| mode == HotspotMode::Prototype).and_then(|h| h.current),
                    declared: true,
                    anchor: *anchor,
                });
            }
            Declaration::Slot { key, label, scope, direction, default, each, level } => {
                let mut s = SlotDef {
                    key: key.clone(),
                    label: label.clone(),
                    direction: *direction,
                    scope: *scope,
                    default: default.clone(),
                    declared: true,
                    script_default: Some(default.clone()),
                    each: each.clone(),
                    level: *level,
                };
                if let Some(old) = before.slot(key, *direction) {
                    let compatible = same_shape(&old.default, default);
                    s.default = merged_default(&old.default, old.script_default.as_ref(), default, compatible);
                }
                slots.push(s);
            }
        }
    }
    // Hand-added entries survive unless the script now declares the same key.
    properties.extend(
        before.properties.iter().filter(|p| !p.declared && !properties.iter().any(|n| n.key == p.key)).cloned().collect::<Vec<_>>(),
    );
    hotspots.extend(
        before.hotspots.iter().filter(|h| !h.declared && !hotspots.iter().any(|n| n.key == h.key)).cloned().collect::<Vec<_>>(),
    );
    slots.extend(
        before
            .slots
            .iter()
            .filter(|s| !s.declared && !slots.iter().any(|n| n.key == s.key && n.direction == s.direction))
            .cloned()
            .collect::<Vec<_>>(),
    );
    next.properties = properties;
    next.hotspots = hotspots;
    next.slots = slots;
    next.construction = msg.construction.clone();
    next.snapshot = msg.snapshot;
    next.volatile = msg.volatile;
    if next == before {
        return false;
    }
    *doc.prototype_mut(owner).expect("looked up above") = next;
    drop_invalid_values(&mut doc, owner);
    prune_instance_leftovers(&mut doc, owner);
    doc.prune_links();
    true
}

/// Remove instance values that no longer fit their property's kind or scope.
fn drop_invalid_values(doc: &mut Document, prototype: PrototypeId) {
    let Some(definition) = doc.prototype(prototype).cloned() else { return };
    for id in all_nodes(doc) {
        let Some(node) = doc.find_instance_mut(id) else { continue };
        if node.prototype != prototype {
            continue;
        }
        node.property_values.retain(|key, value| {
            definition.property(key).is_some_and(|p| {
                p.scope == PropertyScope::Instance && p.validate_value(value).is_ok()
            })
        });
        node.slot_values.retain(|key, _| {
            definition
                .slot(key, SlotDirection::Input)
                .is_some_and(|s| s.scope == PropertyScope::Instance)
        });
    }
}

type InputSnapshot = Vec<(InstanceId, Map<String, Value>)>;

fn all_inputs(doc: &Document, slots: &SlotState) -> InputSnapshot {
    all_nodes(doc)
        .into_iter()
        .map(|id| (id, doc.resolved_inputs(id, &slots.outputs)))
        .collect()
}

/// `(instance, slot)` pairs whose input value differs between two snapshots.
fn changed_inputs(before: &InputSnapshot, after: &InputSnapshot) -> Vec<(InstanceId, String)> {
    let mut out = Vec::new();
    for (id, inputs) in after {
        let old = before.iter().find(|(i, _)| i == id).map(|(_, m)| m);
        for (key, value) in inputs {
            if old.and_then(|m| m.get(key)) != Some(value) {
                out.push((*id, key.clone()));
            }
        }
    }
    out
}

/// Run a document edit and report which inputs it changed.
pub(super) fn tracking_inputs<T>(
    state: &AppState,
    edit: impl FnOnce(&mut Document, &mut SlotState) -> Result<T, String>,
) -> Result<(T, Vec<(InstanceId, String)>), String> {
    let mut doc = state.doc.lock().expect("document mutex poisoned");
    let mut slots = state.slots.lock().expect("slots mutex poisoned");
    let before = all_inputs(&doc, &slots);
    let value = edit(&mut doc, &mut slots)?;
    let after = all_inputs(&doc, &slots);
    Ok((value, changed_inputs(&before, &after)))
}

/// Store the outputs a script reported; returns the inputs that now differ.
pub fn apply_outputs(
    state: &AppState,
    script_id: &str,
    values: &Map<String, Value>,
) -> Vec<(InstanceId, String)> {
    let Ok(instance) = script_id.parse::<InstanceId>() else { return Vec::new() };
    tracking_inputs(state, |doc, slots| {
        let Some(proto) = doc.find_instance(instance).and_then(|n| doc.prototype(n.prototype)) else {
            return Ok(());
        };
        for (key, value) in values {
            let Some(slot) = proto.slot(key, SlotDirection::Output) else { continue };
            // nothing yet from a box that cannot work does not wipe its kept result
            if super::cache::holds(doc, slots, instance, key, value) {
                slots.held.insert((instance, key.clone()), value.clone());
                continue;
            }
            slots.held.remove(&(instance, key.clone()));
            if !super::cache::empty(value) {
                slots.fresh.insert((instance, key.clone()));
            }
            let reported = slots.reported.entry(instance).or_default();
            if reported.get(key) == Some(value) {
                continue; // not a change made by this script
            }
            reported.insert(key.clone(), value.clone());
            let holders = match slot.scope {
                PropertyScope::Instance => vec![instance],
                PropertyScope::Prototype => all_placements_of(doc, proto.id),
            };
            for holder in holders {
                slots.outputs.entry(holder).or_default().insert(key.clone(), value.clone());
            }
        }
        Ok(())
    })
    .map(|(_, changed)| changed)
    .unwrap_or_default()
}

/// The values a dispatch hands to a script: its inputs, and the shared
/// outputs it must see (recorded as already known to it).
pub fn dispatch_slots(state: &AppState, doc: &Document, id: InstanceId) -> (Option<Value>, Option<Value>) {
    let Some(proto) = doc.find_instance(id).and_then(|n| doc.prototype(n.prototype)) else {
        return (None, None);
    };
    if proto.slots.is_empty() {
        return (None, None);
    }
    let mut slots = state.slots.lock().expect("slots mutex poisoned");
    let inputs = doc.resolved_inputs(id, &slots.outputs);
    let mut shared = Map::new();
    for slot in &proto.slots {
        if slot.direction != SlotDirection::Output || slot.scope != PropertyScope::Prototype {
            continue;
        }
        if let Some(v) = slots.outputs.get(&id).and_then(|m| m.get(&slot.key)).cloned() {
            slots.reported.entry(id).or_default().insert(slot.key.clone(), v.clone());
            shared.insert(slot.key.clone(), v);
        }
    }
    (
        Some(Value::Object(inputs)),
        (!shared.is_empty()).then_some(Value::Object(shared)),
    )
}

/// Every instance's slot values (the document snapshot's `slot_values`).
pub fn snapshot_slots(state: &AppState, doc: &Document) -> HashMap<InstanceId, InstanceSlots> {
    let slots = state.slots.lock().expect("slots mutex poisoned");
    all_nodes(doc)
        .into_iter()
        .filter(|id| {
            doc.find_instance(*id)
                .and_then(|n| doc.prototype(n.prototype))
                .is_some_and(|p| !p.slots.is_empty())
        })
        .map(|id| {
            let values = InstanceSlots {
                inputs: doc.resolved_inputs(id, &slots.outputs),
                outputs: doc.resolved_outputs(id, &slots.outputs),
            };
            (id, values)
        })
        .collect()
}

/// `link.create`.
pub fn link_create(
    state: &AppState,
    from: SlotRef,
    to: SlotRef,
) -> Result<(u64, Vec<(InstanceId, String)>), String> {
    tracking_inputs(state, |doc, _| doc.connect(from, to))
}

/// `link.delete`.
pub fn link_delete(state: &AppState, id: u64) -> Result<Vec<(InstanceId, String)>, String> {
    tracking_inputs(state, |doc, _| {
        if doc.disconnect(id) {
            Ok(())
        } else {
            Err(format!("no link with id {id}"))
        }
    })
    .map(|(_, changed)| changed)
}

/// `prototype.slot.set`: set an input by hand — on the instance for a field
/// slot, as the shared value for a static one.
pub fn slot_set(
    state: &AppState,
    instance: InstanceId,
    key: &str,
    value: &Value,
) -> Result<Vec<(InstanceId, String)>, String> {
    tracking_inputs(state, |doc, _| {
        let owner = doc
            .find_instance(instance)
            .map(|n| n.prototype)
            .ok_or_else(|| format!("no instance with id {instance}"))?;
        let scope = doc
            .prototype(owner)
            .and_then(|p| p.slot(key, SlotDirection::Input))
            .map(|s| s.scope)
            .ok_or_else(|| format!("prototype {owner} declares no input '{key}'"))?;
        match scope {
            PropertyScope::Instance => {
                let node = doc.find_instance_mut(instance).expect("found above");
                node.slot_values.insert(key.to_string(), value.clone());
            }
            PropertyScope::Prototype => {
                let proto = doc.prototype_mut(owner).expect("found above");
                for s in &mut proto.slots {
                    if s.key == key && s.direction == SlotDirection::Input {
                        s.default = value.clone();
                    }
                }
            }
        }
        Ok(())
    })
    .map(|(_, changed)| changed)
}

/// One atomic placement update, used while an object is constructed by
/// clicks: transform, property values and hotspot points together. Unknown
/// property and hotspot keys are ignored (the script may not have declared
/// them yet). Returns every instance that must re-run.
#[allow(clippy::too_many_arguments)]
pub fn instance_configure(
    state: &AppState,
    id: InstanceId,
    origin: Option<[f32; 2]>,
    axis_u: Option<[f32; 2]>,
    axis_v: Option<[f32; 2]>,
    properties: &Map<String, Value>,
    hotspots: &std::collections::HashMap<String, [f32; 2]>,
) -> Result<Vec<InstanceId>, String> {
    super::instance_transform(state, id, origin, axis_u, axis_v)?;
    let mut doc = state.doc.lock().expect("document mutex poisoned");
    let owner = doc
        .find_instance(id)
        .map(|n| n.prototype)
        .ok_or_else(|| format!("no instance with id {id}"))?;
    let definition = doc.prototype(owner).cloned().ok_or("dangling prototype reference")?;
    let mut affected = BTreeSet::from([id]);

    for (key, value) in properties {
        let Some(p) = definition.property(key) else { continue };
        p.validate_value(value)?;
        if p.scope == PropertyScope::Instance {
            let node = doc.find_instance_mut(id).expect("found above");
            node.property_values.insert(key.clone(), value.clone());
        }
    }
    // Handle positions arrive in object-local coordinates; anchors follow the
    // size just applied.
    let values = doc.find_instance(id).expect("found above").resolved_properties(&definition);
    for (key, point) in hotspots {
        if !point.iter().all(|v| v.is_finite()) {
            return Err("instance.configure: hotspot points must be finite".to_string());
        }
        let Some(h) = definition.hotspot(key) else { continue };
        let offset = h.anchor_offset(|k| values.get(k));
        let point = &[point[0] - offset[0], point[1] - offset[1]];
        match h.mode {
            HotspotMode::Instance => {
                let node = doc.find_instance_mut(id).expect("found above");
                node.hotspot_values.insert(key.clone(), *point);
            }
            HotspotMode::Prototype => {
                let proto = doc.prototype_mut(owner).expect("found above");
                for h in proto.hotspots.iter_mut().filter(|h| &h.key == key) {
                    h.current = Some(*point);
                }
                affected.extend(all_placements_of(&doc, owner));
            }
        }
    }
    Ok(affected.into_iter().collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prototypes::{instantiate, library, property_set};
    use serde_json::json;

    fn declarations(id: InstanceId, items: Value) -> DeclarationsMsg {
        serde_json::from_value(json!({ "scriptId": id.to_string(), "declarations": items })).unwrap()
    }

    fn object(state: &AppState) -> (PrototypeId, InstanceId) {
        let proto = library::create_blank(state, "Custom");
        (proto, instantiate(state, proto, 0.0, 0.0).unwrap())
    }

    fn number(key: &str, default: i64) -> Value {
        json!({ "type": "property", "key": key, "label": key, "scope": "instance", "kind": "number", "default": default })
    }

    #[test]
    fn declarations_follow_the_script_but_keep_user_edits() {
        let state = AppState::new();
        let (proto, id) = object(&state);
        let msg = declarations(id, json!([
            number("n", 1),
            { "type": "property", "key": "title", "label": "T", "scope": "prototype", "kind": "text", "default": "a" },
            { "type": "hotspot", "key": "h", "label": "H", "scope": "instance", "position": [1, 2],
              "shape": "diamond", "color": [1, 2, 3, 4], "operation": "move" },
        ]));
        assert!(apply_declarations(&state, &msg));
        assert!(!apply_declarations(&state, &msg), "idempotent");

        property_set(&state, Some(id), None, "title", &json!("mine")).unwrap();
        let next = declarations(id, json!([
            number("n", 5),
            { "type": "property", "key": "title", "label": "T", "scope": "prototype", "kind": "text", "default": "b" },
        ]));
        apply_declarations(&state, &next);
        let doc = state.doc.lock().unwrap();
        let p = doc.prototype(proto).unwrap();
        assert_eq!(p.property("n").unwrap().default, json!(5), "unedited default follows the script");
        assert_eq!(p.property("title").unwrap().default, json!("mine"), "user edit kept");
        assert!(p.hotspot("h").is_none(), "removed declarations disappear");
        assert!(p.property("width").is_none(), "declared entries the script dropped go away");
    }

    #[test]
    fn outputs_travel_along_links_once() {
        let state = AppState::new();
        let (_, a) = object(&state);
        let (_, b) = object(&state);
        let slot = |dir: &str, key: &str| json!([{ "type": "slot", "key": key, "label": key,
            "scope": "instance", "direction": dir, "default": 0 }]);
        apply_declarations(&state, &declarations(a, slot("output", "total")));
        apply_declarations(&state, &declarations(b, slot("input", "value")));
        let end = |instance, slot: &str| SlotRef { instance, slot: slot.into() };
        let (link, changed) = link_create(&state, end(a, "total"), end(b, "value")).unwrap();
        assert!(changed.is_empty(), "same value, nothing to re-run");

        let values = json!({ "total": 9 }).as_object().unwrap().clone();
        assert_eq!(apply_outputs(&state, &a.to_string(), &values), vec![(b, "value".to_string())]);
        assert!(apply_outputs(&state, &a.to_string(), &values).is_empty());
        {
            let doc = state.doc.lock().unwrap();
            assert_eq!(dispatch_slots(&state, &doc, b).0, Some(json!({ "value": 9 })));
        }
        assert_eq!(link_delete(&state, link).unwrap(), vec![(b, "value".to_string())]);
        assert_eq!(slot_set(&state, b, "value", &json!(3)).unwrap(), vec![(b, "value".to_string())]);
        assert!(slot_set(&state, b, "nope", &json!(3)).is_err());
    }

    #[test]
    fn hand_added_slots_save_survive_declarations_and_round_trip() {
        let state = AppState::new();
        let (proto, a) = object(&state);
        let (_, b) = object(&state);
        let patch: crate::prototypes::PrototypeUpdatePatch = serde_json::from_value(json!({
            "slots": [{ "key": "in", "label": "In", "direction": "input", "scope": "instance", "default": 1 }]
        }))
        .unwrap();
        let patch = patch.or(Default::default());
        crate::prototypes::prototype_update(&state, proto, &patch).unwrap();
        apply_declarations(&state, &declarations(a, json!([number("n", 1)])));
        apply_declarations(&state, &declarations(b, json!([
            { "type": "slot", "key": "out", "label": "Out", "direction": "output", "scope": "instance", "default": 2 }
        ])));
        let end = |instance, slot: &str| SlotRef { instance, slot: slot.into() };
        link_create(&state, end(b, "out"), end(a, "in")).unwrap();

        let path = std::env::temp_dir().join(format!("fc-slots-{}.fcx", std::process::id()));
        crate::ops::save_document(&state, Some(&path)).unwrap();
        let loaded = AppState::new();
        crate::ops::open_document(&loaded, &path).unwrap();
        std::fs::remove_file(&path).ok();
        let doc = loaded.doc.lock().unwrap();
        assert_eq!(doc.links.len(), 1);
        assert_eq!(doc.resolved_inputs(a, &Default::default())["in"], json!(2));
        assert!(doc.prototype(proto).unwrap().slot("in", SlotDirection::Input).is_some());
    }

    #[test]
    fn configure_updates_placement_values_and_hotspots_together() {
        let state = AppState::new();
        let (proto, id) = object(&state);
        apply_declarations(&state, &declarations(id, json!([
            number("width", 10),
            { "type": "hotspot", "key": "shared", "label": "S", "scope": "prototype", "position": [0, 0],
              "shape": "circle", "color": [0, 0, 0, 255], "operation": "move" },
        ])));
        let other = instantiate(&state, proto, 50.0, 0.0).unwrap();
        let props = json!({ "width": 42, "unknown": 1 }).as_object().unwrap().clone();
        let spots = [("shared".to_string(), [3.0, 4.0])].into();
        let affected = instance_configure(&state, id, Some([7.0, 8.0]), None, None, &props, &spots).unwrap();
        assert_eq!(affected, vec![id, other]);
        let doc = state.doc.lock().unwrap();
        let node = doc.find_instance(id).unwrap();
        assert_eq!(node.origin, [7.0, 8.0]);
        assert_eq!(node.property_values["width"], json!(42));
        let h = doc.prototype(proto).unwrap().hotspot("shared").unwrap().clone();
        assert_eq!(h.resolved_current(&Default::default()), [3.0, 4.0]);
    }
}
