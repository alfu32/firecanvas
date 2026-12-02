//! Tests for the M16 tree-model prototype/instance ops.

use super::*;
use crate::state::AppState;
use firecanvas_core::{
    HotspotDef, HotspotMode, PrototypeProperty, PropertyScope, ResolvedInstance, Size,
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

fn select_entities(state: &AppState, ids: &[u64]) {
    *state.selection.lock().unwrap() =
        ids.iter().map(|id| SelectionTarget::Entity { id: *id }).collect();
}

fn select_instance(state: &AppState, id: u64) {
    *state.selection.lock().unwrap() = vec![SelectionTarget::Instance { id }];
}

/// A prototype (source, one 100×50 drawing rect, two properties with
/// different scopes, one Instance-mode hotspot) + one root instance.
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
                ..Default::default()
            },
            PrototypeProperty {
                key: "unit".into(),
                label: "Unit".into(),
                kind: firecanvas_core::PropKind::Enum {
                    options: vec!["C".into(), "F".into()],
                },
                default: json!("C"),
                scope: PropertyScope::Prototype,
                ..Default::default()
            },
        ],
        hotspots: vec![HotspotDef {
            key: "pointer".into(),
            label: "Pointer".into(),
            reference: [5.0, 0.0],
            mode: HotspotMode::Instance,
            ..Default::default()
        }],
        children: Vec::new(),
        ..Default::default()
    };
    let proto_id = doc.add_prototype(proto);
    let inst = doc.add_root_instance(proto_id, [0.0, 0.0]);
    (proto_id, inst)
}

fn node_of(state: &AppState, id: u64) -> InstanceNode {
    state.doc.lock().unwrap().find_instance(id).unwrap().clone()
}

fn resolved_of(state: &AppState, id: u64) -> ResolvedInstance {
    firecanvas_core::resolve_instance(&state.doc.lock().unwrap(), id).unwrap()
}

// ----------------------------------------------------- create_from_selection

#[test]
fn create_from_selection_moves_entities_into_drawing() {
    let state = AppState::new();
    seed_rect(&state, 1, 10.0, 20.0, 100.0, 50.0);
    seed_rect(&state, 2, 60.0, 40.0, 100.0, 50.0);
    select_entities(&state, &[1, 2]);

    let result = create_from_selection(&state, "pair").unwrap();
    let doc = state.doc.lock().unwrap();

    // Selection replaced by exactly one root instance at the bbox origin.
    assert_eq!(doc.entities.len(), 0);
    assert_eq!(doc.get(1), None);
    assert_eq!(doc.get(2), None);
    assert_eq!(doc.instances.len(), 1);
    let node = doc.find_instance(result.instance_id).unwrap();
    assert_eq!(node.prototype, result.prototype_id);
    assert_eq!(node.origin, [10.0, 20.0]);
    assert_eq!(node.axis_u, [1.0, 0.0]);
    assert_eq!(node.axis_v, [0.0, 1.0]);
    // Prototype: drawing re-anchored to local coords, renumbered.
    let proto = doc.prototype(result.prototype_id).unwrap();
    assert_eq!(proto.name, "pair");
    assert_eq!(proto.drawing.len(), 2);
    assert_eq!(proto.drawing[0].anchor, Point::new(0.0, 0.0));
    assert_eq!(proto.drawing[1].anchor, Point::new(50.0, 20.0));
    assert_eq!(proto.drawing[0].id, 0);
    assert_eq!(proto.drawing[1].id, 1);
    assert!(proto.children.is_empty());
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
    select_entities(&state, &[1]);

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
fn create_from_selection_prefills_nothing_but_resolves_defaults() {
    let state = AppState::new();
    seed_rect(&state, 1, 0.0, 0.0, 10.0, 10.0);
    select_entities(&state, &[1]);
    let r = create_from_selection(&state, "p").unwrap();
    // Give the new prototype declared properties, then instantiate a second
    // time and check prefill.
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
                ..Default::default()
            }]),
            ..Default::default()
        },
    )
    .unwrap();
    let second = instantiate(&state, r.prototype_id, 50.0, 50.0).unwrap();
    let node = node_of(&state, second);
    assert_eq!(node.property_values["alpha"], json!(7));
    // The original instance created before the property existed: no stale
    // override — resolves the default.
    let first = node_of(&state, r.instance_id);
    assert!(first.property_values.get("alpha").is_none());
    let proto = state.doc.lock().unwrap().prototype(r.prototype_id).unwrap().clone();
    assert_eq!(first.resolved_properties(&proto)["alpha"], json!(7));
}

