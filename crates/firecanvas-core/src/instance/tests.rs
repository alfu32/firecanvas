//! Tests for the instance tree (DESIGN §5.4): placement math, hotspot
//! operators, resolution + cycle guard, tree helpers, explode, wire shapes.

use crate::entity::EntityKind;
use super::*;

use crate::prototype::{PrototypeProperty, PropKind, PropertyScope};
use serde_json::json;

use crate::{Point, Size};

fn rect(id: EntityId, x: f32, y: f32, w: f32, h: f32) -> Entity {
    Entity::new(id, EntityKind::Rect, Point::new(x, y), Size::new(w, h))
}

fn polyline(id: EntityId, pts: &[[f32; 2]]) -> Entity {
    let mut e = Entity::new(id, EntityKind::Ink, Point::new(0., 0.), Size::new(0., 0.));
    e.data = serde_json::to_value(pts).unwrap();
    e
}

/// A (id 1): one 10×10 rect. B (id 2): one 5×5 rect.
fn two_prototype_doc() -> Document {
    let mut doc = Document::new();
    doc.next_prototype_id = 3;
    doc.prototypes.push(Prototype {
        id: 1,
        name: "A".into(),
        drawing: vec![rect(0, 0.0, 0.0, 10.0, 10.0)],
        ..Default::default()
    });
    doc.prototypes.push(Prototype {
        id: 2,
        name: "B".into(),
        drawing: vec![rect(5, 0.0, 0.0, 5.0, 5.0)],
        ..Default::default()
    });
    doc
}

// ------------------------------------------------------------- placement

#[test]
fn placement_math() {
    let t = Placement { origin: [10.0, 20.0], axis_u: [2.0, 0.0], axis_v: [0.0, 3.0] };
    assert_eq!(t.apply_point([1.0, 1.0]), [12.0, 23.0]);
    assert_eq!(t.apply_linear([1.0, 1.0]), [2.0, 3.0]);

    // compose: outer translate(100,50) ∘ inner translate(20,0)
    let outer = Placement { origin: [100.0, 50.0], ..Default::default() };
    let inner = Placement { origin: [20.0, 0.0], ..Default::default() };
    let c = outer.compose(&inner);
    assert_eq!(c.origin, [120.0, 50.0]);
    assert_eq!(c.apply_point([0.0, 0.0]), [120.0, 50.0]);

    // similarity decomposition: rotation 90°
    let rot = Placement { origin: [0.0, 0.0], axis_u: [0.0, 1.0], axis_v: [-1.0, 0.0] };
    assert_eq!(rot.similarity(), Some((1.0, 90.0)));
    // non-similarity: shear
    let shear = Placement { origin: [0.0, 0.0], axis_u: [1.0, 0.0], axis_v: [1.0, 1.0] };
    assert_eq!(shear.similarity(), None);
}

#[test]
fn transform_entity_by_placement_similarity_and_fallback() {
    let mut e = rect(0, 0.0, 0.0, 10.0, 10.0);
    let t = Placement { origin: [100.0, 0.0], axis_u: [0.0, 1.0], axis_v: [-1.0, 0.0] };
    transform_entity_by_placement(&mut e, &t);
    // anchor (0,0) → (100,0); rotated 90°; size unchanged
    assert_eq!((e.anchor.x, e.anchor.y), (100.0, 0.0));
    assert!((e.rotation_deg - 90.0).abs() < 1e-4);
    assert_eq!((e.size.width, e.size.height), (10.0, 10.0));

    // uniform scale 2 + translate
    let mut e2 = rect(0, 10.0, 10.0, 5.0, 5.0);
    let t2 = Placement { origin: [1.0, 2.0], axis_u: [2.0, 0.0], axis_v: [0.0, 2.0] };
    transform_entity_by_placement(&mut e2, &t2);
    assert_eq!((e2.anchor.x, e2.anchor.y), (21.0, 22.0));
    assert_eq!((e2.size.width, e2.size.height), (10.0, 10.0));

    // line points transform exactly, even under shear (fallback arm):
    // (1,0) ↦ u·1 + v·0 = (1,0); (0,1) ↦ v = (1,1)
    let mut line = polyline(0, &[[1.0, 0.0], [0.0, 1.0]]);
    let shear = Placement { origin: [0.0, 0.0], axis_u: [1.0, 0.0], axis_v: [1.0, 1.0] };
    transform_entity_by_placement(&mut line, &shear);
    assert_eq!(line.line_points().unwrap()[0], Point::new(1.0, 0.0));
    assert_eq!(line.line_points().unwrap()[1], Point::new(1.0, 1.0));
}

