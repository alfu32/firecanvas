//! Prototype operations — the M14.2 extension of the ops layer
//! (DESIGN §5.3, DECISIONS D-019; TASKS 14.2).
//!
//! Same contract as [`crate::ops`]: single mutation layer over
//! `firecanvas-core`; pure document state in/out. **Notifications are not
//! sent here** — the callers ([`crate::commands`]) emit `document-changed`,
//! the RPC `document_changed { worker: "external", tick: 0 }` and the
//! `run_script` re-dispatches (D-018/D-021 origin-tagging contract: user ops
//! are `external`, tick 0). Each op documents which instances it affected so
//! the caller can re-dispatch exactly those.
//!
//! Binding choices made here (all within DESIGN §5.3's freedom):
//!
//! - **`create_from_selection`** moves the selected entities into the new
//!   prototype's `drawing`, re-anchored to prototype-local coordinates
//!   (shifted by the selection's bounding-box origin) and renumbered
//!   (0..n — drawing entities are prototype-internal, they must not carry
//!   document ids). The selection is replaced by **one** `Scripted` instance
//!   at the bounding box (anchor = box origin, size = box size) with the
//!   `Instance`-scope property defaults prefilled.
//! - **`prototype.delete` deletes all instances** (the other §5.3 option,
//!   "detach", would leave orphaned `Scripted` entities with no script).
//! - **`Prototype`-scope property set** writes the prototype's `default`
//!   **and clears every instance's override of that key** — propagation is
//!   real: after the op all instances resolve the new value (instance values
//!   would otherwise win over the default per the resolution rule and
//!   silently swallow the propagation).
//! - **Hotspot set** on an instance writes `hotspot_current[key]` and is
//!   only valid for `Instance`-mode hotspots (a `Prototype`-mode hotspot has
//!   no per-instance current — its position *is* the reference). On the
//!   prototype it moves the hotspot's `reference` (prototype editor concern)
//!   and affects all instances.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use firecanvas_core::{
    Entity, EntityId, EntityKind, HotspotDef, Point, Prototype, PrototypeId, PrototypeProperty,
    PrototypeRef, Size,
};

use crate::state::AppState;

/// Instances affected by one prototype op — the ids the caller re-dispatches
/// (`run_script`) and the ones a delete/stop applies to. Document order.
pub type Affected = Vec<EntityId>;

/// Partial patch for [`prototype_update`] — absent fields are untouched.
/// Wire shape of the `prototype.update` command args (DESIGN §5.3: name /
/// source / drawing / properties / hotspots; the id cannot change).
///
/// No `schemars` derive: `Entity`/`PrototypeProperty`/`HotspotDef` live in
/// `firecanvas-core`, which must stay free of the schemars dependency
/// (D-016 keeps core the base crate). The registry builds this arg schema
/// by hand (see `registry::prototype_update_schema`) — shallow-typed where
/// the wire shape is primitive, permissive `object` where it embeds core
/// types (the handler's serde deserialization is the real validation).
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct PrototypeUpdatePatch {
    pub name: Option<String>,
    pub source: Option<String>,
    /// Replaces the base drawing (prototype-local entities).
    pub drawing: Option<Vec<Entity>>,
    /// Replaces the declared properties (instance overrides of removed
    /// properties are pruned — see [`prototype_update`]).
    pub properties: Option<Vec<PrototypeProperty>>,
    /// Replaces the hotspot definitions (per-instance currents of removed
    /// hotspots are pruned — see [`prototype_update`]).
    pub hotspots: Option<Vec<HotspotDef>>,
}

/// Result of [`create_from_selection`]: the new prototype plus the single
/// instance that replaced the selection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct CreateFromSelectionResult {
    pub prototype_id: PrototypeId,
    pub instance_id: EntityId,
}

