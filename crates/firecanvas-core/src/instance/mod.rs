//! Instance tree, hotspot operators, resolution & explode (DESIGN §5.4,
//! DECISIONS D-025).
//!
//! The M14 flat model (§5.3: `Scripted` entities carrying a `PrototypeRef`)
//! is **superseded**: instances are [`InstanceNode`] placements in a tree —
//! root placements live in `Document.instances`, nested placements are owned
//! by the prototype *definition* (`Prototype.children`) and are shared by all
//! instances of that prototype (meshcraft's "share child-layout templates"
//! direction). The `InstanceNode::children` field exists in the pinned wire
//! shape but is **reserved for future per-instance overrides**: M16 leaves it
//! empty and resolution ignores it.
//!
//! Storage invariant: every node lives in exactly one container —
//! `Document.instances` (root scene) or directly in some prototype's
//! `children` vec (definition-owned).
//!
//! Key invariants (binding):
//! - **Instances are not entities.** They have no entry in
//!   `Document.entities`; identity is [`InstanceId`].
//! - **Hotspot operators are derived, never accumulated.** An instance stores
//!   only `hotspot_values[key] = current`; resolution recomputes the affine
//!   operator from the immutable prototype definition + that value each time
//!   (meshcraft: "repeated motion must not accumulate deformation").
//! - **Cycles surface as errors**, never hangs: resolution tracks the
//!   prototype-id path and returns [`ResolveError::Cycle`].
//! - **Dual-scope property resolution kept** from §5.3: instance values win
//!   over live prototype defaults.

#[cfg(test)]
mod tests;

use crate::draw_list::DrawCmd;
use std::collections::{BTreeMap, HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::entity::Entity;
use crate::geometry::{Point, Rect, Size};
use crate::prototype::{HotspotDef, HotspotOperation, Prototype, PrototypeId};
use crate::{Document, EntityId};

/// Stable id of an [`InstanceNode`] within one document (allocated from
/// `Document::next_instance_id`).
pub type InstanceId = u64;

// ---------------------------------------------------------------------------
// InstanceNode
// ---------------------------------------------------------------------------

/// A placement of a prototype in a parent context (root scene, or another
/// prototype's definition). Instances are NOT entities (DESIGN §5.4).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct InstanceNode {
    pub id: InstanceId,
    pub prototype: PrototypeId,
    /// Placement in the PARENT context's coordinates: origin + basis axes
    /// (columns U,V of the 2×2 linear part). Defaults: [0,0], [1,0], [0,1].
    pub origin: [f32; 2],
    pub axis_u: [f32; 2],
    pub axis_v: [f32; 2],
    /// Instance-scope property values (override prototype defaults — §5.3).
    pub property_values: HashMap<String, serde_json::Value>,
    /// Instance-mode hotspot current points, PROTOTYPE-LOCAL coords (same
    /// convention as the v2 `hotspot_current`).
    pub hotspot_values: HashMap<String, [f32; 2]>,
    /// Reserved for future per-instance child overrides. M16 leaves this
    /// empty: nested placements belong to the prototype definition
    /// (`Prototype.children`) and are shared by all instances; resolution
    /// ignores this field.
    pub children: Vec<InstanceNode>,
    /// Instance-scope input slot values set by hand (D-028); a link wins.
    #[serde(skip_serializing_if = "HashMap::is_empty")]
    pub slot_values: HashMap<String, serde_json::Value>,
    /// What a snapshot instance produced; while present its script is not run.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub captured: Option<Capture>,
    /// What the object's script keeps between runs (`args.memory`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub memory: Option<serde_json::Value>,
    /// The last results of the object's outputs, shown again on opening.
    #[serde(skip_serializing_if = "HashMap::is_empty")]
    pub cache: HashMap<String, serde_json::Value>,
}

/// The result of a snapshot object's run (D-036), saved with the document.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Capture {
    pub draw: Vec<DrawCmd>,
    pub outputs: HashMap<String, serde_json::Value>,
    /// Milliseconds since the epoch.
    pub at: u64,
}

impl Default for InstanceNode {
    fn default() -> Self {
        Self {
            id: 0,
            prototype: 0,
            origin: [0.0, 0.0],
            axis_u: [1.0, 0.0],
            axis_v: [0.0, 1.0],
            property_values: HashMap::new(),
            hotspot_values: HashMap::new(),
            children: Vec::new(),
            slot_values: HashMap::new(),
            captured: None,
            memory: None,
            cache: HashMap::new(),
        }
    }
}

impl InstanceNode {
    pub fn new(id: InstanceId, prototype: PrototypeId, origin: [f32; 2]) -> Self {
        Self { id, prototype, origin, ..Default::default() }
    }

    /// The placement this node expresses, as a parent→local transform.
    pub fn placement(&self) -> Placement {
        Placement {
            origin: self.origin,
            axis_u: self.axis_u,
            axis_v: self.axis_v,
        }
    }

    /// Resolve the property values a script sees: instance values over
    /// prototype defaults (§5.3 rule, kept by D-025). Declared properties
    /// absent from both maps are omitted. Sorted by key for deterministic
    /// wire output.
    pub fn resolved_properties(&self, proto: &Prototype) -> BTreeMap<String, serde_json::Value> {
        let mut out = BTreeMap::new();
        for p in &proto.properties {
            let value = self
                .property_values
                .get(&p.key)
                .cloned()
                .unwrap_or_else(|| p.default.clone());
            out.insert(p.key.clone(), value);
        }
        out
    }