// ------------------------------------------------------------- operators

#[test]
fn operator_move() {
    let h = HotspotDef {
        key: "h".into(),
        reference: [2.0, 3.0],
        operation: HotspotOperation::Move,
        ..Default::default()
    };
    // delta = current − reference = (3, −2)
    let t = hotspot_operator_transform(&h, [5.0, 1.0], [0.0, 0.0]);
    assert_eq!(
        t,
        OperatorTransform::Affine(Placement {
            origin: [3.0, -2.0],
            axis_u: [1.0, 0.0],
            axis_v: [0.0, 1.0]
        })
    );
    let mut attached = [rect(0, 0.0, 0.0, 10.0, 10.0)];
    apply_hotspot_operator(&h, [5.0, 1.0], &mut attached[..]);
    assert_eq!((attached[0].anchor.x, attached[0].anchor.y), (3.0, -2.0));
    // derived, not accumulated: the same definition + current always derives
    // the same transform (resolution recomputes from scratch each time —
    // applying twice to the SAME geometry would of course translate again).
    let mut fresh = [rect(0, 0.0, 0.0, 10.0, 10.0)];
    apply_hotspot_operator(&h, [5.0, 1.0], &mut fresh[..]);
    assert_eq!(fresh[0].anchor, attached[0].anchor);
}

#[test]
fn operator_scale_about_attached_bbox_center() {
    let h = HotspotDef {
        key: "h".into(),
        reference: [5.0, 0.0],
        operation: HotspotOperation::Scale,
        ..Default::default()
    };
    // single rect (0,0,10,10): pivot = bbox center (5,5)
    let mut attached = [rect(0, 0.0, 0.0, 10.0, 10.0)];
    apply_hotspot_operator(&h, [5.0, -5.0], &mut attached[..]);
    // |current−pivot| = 10, |reference−pivot| = 5 → factor 2
    assert_eq!((attached[0].anchor.x, attached[0].anchor.y), (-5.0, -5.0));
    assert_eq!((attached[0].size.width, attached[0].size.height), (20.0, 20.0));
    assert_eq!(attached[0].rotation_deg, 0.0);

    // degenerate: reference == pivot → factor 1 (identity)
    let h2 = HotspotDef {
        key: "h".into(),
        reference: [5.0, 5.0],
        operation: HotspotOperation::Scale,
        ..Default::default()
    };
    let mut degenerate = [rect(0, 0.0, 0.0, 10.0, 10.0)];
    apply_hotspot_operator(&h2, [0.0, 0.0], &mut degenerate[..]);
    assert_eq!(degenerate[0], rect(0, 0.0, 0.0, 10.0, 10.0));
}

#[test]
fn operator_rotate_about_attached_bbox_center() {
    let h = HotspotDef {
        key: "h".into(),
        reference: [10.0, 5.0],
        operation: HotspotOperation::Rotate,
        ..Default::default()
    };
    // rect (0,0,10,10): pivot (5,5). reference at angle 0°, current at 90°.
    let mut attached = [rect(0, 0.0, 0.0, 10.0, 10.0)];
    apply_hotspot_operator(&h, [5.0, 10.0], &mut attached[..]);
    // anchor (0,0) rotates about (5,5) by +90° → (10, 0); rotation += 90°
    assert!((attached[0].anchor.x - 10.0).abs() < 1e-4);
    assert!(attached[0].anchor.y.abs() < 1e-4);
    assert!((attached[0].rotation_deg - 90.0).abs() < 1e-4);
}