/// **Prototype from selection** (DESIGN §5.3 UI, TASKS 14.2): move the
/// currently selected entities into a new prototype's base drawing and
/// replace them with one instance of it.
///
/// The prototype starts with an empty script source (the user authors it in
/// the prototype editor) and no properties/hotspots. Errors when nothing is
/// selected or a selected entity no longer exists.
pub fn create_from_selection(state: &AppState, name: &str) -> Result<CreateFromSelectionResult, String> {
    let selected: Vec<EntityId> = state
        .selection
        .lock()
        .expect("selection mutex poisoned")
        .clone();

    let mut doc = state.doc.lock().expect("document mutex poisoned");

    // Snapshot the selected entities (document order, deduplicated).
    let mut picked: Vec<Entity> = Vec::new();
    for id in &selected {
        if let Some(e) = doc.get(*id) {
            if !picked.iter().any(|p| p.id == *id) {
                picked.push(e.clone());
            }
        }
    }
    if picked.is_empty() {
        return Err("prototype.create_from_selection: nothing is selected".to_string());
    }

    // Selection bounding box → prototype-local re-anchoring.
    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for e in &picked {
        let b = e.bounds();
        min_x = min_x.min(b.origin.x);
        min_y = min_y.min(b.origin.y);
        max_x = max_x.max(b.origin.x + b.size.width);
        max_y = max_y.max(b.origin.y + b.size.height);
    }
    let origin = Point::new(min_x, min_y);
    let size = Size::new((max_x - min_x).max(1.0), (max_y - min_y).max(1.0));

    // Move into the prototype's drawing: prototype-local coords + fresh ids
    // (0..n — drawing entities are prototype-internal).
    let mut drawing = Vec::with_capacity(picked.len());
    for (i, mut e) in picked.into_iter().enumerate() {
        e.id = i as EntityId;
        e.anchor = Point::new(e.anchor.x - origin.x, e.anchor.y - origin.y);
        // Ink/line payloads carry absolute points — shift them too.
        if let Some(points) = e.line_points() {
            e.data = serde_json::json!(
                points
                    .iter()
                    .map(|p| [p.x - origin.x, p.y - origin.y])
                    .collect::<Vec<_>>()
            );
        }
        drawing.push(e);
    }

    // Remove the picked entities from the document (and the selection).
    for id in &selected {
        doc.remove(*id);
    }
    drop(doc);
    state
        .selection
        .lock()
        .expect("selection mutex poisoned")
        .clear();

    // Create the prototype, then the replacing instance.
    let prototype = Prototype {
        id: 0, // assigned by add_prototype
        name: name.to_string(),
        source: String::new(),
        drawing,
        properties: Vec::new(),
        hotspots: Vec::new(),
    };
    let instance_id;
    let prototype_id;
    {
        let mut doc = state.doc.lock().expect("document mutex poisoned");
        prototype_id = doc.add_prototype(prototype);
        // Prefill the Instance-scope defaults (computed before the add —
        // `doc.add` needs `&mut doc`).
        let defaults: std::collections::HashMap<String, Value> = doc
            .prototype(prototype_id)
            .map(|p| {
                p.properties
                    .iter()
                    .filter(|prop| matches!(prop.scope, firecanvas_core::PropertyScope::Instance))
                    .map(|prop| (prop.key.clone(), prop.default.clone()))
                    .collect()
            })
            .unwrap_or_default();
        instance_id = doc.add(Entity {
            kind: EntityKind::Scripted,
            anchor: origin,
            size,
            prototype: Some(PrototypeRef {
                prototype: prototype_id,
                property_values: defaults,
                hotspot_current: Default::default(),
            }),
            ..Entity::default()
        });
    }
    Ok(CreateFromSelectionResult { prototype_id, instance_id })
}

/// `Instance`-scope property defaults for an instance of `prototype_id`
/// (the prefilled `property_values` map — an instance starts fully resolved
/// from the prototype's defaults, with only Instance-scope values stored).
fn instance_defaults(doc: &firecanvas_core::Document, prototype_id: PrototypeId) -> DefaultValues {
    match doc.prototype(prototype_id) {
        Some(p) => p
            .properties
            .iter()
            .filter(|prop| matches!(prop.scope, firecanvas_core::PropertyScope::Instance))
            .map(|prop| (prop.key.clone(), prop.default.clone()))
            .collect(),
        None => Default::default(),
    }
}

/// Shorthand for the defaults map type (kept private; impl detail).
type DefaultValues = std::collections::HashMap<String, Value>;

/// All prototypes (the `prototype.list` read; the document snapshot carries
/// the same list inside `Document`).
pub fn list(state: &AppState) -> Vec<Prototype> {
    state
        .doc
        .lock()
        .expect("document mutex poisoned")
        .prototypes
        .clone()
}

/// Update a prototype's name/source/drawing/properties/hotspots (DESIGN
/// §5.3 "updates propagate"). Absent patch fields are untouched. Replacing
/// `properties`/`hotspots` prunes per-instance leftovers of removed keys
/// (overrides / memorized currents for keys that no longer exist are dead
/// data otherwise). Returns the affected instances (all of them — the script
/// source, drawing, properties and hotspots all feed what a script sees).
pub fn prototype_update(
    state: &AppState,
    id: PrototypeId,
    patch: &PrototypeUpdatePatch,
) -> Result<Affected, String> {
    {
        let mut doc = state.doc.lock().expect("document mutex poisoned");
        let prototype = doc
            .prototype_mut(id)
            .ok_or_else(|| format!("no prototype with id {id}"))?;

        if let Some(name) = &patch.name {
            prototype.name = name.clone();
        }
        if let Some(source) = &patch.source {
            prototype.source = source.clone();
        }
        if let Some(drawing) = &patch.drawing {
            prototype.drawing = drawing.clone();
        }
        if let Some(properties) = &patch.properties {
            prototype.properties = properties.clone();
        }
        if let Some(hotspots) = &patch.hotspots {
            prototype.hotspots = hotspots.clone();
        }
    } // prototype borrow + doc guard end here

    // Prune per-instance leftovers of removed declared keys (dead data).
    let mut doc = state.doc.lock().expect("document mutex poisoned");
    let declared_props: Vec<String> = doc
        .prototype(id)
        .map(|p| p.properties.iter().map(|p| p.key.clone()).collect())
        .unwrap_or_default();
    let declared_hotspots: Vec<String> = doc
        .prototype(id)
        .map(|p| p.hotspots.iter().map(|h| h.key.clone()).collect())
        .unwrap_or_default();
    for entity in &mut doc.entities {
        let Some(r) = entity.prototype.as_mut() else { continue };
        if r.prototype != id {
            continue;
        }
        r.property_values.retain(|k, _| declared_props.contains(k));
        r.hotspot_current.retain(|k, _| declared_hotspots.contains(k));
    }
    let affected = doc.instances_of(id);
    Ok(affected)
}