    /// Resolve the hotspot positions a script sees (§5.3, PROTOTYPE-LOCAL):
    /// `Instance`-mode hotspots resolve to the memorized current point,
    /// falling back to the reference; `Prototype`-mode hotspots resolve to
    /// the shared current point, else the reference. Sorted by key for deterministic wire output.
    pub fn resolved_hotspots(&self, proto: &Prototype) -> BTreeMap<String, [f32; 2]> {
        let mut out = BTreeMap::new();
        for h in &proto.hotspots {
            out.insert(h.key.clone(), h.resolved_current(&self.hotspot_values));
        }
        out
    }

    /// Whether `property_values` carries an explicit override for `key`.
    pub fn has_property_override(&self, key: &str) -> bool {
        self.property_values.contains_key(key)
    }
}

// ---------------------------------------------------------------------------
// Placement transform
// ---------------------------------------------------------------------------

/// A 2D affine placement: translation `origin` + 2×2 linear part given as the
/// basis columns `axis_u`, `axis_v`. A point `p` maps to
/// `origin + axis_u * p.x + axis_v * p.y`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Placement {
    pub origin: [f32; 2],
    pub axis_u: [f32; 2],
    pub axis_v: [f32; 2],
}

impl Default for Placement {
    fn default() -> Self {
        Self::identity()
    }
}

impl Placement {
    pub fn identity() -> Self {
        Self { origin: [0.0, 0.0], axis_u: [1.0, 0.0], axis_v: [0.0, 1.0] }
    }

    /// Map a point from this placement's local space into its parent space.
    pub fn apply_point(&self, p: [f32; 2]) -> [f32; 2] {
        [
            self.origin[0] + self.axis_u[0] * p[0] + self.axis_v[0] * p[1],
            self.origin[1] + self.axis_u[1] * p[0] + self.axis_v[1] * p[1],
        ]
    }

    /// Map a vector (direction/linear part only — no translation).
    pub fn apply_linear(&self, v: [f32; 2]) -> [f32; 2] {
        [
            self.axis_u[0] * v[0] + self.axis_v[0] * v[1],
            self.axis_u[1] * v[0] + self.axis_v[1] * v[1],
        ]
    }

    /// Compose two placements: `outer.compose(inner)` maps a point first by
    /// `inner` (child-local → outer-local), then by `outer` (→ grandparent).
    pub fn compose(&self, inner: &Placement) -> Placement {
        Placement {
            origin: self.apply_point(inner.origin),
            axis_u: self.apply_linear(inner.axis_u),
            axis_v: self.apply_linear(inner.axis_v),
        }
    }

    /// Decompose into `(uniform_scale, rotation_deg)` when the basis is a
    /// similarity (orthogonal, equal-length axes, no reflection). `None` for
    /// shearing/non-uniform placements, which the `Entity` representation
    /// (anchor + size + rotation) cannot express exactly — callers fall back
    /// to the lossy bbox fit in [`transform_entity_by_placement`].
    pub fn similarity(&self) -> Option<(f32, f32)> {
        let [ux, uy] = self.axis_u;
        let [vx, vy] = self.axis_v;
        let su = (ux * ux + uy * uy).sqrt();
        let sv = (vx * vx + vy * vy).sqrt();
        if su < 1e-9 {
            return None; // degenerate (zero) basis
        }
        let eps = 1e-3 * su.max(1.0);
        if (su - sv).abs() > eps || (ux * vx + uy * vy).abs() > eps {
            return None;
        }
        // Proper rotation: v must equal (-uy, ux) (no reflection).
        if (vx + uy).abs() > eps || (vy - ux).abs() > eps {
            return None;
        }
        Some((su, uy.atan2(ux).to_degrees()))
    }
}