#[test]
fn operator_stretch_plus_x_side() {
    let h = HotspotDef {
        key: "h".into(),
        reference: [0.0, 0.0],
        operation: HotspotOperation::Stretch,
        ..Default::default()
    };
    let ink = polyline(0, &[[-1.0, 0.0], [1.0, 0.0], [4.0, 0.0]]);
    let left_box = rect(1, -4.0, 0.0, 2.0, 2.0);
    let right_box = rect(2, 2.0, 0.0, 4.0, 4.0);
    let mut entities = [ink, left_box, right_box];
    apply_hotspot_operator(&h, [3.0, 0.0], &mut entities[..]);
    // per-vertex: vertices with x >= 0 move by (3,0)
    let pts = entities[0].line_points().unwrap();
    assert_eq!((pts[0].x, pts[0].y), (-1.0, 0.0));
    assert_eq!((pts[1].x, pts[1].y), (4.0, 0.0));
    assert_eq!((pts[2].x, pts[2].y), (7.0, 0.0));
    // box entities: center on the −X side stays, +X side translates
    assert_eq!((entities[1].anchor.x, entities[1].anchor.y), (-4.0, 0.0));
    assert_eq!((entities[2].anchor.x, entities[2].anchor.y), (5.0, 0.0));
}

#[test]
fn prototype_mode_hotspot_is_identity_and_values_fall_back_to_reference() {
    use crate::prototype::HotspotMode;
    let h = HotspotDef {
        key: "h".into(),
        reference: [5.0, 0.0],
        mode: HotspotMode::Prototype,
        attached: vec![0],
        ..Default::default()
    };
    let mut drawing = vec![rect(0, 0.0, 0.0, 10.0, 10.0)];
    // even with a stale value stored, Prototype-mode resolves to reference
    let values: HashMap<String, [f32; 2]> =
        [("h".to_string(), [50.0, 50.0])].into_iter().collect();
    apply_hotspot_operators(&[h], &values, &mut drawing);
    assert_eq!(drawing[0], rect(0, 0.0, 0.0, 10.0, 10.0));

    // Instance-mode without a stored value → reference → identity
    let h2 = HotspotDef {
        key: "h".into(),
        reference: [5.0, 0.0],
        attached: vec![0],
        ..Default::default()
    };
    let mut drawing2 = vec![rect(0, 0.0, 0.0, 10.0, 10.0)];
    apply_hotspot_operators(&[h2], &HashMap::new(), &mut drawing2);
    assert_eq!(drawing2[0], rect(0, 0.0, 0.0, 10.0, 10.0));
}

// ------------------------------------------------------------- resolution

#[test]
fn resolution_nested_children_and_transforms() {
    let mut doc = two_prototype_doc();
    // A gains a child placement of B at (20, 0) scaled ×2.
    let child_id = doc.add_child_instance(1, 2, [20.0, 0.0]).unwrap();
    doc.find_instance_mut(child_id).unwrap().axis_u = [2.0, 0.0];
    doc.find_instance_mut(child_id).unwrap().axis_v = [0.0, 2.0];
    // Root instance of A at (100, 50).
    let root = doc.add_root_instance(1, [100.0, 50.0]);

    let r = resolve_instance(&doc, root).unwrap();
    assert_eq!(r.prototype, 1);
    assert_eq!(r.world.origin, [100.0, 50.0]);
    // A's rect (0,0,10,10) → (100,50) size 10×10 (identity axes).
    assert_eq!((r.entities[0].anchor.x, r.entities[0].anchor.y), (100.0, 50.0));
    assert_eq!((r.entities[0].size.width, r.entities[0].size.height), (10.0, 10.0));
    // Child: world = (100,50) ∘ (20,0)·scale2 → origin (120,50), scale 2.
    assert_eq!(r.children.len(), 1);
    let child = &r.children[0];
    assert_eq!(child.instance_id, child_id);
    assert_eq!(child.world.origin, [120.0, 50.0]);
    assert_eq!(child.world.axis_u, [2.0, 0.0]);
    // B's rect (0,0,5,5) → (120,50) size 10×10.
    assert_eq!((child.entities[0].anchor.x, child.entities[0].anchor.y), (120.0, 50.0));
    assert_eq!((child.entities[0].size.width, child.entities[0].size.height), (10.0, 10.0));

    // Definition-owned node resolves in its owning prototype's space.
    let rd = resolve_instance(&doc, child_id).unwrap();
    assert_eq!(rd.world.origin, [20.0, 0.0]);
    assert_eq!((rd.entities[0].anchor.x, rd.entities[0].anchor.y), (20.0, 0.0));

    // Definition preview resolves the same content.
    let def = resolve_definition(&doc, 1).unwrap();
    assert_eq!(def.children.len(), 1);
    assert_eq!(def.children[0].world.origin, [20.0, 0.0]);
}

