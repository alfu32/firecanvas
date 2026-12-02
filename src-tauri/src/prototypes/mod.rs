//! Prototype & instance operations — the M16 tree-model rework of the M14.2
//! ops layer (DESIGN §5.4, DECISIONS D-025; TASKS 16.2).
//!
//! Same contract as [`crate::ops`]: single mutation layer over
//! `firecanvas-core`; pure document state in/out. **Notifications are not
//! sent here** — the callers ([`crate::commands`]) emit `document-changed`,
//! the RPC `document_changed { worker: "external", tick: 0 }` and the
//! `run_script` re-dispatches (D-018/D-021 origin-tagging contract: user ops
//! are `external`, tick 0). Each op documents which *placements* it affected
//! so the caller can re-dispatch exactly those (D-022 changed-trigger
//! semantics over the tree).
//!
//! Model (§5.4): instances are [`InstanceNode`] placements in a tree —
//! `Document.instances` (root scene) + `Prototype.children` (definition-owned,
//! shared by all instances). Instances are NOT entities; identity is
//! [`InstanceId`]. Everything below addresses instances through the core tree
//! helpers (`find_instance` / `remove_instance` / `occurrences_of`).
//!
//! Binding choices made here (all within DESIGN §5.4's freedom):
//!
//! - **`create_from_selection`** moves the selected entities into the new
//!   prototype's `drawing`, re-anchored to prototype-local coordinates
//!   (shifted by the selection's bounding-box origin) and renumbered (0..n).
//!   The selection is replaced by **one root** [`InstanceNode`] whose origin
//!   is the bounding-box origin (identity axes — bbox-fit, since the drawing
//!   is re-anchored to the local origin).
//! - **`instantiate`** is bbox-fit at (`x`, `y`): the placement origin is
//!   offset by the drawing's local bbox min, so the placed content's bounding
//!   box starts at the requested point.
//! - **`prototype.delete` deletes every placement anywhere** (D-022 binding,
//!   now recursive over the tree — root placements *and* placements inside
//!   other prototypes' definitions).
//! - **`Prototype`-scope property set** writes the prototype's `default`
//!   **and clears every placement's override of that key, recursively** —
//!   propagation is real (instance values would otherwise win over the
//!   default per the dual-scope rule and silently swallow it).
//! - **Hotspot set** on an instance writes `hotspot_values[key]` (instance
//!   current, prototype-local) and is only valid for `Instance`-mode
//!   hotspots; on the prototype it moves the hotspot's `reference`.
//! - **Edit-context confinement**: while `Document.edit_context` is set,
//!   instance mutations are confined to the edited prototype's immediate
//!   child placements ([`Document::is_instance_within_edit_context`]);
//!   outside targets are rejected with a clear error. Entity mutations are
//!   confined in [`crate::ops`].

pub mod cache;
pub mod interface;
pub mod library;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, HashMap, HashSet};

use serde::Deserialize;
use serde_json::Value;

use firecanvas_core::{
    resolve_definition, Document, Entity, EntityId, EntityKind, HotspotDef, InstanceId,
    InstanceNode, Point, Prototype, PrototypeId, PrototypeProperty, SelectionTarget,
};

use crate::state::AppState;

/// Placements affected by one prototype op — the [`InstanceId`]s the caller
/// re-dispatches (`run_script`) and the ones a delete/stop applies to.
/// Document order (root placements first, then definition-owned ones).
pub type Affected = Vec<InstanceId>;

/// Result of [`create_from_selection`]: the new prototype plus the single
/// root instance that replaced the selection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub struct CreateFromSelectionResult {
    pub prototype_id: PrototypeId,
    pub instance_id: InstanceId,
}

/// Partial patch for [`prototype_update`] — absent fields are untouched.
/// Wire shape of the `prototype.update` command args (DESIGN §5.3/§5.4: name
/// / source / drawing / properties / hotspots; the id cannot change).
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
    /// Replaces the slot definitions (links to removed slots are dropped).
    pub slots: Option<Vec<firecanvas_core::SlotDef>>,
}