/// Transform an entity (in place) by a placement. Exact for point-payload
/// entities (Line/Ink — every point is mapped). For anchor+size entities the
/// placement is decomposed as a similarity (uniform scale + rotation — see
/// [`Placement::similarity`]); shearing placements fall back to the lossy
/// bbox of the transformed bounds corners (rotation kept as-is) — documented
/// simplification, hit only by hand-crafted non-similarity axes.
pub fn transform_entity_by_placement(entity: &mut Entity, t: &Placement) {
    entity.map_points(|p| {
        let q = t.apply_point([p.x, p.y]);
        Point::new(q[0], q[1])
    });
    match t.similarity() {
        Some((scale, rot_deg)) => {
            let a = t.apply_point([entity.anchor.x, entity.anchor.y]);
            entity.anchor = Point::new(a[0], a[1]);
            entity.rotation_deg += rot_deg;
            entity.size.width *= scale;
            entity.size.height *= scale;
        }
        None => {
            // Lossy fallback: bbox of the transformed bounds corners.
            let mut pts = Vec::with_capacity(4);
            for c in entity.bounds().corners() {
                pts.push(t.apply_point([c.x, c.y]));
            }
            if let Some(b) = points_bbox(pts.into_iter()) {
                entity.anchor = b.origin;
                entity.size = b.size;
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Hotspot operators (derived, never accumulated)
// ---------------------------------------------------------------------------

/// The transform a hotspot operator induces in **prototype-local**
/// coordinates, derived from the immutable definition + the instance's
/// current point. Callers compose it with the instance placement: apply the
/// operator first (it lives in the prototype's local space), then the
/// placement.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum OperatorTransform {
    /// Move/Scale/Rotate: a similarity affine `p ↦ origin + u·p.x + v·p.y`.
    Affine(Placement),
    /// Stretch is piecewise (per-vertex side test) and not a single affine.
    Stretch {
        /// The hotspot's reference point (prototype-local).
        reference: [f32; 2],
        /// `current − reference` (prototype-local).
        delta: [f32; 2],
    },
}

impl OperatorTransform {
    pub fn apply_point(&self, p: [f32; 2]) -> [f32; 2] {
        match self {
            OperatorTransform::Affine(t) => t.apply_point(p),
            OperatorTransform::Stretch { reference, delta } => {
                if p[0] >= reference[0] {
                    [p[0] + delta[0], p[1] + delta[1]]
                } else {
                    p
                }
            }
        }
    }

    /// Apply to an entity (prototype drawing entity). See the per-kind rules
    /// in [`apply_stretch_to_entity`] for Stretch, and
    /// [`transform_entity_by_placement`] for the affine arm.
    pub fn apply_to_entity(&self, entity: &mut Entity) {
        match self {
            OperatorTransform::Affine(t) => transform_entity_by_placement(entity, t),
            OperatorTransform::Stretch { reference, delta } => {
                apply_stretch_to_entity(entity, *reference, *delta)
            }
        }
    }

    pub fn is_identity(&self) -> bool {
        match self {
            OperatorTransform::Affine(t) => *t == Placement::identity(),
            OperatorTransform::Stretch { delta, .. } => {
                delta[0].abs() < 1e-9 && delta[1].abs() < 1e-9
            }
        }
    }
}

/// Derive the operator transform for `hotspot` at `current`, about `pivot`.
///
/// **Pivot simplification (documented, D-025):** Scale/Rotate pivot on the
/// bbox center of the attached entity set — not on the hotspot reference
/// point and not per-vertex. Stretch is +X-directional for now (a direction
/// field may come later).
pub fn hotspot_operator_transform(
    hotspot: &HotspotDef,
    current: [f32; 2],
    pivot: [f32; 2],
) -> OperatorTransform {
    let reference = hotspot.reference;
    match hotspot.operation {
        HotspotOperation::Move => {
            let d = [current[0] - reference[0], current[1] - reference[1]];
            OperatorTransform::Affine(Placement {
                origin: d,
                axis_u: [1.0, 0.0],
                axis_v: [0.0, 1.0],
            })
        }
        HotspotOperation::Scale => {
            // Uniform scale about the pivot by |current−pivot| / |reference−pivot|.
            let dr = dist(reference, pivot);
            let dc = dist(current, pivot);
            let s = if dr < 1e-6 { 1.0 } else { dc / dr };
            OperatorTransform::Affine(Placement {
                origin: [pivot[0] - s * pivot[0], pivot[1] - s * pivot[1]],
                axis_u: [s, 0.0],
                axis_v: [0.0, s],
            })
        }
        HotspotOperation::Rotate => {
            // Rotate about the pivot by angle(current−pivot) − angle(reference−pivot).
            let d_ref = [reference[0] - pivot[0], reference[1] - pivot[1]];
            let d_cur = [current[0] - pivot[0], current[1] - pivot[1]];
            let a = d_cur[1].atan2(d_cur[0]) - d_ref[1].atan2(d_ref[0]);
            let (c, s) = (a.cos(), a.sin());
            // p' = pivot + R(p − pivot) = R·p + (pivot − R·pivot)
            let rp = [c * pivot[0] - s * pivot[1], s * pivot[0] + c * pivot[1]];
            OperatorTransform::Affine(Placement {
                origin: [pivot[0] - rp[0], pivot[1] - rp[1]],
                axis_u: [c, s],
                axis_v: [-s, c],
            })
        }
        HotspotOperation::Stretch => {
            let delta = [current[0] - reference[0], current[1] - reference[1]];
            OperatorTransform::Stretch { reference, delta }
        }
    }
}

/// Pure operator application (DESIGN §5.4): given the hotspot definition, the
/// instance's current point and the attached entities (mutable — exactly the
/// entities listed in `hotspot.attached`, prototype-local), applies the
/// derived operator. Never accumulates: the transform is recomputed from the
/// definition + `current` alone.
pub fn apply_hotspot_operator(hotspot: &HotspotDef, current: [f32; 2], attached: &mut [Entity]) {
    if attached.is_empty() {
        return;
    }
    let pivot = bbox_center(attached.iter().map(entity_bbox));
    let t = hotspot_operator_transform(hotspot, current, pivot);
    if t.is_identity() {
        return;
    }
    for e in attached.iter_mut() {
        t.apply_to_entity(e);
    }
}

/// Apply every declared hotspot operator of a prototype to its drawing, in
/// prototype-local coordinates, using the placing instance's
/// `hotspot_values`. `Prototype`-mode hotspots resolve to their reference
/// (shared current == reference ⇒ identity); `Instance`-mode ones to the
/// stored value, falling back to the reference.
pub fn apply_hotspot_operators(
    hotspots: &[HotspotDef],
    values: &HashMap<String, [f32; 2]>,
    drawing: &mut [Entity],
) {
    for h in hotspots {
        if h.attached.is_empty() {
            continue;
        }
        let current = h.resolved_current(values);
        let idxs: Vec<usize> = drawing
            .iter()
            .enumerate()
            .filter(|(_, e)| h.attached.contains(&e.id))
            .map(|(i, _)| i)
            .collect();
        if idxs.is_empty() {
            continue;
        }
        let pivot = bbox_center(idxs.iter().map(|&i| entity_bbox(&drawing[i])));
        let t = hotspot_operator_transform(h, current, pivot);
        if t.is_identity() {
            continue;
        }
        for &i in &idxs {
            t.apply_to_entity(&mut drawing[i]);
        }
    }
}

/// Stretch semantics (documented simplifications): point-payload entities
/// (Line/Ink) transform **per vertex** — every vertex on the +X side of
/// `reference` (inclusive boundary) translates by `delta`. Box-like entities
/// (anchor+size) cannot represent the shear a straddling box would need, so
/// they move or stay as a unit: translated iff their bounds center is on the
/// +X side of `reference`.
fn apply_stretch_to_entity(entity: &mut Entity, reference: [f32; 2], delta: [f32; 2]) {
    if entity.outline().is_some() {
        entity.map_points(|p| {
            if p.x >= reference[0] { Point::new(p.x + delta[0], p.y + delta[1]) } else { p }
        });
        return;
    }
    let center = entity.bounds().center();
    if center.x >= reference[0] {
        entity.anchor.x += delta[0];
        entity.anchor.y += delta[1];
    }
}

// ---------------------------------------------------------------------------
// Geometry helpers
// ---------------------------------------------------------------------------

fn dist(a: [f32; 2], b: [f32; 2]) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)).sqrt()
}