// -------------------------------------------------------------------- update

#[test]
fn prototype_update_applies_fields_and_reports_all_placements() {
    let state = AppState::new();
    let (proto_id, inst) = make_prototype_with_props(&state);
    // a nested placement of the same prototype inside another definition
    {
        let mut doc = state.doc.lock().unwrap();
        let wrapper = doc.add_prototype(Prototype {
            id: 0,
            name: "wrapper".into(),
            children: vec![InstanceNode::new(999, proto_id, [1.0, 1.0])],
            ..Default::default()
        });
        doc.add_root_instance(wrapper, [0.0, 0.0]);
    }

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
    // both the root placement and the definition-owned nested one
    assert!(affected.contains(&inst));
    assert_eq!(affected.len(), 2, "recursive: {affected:?}");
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
    property_set(&state, Some(inst), None, "threshold", &json!(99)).unwrap();
    assert_eq!(node_of(&state, inst).property_values["threshold"], json!(99));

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
                ..Default::default()
            }]),
            ..Default::default()
        },
    )
    .unwrap();
    let node = node_of(&state, inst);
    assert!(node.property_values.get("threshold").is_none(), "stale override pruned");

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
                ..Default::default()
            }]),
            ..Default::default()
        },
    )
    .unwrap();
    let node = node_of(&state, inst);
    assert!(node.hotspot_values.get("pointer").is_none(), "stale current pruned");
}

// -------------------------------------------------------------------- delete

#[test]
fn prototype_delete_removes_placements_recursively() {
    let state = AppState::new();
    let (proto_id, inst) = make_prototype_with_props(&state);
    // a placement of proto_id inside ANOTHER prototype's definition
    {
        let mut doc = state.doc.lock().unwrap();
        let wrapper = doc.add_prototype(Prototype {
            id: 0,
            name: "wrapper".into(),
            children: vec![InstanceNode::new(999, proto_id, [0.0, 0.0])],
            ..Default::default()
        });
        doc.add_root_instance(wrapper, [0.0, 0.0]);
    }
    seed_rect(&state, 100, 0.0, 0.0, 10.0, 10.0);
    select_instance(&state, inst);

    let deleted = prototype_delete(&state, proto_id).unwrap();
    assert_eq!(deleted.len(), 2, "root + definition-owned placement");
    assert!(deleted.contains(&inst));
    let doc = state.doc.lock().unwrap();
    assert!(doc.prototype(proto_id).is_none());
    assert!(doc.find_instance(inst).is_none());
    assert_eq!(doc.occurrences_of(proto_id), 0);
    assert_eq!(doc.entities.len(), 1, "unrelated entity untouched");
    drop(doc);
    assert!(state.selection.lock().unwrap().is_empty(), "selection pruned");

    assert!(prototype_delete(&state, proto_id).is_err());
}

// --------------------------------------------------------------- instantiate