impl PrototypeUpdatePatch {
    /// Field by field, `self` where it carries a value, else `other`.
    pub fn or(self, other: Self) -> Self {
        // exhaustive on purpose: a new field must be merged here
        Self {
            name: self.name.or(other.name),
            source: self.source.or(other.source),
            drawing: self.drawing.or(other.drawing),
            properties: self.properties.or(other.properties),
            hotspots: self.hotspots.or(other.hotspots),
            slots: self.slots.or(other.slots),
        }
    }
}

/// `prototype.list` item (§5.4 wire): the prototype plus its recursive
/// occurrence count. `external` is always `false` (M16 has no xrefs yet —
/// D-025 deferred them; the field is pinned so the UI can render the badge).
#[derive(Debug, Clone, serde::Serialize)]
pub struct PrototypeListEntry {
    #[serde(flatten)]
    pub prototype: Prototype,
    pub occurrences: usize,
    pub external: bool,
}

/// `prototype.tree` payload (§5.4 wire): the root-scene placements plus the
/// definition-owned children of every prototype (string-keyed by prototype
/// id — JSON object keys are strings).
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct InstanceTree {
    pub root: Vec<InstanceNode>,
    pub prototypes: BTreeMap<String, Vec<InstanceNode>>,
}

// ---------------------------------------------------------------------------
// Tree helpers (shared by the ops below)
// ---------------------------------------------------------------------------

/// Every placement id of `prototype` in the whole tree, recursively (root
/// placements first, then definition-owned ones — including placements nested
/// inside other definitions). Cycle-guarded.
pub fn all_placements_of(doc: &Document, prototype: PrototypeId) -> Vec<InstanceId> {
    let mut out = Vec::new();
    let mut visited = HashSet::new();
    for node in &doc.instances {
        collect_placements(doc, node, prototype, &mut visited, &mut out);
    }
    for p in &doc.prototypes {
        if visited.insert(p.id) {
            for node in &p.children {
                collect_placements(doc, node, prototype, &mut visited, &mut out);
            }
        }
    }
    out
}

fn collect_placements(
    doc: &Document,
    node: &InstanceNode,
    prototype: PrototypeId,
    visited: &mut HashSet<PrototypeId>,
    out: &mut Vec<InstanceId>,
) {
    if node.prototype == prototype {
        out.push(node.id);
    }
    if visited.insert(node.prototype) {
        if let Some(p) = doc.prototype(node.prototype) {
            for child in &p.children {
                collect_placements(doc, child, prototype, visited, out);
            }
        }
    }
}

/// Every instance node id in the document (root placements first, then all
/// definition-owned ones, preorder). Cycle-guarded.
pub fn all_nodes(doc: &Document) -> Vec<InstanceId> {
    let mut out = Vec::new();
    let mut visited = HashSet::new();
    for node in &doc.instances {
        collect_nodes(doc, node, &mut visited, &mut out);
    }
    for p in &doc.prototypes {
        if visited.insert(p.id) {
            for node in &p.children {
                collect_nodes(doc, node, &mut visited, &mut out);
            }
        }
    }
    out
}

fn collect_nodes(
    doc: &Document,
    node: &InstanceNode,
    visited: &mut HashSet<PrototypeId>,
    out: &mut Vec<InstanceId>,
) {
    out.push(node.id);
    if visited.insert(node.prototype) {
        if let Some(p) = doc.prototype(node.prototype) {
            for child in &p.children {
                collect_nodes(doc, child, visited, out);
            }
        }
    }
}

/// Prune per-instance leftovers of removed declared keys across the whole
/// tree for every placement of `prototype` (dead data otherwise).
fn prune_instance_leftovers(doc: &mut Document, prototype: PrototypeId) {
    let declared_props: Vec<String> = doc
        .prototype(prototype)
        .map(|p| p.properties.iter().map(|p| p.key.clone()).collect())
        .unwrap_or_default();
    let declared_hotspots: Vec<String> = doc
        .prototype(prototype)
        .map(|p| p.hotspots.iter().map(|h| h.key.clone()).collect())
        .unwrap_or_default();
    for id in all_nodes(doc) {
        let Some(node) = doc.find_instance_mut(id) else { continue };
        if node.prototype != prototype {
            continue;
        }
        node.property_values.retain(|k, _| declared_props.contains(k));
        node.hotspot_values.retain(|k, _| declared_hotspots.contains(k));
    }
}