/// Geometric bbox of an entity: the actual point cloud for Line/Ink (their
/// `anchor`/`size` may lag the recorded points), the bounds otherwise.
pub fn entity_bbox(entity: &Entity) -> Rect {
    if let Some(points) = entity.outline() {
        if let Some(rect) = points_bbox(points.iter().map(|p| [p.x, p.y])) {
            return rect;
        }
    }
    entity.bounds()
}

fn points_bbox(points: impl Iterator<Item = [f32; 2]>) -> Option<Rect> {
    let mut min = [f32::MAX; 2];
    let mut max = [f32::MIN; 2];
    let mut any = false;
    for p in points {
        any = true;
        for i in 0..2 {
            min[i] = min[i].min(p[i]);
            max[i] = max[i].max(p[i]);
        }
    }
    if !any {
        return None;
    }
    Some(Rect {
        origin: Point::new(min[0], min[1]),
        size: Size::new(max[0] - min[0], max[1] - min[1]),
    })
}

fn bbox_center(rects: impl Iterator<Item = Rect>) -> [f32; 2] {
    let mut min = [f32::MAX; 2];
    let mut max = [f32::MIN; 2];
    let mut any = false;
    for r in rects {
        any = true;
        min[0] = min[0].min(r.origin.x);
        min[1] = min[1].min(r.origin.y);
        max[0] = max[0].max(r.origin.x + r.size.width);
        max[1] = max[1].max(r.origin.y + r.size.height);
    }
    if !any {
        return [0.0, 0.0];
    }
    [(min[0] + max[0]) / 2.0, (min[1] + max[1]) / 2.0]
}

/// Bbox center of the attached subset of `drawing` (prototype-local) — the
/// operator pivot. `[0,0]` when no attached entity is present.
pub fn attached_pivot(drawing: &[Entity], attached: &[EntityId]) -> [f32; 2] {
    bbox_center(
        drawing
            .iter()
            .filter(|e| attached.contains(&e.id))
            .map(entity_bbox),
    )
}

// ---------------------------------------------------------------------------
// Resolution
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResolveError {
    UnknownInstance(InstanceId),
    UnknownPrototype(PrototypeId),
    /// A prototype placement cycle (direct or transitive); carries the
    /// prototype-id path at which the cycle closed.
    Cycle(Vec<PrototypeId>),
}

impl std::fmt::Display for ResolveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ResolveError::UnknownInstance(id) => write!(f, "unknown instance {id}"),
            ResolveError::UnknownPrototype(id) => write!(f, "unknown prototype {id}"),
            ResolveError::Cycle(path) => write!(f, "prototype placement cycle: {path:?}"),
        }
    }
}

/// A recursively resolved instance: transformed content + the transform chain.
/// Script drawables are NOT resolved here (they are the host's output) — the
/// `hotspot_transforms` + `world` fields expose everything a caller needs to
/// place them.
#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedInstance {
    pub instance_id: InstanceId,
    pub prototype: PrototypeId,
    /// Placement chain from this node's container context down to this node,
    /// inclusive (`world` == the product of the chain; exactly one entry in
    /// M16, since nodes are direct entries of their container). For nested
    /// children (see `children`) the chain/world are relative to the parent
    /// context, not world.
    pub chain: Vec<Placement>,
    /// The composed transform mapping this prototype's local space into the
    /// parent context (world space for root-scene instances; definition-local
    /// space for instances resolved inside a prototype definition — see
    /// [`resolve_instance`]).
    pub world: Placement,
    /// The prototype's drawing entities with hotspot operator transforms and
    /// `world` applied (copies; ids are the prototype-local drawing ids).
    pub entities: Vec<Entity>,
    /// Per-hotspot operator transforms in **prototype-local** space (only
    /// hotspots with attached entities). To place script drawables: apply the
    /// operator transform, then `world`.
    pub hotspot_transforms: BTreeMap<String, OperatorTransform>,
    /// Resolved property values (instance values over prototype defaults).
    pub properties: BTreeMap<String, serde_json::Value>,
    /// Resolved hotspot current points, prototype-local.
    pub hotspots: BTreeMap<String, [f32; 2]>,
    /// Recursively resolved child placements (the prototype definition's
    /// `children`), in draw order. `world`/`chain` of a child are relative to
    /// THIS node's placed space (its `world`), not world space.
    pub children: Vec<ResolvedInstance>,
}

/// A prototype definition resolved in its own local space (edit-context
/// preview / `prototype.tree` support): drawing + definition-owned child
/// placements, with hotspot operators applied.
#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedDefinition {
    pub prototype: PrototypeId,
    /// Drawing entities with hotspot operator transforms applied
    /// (definition-local coords; ids are the drawing ids).
    pub entities: Vec<Entity>,
    /// Per-hotspot operator transforms, prototype-local (attached hotspots
    /// only). See [`ResolvedInstance::hotspot_transforms`].
    pub hotspot_transforms: BTreeMap<String, OperatorTransform>,
    /// Hotspot current points (prototype-local): the reference for both
    /// modes — no instance values exist at definition level.
    pub hotspots: BTreeMap<String, [f32; 2]>,
    /// Declared property defaults.
    pub properties: BTreeMap<String, serde_json::Value>,
    /// Resolved definition-owned child placements, definition-local.
    pub children: Vec<ResolvedInstance>,
}