#[test]
fn instantiate_places_instance_bbox_fit() {
    let state = AppState::new();
    let (proto_id, _) = make_prototype_with_props(&state);

    let id = instantiate(&state, proto_id, 30.0, 40.0).unwrap();
    {
        let doc = state.doc.lock().unwrap();
        let node = doc.find_instance(id).unwrap();
        assert_eq!(node.prototype, proto_id);
        // drawing = one rect at (0,0) → bbox min (0,0) → origin (30,40)
        assert_eq!(node.origin, [30.0, 40.0]);
        assert_eq!(node.property_values["threshold"], json!(40), "instance defaults prefilled");
        assert!(doc.get(id).is_none(), "instances are not entities");
    }
    let resolved = resolved_of(&state, id);
    assert_eq!(resolved.entities.len(), 1);
    assert_eq!(
        (resolved.entities[0].anchor.x, resolved.entities[0].anchor.y),
        (30.0, 40.0)
    );

    // unknown prototype errors
    assert!(instantiate(&state, 999, 0.0, 0.0).is_err());

    // drawing content away from the local origin → bbox-fit offsets it
    let mut doc = state.doc.lock().unwrap();
    let off_id = doc.add_prototype(Prototype {
        id: 0,
        name: "offset".into(),
        drawing: vec![Entity::new(0, EntityKind::Rect, Point::new(10.0, 20.0), Size::new(5.0, 5.0))],
        ..Default::default()
    });
    drop(doc);
    let id2 = instantiate(&state, off_id, 0.0, 0.0).unwrap();
    assert_eq!(node_of(&state, id2).origin, [-10.0, -20.0], "bbox-fit at (0,0)");

    // empty-drawing prototype → origin is the requested point
    let mut doc = state.doc.lock().unwrap();
    let empty_id = doc.add_prototype(Prototype {
        id: 0,
        name: "empty".into(),
        ..Default::default()
    });
    drop(doc);
    let id3 = instantiate(&state, empty_id, 7.0, 9.0).unwrap();
    assert_eq!(node_of(&state, id3).origin, [7.0, 9.0]);
}

// -------------------------------------------------------------- instance.tree

#[test]
fn tree_reports_root_and_per_prototype_children() {
    let state = AppState::new();
    let (proto_id, inst) = make_prototype_with_props(&state);
    {
        let mut doc = state.doc.lock().unwrap();
        doc.add_child_instance(proto_id, proto_id, [5.0, 5.0])
            .expect_err("self-placement is a cycle");
        let wrapper = doc.add_prototype(Prototype {
            id: 0,
            name: "wrapper".into(),
            ..Default::default()
        });
        doc.add_child_instance(wrapper, proto_id, [1.0, 2.0]).unwrap();
    }
    let tree = tree(&state);
    assert_eq!(tree.root.len(), 1);
    assert_eq!(tree.root[0].id, inst);
    assert_eq!(
        tree.prototypes.get(&proto_id.to_string()).map(|c| c.len()),
        Some(0),
        "self-placement was rejected"
    );
    // occurrences: the root instance + the wrapper's nested placement
    assert_eq!(state.doc.lock().unwrap().occurrences_of(proto_id), 2);
}

// ------------------------------------------------------------------ add_child

#[test]
fn instance_add_child_cycle_guarded_and_bbox_fit() {
    let state = AppState::new();
    let (proto_id, inst) = make_prototype_with_props(&state);
    let wrapper = {
        let mut doc = state.doc.lock().unwrap();
        doc.add_prototype(Prototype { id: 0, name: "wrapper".into(), ..Default::default() })
    };

    // add wrapper as a child of the gauge instance → lands in the gauge
    // definition, shared by all gauge placements
    let child = instance_add_child(&state, Some(inst), None, wrapper, 3.0, 4.0).unwrap();
    {
        let doc = state.doc.lock().unwrap();
        assert!(doc.prototype(proto_id).unwrap().children.iter().any(|c| c.id == child));
        assert_eq!(doc.find_instance(child).unwrap().origin, [3.0, 4.0]);
    }

    // direct cycle: placing wrapper inside wrapper is a cycle
    assert!(instance_add_child(&state, None, Some(wrapper), wrapper, 0.0, 0.0).is_err());
    // transitive cycle: wrapper → gauge → wrapper
    assert!(instance_add_child(&state, None, Some(wrapper), proto_id, 0.0, 0.0).is_err());
    // unknown parents / prototypes
    assert!(instance_add_child(&state, Some(999), None, wrapper, 0.0, 0.0).is_err());
    assert!(instance_add_child(&state, Some(inst), None, 999, 0.0, 0.0).is_err());
    // missing addressing
    assert!(instance_add_child(&state, None, None, wrapper, 0.0, 0.0).is_err());
}