/// Reject instance mutations outside the active edit context (§5.4: confined
/// to the edited prototype's drawing + its immediate child placements).
fn confinement_error(doc: &Document, instance_id: InstanceId) -> Result<(), String> {
    if let Some(ctx) = doc.edit_context {
        if !doc.is_instance_within_edit_context(instance_id, ctx) {
            return Err(format!(
                "instance {instance_id} is outside the edit context (prototype {ctx}) — \
                 only its immediate child placements are editable in place"
            ));
        }
    }
    Ok(())
}

/// The instance-scope property defaults of `prototype_id` (the prefilled
/// `property_values` map — a fresh instance starts fully resolved from the
/// prototype's defaults, storing only Instance-scope values).
fn instance_defaults(doc: &Document, prototype_id: PrototypeId) -> HashMap<String, Value> {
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

/// Bbox-fit placement origin for a placement of `prototype` whose content
/// should start at (`x`, `y`): the drawing's local bbox min is subtracted so
/// the placed bounding box's top-left lands exactly on the point (identity
/// for drawings already anchored at the local origin; (`x`, `y`) itself for
/// an empty drawing).
fn bbox_fit_origin(doc: &Document, prototype: PrototypeId, x: f32, y: f32) -> [f32; 2] {
    let Some(p) = doc.prototype(prototype) else { return [x, y] };
    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    for e in &p.drawing {
        let b = e.bounds();
        min_x = min_x.min(b.origin.x);
        min_y = min_y.min(b.origin.y);
    }
    if min_x.is_finite() {
        [x - min_x, y - min_y]
    } else {
        [x, y]
    }
}

// ---------------------------------------------------------------------------
// Ops
// ---------------------------------------------------------------------------

/// **Prototype from selection** (DESIGN §5.4 UI, TASKS 16.2): move the
/// currently selected entities into a new prototype's base drawing and
/// replace them with one root instance of it (bbox-fit at the box origin).
///
/// The prototype starts with an empty script source (the user authors it in
/// the prototype editor), no properties/hotspots and no child placements.
/// Only entity targets are picked (selected instances are ignored); errors
/// when no entity is selected or a selected entity no longer exists.
pub fn create_from_selection(state: &AppState, name: &str) -> Result<CreateFromSelectionResult, String> {
    let selected: Vec<SelectionTarget> = state
        .selection
        .lock()
        .expect("selection mutex poisoned")
        .clone();

    let mut doc = state.doc.lock().expect("document mutex poisoned");

    // Snapshot the selected entities (document order, deduplicated).
    let mut picked: Vec<Entity> = Vec::new();
    for target in &selected {
        let SelectionTarget::Entity { id } = target else { continue };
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

    // Move into the prototype's drawing: prototype-local coords + fresh ids
    // (0..n — drawing entities are prototype-internal).
    let mut drawing = Vec::with_capacity(picked.len());
    for (i, mut e) in picked.into_iter().enumerate() {
        e.id = i as EntityId;
        e.anchor = Point::new(e.anchor.x - origin.x, e.anchor.y - origin.y);
        // lines, ink and paths carry absolute coordinates — shift them too
        e.map_points(|p| Point::new(p.x - origin.x, p.y - origin.y));
        drawing.push(e);
    }

    // Remove the picked entities from the document (and the selection).
    for target in &selected {
        if let SelectionTarget::Entity { id } = target {
            doc.remove(*id);
        }
    }
    drop(doc);
    state
        .selection
        .lock()
        .expect("selection mutex poisoned")
        .clear();

    // Create the prototype, then the replacing root instance (bbox-fit: the
    // drawing is re-anchored to the local origin → origin = box origin,
    // identity axes).
    let mut doc = state.doc.lock().expect("document mutex poisoned");
    let prototype = Prototype {
        id: 0, // assigned by add_prototype
        name: name.to_string(),
        source: String::new(),
        drawing,
        properties: Vec::new(),
        hotspots: Vec::new(),
        children: Vec::new(),
        ..Default::default()
    };
    let prototype_id = doc.add_prototype(prototype);
    let instance_id = doc.add_root_instance(prototype_id, [origin.x, origin.y]);
    Ok(CreateFromSelectionResult { prototype_id, instance_id })
}

/// All prototypes (the `prototype.list` read; the document snapshot carries
/// the same list inside `Document`). Items carry the recursive `occurrences`
/// count and `external: false` (§5.4 wire).
pub fn list(state: &AppState) -> Vec<PrototypeListEntry> {
    let doc = state.doc.lock().expect("document mutex poisoned");
    doc.prototypes
        .iter()
        .map(|p| PrototypeListEntry {
            occurrences: doc.occurrences_of(p.id),
            external: false,
            prototype: p.clone(),
        })
        .collect()
}

/// The `prototype.tree` read (§5.4): root placements + per-prototype
/// definition-owned children.
pub fn tree(state: &AppState) -> InstanceTree {
    let doc = state.doc.lock().expect("document mutex poisoned");
    InstanceTree {
        root: doc.instances.clone(),
        prototypes: doc
            .prototypes
            .iter()
            .map(|p| (p.id.to_string(), p.children.clone()))
            .collect(),
    }
}

/// Update a prototype's name/source/drawing/properties/hotspots (DESIGN
/// §5.3 "updates propagate", over the tree). Absent patch fields are
/// untouched. Replacing `properties`/`hotspots` prunes per-instance
/// leftovers of removed keys across every placement (overrides / memorized
/// currents for keys that no longer exist are dead data otherwise). Returns
/// the affected placements — **every occurrence recursively** (the script
/// source, drawing, properties and hotspots all feed what a script sees).
pub fn prototype_update(
    state: &AppState,
    id: PrototypeId,
    patch: &PrototypeUpdatePatch,
) -> Result<Affected, String> {
    {
        let mut doc = state.doc.lock().expect("document mutex poisoned");
        let mut changed_script = false;
        let prototype = doc
            .prototype_mut(id)
            .ok_or_else(|| format!("no prototype with id {id}"))?;

        if let Some(name) = &patch.name {
            prototype.name = name.clone();
        }
        if let Some(source) = &patch.source {
            if prototype.source != *source {
                // a different script: its snapshots are taken again
                prototype.snapshot = false;
                changed_script = true;
            }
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
        if let Some(slots) = &patch.slots {
            prototype.slots = slots.clone();
        }
        if changed_script {
            for node in all_nodes(&doc) {
                if let Some(n) = doc.find_instance_mut(node).filter(|n| n.prototype == id) {
                    n.captured = None;
                }
            }
        }
    } // prototype borrow + doc guard end here

    // Prune per-instance leftovers of removed declared keys (dead data).
    let mut doc = state.doc.lock().expect("document mutex poisoned");
    prune_instance_leftovers(&mut doc, id);
    doc.prune_links();
    // Every placement recursively is affected (definition edits re-dispatch
    // all of them — D-022 over the tree).
    Ok(all_placements_of(&doc, id))
}

/// Delete a prototype **and every placement of it anywhere in the tree**
/// (D-022 binding — the alternative, detaching placements, would leave
/// instances whose script lives nowhere). Recursive: root placements *and*
/// placements inside other prototypes' definitions. Returns the deleted
/// placement ids so the caller can stop their host scripts. Errors when the
/// prototype does not exist.
pub fn prototype_delete(
    state: &AppState,
    id: PrototypeId,
) -> Result<Affected, String> {
    let mut doc = state.doc.lock().expect("document mutex poisoned");
    if doc.prototype(id).is_none() {
        return Err(format!("no prototype with id {id}"));
    }
    let placements = all_placements_of(&doc, id);
    for instance in &placements {
        doc.remove_instance(*instance);
        // Keep the selection consistent (same contract as ops::delete_entity).
        state
            .selection
            .lock()
            .expect("selection mutex poisoned")
            .retain(|s| *s != SelectionTarget::Instance { id: *instance });
    }
    doc.remove_prototype(id);
    Ok(placements)
}

/// Place a new root instance of `prototype_id` at world position (`x`, `y`)
/// (DESIGN §5.4 "instantiate"), bbox-fit: the placement origin is offset by
/// the drawing's local bbox min so the placed content's box starts at the
/// point. `property_values` is prefilled with the `Instance`-scope defaults;
/// `Prototype`-scope properties resolve through the shared default at runtime.
pub fn instantiate(
    state: &AppState,
    prototype_id: PrototypeId,
    x: f32,
    y: f32,
) -> Result<InstanceId, String> {
    let mut doc = state.doc.lock().expect("document mutex poisoned");
    if doc.prototype(prototype_id).is_none() {
        return Err(format!("no prototype with id {prototype_id}"));
    }
    let origin = bbox_fit_origin(&doc, prototype_id, x, y);
    let mut node = InstanceNode::new(0, prototype_id, origin);
    node.property_values = instance_defaults(&doc, prototype_id);
    let id = doc.allocate_instance_id();
    node.id = id;
    doc.instances.push(node);
    Ok(id)
}

/// Move / re-transform an existing placement (`instance.transform`): origin
/// and/or axes, in the PARENT context's coordinates. Errors for unknown
/// instances and outside the active edit context.
pub fn instance_transform(
    state: &AppState,
    instance_id: InstanceId,
    origin: Option<[f32; 2]>,
    axis_u: Option<[f32; 2]>,
    axis_v: Option<[f32; 2]>,
) -> Result<(), String> {
    for candidate in [origin, axis_u, axis_v].into_iter().flatten() {
        if !candidate.iter().all(|v| v.is_finite()) {
            return Err("instance.transform: values must be finite".to_string());
        }
    }
    let mut doc = state.doc.lock().expect("document mutex poisoned");
    if doc.find_instance(instance_id).is_none() {
        return Err(format!("no instance with id {instance_id}"));
    }
    confinement_error(&doc, instance_id)?;
    let node = doc.find_instance_mut(instance_id).expect("checked above");
    if let Some(o) = origin {
        node.origin = o;
    }
    if let Some(u) = axis_u {
        node.axis_u = u;
    }
    if let Some(v) = axis_v {
        node.axis_v = v;
    }
    Ok(())
}

/// Delete one placement (`instance.delete`). Child placements belong to the
/// prototype definition and are shared, so removing the node removes only
/// the placement (not the definition's other content). Errors for unknown
/// instances and outside the active edit context. Returns whether a node was
/// removed.
pub fn instance_delete(state: &AppState, instance_id: InstanceId) -> Result<bool, String> {
    let mut doc = state.doc.lock().expect("document mutex poisoned");
    if doc.find_instance(instance_id).is_none() {
        return Ok(false);
    }
    confinement_error(&doc, instance_id)?;
    doc.remove_instance(instance_id);
    state
        .selection
        .lock()
        .expect("selection mutex poisoned")
        .retain(|s| *s != SelectionTarget::Instance { id: instance_id });
    Ok(true)
}

/// Add a child placement (`instance.add_child`): under `parent_instance_id`
/// (the child is appended to the parent's prototype definition — shared by
/// all instances of it), or under `parent_prototype_id` directly (the
/// in-place edit path). Bbox-fit at (`x`, `y`); cycle-guarded (a placement
/// that would make its own prototype a descendant of itself is rejected).
/// With an active edit context the parent must be the edited prototype.
pub fn instance_add_child(
    state: &AppState,
    parent_instance_id: Option<InstanceId>,
    parent_prototype_id: Option<PrototypeId>,
    child_prototype_id: PrototypeId,
    x: f32,
    y: f32,
) -> Result<InstanceId, String> {
    let mut doc = state.doc.lock().expect("document mutex poisoned");
    if doc.prototype(child_prototype_id).is_none() {
        return Err(format!("no prototype with id {child_prototype_id}"));
    }

    let owner: PrototypeId = match (parent_instance_id, parent_prototype_id) {
        (Some(parent), _) => {
            let owner = doc
                .find_instance(parent)
                .map(|n| n.prototype)
                .ok_or_else(|| format!("no instance with id {parent}"))?;
            if let Some(ctx) = doc.edit_context {
                if owner != ctx {
                    return Err(format!(
                        "instance {parent} belongs to prototype {owner}, which is not the \
                         edit context (prototype {ctx})"
                    ));
                }
            }
            owner
        }
        (None, Some(owner)) => {
            if let Some(ctx) = doc.edit_context {
                if owner != ctx {
                    return Err(format!(
                        "prototype {owner} is not the edit context (prototype {ctx})"
                    ));
                }
            }
            owner
        }
        (None, None) => {
            return Err(
                "instance.add_child requires parentInstanceId or prototypeId".to_string()
            )
        }
    };

    let origin = bbox_fit_origin(&doc, child_prototype_id, x, y);
    let id = doc
        .add_child_instance(owner, child_prototype_id, origin)
        .map_err(|e| match e {
            firecanvas_core::AddInstanceError::UnknownPrototype(p) => {
                format!("no prototype with id {p}")
            }
            firecanvas_core::AddInstanceError::UnknownParentInstance(i) => {
                format!("no instance with id {i}")
            }
            firecanvas_core::AddInstanceError::Cycle { prototypes } => format!(
                "instance.add_child rejected: placing prototype {} inside prototype {} \
                 would create a cycle ({:?})",
                child_prototype_id, owner, prototypes
            ),
        })?;
    Ok(id)
}

/// Enter in-place definition editing (`prototype.edit.enter`): sets
/// `Document.edit_context`. The selection is cleared (the UI re-selects
/// inside the context). Errors when the prototype does not exist.
pub fn edit_enter(state: &AppState, prototype_id: PrototypeId) -> Result<(), String> {
    let mut doc = state.doc.lock().expect("document mutex poisoned");
    if doc.prototype(prototype_id).is_none() {
        return Err(format!("no prototype with id {prototype_id}"));
    }
    doc.edit_context = Some(prototype_id);
    drop(doc);
    state
        .selection
        .lock()
        .expect("selection mutex poisoned")
        .clear();
    Ok(())
}

/// Exit in-place definition editing (`prototype.edit.exit`).
pub fn edit_exit(state: &AppState) {
    let mut doc = state.doc.lock().expect("document mutex poisoned");
    doc.edit_context = None;
}

/// Explode (`prototype.explode`, §5.4): replace the placement with its
/// resolved, now-ordinary content in the parent context (root placements →
/// `Document.entities`; definition-owned → the owner prototype's drawing;
/// children recursively into the same context). Script drawables are NOT
/// baked — they are reported in the outcome so the caller can stop their
/// host instances and warn. Errors for unknown instances and outside the
/// active edit context.
pub fn prototype_explode(
    state: &AppState,
    instance_id: InstanceId,
) -> Result<firecanvas_core::ExplodeOutcome, String> {
    let mut doc = state.doc.lock().expect("document mutex poisoned");
    if doc.find_instance(instance_id).is_none() {
        return Err(format!("no instance with id {instance_id}"));
    }
    confinement_error(&doc, instance_id)?;
    // A purely script-drawn object has no geometry to explode into — removing
    // the placement would silently delete what is on screen.
    let script_only = doc
        .find_instance(instance_id)
        .and_then(|n| doc.prototype(n.prototype))
        .is_some_and(|p| p.drawing.is_empty() && p.children.is_empty() && !p.source.is_empty());
    if script_only {
        return Err("prototype.explode: this object is drawn by its script; there is no static geometry to explode into".into());
    }
    firecanvas_core::explode_instance(&mut doc, instance_id)
        .map_err(|e| format!("prototype.explode: {e}"))
}

/// Outcome of a scoped [`property_set`].
#[derive(Debug, Clone, PartialEq)]
pub enum PropertySetOutcome {
    /// Instance scope: the value landed on the one placement.
    Instance(InstanceId),
    /// Prototype scope: the shared default changed and every placement's
    /// override of the key was cleared, recursively (real propagation).
    Prototype(Affected),
}

/// The root objects that have a run button (a `run` property of kind button):
/// the selected ones, or all. Each is a `(instance, key)` pair.
pub fn runnable(state: &AppState, selected_only: bool) -> Vec<InstanceId> {
    let selected: Vec<SelectionTarget> = state.selection.lock().expect("selection mutex poisoned").clone();
    let doc = state.doc.lock().expect("document mutex poisoned");
    doc.instances
        .iter()
        .filter(|node| {
            !selected_only || selected.contains(&SelectionTarget::Instance { id: node.id })
        })
        .filter(|node| {
            doc.prototype(node.prototype).is_some_and(|p| {
                p.property("run").is_some_and(|prop| matches!(prop.kind, firecanvas_core::PropKind::Button))
            })
        })
        .map(|node| node.id)
        .collect()
}

/// Press the run button of one object: its `run` property becomes the current
/// time in ms, always greater than the last press.
pub fn press_run(state: &AppState, instance: InstanceId) -> Result<PropertySetOutcome, String> {
    let last = {
        let doc = state.doc.lock().expect("document mutex poisoned");
        let node = doc.find_instance(instance).ok_or_else(|| format!("no instance with id {instance}"))?;
        let proto = doc.prototype(node.prototype).ok_or("prototype not found")?;
        node.resolved_properties(proto).get("run").and_then(Value::as_f64).unwrap_or(0.0)
    };
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as f64)
        .unwrap_or(0.0);
    property_set(state, Some(instance), None, "run", &serde_json::json!(now.max(last + 1.0)))
}

/// Scope-aware property set (DESIGN §5.3/§5.4). The scope comes from the
/// property's declaration in the prototype, not from the caller:
///
/// - `Instance` → writes `instance.property_values[key]`, affects only that
///   placement (its script gets `onUpdate` via the caller's re-dispatch).
/// - `Prototype` → writes the prototype's `default` **and clears every
///   placement's override of the key, recursively** (propagation — see the
///   module doc), affects all placements.
///
/// `instance_id` and `prototype_id` are alternative addressings: with an
/// instance the prototype is resolved through it (both scopes allowed); with
/// only a prototype, the property must be `Prototype`-scoped (an
/// `Instance`-scoped property has no shared value to change).
pub fn property_set(
    state: &AppState,
    instance_id: Option<InstanceId>,
    prototype_id: Option<PrototypeId>,
    key: &str,
    value: &Value,
) -> Result<PropertySetOutcome, String> {
    let mut doc = state.doc.lock().expect("document mutex poisoned");

    // Resolve the owning prototype (through the placement when given).
    let (owner_id, from_instance) = match (instance_id, prototype_id) {
        (Some(instance), _) => {
            let node = doc
                .find_instance(instance)
                .ok_or_else(|| format!("no instance with id {instance}"))?;
            (node.prototype, Some(instance))
        }
        (None, Some(proto)) => (proto, None),
        (None, None) => {
            return Err(
                "prototype.property.set requires instanceId or prototypeId".to_string(),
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
            confinement_error(&doc, instance)?;
            doc.find_instance_mut(instance)
                .expect("instance existed above")
                .property_values
                .insert(key.to_string(), value.clone());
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
            // Real propagation: drop every placement's override of this key
            // (recursively over the tree) so all instances resolve the new
            // default.
            let mut affected = Vec::new();
            for node_id in all_nodes(&doc) {
                let Some(node) = doc.find_instance_mut(node_id) else { continue };
                if node.prototype != owner_id {
                    continue;
                }
                node.property_values.remove(key);
                affected.push(node_id);
            }
            Ok(PropertySetOutcome::Prototype(affected))
        }
    }
}

/// Outcome of a scoped [`hotspot_set`].
#[derive(Debug, Clone, PartialEq)]
pub enum HotspotSetOutcome {
    /// Instance current point written (Instance-mode hotspot).
    Instance(InstanceId),
    /// Prototype reference moved; all placements are affected (Instance-mode
    /// hotspots fall back to the reference, Prototype-mode hotspots *are*
    /// the reference).
    Prototype(Affected),
}

/// Scope-aware hotspot set (DESIGN §5.3/§5.4).
///
/// - With `instance_id`: moves the hotspot's current point — the placement's
///   own (`hotspot_values[key]`, prototype-local) for `Instance` mode, the
///   shared one ([`HotspotDef::current`], affecting every placement) for
///   `Prototype` mode. This is the canvas-drag path (also
///   `model.set_hotspot`).
/// - With `prototype_id` (no instance): moves the hotspot's `reference`
///   (prototype-local; prototype editor path). Affects all placements.
pub fn hotspot_set(
    state: &AppState,
    instance_id: Option<InstanceId>,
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
        let owner = doc
            .find_instance(instance)
            .map(|n| n.prototype)
            .ok_or_else(|| format!("no instance with id {instance}"))?;
        let hotspot = doc
            .prototype(owner)
            .and_then(|p| p.hotspot(key))
            .ok_or_else(|| format!("prototype {owner} declares no hotspot '{key}'"))?
            .clone();
        confinement_error(&doc, instance)?;
        let definition = doc.prototype(owner).expect("prototype looked up above");
        let values = doc
            .find_instance(instance)
            .expect("instance existed above")
            .resolved_properties(definition);
        let offset = hotspot.anchor_offset(|k| values.get(k));
        let (x, y) = (x - offset[0], y - offset[1]);
        if hotspot.mode == firecanvas_core::HotspotMode::Prototype {
            let definition = doc.prototype_mut(owner).expect("prototype looked up above");
            for h in definition.hotspots.iter_mut().filter(|h| h.key == key) {
                h.current = Some([x, y]);
            }
            return Ok(HotspotSetOutcome::Prototype(all_placements_of(&doc, owner)));
        }
        doc.find_instance_mut(instance)
            .expect("instance existed above")
            .hotspot_values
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
        hotspot.current = None;
        let affected = all_placements_of(&doc, owner);
        return Ok(HotspotSetOutcome::Prototype(affected));
    }

    Err("prototype.hotspot.set requires instanceId or prototypeId".to_string())
}

/// Whether the entity is a scripted entity with a non-empty own script
/// source (the plain-script dispatch path — prototype instances do NOT live
/// here anymore; see [`instance_dispatchable`]).
pub fn dispatchable(state: &AppState, id: EntityId) -> bool {
    let doc = state.doc.lock().expect("document mutex poisoned");
    let Some(e) = doc.get(id) else { return false };
    if e.kind != EntityKind::Scripted {
        return false;
    }
    e.script.as_ref().is_some_and(|s| !s.source.is_empty())
}

/// [`dispatchable`] for placements: the placement exists and its prototype's
/// source is non-empty (used by the supervisor's dispatch pipeline).
pub fn instance_dispatchable(state: &AppState, id: InstanceId) -> bool {
    let doc = state.doc.lock().expect("document mutex poisoned");
    match doc.find_instance(id) {
        Some(node) => doc
            .prototype(node.prototype)
            .is_some_and(|p| !p.source.is_empty()),
        None => false,
    }
}

/// Resolved definition of a prototype (edit-context preview support — the
/// read-only resolution the UI lane renders in place). Errors for unknown
/// prototypes and placement cycles. Test-covered; reserved for 16.3's
/// in-place editing surface.
#[cfg_attr(not(test), allow(dead_code))]
pub fn resolved_definition(
    state: &AppState,
    prototype_id: PrototypeId,
) -> Result<firecanvas_core::ResolvedDefinition, String> {
    let doc = state.doc.lock().expect("document mutex poisoned");
    resolve_definition(&doc, prototype_id).map_err(|e| format!("resolve definition: {e}"))
}