#[test]
fn resolution_properties_and_hotspots_dual_scope() {
    let mut doc = Document::new();
    doc.next_prototype_id = 1;
    doc.prototypes.push(Prototype {
        id: 1,
        name: "p".into(),
        drawing: vec![rect(0, 0.0, 0.0, 10.0, 10.0)],
        properties: vec![PrototypeProperty {
            key: "threshold".into(),
            label: "t".into(),
            kind: PropKind::Number,
            default: json!(40),
            scope: PropertyScope::Instance,
            ..Default::default()
        }],
        hotspots: vec![HotspotDef { key: "ptr".into(), reference: [5.0, 0.0], ..Default::default() }],
        ..Default::default()
    });
    let mut node = InstanceNode::new(0, 1, [0.0, 0.0]);
    node.property_values.insert("threshold".into(), json!(90));
    node.hotspot_values.insert("ptr".into(), [3.0, 4.0]);
    doc.instances.push(node);

    let r = resolve_instance(&doc, 0).unwrap();
    assert_eq!(r.properties["threshold"], json!(90));
    assert_eq!(r.hotspots["ptr"], [3.0, 4.0]);

    // Bare instance: defaults everywhere.
    doc.instances[0] = InstanceNode::new(0, 1, [0.0, 0.0]);
    let r = resolve_instance(&doc, 0).unwrap();
    assert_eq!(r.properties["threshold"], json!(40));
    assert_eq!(r.hotspots["ptr"], [5.0, 0.0]);
}

#[test]
fn resolution_hotspot_operator_transforms_attached_entities() {
    let mut doc = Document::new();
    doc.next_prototype_id = 1;
    doc.prototypes.push(Prototype {
        id: 1,
        name: "p".into(),
        drawing: vec![rect(0, 0.0, 0.0, 10.0, 10.0), rect(1, 100.0, 0.0, 10.0, 10.0)],
        hotspots: vec![HotspotDef {
            key: "slide".into(),
            reference: [0.0, 0.0],
            attached: vec![0], // only the first rect
            ..Default::default()
        }],
        ..Default::default()
    });
    let mut node = InstanceNode::new(0, 1, [100.0, 100.0]);
    node.hotspot_values.insert("slide".into(), [7.0, 2.0]);
    doc.instances.push(node);

    let r = resolve_instance(&doc, 0).unwrap();
    // Attached rect moves by (7,2) then by placement (100,100).
    assert_eq!((r.entities[0].anchor.x, r.entities[0].anchor.y), (107.0, 102.0));
    // Unattached rect unaffected by the operator, placed normally.
    assert_eq!((r.entities[1].anchor.x, r.entities[1].anchor.y), (200.0, 100.0));
    // Operator transform exposed for script drawables (prototype-local).
    assert_eq!(
        r.hotspot_transforms["slide"],
        OperatorTransform::Affine(Placement {
            origin: [7.0, 2.0],
            axis_u: [1.0, 0.0],
            axis_v: [0.0, 1.0]
        })
    );
}

#[test]
fn cycle_detection_direct_and_transitive() {
    let mut doc = Document::new();
    doc.next_prototype_id = 3;
    doc.prototypes.push(Prototype { id: 1, name: "A".into(), ..Default::default() });
    doc.prototypes.push(Prototype { id: 2, name: "B".into(), ..Default::default() });
    // A places B, B places A — constructed directly, since
    // `add_child_instance` guards against creating cycles; resolution must
    // still catch hand-crafted (or historically migrated) ones.
    doc.prototypes[0].children.push(InstanceNode::new(10, 2, [0.0, 0.0]));
    doc.prototypes[1].children.push(InstanceNode::new(11, 1, [0.0, 0.0]));
    let root = doc.add_root_instance(1, [0.0, 0.0]);

    assert_eq!(resolve_instance(&doc, root).unwrap_err(), ResolveError::Cycle(vec![1, 2, 1]));

    // Self-cycle.
    let mut doc2 = Document::new();
    doc2.next_prototype_id = 1;
    doc2.prototypes.push(Prototype { id: 1, name: "S".into(), ..Default::default() });
    doc2.prototypes[0].children.push(InstanceNode::new(10, 1, [0.0, 0.0]));
    let root2 = doc2.add_root_instance(1, [0.0, 0.0]);
    assert_eq!(
        resolve_instance(&doc2, root2).unwrap_err(),
        ResolveError::Cycle(vec![1, 1])
    );

    // Unknown prototype / instance surface as errors, not panics.
    assert_eq!(
        resolve_instance(&doc2, 999).unwrap_err(),
        ResolveError::UnknownInstance(999)
    );
    doc2.instances.push(InstanceNode::new(5, 42, [0.0, 0.0]));
    assert_eq!(
        resolve_instance(&doc2, 5).unwrap_err(),
        ResolveError::UnknownPrototype(42)
    );
}