/// Resolve an instance into transformed, container-context content.
///
/// - A **root-scene** instance resolves in world space (identity parent).
/// - A **definition-owned** instance (found in some `Prototype.children`)
///   resolves in its owning prototype's local space — there is no world
///   position until the owning prototype is placed; this is exactly what the
///   in-place editor / preview needs.
///
/// Cycles (a prototype placing itself, directly or transitively) surface as
/// [`ResolveError::Cycle`]. The `InstanceNode::children` field is ignored
/// (reserved — nested placements live in `Prototype.children` in M16).
pub fn resolve_instance(
    doc: &Document,
    instance_id: InstanceId,
) -> Result<ResolvedInstance, ResolveError> {
    let (node, container) = doc
        .locate_instance(instance_id)
        .ok_or(ResolveError::UnknownInstance(instance_id))?;
    let mut path = Vec::new();
    if let InstanceOwner::Prototype(p) = container {
        path.push(p);
    }
    resolve_node(doc, node, &Placement::identity(), &mut path)
}

/// Resolve a prototype definition in its own local space.
pub fn resolve_definition(
    doc: &Document,
    prototype: PrototypeId,
) -> Result<ResolvedDefinition, ResolveError> {
    let proto = doc
        .prototype(prototype)
        .ok_or(ResolveError::UnknownPrototype(prototype))?;
    let mut path = vec![prototype];
    let empty: HashMap<String, [f32; 2]> = HashMap::new();
    let mut entities = proto.drawing.clone();
    apply_hotspot_operators(&proto.hotspots, &empty, &mut entities);
    let hotspot_transforms = definition_hotspot_transforms(proto, &empty);
    let mut properties = BTreeMap::new();
    for p in &proto.properties {
        properties.insert(p.key.clone(), p.default.clone());
    }
    let mut hotspots = BTreeMap::new();
    for h in &proto.hotspots {
        hotspots.insert(h.key.clone(), h.resolved_current(&empty));
    }
    let mut children = Vec::new();
    for child in &proto.children {
        children.push(resolve_node(doc, child, &Placement::identity(), &mut path)?);
    }
    Ok(ResolvedDefinition {
        prototype,
        entities,
        hotspot_transforms,
        hotspots,
        properties,
        children,
    })
}

/// Hotspot operator transforms of a prototype against `values`
/// (prototype-local; attached hotspots only).
fn definition_hotspot_transforms(
    proto: &Prototype,
    values: &HashMap<String, [f32; 2]>,
) -> BTreeMap<String, OperatorTransform> {
    let mut out = BTreeMap::new();
    for h in &proto.hotspots {
        if h.attached.is_empty() {
            continue;
        }
        let current = h.resolved_current(values);
        let pivot = attached_pivot(&proto.drawing, &h.attached);
        out.insert(h.key.clone(), hotspot_operator_transform(h, current, pivot));
    }
    out
}

fn resolve_node(
    doc: &Document,
    node: &InstanceNode,
    parent: &Placement,
    path: &mut Vec<PrototypeId>,
) -> Result<ResolvedInstance, ResolveError> {
    if path.contains(&node.prototype) {
        let mut cycle = path.clone();
        cycle.push(node.prototype);
        return Err(ResolveError::Cycle(cycle));
    }
    let proto = doc
        .prototype(node.prototype)
        .ok_or(ResolveError::UnknownPrototype(node.prototype))?;

    let placement = parent.compose(&node.placement());

    // 1. Drawing entities: hotspot operators (prototype-local, derived from
    //    the immutable definition + this instance's values — never
    //    accumulated), then the placement transform.
    let mut entities = proto.drawing.clone();
    apply_hotspot_operators(&proto.hotspots, &node.hotspot_values, &mut entities);
    for e in entities.iter_mut() {
        transform_entity_by_placement(e, &placement);
    }

    // 2. Hotspot operator transforms exposed for script-drawable callers
    //    (prototype-local — compose with `placement`/`world` afterwards).
    let hotspot_transforms = definition_hotspot_transforms(proto, &node.hotspot_values);

    // 3. Children: the prototype definition's placements, resolved in this
    //    node's placed space.
    path.push(node.prototype);
    let mut children = Vec::with_capacity(proto.children.len());
    for child in &proto.children {
        children.push(resolve_node(doc, child, &placement, path)?);
    }
    path.pop();

    Ok(ResolvedInstance {
        instance_id: node.id,
        prototype: node.prototype,
        chain: vec![placement],
        world: placement,
        entities,
        hotspot_transforms,
        properties: node.resolved_properties(proto),
        hotspots: node.resolved_hotspots(proto),
        children,
    })
}