/// Delete a prototype **and every instance of it** (binding choice — the
/// alternative, detaching instances, would leave `Scripted` entities whose
/// script lives nowhere). Returns the deleted instance ids so the caller can
/// stop their host scripts. Errors when the prototype does not exist.
pub fn prototype_delete(
    state: &AppState,
    id: PrototypeId,
) -> Result<Vec<EntityId>, String> {
    let mut doc = state.doc.lock().expect("document mutex poisoned");
    if doc.prototype(id).is_none() {
        return Err(format!("no prototype with id {id}"));
    }
    let instances = doc.instances_of(id);
    for instance in &instances {
        doc.remove(*instance);
        // Keep the selection consistent (same contract as ops::delete_entity).
        state
            .selection
            .lock()
            .expect("selection mutex poisoned")
            .retain(|s| *s != *instance);
    }
    doc.remove_prototype(id);
    Ok(instances)
}

/// Place a new instance of `prototype_id` at world position (`x`, `y`)
/// (DESIGN §5.3 "instantiate"). Size = the base drawing's bounding box, or
/// the 200 × 150 fallback when the drawing is empty. `property_values` is
/// prefilled with the `Instance`-scope defaults; `Prototype`-scope
/// properties resolve through the shared default at runtime.
pub fn instantiate(
    state: &AppState,
    prototype_id: PrototypeId,
    x: f32,
    y: f32,
) -> Result<EntityId, String> {
    let mut doc = state.doc.lock().expect("document mutex poisoned");
    let prototype = doc
        .prototype(prototype_id)
        .ok_or_else(|| format!("no prototype with id {prototype_id}"))?
        .clone();

    // Size from the drawing's bounding box (prototype-local — same box the
    // instance was created with in create_from_selection).
    let mut size = Size::new(200.0, 150.0);
    if !prototype.drawing.is_empty() {
        let mut max_x = f32::NEG_INFINITY;
        let mut max_y = f32::NEG_INFINITY;
        for e in &prototype.drawing {
            let b = e.bounds();
            max_x = max_x.max(b.origin.x + b.size.width);
            max_y = max_y.max(b.origin.y + b.size.height);
        }
        size = Size::new(max_x.max(1.0), max_y.max(1.0));
    }

    // Prefill the Instance-scope defaults (computed before the add —
    // `doc.add` needs `&mut doc`).
    let defaults = instance_defaults(&doc, prototype_id);
    let id = doc.add(Entity {
        kind: EntityKind::Scripted,
        anchor: Point::new(x, y),
        size,
        prototype: Some(PrototypeRef {
            prototype: prototype_id,
            property_values: defaults,
            hotspot_current: Default::default(),
        }),
        ..Entity::default()
    });
    Ok(id)
}

/// Outcome of a scoped [`property_set`].
#[derive(Debug, Clone, PartialEq)]
pub enum PropertySetOutcome {
    /// Instance scope: the value landed on the one instance.
    Instance(EntityId),
    /// Prototype scope: the shared default changed and the per-instance
    /// overrides of the key were cleared (real propagation).
    Prototype(Affected),
}

