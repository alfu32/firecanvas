//! Results kept with the document (D-051): what each object last put out is
//! saved in the `.fcx` and given back on opening, so that objects and their
//! links show it before — or without — working it out again.
//!
//! A kept result is replaced by the next one that says something. An empty one
//! replaces it only once the object has produced something in this session, or
//! the user changed the object: a box that cannot work yet (no permission, no
//! network) reports nothing, which is not news.

use std::collections::HashMap;

use firecanvas_core::{Document, InstanceId, PropertyScope, SlotDirection};
use serde_json::Value;

use crate::state::{AppState, SlotState};

/// Larger results are not kept.
const MAX: usize = 1024 * 1024;

/// Changing these changes only how an object looks.
const APPEARANCE: [&str; 6] = ["width", "height", "fill", "stroke", "strokeWidth", "title"];

/// The user changed what an object works from: from now on an empty result
/// counts, including one it already gave. Returns the inputs that now differ.
pub fn release(state: &AppState, id: InstanceId, key: &str) -> Vec<(InstanceId, String)> {
    if APPEARANCE.contains(&key) {
        return Vec::new();
    }
    super::interface::tracking_inputs(state, |doc, slots| {
        slots.edited.insert(id);
        let held: Vec<_> = slots.held.keys().filter(|(i, _)| *i == id).cloned().collect();
        for slot in held {
            if let Some(value) = slots.held.remove(&slot) {
                slots.outputs.entry(id).or_default().insert(slot.1.clone(), value);
                if let Some(node) = doc.find_instance_mut(id) {
                    node.cache.remove(&slot.1);
                }
            }
        }
        Ok(())
    })
    .map(|(_, changed)| changed)
    .unwrap_or_default()
}

/// Whether a value says nothing.
pub fn empty(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::String(s) => s.is_empty(),
        Value::Array(a) => a.is_empty(),
        Value::Object(o) => o.get("packets").and_then(Value::as_array).is_some_and(|p| p.is_empty()),
        _ => false,
    }
}

/// Whether a reported value is to be disregarded in favour of the kept one.
pub fn holds(doc: &Document, slots: &SlotState, id: InstanceId, key: &str, value: &Value) -> bool {
    empty(value)
        && !slots.edited.contains(&id)
        && !slots.fresh.contains(&(id, key.to_string()))
        && doc.find_instance(id).is_some_and(|n| n.cache.contains_key(key))
}

/// Write the current results into the document.
pub fn keep(state: &AppState) {
    let mut doc = state.doc.lock().expect("document mutex poisoned");
    let slots = state.slots.lock().expect("slots mutex poisoned");
    for id in super::all_nodes(&doc) {
        let Some(proto) = doc.find_instance(id).and_then(|n| doc.prototype(n.prototype)) else { continue };
        let volatile = proto.volatile;
        let outputs: Vec<String> = proto
            .slots
            .iter()
            .filter(|s| s.direction == SlotDirection::Output && s.scope == PropertyScope::Instance)
            .map(|s| s.key.clone())
            .collect();
        let Some(node) = doc.find_instance_mut(id) else { continue };
        node.cache.retain(|key, _| !volatile && outputs.contains(key));
        if volatile {
            continue;
        }
        for key in outputs {
            match slots.outputs.get(&id).and_then(|m| m.get(&key)) {
                Some(value) if !empty(value) => {
                    if value.to_string().len() <= MAX {
                        node.cache.insert(key, value.clone());
                    } else {
                        node.cache.remove(&key);
                    }
                }
                // an empty result that counts: nothing to keep
                Some(_) if slots.edited.contains(&id) || slots.fresh.contains(&(id, key.clone())) => {
                    node.cache.remove(&key);
                }
                _ => {}
            }
        }
    }
}

/// The slot state a session starts from: the kept results.
pub fn seeded(doc: &Document) -> SlotState {
    let mut slots = SlotState::default();
    for id in super::all_nodes(doc) {
        let Some(node) = doc.find_instance(id) else { continue };
        if !node.cache.is_empty() {
            let kept: HashMap<_, _> = node.cache.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
            slots.outputs.insert(id, kept.into_iter().collect());
        }
    }
    slots
}