/// Bbox of fully resolved content (entities + children, recursive) in the
/// node's container context. `None` when the subtree draws nothing.
/// Approximation: Line/Ink entities contribute their geometric bbox (see
/// [`entity_bbox`]).
pub fn resolved_bounds(resolved: &ResolvedInstance) -> Option<Rect> {
    fn merge(acc: &mut Option<Rect>, r: Rect) {
        let max = |a: f32, b: f32| if a > b { a } else { b };
        *acc = Some(match *acc {
            Some(cur) => {
                let min_x = cur.origin.x.min(r.origin.x);
                let min_y = cur.origin.y.min(r.origin.y);
                let max_x = max(cur.origin.x + cur.size.width, r.origin.x + r.size.width);
                let max_y = max(cur.origin.y + cur.size.height, r.origin.y + r.size.height);
                Rect {
                    origin: Point::new(min_x, min_y),
                    size: Size::new(max_x - min_x, max_y - min_y),
                }
            }
            None => r,
        });
    }
    fn walk(resolved: &ResolvedInstance, acc: &mut Option<Rect>) {
        for e in &resolved.entities {
            merge(acc, entity_bbox(e));
        }
        for c in &resolved.children {
            walk(c, acc);
        }
    }
    let mut acc = None;
    walk(resolved, &mut acc);
    acc
}

// ---------------------------------------------------------------------------
// Tree helpers
// ---------------------------------------------------------------------------

/// Where an instance node physically lives. M16 nodes are stored either in
/// the root scene (`Document.instances`) or directly in some prototype's
/// definition (`Prototype.children`) — `InstanceNode::children` is reserved
/// and always empty, so every node has exactly one container.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstanceOwner {
    /// Root scene (`Document.instances`).
    RootScene,
    /// Prototype definition (`Prototype.children` of this id).
    Prototype(PrototypeId),
}

/// What a whole-document tree validation may fail on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TreeError {
    /// Prototype placement cycle; carries the prototype-id path at which the
    /// cycle closed.
    Cycle { prototypes: Vec<PrototypeId> },
    DepthExceeded { at_instance: InstanceId, max_depth: u32 },
    UnknownPrototype { at_instance: InstanceId, prototype: PrototypeId },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AddInstanceError {
    UnknownPrototype(PrototypeId),
    UnknownParentInstance(InstanceId),
    /// The placement would create a prototype cycle.
    Cycle { prototypes: Vec<PrototypeId> },
}

/// Selection addressing: a picked thing is either an ordinary entity or an
/// instance placement (wire: `{"type":"entity","id":1}` /
/// `{"type":"instance","id":3}`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum SelectionTarget {
    Entity { id: EntityId },
    Instance { id: InstanceId },
}

/// Default bound for definition nesting ([`Document::validate_tree`]).
pub const MAX_TREE_DEPTH: u32 = 64;

impl Document {
    // ------------------------------------------------------------ allocation

    /// A fresh instance id, also unused by any entity (see
    /// [`Document::allocate_id`]).
    pub fn allocate_instance_id(&mut self) -> InstanceId {
        let id = self.next_id.max(self.next_instance_id);
        self.next_instance_id = id + 1;
        id
    }

    /// Place a prototype at the root scene. Returns the new [`InstanceId`].
    pub fn add_root_instance(&mut self, prototype: PrototypeId, origin: [f32; 2]) -> InstanceId {
        let id = self.allocate_instance_id();
        self.instances.push(InstanceNode::new(id, prototype, origin));
        id
    }

    /// Add a child placement to a prototype **definition** (shared by all
    /// instances of `owner` — M16 has no per-instance child layout). Guarded
    /// against cycles.
    pub fn add_child_instance(
        &mut self,
        owner: PrototypeId,
        prototype: PrototypeId,
        origin: [f32; 2],
    ) -> Result<InstanceId, AddInstanceError> {
        if self.prototype(owner).is_none() {
            return Err(AddInstanceError::UnknownPrototype(owner));
        }
        if self.prototype(prototype).is_none() {
            return Err(AddInstanceError::UnknownPrototype(prototype));
        }
        if definition_reaches(self, prototype, owner) {
            return Err(AddInstanceError::Cycle { prototypes: vec![owner, prototype] });
        }
        let id = self.allocate_instance_id();
        if let Some(p) = self.prototype_mut(owner) {
            p.children.push(InstanceNode::new(id, prototype, origin));
        }
        Ok(id)
    }

    /// Add a child placement under a parent instance — the child is appended
    /// to the parent's prototype definition (shared by all instances of that
    /// prototype; M16 semantics).
    pub fn add_child_of_instance(
        &mut self,
        parent_instance: InstanceId,
        prototype: PrototypeId,
        origin: [f32; 2],
    ) -> Result<InstanceId, AddInstanceError> {
        let owner = self
            .find_instance(parent_instance)
            .map(|n| n.prototype)
            .ok_or(AddInstanceError::UnknownParentInstance(parent_instance))?;
        self.add_child_instance(owner, prototype, origin)
    }

    // ------------------------------------------------------------ lookup

    /// Find a node by id. Every node lives in `Document.instances` or
    /// directly in some prototype's `children` vec — one flat scan per
    /// container covers the whole graph.
    pub fn find_instance(&self, id: InstanceId) -> Option<&InstanceNode> {
        self.locate_instance(id).map(|(node, _)| node)
    }

    pub fn find_instance_mut(&mut self, id: InstanceId) -> Option<&mut InstanceNode> {
        for node in &mut self.instances {
            if node.id == id {
                return Some(node);
            }
        }
        for p in &mut self.prototypes {
            if let Some(node) = p.children.iter_mut().find(|n| n.id == id) {
                return Some(node);
            }
        }
        None
    }

    /// Locate a node and its physical container.
    pub fn locate_instance(&self, id: InstanceId) -> Option<(&InstanceNode, InstanceOwner)> {
        if let Some(node) = self.instances.iter().find(|n| n.id == id) {
            return Some((node, InstanceOwner::RootScene));
        }
        for p in &self.prototypes {
            if let Some(node) = p.children.iter().find(|n| n.id == id) {
                return Some((node, InstanceOwner::Prototype(p.id)));
            }
        }
        None
    }

