//! Slot links (DESIGN §5.5, D-028): a link carries an output slot of one
//! instance to an input slot of another.
//!
//! A `Prototype`-scope (static) slot is shared: linking to it through any
//! instance feeds every instance of that prototype.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::prototype::{PropertyScope, SlotDirection};
use crate::{Document, InstanceId};

/// One end of a link.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SlotRef {
    pub instance: InstanceId,
    pub slot: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Link {
    pub id: u64,
    /// The output being read.
    pub from: SlotRef,
    /// The input being fed.
    pub to: SlotRef,
}

/// Latest output values per instance (runtime state, not saved).
pub type OutputValues = HashMap<InstanceId, Map<String, Value>>;

impl Document {
    /// Whether two input endpoints address the same stored input: the same
    /// instance, or — for a static slot — the same prototype.
    fn same_input(&self, a: &SlotRef, b: &SlotRef) -> bool {
        if a.slot != b.slot {
            return false;
        }
        if a.instance == b.instance {
            return true;
        }
        let proto = |id| self.find_instance(id).map(|n| n.prototype);
        match (proto(a.instance), proto(b.instance)) {
            (Some(p), Some(q)) if p == q => self
                .prototype(p)
                .and_then(|p| p.slot(&a.slot, SlotDirection::Input))
                .is_some_and(|s| s.scope == PropertyScope::Prototype),
            _ => false,
        }
    }

    /// Link an output to an input. An input has at most one source, so an
    /// existing link to it is replaced. Returns the new link id.
    pub fn connect(&mut self, from: SlotRef, to: SlotRef) -> Result<u64, String> {
        for (end, direction) in [(&from, SlotDirection::Output), (&to, SlotDirection::Input)] {
            let node = self
                .find_instance(end.instance)
                .ok_or_else(|| format!("no instance with id {}", end.instance))?;
            let declared = self
                .prototype(node.prototype)
                .is_some_and(|p| p.slot(&end.slot, direction).is_some());
            if !declared {
                let kind = if direction == SlotDirection::Output { "output" } else { "input" };
                return Err(format!("instance {} has no {kind} slot '{}'", end.instance, end.slot));
            }
        }
        if from.instance == to.instance {
            return Err("an object cannot be linked to itself".to_string());
        }
        let replaced: Vec<u64> = self
            .links
            .iter()
            .filter(|l| self.same_input(&l.to, &to))
            .map(|l| l.id)
            .collect();
        self.links.retain(|l| !replaced.contains(&l.id));
        self.next_link_id += 1;
        let id = self.next_link_id;
        self.links.push(Link { id, from, to });
        Ok(id)
    }

    /// Remove a link; `false` when there is none with this id.
    pub fn disconnect(&mut self, id: u64) -> bool {
        let before = self.links.len();
        self.links.retain(|l| l.id != id);
        self.links.len() != before
    }

    /// Drop links whose instance or slot no longer exists.
    pub fn prune_links(&mut self) {
        let valid = |end: &SlotRef, direction| {
            self.find_instance(end.instance)
                .and_then(|n| self.prototype(n.prototype))
                .is_some_and(|p| p.slot(&end.slot, direction).is_some())
        };
        let keep: Vec<bool> = self
            .links
            .iter()
            .map(|l| valid(&l.from, SlotDirection::Output) && valid(&l.to, SlotDirection::Input))
            .collect();
        let mut keep = keep.into_iter();
        self.links.retain(|_| keep.next().unwrap_or(false));
    }

    /// The value an output currently offers.
    fn output_value(&self, from: &SlotRef, outputs: &OutputValues) -> Value {
        if let Some(v) = outputs.get(&from.instance).and_then(|m| m.get(&from.slot)) {
            return v.clone();
        }
        self.find_instance(from.instance)
            .and_then(|n| self.prototype(n.prototype))
            .and_then(|p| p.slot(&from.slot, SlotDirection::Output))
            .map(|s| s.default.clone())
            .unwrap_or(Value::Null)
    }

