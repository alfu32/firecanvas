//! Slot links (DESIGN §5.5, D-028): a link carries an output slot of one
//! instance to an input slot of another.
//!
//! A `Prototype`-scope (static) slot is shared: linking to it through any
//! instance feeds every instance of that prototype.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::prototype::{series_count, series_index, PropertyScope, SlotDef, SlotDirection, PENDING};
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

    /// The slots one instance has: the prototype's, every series expanded to
    /// as many as the instance's count says. A linked member beyond the count
    /// stays, so that lowering a count never drops a link silently.
    pub fn slots_of(&self, id: InstanceId) -> Vec<SlotDef> {
        let Some(node) = self.find_instance(id) else { return Vec::new() };
        let Some(proto) = self.prototype(node.prototype) else { return Vec::new() };
        let mut out = Vec::new();
        for slot in &proto.slots {
            let Some(property) = &slot.each else {
                out.push(slot.clone());
                continue;
            };
            let value = node.property_values.get(property).or_else(|| proto.property(property).map(|p| &p.default));
            let count = series_count(value);
            out.extend((1..=count).map(|n| slot.nth(n)));
            let linked: std::collections::BTreeSet<usize> = self
                .links
                .iter()
                .map(|l| if slot.direction == SlotDirection::Output { &l.from } else { &l.to })
                .filter(|end| end.instance == id)
                .filter_map(|end| series_index(&slot.key, &end.slot))
                .filter(|n| *n > count)
                .collect();
            out.extend(linked.into_iter().map(|n| slot.nth(n)));
        }
        out
    }

    /// Link an output to an input. An input has at most one source, so an
    /// existing link to it is replaced. Returns the new link id.
    pub fn connect(&mut self, from: SlotRef, to: SlotRef) -> Result<u64, String> {
        for (end, direction) in [(&from, SlotDirection::Output), (&to, SlotDirection::Input)] {
            let node = self
                .find_instance(end.instance)
                .ok_or_else(|| format!("no instance with id {}", end.instance))?;
            let declared = self.prototype(node.prototype).is_some()
                && self.slots_of(node.id).iter().any(|s| s.key == end.slot && s.direction == direction);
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
        for slot in self.slots_of(id).iter().filter(|s| s.direction == SlotDirection::Input) {
            let end = SlotRef { instance: id, slot: slot.key.clone() };
            let value = match self.links.iter().find(|l| self.same_input(&l.to, &end)) {
                Some(link) => match self.output_value(&link.from, outputs) {
                    Value::Null if slot.level => Value::from(PENDING),
                    value => value,
                },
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
        self.slots_of(id)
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

    #[test]
    fn series_keys_count_up_and_are_told_apart() {
        use crate::prototype::series_key;
        assert_eq!([1, 2, 3].map(|n| series_key("pulse", n)), ["pulse", "pulse2", "pulse3"]);
        assert_eq!([1, 4, 26, 27].map(|n| series_key("set_a", n)), ["set_a", "set_d", "set_z", "set_aa"]);
        for n in [1, 2, 26, 27, 703, 10_000] {
            assert_eq!(series_index("a", &series_key("a", n)), Some(n));
            assert_eq!(series_index("pulse", &series_key("pulse", n)), Some(n));
        }
        for key in ["down", "pulse1", "pulse0", "pulse02", "pulses"] {
            assert_eq!(series_index("pulse", key), None, "{key}");
        }
        assert_eq!(series_index("set_a", "b"), None);
        let count = |v: Value| series_count(Some(&v));
        assert_eq!([json!(0), json!(-3), json!("x"), json!(2.4), json!(1e300)].map(count), [1, 1, 1, 2, 10_000]);
    }

    #[test]
    fn a_series_has_as_many_slots_as_each_instance_asks_for() {
        let mut doc = Document::new();
        let button = doc.add_prototype(Prototype {
            slots: vec![
                SlotDef { each: Some("count".into()), ..slot("pulse", SlotDirection::Output, PropertyScope::Instance, json!(0)) },
                slot("down", SlotDirection::Output, PropertyScope::Instance, json!(false)),
            ],
            ..Default::default()
        });
        let sink = doc.add_prototype(Prototype {
            slots: vec![SlotDef { level: true, ..slot("on", SlotDirection::Input, PropertyScope::Instance, Value::Null) }],
            ..Default::default()
        });
        let (a, b) = (doc.add_root_instance(button, [0.0, 0.0]), doc.add_root_instance(sink, [0.0, 0.0]));
        let keys = |doc: &Document| doc.slots_of(a).iter().map(|s| s.key.clone()).collect::<Vec<_>>();
        assert_eq!(keys(&doc), ["pulse", "down"]);
        let from = |slot: &str| SlotRef { instance: a, slot: slot.into() };
        let to = SlotRef { instance: b, slot: "on".into() };
        assert!(doc.connect(from("pulse3"), to.clone()).is_err());
        doc.find_instance_mut(a).unwrap().property_values.insert("count".into(), json!(300));
        assert_eq!(keys(&doc).len(), 301);
        doc.connect(from("pulse3"), to.clone()).unwrap();
        // lowering the count keeps the linked one
        doc.find_instance_mut(a).unwrap().property_values.insert("count".into(), json!(1));
        doc.prune_links();
        assert_eq!(keys(&doc), ["pulse", "pulse3", "down"]);
        assert_eq!(doc.links.len(), 1);
        // a level input: unlinked is empty, linked but silent is pending
        let silent = |doc: &Document| doc.resolved_inputs(b, &Default::default())["on"].clone();
        doc.prototype_mut(button).unwrap().slots[0].default = Value::Null;
        assert_eq!(silent(&doc), json!(crate::prototype::PENDING));
        doc.links.clear();
        assert_eq!(silent(&doc), Value::Null);
    }
}