    /// Physical container of a node (`RootScene` or the owning prototype's
    /// definition). Definition-owned placements are shared by all instances
    /// of their owner, so there is no single parent *instance* — see
    /// [`Document::instance_parent_instances`] for the logical parents.
    pub fn instance_container(&self, id: InstanceId) -> Option<InstanceOwner> {
        self.locate_instance(id).map(|(_, owner)| owner)
    }

    /// Logical parents of a node: for a definition-owned node, every root
    /// placement whose prototype's definition (transitively) contains it
    /// (shared by all such instances — possibly several, possibly none when
    /// the owner prototype is itself unplaced). Empty for root nodes.
    pub fn instance_parent_instances(&self, id: InstanceId) -> Vec<InstanceId> {
        match self.instance_container(id) {
            Some(InstanceOwner::Prototype(_)) => self
                .instances
                .iter()
                .filter(|n| {
                    let mut seen = HashSet::new();
                    subtree_contains(self, std::slice::from_ref(*n), id, &mut seen)
                })
                .map(|n| n.id)
                .collect(),
            _ => Vec::new(),
        }
    }

    /// Remove a node from wherever it lives; returns the node + its container.
    pub fn remove_instance(&mut self, id: InstanceId) -> Option<(InstanceNode, InstanceOwner)> {
        let removed = if let Some(pos) = self.instances.iter().position(|n| n.id == id) {
            Some((self.instances.remove(pos), InstanceOwner::RootScene))
        } else {
            self.prototypes.iter_mut().find_map(|p| {
                let pos = p.children.iter().position(|n| n.id == id)?;
                Some((p.children.remove(pos), InstanceOwner::Prototype(p.id)))
            })
        };
        if removed.is_some() {
            self.links.retain(|l| l.from.instance != id && l.to.instance != id);
        }
        removed
    }

    // ------------------------------------------------------------ counting

    /// Recursive occurrence count of a prototype: every placement of it in
    /// the root scene and inside any prototype definition (cycle-guarded).
    pub fn occurrences_of(&self, prototype: PrototypeId) -> usize {
        let mut visited = HashSet::new();
        let mut count = 0;
        for node in &self.instances {
            count += count_occurrences(self, node, prototype, &mut visited);
        }
        for p in &self.prototypes {
            if visited.insert(p.id) {
                for node in &p.children {
                    count += count_occurrences(self, node, prototype, &mut visited);
                }
            }
        }
        count
    }

    // ------------------------------------------------------------ validation

    /// Cycle/depth validation of the whole placement graph (root scene +
    /// every definition). `max_depth` bounds definition nesting; a sensible
    /// value is [`MAX_TREE_DEPTH`].
    pub fn validate_tree(&self, max_depth: u32) -> Result<(), TreeError> {
        let mut path = Vec::new();
        for node in &self.instances {
            validate_node(self, node, &mut path, 1, max_depth)?;
        }
        for p in &self.prototypes {
            path.clear();
            path.push(p.id);
            for node in &p.children {
                validate_node(self, node, &mut path, 1, max_depth)?;
            }
        }
        Ok(())
    }

    // ------------------------------------------------------------ edit context

    /// Whether the instance is directly editable in the given edit context:
    /// it must live directly in that prototype's definition
    /// (`Prototype.children`), matching §5.4's "confined to that prototype's
    /// drawing + immediate child instances". Root-scene instances and
    /// placements inside other definitions are outside.
    pub fn is_instance_within_edit_context(
        &self,
        instance_id: InstanceId,
        ctx: PrototypeId,
    ) -> bool {
        matches!(
            self.instance_container(instance_id),
            Some(InstanceOwner::Prototype(p)) if p == ctx
        )
    }

    /// Whether the entity belongs to the edited prototype's drawing.
    pub fn is_entity_within_edit_context(&self, entity_id: EntityId, ctx: PrototypeId) -> bool {
        self.prototype(ctx)
            .is_some_and(|p| p.drawing.iter().any(|e| e.id == entity_id))
    }

    // ------------------------------------------------------------ hit-testing

    /// Hit-test addressing both ordinary entities and instance placements.
    /// Entities win (they are hit-tested precisely); instances are matched by
    /// the bbox of their resolved content (documented simplification —
    /// per-entity instance hit-testing is the backend/UI lanes' concern).
    /// Later-placed root instances win among instances.
    pub fn hit_test_target(&self, world_p: Point) -> Option<SelectionTarget> {
        if let Some(id) = self.hit_test(world_p) {
            return Some(SelectionTarget::Entity { id });
        }
        for node in self.instances.iter().rev() {
            if let Ok(resolved) = resolve_instance(self, node.id) {
                if resolved_bounds(&resolved).is_some_and(|b| b.contains(world_p)) {
                    return Some(SelectionTarget::Instance { id: node.id });
                }
            }
        }
        None
    }
}

// ----------------------------------------------------------------- internals

/// Logical subtree membership: does any node of `nodes` (or, recursively, its
/// prototype's definition children) contain `id`? Cycle-guarded.
fn subtree_contains(
    doc: &Document,
    nodes: &[InstanceNode],
    id: InstanceId,
    visited: &mut HashSet<PrototypeId>,
) -> bool {
    for node in nodes {
        if node.id == id {
            return true;
        }
        if visited.insert(node.prototype) {
            if let Some(p) = doc.prototype(node.prototype) {
                if subtree_contains(doc, &p.children, id, visited) {
                    return true;
                }
            }
        }
    }
    false
}