/// Scope-aware property set (DESIGN §5.3 / TASKS 14.2). The scope comes from
/// the property's declaration in the prototype, not from the caller:
///
/// - `Instance` → writes `instance.property_values[key]`, affects only that
///   instance (its script gets `onUpdate` via the caller's re-dispatch).
/// - `Prototype` → writes the prototype's `default` **and clears every
///   instance's override of the key** (propagation — see the module doc),
///   affects all instances.
///
/// `instance_id` and `prototype_id` are alternative addressings: with an
/// instance the prototype is resolved through it (both scopes allowed); with
/// only a prototype, the property must be `Prototype`-scoped (an
/// `Instance`-scoped property has no shared value to change).
pub fn property_set(
    state: &AppState,
    instance_id: Option<EntityId>,
    prototype_id: Option<PrototypeId>,
    key: &str,
    value: &Value,
) -> Result<PropertySetOutcome, String> {
    let mut doc = state.doc.lock().expect("document mutex poisoned");

    // Resolve the owning prototype (through the instance when given).
    let (owner_id, from_instance) = match (instance_id, prototype_id) {
        (Some(instance), _) => {
            let entity = doc
                .get(instance)
                .ok_or_else(|| format!("no entity with id {instance}"))?;
            let r = entity
                .prototype
                .as_ref()
                .ok_or_else(|| format!("entity {instance} is not a prototype instance"))?;
            (r.prototype, Some(instance))
        }
        (None, Some(proto)) => (proto, None),
        (None, None) => {
            return Err(
                "prototype.property.set requires instance_id or prototype_id".to_string(),
            )
        }
    };

    let prototype = doc
        .prototype(owner_id)
        .ok_or_else(|| format!("prototype {owner_id} not found (dangling reference)"))?;
    let declared = prototype
        .property(key)
        .ok_or_else(|| format!("prototype {owner_id} declares no property '{key}'"))?
        .clone();
    declared
        .validate_value(value)
        .map_err(|e| format!("prototype.property.set: {e}"))?;

    match declared.scope {
        firecanvas_core::PropertyScope::Instance => {
            let instance = from_instance.ok_or_else(|| {
                format!(
                    "property '{key}' has Instance scope — set it on an instance, not the prototype"
                )
            })?;
            let entity = doc
                .get_mut(instance)
                .ok_or_else(|| format!("no entity with id {instance}"))?;
            let r = entity
                .prototype
                .as_mut()
                .ok_or_else(|| format!("entity {instance} is not a prototype instance"))?;
            r.property_values.insert(key.to_string(), value.clone());
            Ok(PropertySetOutcome::Instance(instance))
        }
        firecanvas_core::PropertyScope::Prototype => {
            doc.prototype_mut(owner_id)
                .expect("prototype existed two lines ago")
                .properties
                .iter_mut()
                .find(|p| p.key == key)
                .expect("declared property exists")
                .default = value.clone();
            // Real propagation: drop every instance override of this key so
            // all instances resolve the new default.
            let mut affected = Vec::new();
            for entity in &mut doc.entities {
                let Some(r) = entity.prototype.as_mut() else { continue };
                if r.prototype != owner_id {
                    continue;
                }
                r.property_values.remove(key);
                affected.push(entity.id);
            }
            Ok(PropertySetOutcome::Prototype(affected))
        }
    }
}

/// Outcome of a scoped [`hotspot_set`].
#[derive(Debug, Clone, PartialEq)]
pub enum HotspotSetOutcome {
    /// Instance current point written (Instance-mode hotspot).
    Instance(EntityId),
    /// Prototype reference moved; all instances are affected (Instance-mode
    /// hotspots fall back to the reference, Prototype-mode hotspots *are*
    /// the reference).
    Prototype(Affected),
}

/// Scope-aware hotspot set (DESIGN §5.3 / TASKS 14.2).
///
/// - With `instance_id`: writes the instance's memorized current point
///   (`hotspot_current[key]`). Valid **only for `Instance`-mode hotspots**
///   (a `Prototype`-mode hotspot has no per-instance current — move its
///   reference on the prototype instead). This is the canvas-drag path.
/// - With `prototype_id` (no instance): moves the hotspot's `reference`
///   (prototype-local; prototype editor path). Affects all instances.
pub fn hotspot_set(
    state: &AppState,
    instance_id: Option<EntityId>,
    prototype_id: Option<PrototypeId>,
    key: &str,
    point: [f32; 2],
) -> Result<HotspotSetOutcome, String> {
    let [x, y] = point;
    if !x.is_finite() || !y.is_finite() {
        return Err("prototype.hotspot.set: point must be finite".to_string());
    }

    let mut doc = state.doc.lock().expect("document mutex poisoned");

    if let Some(instance) = instance_id {
        let entity = doc
            .get(instance)
            .ok_or_else(|| format!("no entity with id {instance}"))?;
        let owner = entity
            .prototype
            .as_ref()
            .ok_or_else(|| format!("entity {instance} is not a prototype instance"))?
            .prototype;
        let hotspot = doc
            .prototype(owner)
            .and_then(|p| p.hotspot(key))
            .ok_or_else(|| format!("prototype {owner} declares no hotspot '{key}'"))?
            .clone();
        if hotspot.mode != firecanvas_core::HotspotMode::Instance {
            return Err(format!(
                "hotspot '{key}' is Prototype-mode (shared) — its position is the prototype reference, not per-instance"
            ));
        }
        doc.get_mut(instance)
            .expect("entity existed above")
            .prototype
            .as_mut()
            .expect("instance ref existed above")
            .hotspot_current
            .insert(key.to_string(), [x, y]);
        return Ok(HotspotSetOutcome::Instance(instance));
    }

    if let Some(owner) = prototype_id {
        let prototype = doc
            .prototype_mut(owner)
            .ok_or_else(|| format!("no prototype with id {owner}"))?;
        let hotspot = prototype
            .hotspots
            .iter_mut()
            .find(|h| h.key == key)
            .ok_or_else(|| format!("prototype {owner} declares no hotspot '{key}'"))?;
        hotspot.reference = [x, y];
        let affected = doc.instances_of(owner);
        return Ok(HotspotSetOutcome::Prototype(affected));
    }

    Err("prototype.hotspot.set requires instance_id or prototype_id".to_string())
}