// --------------------------------------------------------- tree helpers

#[test]
fn find_parent_container_and_remove() {
    let mut doc = two_prototype_doc();
    doc.add_child_instance(1, 2, [20.0, 0.0]).unwrap();
    let root = doc.add_root_instance(1, [100.0, 50.0]);

    assert!(doc.find_instance(root).is_some());
    assert_eq!(doc.instance_container(root), Some(InstanceOwner::RootScene));
    // The definition child of A lives in A's definition…
    let child = doc.prototypes[0].children[0].id;
    assert_eq!(doc.instance_container(child), Some(InstanceOwner::Prototype(1)));
    assert_eq!(doc.instance_parent_instances(child), vec![root]);
    assert_eq!(doc.instance_parent_instances(root), Vec::<InstanceId>::new());

    // Mutate through find_instance_mut.
    doc.find_instance_mut(root).unwrap().origin = [1.0, 2.0];
    assert_eq!(doc.find_instance(root).unwrap().origin, [1.0, 2.0]);

    // Remove from the definition container, then from the root scene.
    let (node, owner) = doc.remove_instance(child).unwrap();
    assert_eq!(node.id, child);
    assert_eq!(owner, InstanceOwner::Prototype(1));
    assert!(doc.find_instance(child).is_none());
    let (node, owner) = doc.remove_instance(root).unwrap();
    assert_eq!(owner, InstanceOwner::RootScene);
    assert_eq!(node.prototype, 1);
}

#[test]
fn occurrence_counts_recursive() {
    let mut doc = Document::new();
    doc.next_prototype_id = 4;
    for (id, name) in [(1u64, "A"), (2, "B"), (3, "C")] {
        doc.prototypes.push(Prototype { id, name: name.into(), ..Default::default() });
    }
    // A.children = [C]; C.children = [B, B]
    doc.add_child_instance(1, 3, [0.0, 0.0]).unwrap();
    doc.add_child_instance(3, 2, [0.0, 0.0]).unwrap();
    doc.add_child_instance(3, 2, [10.0, 0.0]).unwrap();
    // Roots: two placements of A, one of B.
    doc.add_root_instance(1, [0.0, 0.0]);
    doc.add_root_instance(1, [100.0, 0.0]);
    doc.add_root_instance(2, [200.0, 0.0]);

    assert_eq!(doc.occurrences_of(1), 2); // roots only
    assert_eq!(doc.occurrences_of(2), 3); // 1 root + 2 inside C
    assert_eq!(doc.occurrences_of(3), 1); // inside A's definition
    assert_eq!(doc.occurrences_of(99), 0);
}

#[test]
fn validate_tree_depth_and_cycles() {
    let mut doc = two_prototype_doc();
    doc.add_child_instance(1, 2, [0.0, 0.0]).unwrap();
    doc.add_root_instance(1, [0.0, 0.0]);
    assert_eq!(doc.validate_tree(MAX_TREE_DEPTH), Ok(()));

    // Cycle: B places A (constructed directly — the add guard rejects it).
    doc.prototypes[1].children.push(InstanceNode::new(20, 1, [0.0, 0.0]));
    assert_eq!(
        doc.validate_tree(MAX_TREE_DEPTH),
        Err(TreeError::Cycle { prototypes: vec![1, 2, 1] })
    );

    // Depth bound: nesting depth counts definition levels (a child placement
    // of A is depth 1). Chain A→B→C exceeds max_depth 1 at the C node, is
    // fine at max_depth 2.
    let mut doc2 = Document::new();
    doc2.next_prototype_id = 4;
    for id in [1u64, 2, 3] {
        doc2.prototypes.push(Prototype { id, name: format!("P{id}"), ..Default::default() });
    }
    doc2.add_child_instance(1, 2, [0.0, 0.0]).unwrap();
    let c_node = doc2.add_child_instance(2, 3, [0.0, 0.0]).unwrap();
    assert_eq!(doc2.validate_tree(2), Ok(()));
    assert_eq!(
        doc2.validate_tree(1),
        Err(TreeError::DepthExceeded { at_instance: c_node, max_depth: 1 })
    );

    // Unknown prototype.
    let mut doc3 = Document::new();
    doc3.instances.push(InstanceNode::new(0, 77, [0.0, 0.0]));
    assert_eq!(
        doc3.validate_tree(MAX_TREE_DEPTH),
        Err(TreeError::UnknownPrototype { at_instance: 0, prototype: 77 })
    );
}