    /// Input values of an instance: linked output, else (field slots) the
    /// value set on the instance, else the slot default.
    pub fn resolved_inputs(&self, id: InstanceId, outputs: &OutputValues) -> Map<String, Value> {
        let mut out = Map::new();
        let Some(node) = self.find_instance(id) else { return out };
        let Some(proto) = self.prototype(node.prototype) else { return out };
        for slot in proto.slots.iter().filter(|s| s.direction == SlotDirection::Input) {
            let end = SlotRef { instance: id, slot: slot.key.clone() };
            let value = match self.links.iter().find(|l| self.same_input(&l.to, &end)) {
                Some(link) => self.output_value(&link.from, outputs),
                None => match slot.scope {
                    PropertyScope::Instance => node.slot_values.get(&slot.key).cloned(),
                    PropertyScope::Prototype => None,
                }
                .unwrap_or_else(|| slot.default.clone()),
            };
            out.insert(slot.key.clone(), value);
        }
        out
    }

    /// Output values of an instance (reported, else default).
    pub fn resolved_outputs(&self, id: InstanceId, outputs: &OutputValues) -> Map<String, Value> {
        let Some(proto) = self.find_instance(id).and_then(|n| self.prototype(n.prototype)) else {
            return Map::new();
        };
        proto
            .slots
            .iter()
            .filter(|s| s.direction == SlotDirection::Output)
            .map(|s| {
                let end = SlotRef { instance: id, slot: s.key.clone() };
                (s.key.clone(), self.output_value(&end, outputs))
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prototype::{Prototype, SlotDef};
    use serde_json::json;

    fn slot(key: &str, direction: SlotDirection, scope: PropertyScope, default: Value) -> SlotDef {
        SlotDef { key: key.into(), direction, scope, default, ..Default::default() }
    }

    fn doc() -> (Document, u64, u64, u64) {
        let mut doc = Document::new();
        let source = doc.add_prototype(Prototype {
            slots: vec![slot("out", SlotDirection::Output, PropertyScope::Instance, json!(1))],
            ..Default::default()
        });
        let sink = doc.add_prototype(Prototype {
            slots: vec![
                slot("field", SlotDirection::Input, PropertyScope::Instance, json!("d")),
                slot("shared", SlotDirection::Input, PropertyScope::Prototype, json!("s")),
            ],
            ..Default::default()
        });
        let a = doc.add_root_instance(source, [0.0, 0.0]);
        let b = doc.add_root_instance(sink, [0.0, 0.0]);
        let c = doc.add_root_instance(sink, [0.0, 0.0]);
        (doc, a, b, c)
    }

    fn end(instance: u64, slot: &str) -> SlotRef {
        SlotRef { instance, slot: slot.into() }
    }

    #[test]
    fn links_feed_inputs_and_static_inputs_are_shared() {
        let (mut doc, a, b, c) = doc();
        let mut outputs = OutputValues::new();
        assert_eq!(doc.resolved_inputs(b, &outputs)["field"], json!("d"));
        doc.find_instance_mut(b).unwrap().slot_values.insert("field".into(), json!("typed"));
        assert_eq!(doc.resolved_inputs(b, &outputs)["field"], json!("typed"));

        doc.connect(end(a, "out"), end(b, "field")).unwrap();
        doc.connect(end(a, "out"), end(b, "shared")).unwrap();
        assert_eq!(doc.resolved_inputs(b, &outputs)["field"], json!(1));
        outputs.entry(a).or_default().insert("out".into(), json!(7));
        assert_eq!(doc.resolved_inputs(b, &outputs)["field"], json!(7));
        assert_eq!(doc.resolved_inputs(c, &outputs)["field"], json!("d"));
        assert_eq!(doc.resolved_inputs(c, &outputs)["shared"], json!(7));
    }

    #[test]
    fn one_source_per_input_and_invalid_ends_are_refused() {
        let (mut doc, a, b, c) = doc();
        doc.connect(end(a, "out"), end(b, "shared")).unwrap();
        doc.connect(end(a, "out"), end(c, "shared")).unwrap();
        assert_eq!(doc.links.len(), 1, "a static input has one source for the prototype");
        assert!(doc.connect(end(b, "field"), end(c, "field")).is_err());
        assert!(doc.connect(end(a, "out"), end(b, "nope")).is_err());
        assert!(doc.connect(end(a, "out"), end(99, "field")).is_err());
        let id = doc.links[0].id;
        assert!(doc.disconnect(id) && !doc.disconnect(id));
    }

    #[test]
    fn removing_an_instance_prunes_its_links() {
        let (mut doc, a, b, _) = doc();
        doc.connect(end(a, "out"), end(b, "field")).unwrap();
        doc.remove_instance(a);
        assert!(doc.links.is_empty());
    }
}