/// Whether the entity is a prototype instance whose prototype has a
/// non-empty script source — i.e. a dispatchable scripted entity (used by
/// the supervisor's dispatch pipeline).
pub fn dispatchable(state: &AppState, id: EntityId) -> bool {
    let doc = state.doc.lock().expect("document mutex poisoned");
    let Some(e) = doc.get(id) else { return false };
    if e.kind != EntityKind::Scripted {
        return false;
    }
    if let Some(r) = &e.prototype {
        return doc
            .prototype(r.prototype)
            .is_some_and(|p| !p.source.is_empty());
    }
    e.script.as_ref().is_some_and(|s| !s.source.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::AppState;
    use firecanvas_core::{
        HotspotDef, HotspotMode, PrototypeProperty, PropertyScope,
    };
    use serde_json::json;

    fn seed_rect(state: &AppState, id: u64, x: f32, y: f32, w: f32, h: f32) {
        let mut e = Entity::new(id, EntityKind::Rect, Point::new(x, y), Size::new(w, h));
        e.id = id;
        let mut doc = state.doc.lock().unwrap();
        // `allocate_id` returns `next_id` itself → pin it at `id`.
        doc.next_id = id;
        let assigned = doc.add(e);
        assert_eq!(assigned, id);
    }

    fn select(state: &AppState, ids: &[u64]) {
        *state.selection.lock().unwrap() = ids.to_vec();
    }

    fn instance_of(state: &AppState, id: u64) -> PrototypeRef {
        state
            .doc
            .lock()
            .unwrap()
            .get(id)
            .unwrap()
            .prototype
            .clone()
            .expect("entity is a prototype instance")
    }

    fn make_prototype_with_props(state: &AppState) -> (u64, u64) {
        let mut doc = state.doc.lock().unwrap();
        let proto = Prototype {
            id: 0,
            name: "gauge".into(),
            source: "class Gauge {}".into(),
            drawing: vec![Entity::new(0, EntityKind::Rect, Point::new(0., 0.), Size::new(100., 50.))],
            properties: vec![
                PrototypeProperty {
                    key: "threshold".into(),
                    label: "Threshold".into(),
                    kind: firecanvas_core::PropKind::Number,
                    default: json!(40),
                    scope: PropertyScope::Instance,
                },
                PrototypeProperty {
                    key: "unit".into(),
                    label: "Unit".into(),
                    kind: firecanvas_core::PropKind::Enum {
                        options: vec!["C".into(), "F".into()],
                    },
                    default: json!("C"),
                    scope: PropertyScope::Prototype,
                },
            ],
            hotspots: vec![HotspotDef {
                key: "pointer".into(),
                label: "Pointer".into(),
                reference: [5.0, 0.0],
                mode: HotspotMode::Instance,
            }],
        };
        let proto_id = doc.add_prototype(proto);
        let inst = doc.add(Entity {
            kind: EntityKind::Scripted,
            anchor: Point::new(0., 0.),
            size: Size::new(100., 50.),
            prototype: Some(PrototypeRef { prototype: proto_id, ..Default::default() }),
            ..Entity::default()
        });
        (proto_id, inst)
    }

    // ------------------------------------------------- create_from_selection

    #[test]
    fn create_from_selection_moves_entities_into_drawing() {
        let state = AppState::new();
        seed_rect(&state, 1, 10.0, 20.0, 100.0, 50.0);
        seed_rect(&state, 2, 60.0, 40.0, 100.0, 50.0);
        select(&state, &[1, 2]);

        let result = create_from_selection(&state, "pair").unwrap();
        let doc = state.doc.lock().unwrap();

        // Selection replaced by exactly one instance at the bounding box.
        assert_eq!(doc.entities.len(), 1);
        assert_eq!(doc.get(1), None);
        assert_eq!(doc.get(2), None);
        let inst = doc.get(result.instance_id).unwrap();
        assert_eq!(inst.kind, EntityKind::Scripted);
        assert_eq!(inst.anchor, Point::new(10.0, 20.0));
        assert_eq!(inst.size, Size::new(150.0, 70.0));
        // Prototype: drawing re-anchored to local coords, renumbered.
        let proto = doc.prototype(result.prototype_id).unwrap();
        assert_eq!(proto.name, "pair");
        assert_eq!(proto.drawing.len(), 2);
        assert_eq!(proto.drawing[0].anchor, Point::new(0.0, 0.0));
        assert_eq!(proto.drawing[1].anchor, Point::new(50.0, 20.0));
        assert_eq!(proto.drawing[0].id, 0);
        assert_eq!(proto.drawing[1].id, 1);
        // Selection cleared.
        drop(doc);
        assert!(state.selection.lock().unwrap().is_empty());
    }

    #[test]
    fn create_from_selection_shifts_ink_points_and_requires_selection() {
        let state = AppState::new();
        // ink entity with absolute points
        let mut ink = Entity::new(1, EntityKind::Ink, Point::new(100.0, 100.0), Size::new(50.0, 30.0));
        ink.data = json!([[100.0, 100.0], [150.0, 130.0]]);
        {
            let mut doc = state.doc.lock().unwrap();
            doc.next_id = 1; // ink gets id 1 (allocate_id returns next_id)
            doc.add(ink);
        }
        select(&state, &[1]);

        // empty selection errors
        let empty_state = AppState::new();
        assert!(create_from_selection(&empty_state, "x").is_err());

        let result = create_from_selection(&state, "stroke").unwrap();
        let doc = state.doc.lock().unwrap();
        let drawing = &doc.prototype(result.prototype_id).unwrap().drawing;
        assert_eq!(drawing[0].data, json!([[0.0, 0.0], [50.0, 30.0]]));
        assert_eq!(drawing[0].anchor, Point::new(0.0, 0.0));
    }

    #[test]
    fn create_from_selection_prefills_instance_defaults() {
        let state = AppState::new();
        seed_rect(&state, 1, 0.0, 0.0, 10.0, 10.0);
        select(&state, &[1]);
        // Give the new prototype declared properties by patching it after
        // creation, then instantiate a second time and check prefill.
        let r = create_from_selection(&state, "p").unwrap();
        prototype_update(
            &state,
            r.prototype_id,
            &PrototypeUpdatePatch {
                properties: Some(vec![PrototypeProperty {
                    key: "alpha".into(),
                    label: "Alpha".into(),
                    kind: firecanvas_core::PropKind::Number,
                    default: json!(7),
                    scope: PropertyScope::Instance,
                }]),
                ..Default::default()
            },
        )
        .unwrap();
        let second = instantiate(&state, r.prototype_id, 50.0, 50.0).unwrap();
        let inst = instance_of(&state, second);
        assert_eq!(inst.property_values["alpha"], json!(7));
        // The original instance created before the property existed: no
        // stale override — resolves the default.
        let first = instance_of(&state, r.instance_id);
        assert!(first.property_values.get("alpha").is_none());
        {
            let proto = state.doc.lock().unwrap().prototype(r.prototype_id).unwrap().clone();
            assert_eq!(first.resolved_properties(&proto)["alpha"], json!(7));
        }
    }

    // --------------------------------------------------------------- update

    #[test]
    fn prototype_update_applies_fields_and_reports_all_instances() {
        let state = AppState::new();
        let (proto_id, inst) = make_prototype_with_props(&state);

        let affected = prototype_update(
            &state,
            proto_id,
            &PrototypeUpdatePatch {
                name: Some("renamed".into()),
                source: Some("class Gauge2 {}".into()),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(affected, vec![inst]);
        {
            let doc = state.doc.lock().unwrap();
            let p = doc.prototype(proto_id).unwrap();
            assert_eq!(p.name, "renamed");
            assert_eq!(p.source, "class Gauge2 {}");
            assert_eq!(p.properties.len(), 2); // untouched by this patch
            assert_eq!(p.hotspots.len(), 1);
        }

        // unknown prototype errors
        assert!(prototype_update(&state, 999, &PrototypeUpdatePatch::default()).is_err());
    }

    #[test]
    fn prototype_update_replaces_properties_and_prunes_overrides() {
        let state = AppState::new();
        let (proto_id, inst) = make_prototype_with_props(&state);
        // instance override of "threshold"
        property_set(
            &state,
            Some(inst),
            None,
            "threshold",
            &json!(99),
        )
        .unwrap();
        assert_eq!(instance_of(&state, inst).property_values["threshold"], json!(99));

        // Replace properties: threshold gone, "alpha" appears.
        prototype_update(
            &state,
            proto_id,
            &PrototypeUpdatePatch {
                properties: Some(vec![PrototypeProperty {
                    key: "alpha".into(),
                    label: "Alpha".into(),
                    kind: firecanvas_core::PropKind::Number,
                    default: json!(1),
                    scope: PropertyScope::Instance,
                }]),
                ..Default::default()
            },
        )
        .unwrap();
        let inst_ref = instance_of(&state, inst);
        assert!(inst_ref.property_values.get("threshold").is_none(), "stale override pruned");

        // Replace hotspots: "pointer" gone → memorized current pruned.
        prototype_update(
            &state,
            proto_id,
            &PrototypeUpdatePatch {
                hotspots: Some(vec![HotspotDef {
                    key: "pivot".into(),
                    label: "Pivot".into(),
                    reference: [1.0, 2.0],
                    mode: HotspotMode::Prototype,
                }]),
                ..Default::default()
            },
        )
        .unwrap();
        let inst_ref = instance_of(&state, inst);
        assert!(inst_ref.hotspot_current.get("pointer").is_none(), "stale current pruned");
    }

    // --------------------------------------------------------------- delete

    #[test]
    fn prototype_delete_removes_instances_and_keeps_others() {
        let state = AppState::new();
        let (proto_id, inst) = make_prototype_with_props(&state);
        seed_rect(&state, 100, 0.0, 0.0, 10.0, 10.0);
        select(&state, &[inst]);

        let deleted = prototype_delete(&state, proto_id).unwrap();
        assert_eq!(deleted, vec![inst]);
        let doc = state.doc.lock().unwrap();
        assert!(doc.prototype(proto_id).is_none());
        assert!(doc.get(inst).is_none());
        assert!(doc.get(100).is_some(), "unrelated entity untouched");
        drop(doc);
        assert!(state.selection.lock().unwrap().is_empty(), "selection pruned");

        assert!(prototype_delete(&state, proto_id).is_err());
    }

    // ---------------------------------------------------------- instantiate

    #[test]
    fn instantiate_places_instance_sized_by_drawing() {
        let state = AppState::new();
        let (proto_id, _) = make_prototype_with_props(&state);

        let id = instantiate(&state, proto_id, 30.0, 40.0).unwrap();
        let doc = state.doc.lock().unwrap();
        let e = doc.get(id).unwrap();
        assert_eq!(e.kind, EntityKind::Scripted);
        assert_eq!(e.anchor, Point::new(30.0, 40.0));
        // drawing = one 100×50 rect at 0,0 → instance size 100×50
        assert_eq!(e.size, Size::new(100.0, 50.0));
        drop(doc);
        let r = instance_of(&state, id);
        assert_eq!(r.prototype, proto_id);

        // unknown prototype errors
        assert!(instantiate(&state, 999, 0.0, 0.0).is_err());

        // empty-drawing prototype → fallback size
        let _ = create_from_selection(&state, "empty"); // nothing selected → error
        let mut doc = state.doc.lock().unwrap();
        let empty_id = doc.add_prototype(Prototype {
            id: 0,
            name: "empty".into(),
            source: String::new(),
            drawing: Vec::new(),
            properties: Vec::new(),
            hotspots: Vec::new(),
        });
        drop(doc);
        let id = instantiate(&state, empty_id, 0.0, 0.0).unwrap();
        assert_eq!(state.doc.lock().unwrap().get(id).unwrap().size, Size::new(200.0, 150.0));
    }

    // --------------------------------------------------------- property.set

    #[test]
    fn property_set_instance_scope_writes_only_that_instance() {
        let state = AppState::new();
        let (proto_id, inst) = make_prototype_with_props(&state);
        let inst2 = instantiate(&state, proto_id, 200.0, 0.0).unwrap();

        let outcome = property_set(&state, Some(inst), None, "threshold", &json!(85)).unwrap();
        assert_eq!(outcome, PropertySetOutcome::Instance(inst));
        assert_eq!(instance_of(&state, inst).property_values["threshold"], json!(85));
        // the other instance untouched (keeps its prefilled default)
        assert_eq!(instance_of(&state, inst2).property_values["threshold"], json!(40));
        // prototype default untouched
        assert_eq!(
            state.doc.lock().unwrap().prototype(proto_id).unwrap()
                .property("threshold").unwrap().default,
            json!(40)
        );
    }

    #[test]
    fn property_set_prototype_scope_updates_default_and_clears_overrides() {
        let state = AppState::new();
        let (proto_id, inst) = make_prototype_with_props(&state);
        let inst2 = instantiate(&state, proto_id, 200.0, 0.0).unwrap();
        // Plant an instance override of the Prototype-scope key by hand
        // (property_set would route a "unit" edit to the shared default —
        // scope comes from the declaration).
        {
            let mut doc = state.doc.lock().unwrap();
            doc.get_mut(inst2)
                .unwrap()
                .prototype
                .as_mut()
                .unwrap()
                .property_values
                .insert("unit".into(), json!("F"));
        }
        assert_eq!(instance_of(&state, inst2).property_values["unit"], json!("F"));

        let outcome = property_set(&state, None, Some(proto_id), "unit", &json!("F")).unwrap();
        assert_eq!(outcome, PropertySetOutcome::Prototype(vec![inst, inst2]));

        let doc = state.doc.lock().unwrap();
        assert_eq!(doc.prototype(proto_id).unwrap().property("unit").unwrap().default, json!("F"));
        drop(doc);
        // overrides cleared on ALL instances → everyone resolves the new value
        for id in [inst, inst2] {
            let r = instance_of(&state, id);
            assert!(r.property_values.get("unit").is_none(), "override cleared on {id}");
            let proto = state.doc.lock().unwrap().prototype(proto_id).unwrap().clone();
            assert_eq!(r.resolved_properties(&proto)["unit"], json!("F"));
        }
    }

    #[test]
    fn property_set_validates_and_errors_clearly() {
        let state = AppState::new();
        let (proto_id, inst) = make_prototype_with_props(&state);

        // undeclared key
        assert!(property_set(&state, Some(inst), None, "nope", &json!(1)).is_err());
        // wrong type for the declared kind
        assert!(property_set(&state, Some(inst), None, "threshold", &json!("hot")).is_err());
        // enum outside options
        assert!(property_set(&state, Some(inst), None, "unit", &json!("K")).is_err());
        // Instance-scope property on the prototype directly → clear error
        assert!(property_set(&state, None, Some(proto_id), "threshold", &json!(5)).is_err());
        // non-instance entity
        seed_rect(&state, 100, 0.0, 0.0, 5.0, 5.0);
        assert!(property_set(&state, Some(100), None, "threshold", &json!(5)).is_err());
        // missing addressing
        assert!(property_set(&state, None, None, "threshold", &json!(5)).is_err());
        // nothing changed by the failed calls
        assert_eq!(
            state.doc.lock().unwrap().prototype(proto_id).unwrap().property("unit").unwrap().default,
            json!("C")
        );
    }

    // ----------------------------------------------------------- hotspot.set

    #[test]
    fn hotspot_set_instance_current_and_prototype_reference() {
        let state = AppState::new();
        let (proto_id, inst) = make_prototype_with_props(&state);
        let inst2 = instantiate(&state, proto_id, 200.0, 0.0).unwrap();

        // instance current point
        let outcome = hotspot_set(&state, Some(inst), None, "pointer", [12.0, 34.0]).unwrap();
        assert_eq!(outcome, HotspotSetOutcome::Instance(inst));
        let r = instance_of(&state, inst);
        assert_eq!(r.hotspot_current["pointer"], [12.0, 34.0]);
        // only that instance memorized it
        assert!(instance_of(&state, inst2).hotspot_current.get("pointer").is_none());

        // prototype reference move affects all instances
        let outcome = hotspot_set(&state, None, Some(proto_id), "pointer", [1.0, 2.0]).unwrap();
        assert_eq!(outcome, HotspotSetOutcome::Prototype(vec![inst, inst2]));
        assert_eq!(
            state.doc.lock().unwrap().prototype(proto_id).unwrap().hotspot("pointer").unwrap().reference,
            [1.0, 2.0]
        );
        // inst keeps its memorized current; inst2 falls back to the new reference
        assert_eq!(instance_of(&state, inst).hotspot_current["pointer"], [12.0, 34.0]);
        let proto = state.doc.lock().unwrap().prototype(proto_id).unwrap().clone();
        assert_eq!(instance_of(&state, inst2).resolved_hotspots(&proto)["pointer"], [1.0, 2.0]);
    }

    #[test]
    fn hotspot_set_errors_clearly() {
        let state = AppState::new();
        let (proto_id, inst) = make_prototype_with_props(&state);
        // undeclared hotspot
        assert!(hotspot_set(&state, Some(inst), None, "nope", [0.0, 0.0]).is_err());
        // non-finite point
        assert!(hotspot_set(&state, Some(inst), None, "pointer", [f32::NAN, 0.0]).is_err());
        // non-instance entity
        seed_rect(&state, 100, 0.0, 0.0, 5.0, 5.0);
        assert!(hotspot_set(&state, Some(100), None, "pointer", [0.0, 0.0]).is_err());
        // missing addressing
        assert!(hotspot_set(&state, None, None, "pointer", [0.0, 0.0]).is_err());
        // Prototype-mode hotspot has no per-instance current — add one and try
        {
            let mut doc = state.doc.lock().unwrap();
            doc.prototype_mut(proto_id).unwrap().hotspots.push(HotspotDef {
                key: "pivot".into(),
                label: "Pivot".into(),
                reference: [0.0, 0.0],
                mode: HotspotMode::Prototype,
            });
        }
        let err = hotspot_set(&state, Some(inst), None, "pivot", [1.0, 1.0]).unwrap_err();
        assert!(err.contains("Prototype-mode"), "{err}");
        // …but the prototype reference move works for it
        assert!(hotspot_set(&state, None, Some(proto_id), "pivot", [3.0, 3.0]).is_ok());
    }

    // ----------------------------------------------------------- dispatchable

    #[test]
    fn dispatchable_covers_plain_scripted_and_instances() {
        let state = AppState::new();
        let (proto_id, inst) = make_prototype_with_props(&state);
        // instance of a prototype with a source → dispatchable
        assert!(dispatchable(&state, inst));
        // plain scripted entity with source → dispatchable
        let mut e = Entity::new(50, EntityKind::Scripted, Point::new(0., 0.), Size::new(10., 10.));
        e.script = Some(firecanvas_core::ScriptData {
            source: "class X {}".into(),
            class_name: "X".into(),
        });
        {
            let mut doc = state.doc.lock().unwrap();
            doc.next_id = 50;
            doc.add(e);
        }
        assert!(dispatchable(&state, 50));
        // prototype with empty source → not dispatchable
        prototype_update(&state, proto_id, &PrototypeUpdatePatch {
            source: Some(String::new()),
            ..Default::default()
        }).unwrap();
        assert!(!dispatchable(&state, inst));
        // missing entity → false
        assert!(!dispatchable(&state, 999));
    }
}