fn reaches_prototype(
    doc: &Document,
    node: &InstanceNode,
    prototype: PrototypeId,
    visited: &mut HashSet<PrototypeId>,
) -> bool {
    if node.prototype == prototype {
        return true;
    }
    if visited.insert(node.prototype) {
        if let Some(p) = doc.prototype(node.prototype) {
            return p
                .children
                .iter()
                .any(|c| reaches_prototype(doc, c, prototype, visited));
        }
    }
    false
}

/// Whether placing `prototype` would (transitively) place `target` — i.e.
/// whether the new edge would close a cycle.
fn definition_reaches(doc: &Document, prototype: PrototypeId, target: PrototypeId) -> bool {
    if prototype == target {
        return true;
    }
    let mut visited = HashSet::new();
    doc.prototype(prototype).is_some_and(|p| {
        p.children
            .iter()
            .any(|c| reaches_prototype(doc, c, target, &mut visited))
    })
}

fn count_occurrences(
    doc: &Document,
    node: &InstanceNode,
    prototype: PrototypeId,
    visited: &mut HashSet<PrototypeId>,
) -> usize {
    let mut count = usize::from(node.prototype == prototype);
    if visited.insert(node.prototype) {
        if let Some(p) = doc.prototype(node.prototype) {
            for child in &p.children {
                count += count_occurrences(doc, child, prototype, visited);
            }
        }
    }
    count
}

fn validate_node(
    doc: &Document,
    node: &InstanceNode,
    path: &mut Vec<PrototypeId>,
    depth: u32,
    max_depth: u32,
) -> Result<(), TreeError> {
    if depth > max_depth {
        return Err(TreeError::DepthExceeded { at_instance: node.id, max_depth });
    }
    if path.contains(&node.prototype) {
        let mut cycle = path.clone();
        cycle.push(node.prototype);
        return Err(TreeError::Cycle { prototypes: cycle });
    }
    let proto = doc.prototype(node.prototype).ok_or(TreeError::UnknownPrototype {
        at_instance: node.id,
        prototype: node.prototype,
    })?;
    path.push(node.prototype);
    for child in &proto.children {
        validate_node(doc, child, path, depth + 1, max_depth)?;
    }
    path.pop();
    Ok(())
}

// ---------------------------------------------------------------------------
// Explode
// ---------------------------------------------------------------------------

/// A script drawable that could not be baked by core (script output is the
/// host's concern); the backend may rasterize it to static ink itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DroppedScriptDrawable {
    pub instance: InstanceId,
    pub prototype: PrototypeId,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct ExplodeOutcome {
    /// Baked ordinary entities in parent-context coordinates, in draw order
    /// (already inserted into the document; ids reassigned).
    pub entities: Vec<Entity>,
    /// Script drawables dropped (one entry per placed prototype whose script
    /// is non-empty — its dynamic content is not core-bakeable).
    pub dropped_script_drawables: Vec<DroppedScriptDrawable>,
}

/// Explode (DESIGN §5.4): replace the placement with its resolved, now-
/// ordinary content in the parent context. Root-scene placements bake into
/// `Document.entities` (fresh entity ids, z-order on top); definition-owned
/// placements bake into their owning prototype's drawing (ids continue past
/// the current drawing max, keeping drawings' prototype-local id spaces).
/// Child placements explode recursively into the same parent context. No
/// "exploded" prototype is created; the result is not re-wrappable. Script
/// drawables are NOT baked here — they are reported in
/// [`ExplodeOutcome::dropped_script_drawables`].
pub fn explode_instance(
    doc: &mut Document,
    instance_id: InstanceId,
) -> Result<ExplodeOutcome, ResolveError> {
    // Resolve first: cycle/unknown detection happens before any mutation.
    let resolved = resolve_instance(doc, instance_id)?;
    let container = doc
        .instance_container(instance_id)
        .ok_or(ResolveError::UnknownInstance(instance_id))?;
    doc.remove_instance(instance_id)
        .ok_or(ResolveError::UnknownInstance(instance_id))?;

    // Flatten the resolved tree (preorder = draw order) and collect dropped
    // script drawables (one per placed prototype with a non-empty script).
    let mut flat: Vec<Entity> = Vec::new();
    let mut dropped = Vec::new();
    fn walk(
        doc: &Document,
        resolved: &ResolvedInstance,
        flat: &mut Vec<Entity>,
        dropped: &mut Vec<DroppedScriptDrawable>,
    ) {
        flat.extend(resolved.entities.iter().cloned());
        if doc
            .prototype(resolved.prototype)
            .is_some_and(|p| !p.source.trim().is_empty())
        {
            dropped.push(DroppedScriptDrawable {
                instance: resolved.instance_id,
                prototype: resolved.prototype,
            });
        }
        for child in &resolved.children {
            walk(doc, child, flat, dropped);
        }
    }
    walk(doc, &resolved, &mut flat, &mut dropped);

    // Reassign ids and insert into the parent context.
    let mut baked = Vec::with_capacity(flat.len());
    match container {
        InstanceOwner::RootScene => {
            for mut e in flat {
                e.id = doc.allocate_id();
                baked.push(e.clone());
                doc.entities.push(e);
            }
        }
        InstanceOwner::Prototype(owner) => {
            let mut next = doc
                .prototype(owner)
                .and_then(|p| p.drawing.iter().map(|e| e.id).max())
                .unwrap_or(0)
                + 1;
            let proto = doc
                .prototype_mut(owner)
                .ok_or(ResolveError::UnknownPrototype(owner))?;
            for mut e in flat {
                e.id = next;
                next += 1;
                baked.push(e.clone());
                proto.drawing.push(e);
            }
        }
    }

    Ok(ExplodeOutcome {
        entities: baked,
        dropped_script_drawables: dropped,
    })
}