// --------------------------------------------------------- instance.transform

#[test]
fn instance_transform_moves_placement_and_validates() {
    let state = AppState::new();
    let (_, inst) = make_prototype_with_props(&state);

    instance_transform(&state, inst, Some([10.0, 20.0]), Some([2.0, 0.0]), None).unwrap();
    let node = node_of(&state, inst);
    assert_eq!(node.origin, [10.0, 20.0]);
    assert_eq!(node.axis_u, [2.0, 0.0]);
    assert_eq!(node.axis_v, [0.0, 1.0], "absent axis untouched");

    // placement math flows into the resolved geometry: the drawing rect sits
    // at the local origin → it maps exactly to the placement origin
    let resolved = resolved_of(&state, inst);
    assert_eq!(
        (resolved.entities[0].anchor.x, resolved.entities[0].anchor.y),
        (10.0, 20.0)
    );

    // unknown instance, non-finite values
    assert!(instance_transform(&state, 999, Some([0.0, 0.0]), None, None).is_err());
    assert!(instance_transform(&state, inst, Some([f32::NAN, 0.0]), None, None).is_err());
}

// ---------------------------------------------------------- instance.delete

#[test]
fn instance_delete_removes_the_placement_and_prunes_selection() {
    let state = AppState::new();
    let (proto_id, inst) = make_prototype_with_props(&state);
    select_instance(&state, inst);

    assert!(instance_delete(&state, inst).unwrap());
    assert!(state.doc.lock().unwrap().find_instance(inst).is_none());
    assert!(state.selection.lock().unwrap().is_empty());
    assert_eq!(state.doc.lock().unwrap().occurrences_of(proto_id), 0);
    // deleting again is a no-op `false`
    assert!(!instance_delete(&state, inst).unwrap());
}

// -------------------------------------------------------------- edit context

#[test]
fn edit_context_confinement_accepts_and_rejects() {
    let state = AppState::new();
    let (proto_id, inst) = make_prototype_with_props(&state);
    let other = instantiate(&state, proto_id, 500.0, 500.0).unwrap();

    // enter edit context on the prototype → only its immediate children are
    // editable (inst is a ROOT placement → outside)
    edit_enter(&state, proto_id).unwrap();
    assert_eq!(state.doc.lock().unwrap().edit_context, Some(proto_id));
    assert!(state.selection.lock().unwrap().is_empty(), "selection cleared on enter");

    // root instance mutations are rejected
    let err = instance_transform(&state, inst, Some([1.0, 1.0]), None, None).unwrap_err();
    assert!(err.contains("outside the edit context"), "{err}");
    assert!(instance_delete(&state, inst).is_err());
    assert!(property_set(&state, Some(inst), None, "threshold", &json!(1)).is_err());
    assert!(hotspot_set(&state, Some(inst), None, "pointer", [1.0, 1.0]).is_err());

    // definition-owned placements ARE editable
    let mut doc = state.doc.lock().unwrap();
    let wrapper = doc.add_prototype(Prototype { id: 0, name: "w".into(), ..Default::default() });
    drop(doc);
    let child = instance_add_child(&state, None, Some(proto_id), wrapper, 2.0, 2.0).unwrap();
    instance_transform(&state, child, Some([3.0, 3.0]), None, None).unwrap();
    assert_eq!(node_of(&state, child).origin, [3.0, 3.0]);

    // add_child under a different prototype is rejected while editing …
    assert!(instance_add_child(&state, None, Some(wrapper), wrapper, 0.0, 0.0).is_err());
    // … but a parent instance whose prototype IS the edit context is fine
    // (`other` is a gauge placement → the child lands in the gauge definition)
    assert!(instance_add_child(&state, Some(other), None, wrapper, 0.0, 0.0).is_ok());

    // exit → everything editable again
    edit_exit(&state);
    assert!(state.doc.lock().unwrap().edit_context.is_none());
    instance_transform(&state, inst, Some([9.0, 9.0]), None, None).unwrap();

    // unknown prototype on enter
    assert!(edit_enter(&state, 999).is_err());
}