#[test]
fn add_child_guards_cycles_and_unknown_ids() {
    let mut doc = two_prototype_doc();
    // Unknown owner/prototype.
    assert_eq!(
        doc.add_child_instance(9, 1, [0.0, 0.0]),
        Err(AddInstanceError::UnknownPrototype(9))
    );
    assert_eq!(
        doc.add_child_instance(1, 9, [0.0, 0.0]),
        Err(AddInstanceError::UnknownPrototype(9))
    );
    // Self-placement is a cycle.
    assert!(matches!(
        doc.add_child_instance(1, 1, [0.0, 0.0]),
        Err(AddInstanceError::Cycle { .. })
    ));
    // A places B; then B placing A is rejected.
    doc.add_child_instance(1, 2, [0.0, 0.0]).unwrap();
    assert!(matches!(
        doc.add_child_instance(2, 1, [0.0, 0.0]),
        Err(AddInstanceError::Cycle { .. })
    ));
    // Unknown parent instance.
    assert_eq!(
        doc.add_child_of_instance(999, 2, [0.0, 0.0]),
        Err(AddInstanceError::UnknownParentInstance(999))
    );
}

#[test]
fn edit_context_confinement() {
    let mut doc = two_prototype_doc();
    doc.add_child_instance(1, 2, [0.0, 0.0]).unwrap(); // B placement in A's definition
    let root = doc.add_root_instance(1, [0.0, 0.0]);

    let child_in_a = doc.prototypes[0].children[0].id;
    assert!(doc.is_instance_within_edit_context(child_in_a, 1));
    assert!(!doc.is_instance_within_edit_context(child_in_a, 2));
    assert!(!doc.is_instance_within_edit_context(root, 1)); // root scene
    assert!(!doc.is_instance_within_edit_context(999, 1));

    // Entity confinement: A's drawing entity is within A's context.
    assert!(doc.is_entity_within_edit_context(0, 1));
    assert!(!doc.is_entity_within_edit_context(0, 2));
    assert!(!doc.is_entity_within_edit_context(999, 1));
}

// ------------------------------------------------------------- explode

#[test]
fn explode_root_instance_bakes_children_recursively() {
    let mut doc = two_prototype_doc();
    doc.prototypes[0].source = "class A {}".into(); // script → dropped drawable
    doc.add_child_instance(1, 2, [20.0, 0.0]).unwrap();
    let root = doc.add_root_instance(1, [100.0, 50.0]);
    let next_entity_before = doc.next_id.max(doc.next_instance_id);

    let outcome = explode_instance(&mut doc, root).unwrap();
    // Placement removed.
    assert!(doc.find_instance(root).is_none());
    // Two baked entities: A's rect at (100,50), B's rect at (120,50).
    assert_eq!(outcome.entities.len(), 2);
    assert_eq!(doc.entities.len(), 2);
    assert_eq!((doc.entities[0].anchor.x, doc.entities[0].anchor.y), (100.0, 50.0));
    assert_eq!((doc.entities[1].anchor.x, doc.entities[1].anchor.y), (120.0, 50.0));
    // Fresh ids from the entity allocator, in draw order.
    assert_eq!(doc.entities[0].id, next_entity_before);
    assert_eq!(doc.entities[1].id, next_entity_before + 1);
    // Script drawables dropped, not baked.
    assert_eq!(
        outcome.dropped_script_drawables,
        vec![DroppedScriptDrawable { instance: root, prototype: 1 }]
    );
}