// ------------------------------------------------------------------- explode

#[test]
fn explode_bakes_content_and_reports_dropped_scripts() {
    let state = AppState::new();
    let (proto_id, inst) = make_prototype_with_props(&state);
    // gauge has a non-empty source → its script drawable is dropped
    let outcome = prototype_explode(&state, inst).unwrap();
    assert_eq!(outcome.dropped_script_drawables.len(), 1);
    assert_eq!(outcome.dropped_script_drawables[0].prototype, proto_id);
    // the 100×50 drawing rect is baked as an ordinary entity
    assert_eq!(outcome.entities.len(), 1);
    let doc = state.doc.lock().unwrap();
    assert!(doc.find_instance(inst).is_none(), "placement consumed");
    assert_eq!(doc.entities.len(), 1, "baked into the root scene");
    assert_eq!(doc.entities[0].anchor, Point::new(0.0, 0.0));
    drop(doc);

    // unknown instance errors
    assert!(prototype_explode(&state, inst).is_err());
}

#[test]
fn explode_bakes_children_recursively_into_the_same_context() {
    let state = AppState::new();
    let (proto_id, inst) = make_prototype_with_props(&state);
    {
        let mut doc = state.doc.lock().unwrap();
        let empty = doc.add_prototype(Prototype {
            id: 0,
            name: "empty".into(),
            drawing: vec![Entity::new(0, EntityKind::Rect, Point::new(1.0, 1.0), Size::new(2.0, 2.0))],
            ..Default::default()
        });
        doc.add_child_instance(proto_id, empty, [5.0, 5.0]).unwrap();
    }

    let outcome = prototype_explode(&state, inst).unwrap();
    // gauge's drawing rect + the child's rect, both in root coords
    assert_eq!(outcome.entities.len(), 2);
    // the exploding gauge has a script → its drawable drops (the child's
    // prototype has an empty source → nothing to drop for it)
    assert_eq!(outcome.dropped_script_drawables.len(), 1);
    assert_eq!(outcome.dropped_script_drawables[0].prototype, proto_id);
    let doc = state.doc.lock().unwrap();
    assert!(
        doc.entities.iter().any(|e| e.anchor == Point::new(6.0, 6.0)),
        "child baked at composed coords"
    );
    // The definition is NOT mutated: its children are shared by all gauge
    // instances — only the exploded placement is consumed.
    assert_eq!(
        doc.prototype(proto_id).unwrap().children.len(),
        1,
        "definition children untouched by explode"
    );
}

// --------------------------------------------------------------- property.set

#[test]
fn property_set_instance_scope_writes_only_that_instance() {
    let state = AppState::new();
    let (proto_id, inst) = make_prototype_with_props(&state);
    let inst2 = instantiate(&state, proto_id, 200.0, 0.0).unwrap();

    let outcome = property_set(&state, Some(inst), None, "threshold", &json!(85)).unwrap();
    assert_eq!(outcome, PropertySetOutcome::Instance(inst));
    assert_eq!(node_of(&state, inst).property_values["threshold"], json!(85));
    // the other instance untouched (keeps its prefilled default)
    assert_eq!(node_of(&state, inst2).property_values["threshold"], json!(40));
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
        doc.find_instance_mut(inst2).unwrap()
            .property_values
            .insert("unit".into(), json!("F"));
    }
    assert_eq!(node_of(&state, inst2).property_values["unit"], json!("F"));

    let outcome = property_set(&state, None, Some(proto_id), "unit", &json!("F")).unwrap();
    assert_eq!(outcome, PropertySetOutcome::Prototype(vec![inst, inst2]));

    let doc = state.doc.lock().unwrap();
    assert_eq!(doc.prototype(proto_id).unwrap().property("unit").unwrap().default, json!("F"));
    drop(doc);
    // overrides cleared on ALL instances → everyone resolves the new value
    for id in [inst, inst2] {
        let node = node_of(&state, id);
        assert!(node.property_values.get("unit").is_none(), "override cleared on {id}");
        let proto = state.doc.lock().unwrap().prototype(proto_id).unwrap().clone();
        assert_eq!(node.resolved_properties(&proto)["unit"], json!("F"));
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
    // non-instance id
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

// ---------------------------------------------------------------- hotspot.set

#[test]
fn hotspot_set_instance_current_and_prototype_reference() {
    let state = AppState::new();
    let (proto_id, inst) = make_prototype_with_props(&state);
    let inst2 = instantiate(&state, proto_id, 200.0, 0.0).unwrap();

    // instance current point
    let outcome = hotspot_set(&state, Some(inst), None, "pointer", [12.0, 34.0]).unwrap();
    assert_eq!(outcome, HotspotSetOutcome::Instance(inst));
    let node = node_of(&state, inst);
    assert_eq!(node.hotspot_values["pointer"], [12.0, 34.0]);
    // only that instance memorized it
    assert!(node_of(&state, inst2).hotspot_values.get("pointer").is_none());

    // prototype reference move affects all instances
    let outcome = hotspot_set(&state, None, Some(proto_id), "pointer", [1.0, 2.0]).unwrap();
    assert_eq!(outcome, HotspotSetOutcome::Prototype(vec![inst, inst2]));
    assert_eq!(
        state.doc.lock().unwrap().prototype(proto_id).unwrap().hotspot("pointer").unwrap().reference,
        [1.0, 2.0]
    );
    // inst keeps its memorized current; inst2 falls back to the new reference
    assert_eq!(node_of(&state, inst).hotspot_values["pointer"], [12.0, 34.0]);
    let proto = state.doc.lock().unwrap().prototype(proto_id).unwrap().clone();
    assert_eq!(node_of(&state, inst2).resolved_hotspots(&proto)["pointer"], [1.0, 2.0]);
}

#[test]
fn hotspot_set_errors_clearly() {
    let state = AppState::new();
    let (proto_id, inst) = make_prototype_with_props(&state);
    // undeclared hotspot
    assert!(hotspot_set(&state, Some(inst), None, "nope", [0.0, 0.0]).is_err());
    // non-finite point
    assert!(hotspot_set(&state, Some(inst), None, "pointer", [f32::NAN, 0.0]).is_err());
    // non-instance id
    seed_rect(&state, 100, 0.0, 0.0, 5.0, 5.0);
    assert!(hotspot_set(&state, Some(100), None, "pointer", [0.0, 0.0]).is_err());
    // missing addressing
    assert!(hotspot_set(&state, None, None, "pointer", [0.0, 0.0]).is_err());
    // A Prototype-mode hotspot dragged on an instance moves the shared point
    {
        let mut doc = state.doc.lock().unwrap();
        doc.prototype_mut(proto_id).unwrap().hotspots.push(HotspotDef {
            key: "pivot".into(),
            label: "Pivot".into(),
            reference: [0.0, 0.0],
            mode: HotspotMode::Prototype,
            ..Default::default()
        });
    }
    let outcome = hotspot_set(&state, Some(inst), None, "pivot", [1.0, 1.0]).unwrap();
    assert!(matches!(outcome, HotspotSetOutcome::Prototype(ref ids) if ids.contains(&inst)));
    let pivot = |state: &AppState| {
        let doc = state.doc.lock().unwrap();
        doc.prototype(proto_id).unwrap().hotspot("pivot").unwrap().resolved_current(&Default::default())
    };
    assert_eq!(pivot(&state), [1.0, 1.0]);
    assert!(node_of(&state, inst).hotspot_values.get("pivot").is_none());
    // moving the reference (prototype editor) resets the shared point
    assert!(hotspot_set(&state, None, Some(proto_id), "pivot", [3.0, 3.0]).is_ok());
    assert_eq!(pivot(&state), [3.0, 3.0]);
}

// ---------------------------------------------------- occurrences & list

#[test]
fn list_reports_occurrences_and_external_false() {
    let state = AppState::new();
    let (proto_id, _) = make_prototype_with_props(&state);
    instantiate(&state, proto_id, 1.0, 1.0).unwrap();
    instantiate(&state, proto_id, 2.0, 2.0).unwrap();
    let entries = list(&state);
    let entry = entries.iter().find(|e| e.prototype.id == proto_id).unwrap();
    assert_eq!(entry.occurrences, 3, "the seeded root instance + two placed");
    assert!(!entry.external);
}

// ---------------------------------------------------------------- dispatchable

#[test]
fn dispatchable_covers_plain_scripted_and_instances() {
    let state = AppState::new();
    let (proto_id, inst) = make_prototype_with_props(&state);
    // instance of a prototype with a source → dispatchable
    assert!(instance_dispatchable(&state, inst));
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
    assert!(!instance_dispatchable(&state, inst));
    // missing instance/entity → false
    assert!(!instance_dispatchable(&state, 999));
    assert!(!dispatchable(&state, 999));
}

// ------------------------------------------------------- resolved_definition

#[test]
fn resolved_definition_exposes_drawing_and_children() {
    let state = AppState::new();
    let (proto_id, _) = make_prototype_with_props(&state);
    let def = resolved_definition(&state, proto_id).unwrap();
    assert_eq!(def.entities.len(), 1);
    assert_eq!(def.properties["threshold"], json!(40));
    assert!(firecanvas_core::resolve_definition(&state.doc.lock().unwrap(), 999).is_err());
}

// ------------------------------------------------------------ run buttons

fn add_button_prototype(state: &AppState, key: &str) -> u64 {
    let mut doc = state.doc.lock().unwrap();
    doc.add_prototype(Prototype {
        id: 0,
        name: key.into(),
        properties: vec![PrototypeProperty {
            key: key.into(),
            label: "Go".into(),
            kind: firecanvas_core::PropKind::Button,
            default: json!(0),
            scope: PropertyScope::Instance,
            ..Default::default()
        }],
        ..Default::default()
    })
}

#[test]
fn run_selected_and_all_press_only_objects_with_a_run_button() {
    let state = AppState::new();
    let (_, plain) = make_prototype_with_props(&state);
    let with_run = add_button_prototype(&state, "run");
    let other = add_button_prototype(&state, "press");
    let (a, b, push) = {
        let mut doc = state.doc.lock().unwrap();
        (doc.add_root_instance(with_run, [0.0, 0.0]), doc.add_root_instance(with_run, [200.0, 0.0]), doc.add_root_instance(other, [0.0, 200.0]))
    };
    assert_eq!(runnable(&state, false), vec![a, b], "a button called press, or none, has no run");
    // nothing selected
    assert!(runnable(&state, true).is_empty());
    *state.selection.lock().unwrap() = vec![
        SelectionTarget::Instance { id: b },
        SelectionTarget::Instance { id: plain },
        SelectionTarget::Instance { id: push },
    ];
    assert_eq!(runnable(&state, true), vec![b]);
    // each press is later than the one before, even within one millisecond
    press_run(&state, b).unwrap();
    let first = node_of(&state, b).property_values["run"].as_f64().unwrap();
    press_run(&state, b).unwrap();
    let second = node_of(&state, b).property_values["run"].as_f64().unwrap();
    assert!(first > 1.0e12 && second > first);
    assert!(node_of(&state, a).property_values.get("run").is_none(), "the others stay as they were");
}