#[test]
fn explode_definition_owned_instance_bakes_into_owner_drawing() {
    let mut doc = two_prototype_doc();
    let child = doc.add_child_instance(1, 2, [20.0, 0.0]).unwrap();
    // A's drawing currently has entity id 0; baked ids continue at 1.
    let outcome = explode_instance(&mut doc, child).unwrap();
    assert!(outcome.dropped_script_drawables.is_empty());
    assert_eq!(doc.prototypes[0].children.len(), 0);
    assert_eq!(doc.prototypes[0].drawing.len(), 2);
    assert_eq!(doc.prototypes[0].drawing[1].id, 1);
    assert_eq!(
        (doc.prototypes[0].drawing[1].anchor.x, doc.prototypes[0].drawing[1].anchor.y),
        (20.0, 0.0)
    );
}

#[test]
fn explode_reports_cycle_before_mutating() {
    let mut doc = Document::new();
    doc.next_prototype_id = 1;
    doc.prototypes.push(Prototype { id: 1, name: "A".into(), ..Default::default() });
    // Self-cycle, constructed directly (the add guard rejects it).
    doc.prototypes[0].children.push(InstanceNode::new(10, 1, [0.0, 0.0]));
    let root = doc.add_root_instance(1, [0.0, 0.0]);
    assert_eq!(explode_instance(&mut doc, root).unwrap_err(), ResolveError::Cycle(vec![1, 1]));
    // Document untouched.
    assert_eq!(doc.instances.len(), 1);
}

// --------------------------------------------------------- hit-testing

#[test]
fn hit_test_target_addresses_entities_and_instances() {
    let mut doc = two_prototype_doc();
    let root = doc.add_root_instance(1, [100.0, 100.0]);
    // Instance content covers (100..110, 100..110).
    assert_eq!(
        doc.hit_test_target(Point::new(105.0, 105.0)),
        Some(SelectionTarget::Instance { id: root })
    );
    assert_eq!(doc.hit_test_target(Point::new(500.0, 500.0)), None);
    // Ordinary entity wins where both overlap.
    let e = doc.add(rect(9, 105.0, 105.0, 20.0, 20.0));
    assert_eq!(
        doc.hit_test_target(Point::new(105.0, 105.0)),
        Some(SelectionTarget::Entity { id: e })
    );
}

#[test]
fn resolved_bounds_includes_children() {
    let mut doc = two_prototype_doc();
    doc.add_child_instance(1, 2, [20.0, 0.0]).unwrap(); // B rect → (20..25, 0..5)
    let root = doc.add_root_instance(1, [0.0, 0.0]);
    let r = resolve_instance(&doc, root).unwrap();
    let b = resolved_bounds(&r).unwrap();
    assert_eq!((b.origin.x, b.origin.y), (0.0, 0.0));
    assert_eq!((b.size.width, b.size.height), (25.0, 10.0));
}

// --------------------------------------------------------- wire shapes

#[test]
fn instance_node_serde_camel_case_and_defaults() {
    let mut node = InstanceNode::new(3, 7, [30.0, 40.0]);
    node.property_values.insert("threshold".into(), json!(75));
    node.hotspot_values.insert("pointer".into(), [3.5, 4.5]);
    let value = serde_json::to_value(&node).unwrap();
    assert_eq!(value["id"], 3);
    assert_eq!(value["prototype"], 7);
    assert_eq!(value["origin"], json!([30.0, 40.0]));
    // camelCase wire names (DESIGN §5.4: axisU/axisV command args).
    assert_eq!(value["axisU"], json!([1.0, 0.0]));
    assert_eq!(value["axisV"], json!([0.0, 1.0]));
    assert_eq!(value["propertyValues"], json!({"threshold": 75}));
    assert_eq!(value["hotspotValues"], json!({"pointer": [3.5, 4.5]}));
    assert_eq!(value["children"], json!([]));
    let back: InstanceNode = serde_json::from_value(value).unwrap();
    assert_eq!(back, node);
}

#[test]
fn selection_target_serde() {
    let e: serde_json::Value = serde_json::to_value(SelectionTarget::Entity { id: 9 }).unwrap();
    assert_eq!(e, json!({"type": "entity", "id": 9}));
    let i: serde_json::Value = serde_json::to_value(SelectionTarget::Instance { id: 3 }).unwrap();
    assert_eq!(i, json!({"type": "instance", "id": 3}));
}
