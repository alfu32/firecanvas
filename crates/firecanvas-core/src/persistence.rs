//! `.fcx` native format: versioned JSON file, gzip optional.

use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::Document;

const MAGIC: &str = "firecanvas";

#[derive(Debug, Serialize, Deserialize)]
struct FcxFile {
    magic: String,
    version: u32,
    document: Document,
}

pub fn save_document(doc: &Document, path: &Path) -> std::io::Result<()> {
    let file = FcxFile {
        magic: MAGIC.to_string(),
        version: doc.version,
        document: doc.clone(),
    };
    let json = serde_json::to_string_pretty(&file)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    fs::write(path, json)
}

pub fn load_document(path: &Path) -> std::io::Result<Document> {
    let raw = fs::read_to_string(path)?;
    let mut value: serde_json::Value = serde_json::from_str(&raw)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    if value.get("magic").and_then(|v| v.as_str()) != Some(MAGIC) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "not a firecanvas file",
        ));
    }
    // v2 → v3 migration must run at the JSON level: the v2 `Entity
    // .prototype` field no longer exists on the typed `Entity`, so a typed
    // deserialization would silently drop it (serde ignores unknown fields).
    let migrated = migrate_v2_json_to_v3(&mut value);
    let file: FcxFile = serde_json::from_value(value)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    let mut doc = file.document;
    if migrated > 0 {
        assign_migrated_instance_ids(&mut doc);
    }
    repair_instance_ids(&mut doc);
    separate_script_ids(&mut doc);
    // a line or ink stroke is where its points are; older files could carry a
    // box that had been moved without them
    let drawings = doc.prototypes.iter_mut().flat_map(|p| p.drawing.iter_mut());
    doc.entities.iter_mut().chain(drawings).for_each(|e| e.fit_to_points());
    // In-memory version migration: a successfully loaded older document is
    // now a current-version document (new fields are serde-defaulted; the
    // next save writes them). Forward compatibility is serde's job — unknown
    // future versions are NOT rejected here (lenient by design).
    if doc.version < crate::DOCUMENT_VERSION {
        doc.version = crate::DOCUMENT_VERSION;
    }
    Ok(doc)
}

/// v2 → v3 migration at the JSON level (M16, D-025): entities carrying the
/// old `PrototypeRef` become root instance nodes
/// (`origin` = entity anchor, uniform scale derived from entity size vs the
/// prototype drawing bbox when trivially available — else identity —
/// `propertyValues`/`hotspotValues` carried over from `property_values`/
/// `hotspot_current`), and the entity is removed. Returns the number of
/// migrated entities (0 = nothing to do). Ids are assigned in the JSON
/// (starting past the highest existing instance id, else 0) so the typed
/// load sees consistent data; `nextInstanceId` is updated to match.
pub fn migrate_v2_json_to_v3(value: &mut serde_json::Value) -> usize {
    let Some(doc) = value.get_mut("document") else { return 0 };
    // Work on owned copies so the `document` object is not held borrowed.
    let Some(entities) = doc
        .get("entities")
        .and_then(|e| e.as_array())
        .cloned()
    else {
        return 0;
    };
    let prototypes = doc.get("prototypes").cloned().unwrap_or(serde_json::json!([]));
    let mut instances: Vec<serde_json::Value> = doc
        .get("instances")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let mut next = instances
        .iter()
        .filter_map(|n| n.get("id").and_then(|v| v.as_u64()))
        .max()
        .map(|m| m + 1)
        .unwrap_or(0);

    let mut migrated = 0usize;
    let mut kept: Vec<serde_json::Value> = Vec::with_capacity(entities.len());
    for e in entities.into_iter() {
        let Some(proto_ref) = e.get("prototype").cloned() else {
            kept.push(e);
            continue;
        };
        if !proto_ref.is_object() {
            kept.push(e);
            continue;
        }
        let pid = proto_ref.get("prototype").and_then(|v| v.as_u64()).unwrap_or(0);
        let ax = e
            .get("anchor")
            .and_then(|a| a.get("x"))
            .and_then(|v| v.as_f64())
            .unwrap_or(0.0) as f32;
        let ay = e
            .get("anchor")
            .and_then(|a| a.get("y"))
            .and_then(|v| v.as_f64())
            .unwrap_or(0.0) as f32;
        let sw = e
            .get("size")
            .and_then(|a| a.get("width"))
            .and_then(|v| v.as_f64())
            .unwrap_or(0.0) as f32;
        let sh = e
            .get("size")
            .and_then(|a| a.get("height"))
            .and_then(|v| v.as_f64())
            .unwrap_or(0.0) as f32;
        // Uniform scale from entity size vs the prototype drawing bbox, when
        // trivially available; else identity.
        let scale = drawing_bbox_size(&prototypes, pid)
            .and_then(|(bw, bh)| {
                if bw > 0.5 {
                    Some(sw / bw)
                } else if bh > 0.5 {
                    Some(sh / bh)
                } else {
                    None
                }
            })
            .filter(|s| s.is_finite() && *s > 0.0)
            .unwrap_or(1.0);
        instances.push(serde_json::json!({
            "id": next,
            "prototype": pid,
            "origin": [ax, ay],
            "axisU": [scale, 0.0],
            "axisV": [0.0, scale],
            "propertyValues":
                proto_ref.get("property_values").cloned().unwrap_or(serde_json::json!({})),
            "hotspotValues":
                proto_ref.get("hotspot_current").cloned().unwrap_or(serde_json::json!({})),
            "children": [],
        }));
        next += 1;
        migrated += 1;
    }
    if migrated > 0 {
        if let Some(existing) = doc.get("nextInstanceId").and_then(|v| v.as_u64()) {
            next = next.max(existing);
        }
        doc["instances"] = serde_json::Value::Array(instances);
        doc["nextInstanceId"] = serde_json::json!(next);
        doc["entities"] = serde_json::Value::Array(kept);
    }
    migrated
}

/// (width, height) of a prototype's drawing bbox from raw v2 JSON;
/// `None` when the prototype is unknown or has no drawing.
fn drawing_bbox_size(prototypes: &serde_json::Value, pid: u64) -> Option<(f32, f32)> {
    let proto = prototypes.as_array()?.iter().find(|p| p.get("id").and_then(|v| v.as_u64()) == Some(pid))?;
    let drawing = proto.get("drawing")?.as_array()?;
    let mut min = [f32::MAX; 2];
    let mut max = [f32::MIN; 2];
    let mut any = false;
    for e in drawing {
        let ax = e.get("anchor").and_then(|a| a.get("x")).and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
        let ay = e.get("anchor").and_then(|a| a.get("y")).and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
        let sw = e.get("size").and_then(|a| a.get("width")).and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
        let sh = e.get("size").and_then(|a| a.get("height")).and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
        any = true;
        min[0] = min[0].min(ax);
        min[1] = min[1].min(ay);
        max[0] = max[0].max(ax + sw);
        max[1] = max[1].max(ay + sh);
    }
    if !any {
        return None;
    }
    Some((max[0] - min[0], max[1] - min[1]))
}

/// Assign ids to migrated instances (which carry ids from the JSON pass) —
/// kept as a typed post-pass for symmetry with the JSON counters; then
/// repair `next_instance_id` so it always covers the highest id in the tree.
fn assign_migrated_instance_ids(doc: &mut Document) {
    repair_instance_ids(doc);
}

fn repair_instance_ids(doc: &mut Document) {
    fn max_id(nodes: &[crate::InstanceNode]) -> Option<u64> {
        nodes.iter().map(|n| n.id).max()
    }
    let mut max = max_id(&doc.instances);
    for p in &doc.prototypes {
        max = max.max(max_id(&p.children));
    }
    if let Some(max) = max {
        doc.next_instance_id = doc.next_instance_id.max(max + 1);
    }
}

/// Older documents numbered scripted entities and instances independently, so
/// two scripts could share an id. Such instances get a fresh one; their links
/// follow.
fn separate_script_ids(doc: &mut Document) {
    let scripted: Vec<u64> = doc
        .entities
        .iter()
        .filter(|e| e.script.is_some())
        .map(|e| e.id)
        .collect();
    for old in scripted {
        if doc.find_instance(old).is_none() {
            continue;
        }
        let new = doc.allocate_instance_id();
        if let Some(node) = doc.find_instance_mut(old) {
            node.id = new;
        }
        for link in &mut doc.links {
            for end in [&mut link.from, &mut link.to] {
                if end.instance == old {
                    end.instance = new;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scripted_entities_and_instances_never_share_an_id() {
        let mut doc = Document::new();
        let proto = doc.add_prototype(Default::default());
        let first = doc.add_root_instance(proto, [0.0, 0.0]);
        let mut scripted = Entity::new(0, EntityKind::Scripted, Point::new(0.0, 0.0), Size::new(1.0, 1.0));
        scripted.script = Some(Default::default());
        let entity = doc.add(scripted);
        let second = doc.add_root_instance(proto, [0.0, 0.0]);
        assert!(first != entity && second != entity && first != second);

        // an old document where they collide
        doc.find_instance_mut(first).unwrap().id = entity;
        doc.links.push(crate::Link {
            id: 1,
            from: crate::SlotRef { instance: entity, slot: "o".into() },
            to: crate::SlotRef { instance: second, slot: "i".into() },
        });
        let path = std::env::temp_dir().join(format!("fc-ids-{}.fcx", std::process::id()));
        save_document(&doc, &path).unwrap();
        let loaded = load_document(&path).unwrap();
        std::fs::remove_file(path).ok();
        let moved = loaded.instances[0].id;
        assert_ne!(moved, entity);
        assert_eq!(loaded.links[0].from.instance, moved);
    }
    use crate::{
        Entity, EntityKind, HotspotDef, HotspotMode, Point, Prototype,
        PrototypeProperty, PropKind, PropertyScope, Size,
    };
    use serde_json::json;

    #[test]
    fn round_trip() {
        let mut doc = Document::new();
        let mut e = Entity::new(
            doc.allocate_id(),
            EntityKind::Text,
            Point::new(10.0, 20.0),
            Size::new(100.0, 40.0),
        );
        e.text = Some(crate::TextData {
            content: "hello".into(),
            wrap_width: 0.0,
        });
        doc.add(e);
        let dir = std::env::temp_dir();
        let path = dir.join("firecanvas_test_roundtrip.fcx");
        save_document(&doc, &path).unwrap();
        let loaded = load_document(&path).unwrap();
        assert_eq!(loaded.entities.len(), 1);
        assert_eq!(
            loaded.entities[0].text.as_ref().unwrap().content,
            "hello"
        );
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn round_trip_table_and_image() {
        use base64::Engine as _;
        let mut doc = Document::new();
        // table
        let mut t = Entity::new(doc.allocate_id(), EntityKind::Table, Point::new(0., 0.), Size::new(300., 120.));
        t.set_table(2, 3, vec!["a".into(), "b".into(), "c".into(), "d".into(), "e".into(), "f".into()]);
        doc.add(t);
        // image
        let mut im = Entity::new(doc.allocate_id(), EntityKind::Image, Point::new(5., 5.), Size::new(16., 16.));
        im.set_image("dot.png", "iVBORw0KGgoAAAANSUhEUg==");
        doc.add(im);
        let path = std::env::temp_dir().join("firecanvas_test_ri.fcx");
        save_document(&doc, &path).unwrap();
        let loaded = load_document(&path).unwrap();
        assert_eq!(loaded.entities.len(), 2);
        let t2 = loaded.entities.iter().find(|e| e.kind == EntityKind::Table).unwrap();
        assert_eq!(t2.table_shape(), (2, 3));
        assert_eq!(t2.table_cells()[4], "e");
        let im2 = loaded.entities.iter().find(|e| e.kind == EntityKind::Image).unwrap();
        assert_eq!(im2.image_b64(), Some("iVBORw0KGgoAAAANSUhEUg=="));
        std::fs::remove_file(&path).ok();
    }

    /// A v3 document with a prototype (properties, v3 hotspots, a nested
    /// child placement), a root instance with property overrides + memorized
    /// hotspot currents, and an active edit context — round-tripped through
    /// the real `.fcx` file format.
    #[test]
    fn round_trip_v3_instances_hotspots_and_edit_context() {
        let mut doc = Document::new();
        assert_eq!(doc.version, crate::DOCUMENT_VERSION);

        let prototype = Prototype {
            id: 0, // assigned by add_prototype
            name: "gauge".into(),
            source: "class Gauge { onCreate(a) { return a.canvas.rect(0,0,10,10); } }".into(),
            drawing: vec![Entity::new(0, EntityKind::Rect, Point::new(0., 0.), Size::new(10., 10.))],
            properties: vec![
                PrototypeProperty {
                    key: "threshold".into(),
                    label: "Threshold".into(),
                    kind: PropKind::Number,
                    default: json!(40),
                    scope: PropertyScope::Instance,
                    ..Default::default()
                },
                PrototypeProperty {
                    key: "unit".into(),
                    label: "Unit".into(),
                    kind: PropKind::Enum { options: vec!["C".into(), "F".into()] },
                    default: json!("C"),
                    scope: PropertyScope::Prototype,
                    ..Default::default()
                },
            ],
            hotspots: vec![
                HotspotDef {
                    key: "pointer".into(),
                    label: "Pointer".into(),
                    reference: [5.0, 0.0],
                    mode: HotspotMode::Instance,
                    ..Default::default()
                },
                HotspotDef {
                    key: "pivot".into(),
                    label: "Pivot".into(),
                    reference: [0.0, 5.0],
                    mode: HotspotMode::Prototype,
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        let proto_id = doc.add_prototype(prototype);
        assert_eq!(proto_id, 0);

        // Nested placement owned by the definition (a second prototype "dial").
        let dial = doc.add_prototype(Prototype {
            name: "dial".into(),
            drawing: vec![Entity::new(0, EntityKind::Ellipse, Point::new(0., 0.), Size::new(4., 4.))],
            ..Default::default()
        });
        let child = doc.add_child_instance(proto_id, dial, [20.0, 0.0]).unwrap();

        // Root instances with overrides + hotspot currents.
        let root = doc.add_root_instance(proto_id, [30.0, 40.0]);
        {
            let node = doc.find_instance_mut(root).unwrap();
            node.property_values.insert("threshold".to_string(), json!(75));
            node.hotspot_values.insert("pointer".to_string(), [3.5, 4.5]);
        }
        // A second instance without overrides (all defaults).
        doc.add_root_instance(proto_id, [300.0, 40.0]);

        // In-place editing context.
        doc.edit_context = Some(proto_id);

        let path = std::env::temp_dir().join("firecanvas_test_proto.fcx");
        save_document(&doc, &path).unwrap();
        let loaded = load_document(&path).unwrap();

        assert_eq!(loaded.version, crate::DOCUMENT_VERSION);
        assert_eq!(loaded.entities.len(), 0); // instances are not entities
        assert_eq!(loaded.prototypes.len(), 2);
        assert_eq!(loaded.next_prototype_id, 2);
        assert_eq!(loaded.edit_context, Some(proto_id));
        assert_eq!(loaded.next_instance_id, 3); // 2 roots + 1 definition child
        assert_eq!(loaded.instances.len(), 2);

        let proto = loaded.prototype(proto_id).unwrap();
        assert_eq!(proto.name, "gauge");
        assert_eq!(proto.properties.len(), 2);
        assert_eq!(proto.hotspots.len(), 2);
        assert_eq!(proto.hotspots[0].reference, [5.0, 0.0]);
        assert_eq!(proto.hotspots[0].operation, crate::HotspotOperation::Move);
        assert_eq!(proto.children.len(), 1);
        assert_eq!(proto.children[0].id, child);

        let inst = &loaded.instances[0];
        assert_eq!(inst.id, root);
        assert_eq!(inst.property_values["threshold"], json!(75));
        assert_eq!(inst.hotspot_values["pointer"], [3.5, 4.5]);
        let resolved_props = inst.resolved_properties(proto);
        assert_eq!(resolved_props["threshold"], json!(75));
        assert_eq!(resolved_props["unit"], json!("C"));
        let resolved_hotspots = inst.resolved_hotspots(proto);
        assert_eq!(resolved_hotspots["pointer"], [3.5, 4.5]);
        assert_eq!(resolved_hotspots["pivot"], [0.0, 5.0]);
        // Default instance resolves prototype defaults everywhere.
        let inst2 = &loaded.instances[1];
        assert_eq!(inst2.resolved_properties(proto)["threshold"], json!(40));
        assert_eq!(inst2.resolved_hotspots(proto)["pointer"], [5.0, 0.0]);

        // Resolution still works after the round trip.
        let r = crate::resolve_instance(&loaded, root).unwrap();
        assert_eq!(r.children.len(), 1);
        assert_eq!(r.children[0].world.origin, [50.0, 40.0]);

        std::fs::remove_file(&path).ok();
    }

    /// v2 → v3 migration: a `.fcx` written before M16 (version 2, `Scripted`
    /// entities carrying a `PrototypeRef`) loads as a v3 document — the
    /// prototype-ref entities become root instance nodes (origin = entity
    /// anchor, uniform scale derived from entity size vs the prototype
    /// drawing bbox, property/hotspot maps carried over) and the entities are
    /// removed.
    #[test]
    fn v2_document_migrates_prototype_ref_entities_to_root_instances() {
        // Hand-written v2 wire shape (exactly what pre-M16 save_document
        // produced): PrototypeRef serialized as { prototype, property_values,
        // hotspot_current } on a Scripted entity.
        let v2 = json!({
            "magic": "firecanvas",
            "version": 2,
            "document": {
                "version": 2,
                "next_id": 3,
                "entities": [
                    {
                        "id": 1, "kind": "Scripted",
                        "anchor": { "x": 30.0, "y": 40.0 },
                        "size": { "width": 200.0, "height": 200.0 },
                        "rotation_deg": 0.0,
                        "style": { "fill": null, "stroke": null, "stroke_width": 2.0,
                                   "opacity": 1.0, "font_family": "Zed Plex Sans",
                                   "font_size": 16.0, "font_weight": 400,
                                   "text_color": null },
                        "text": null, "script": null, "data": null,
                        "prototype": {
                            "prototype": 0,
                            "property_values": { "threshold": 75 },
                            "hotspot_current": { "pointer": [3.5, 4.5] }
                        }
                    },
                    {
                        "id": 2, "kind": "Rect",
                        "anchor": { "x": 0.0, "y": 0.0 },
                        "size": { "width": 10.0, "height": 10.0 },
                        "rotation_deg": 0.0,
                        "style": { "fill": null, "stroke": null, "stroke_width": 2.0,
                                   "opacity": 1.0, "font_family": "Zed Plex Sans",
                                   "font_size": 16.0, "font_weight": 400,
                                   "text_color": null },
                        "text": null, "script": null, "data": null
                    }
                ],
                "camera": { "pan_x": 0.0, "pan_y": 0.0, "zoom": 1.0 },
                "prototypes": [
                    {
                        "id": 0, "name": "gauge", "source": "class Gauge {}",
                        "drawing": [
                            { "id": 0, "kind": "Rect",
                              "anchor": { "x": 0.0, "y": 0.0 },
                              "size": { "width": 10.0, "height": 10.0 },
                              "rotation_deg": 0.0,
                              "style": { "fill": null, "stroke": null, "stroke_width": 2.0,
                                         "opacity": 1.0, "font_family": "Zed Plex Sans",
                                         "font_size": 16.0, "font_weight": 400,
                                         "text_color": null },
                              "text": null, "script": null, "data": null }
                        ],
                        "properties": [], "hotspots": []
                    }
                ],
                "next_prototype_id": 1
            }
        });
        let path = std::env::temp_dir().join("firecanvas_test_v2.fcx");
        std::fs::write(&path, serde_json::to_string_pretty(&v2).unwrap()).unwrap();
        let doc = load_document(&path).unwrap();
        std::fs::remove_file(&path).ok();

        assert_eq!(doc.version, crate::DOCUMENT_VERSION);
        // The prototype-ref entity is gone (the plain rect stays).
        assert_eq!(doc.entities.len(), 1);
        assert_eq!(doc.entities[0].kind, EntityKind::Rect);
        // …and became a root instance node.
        assert_eq!(doc.instances.len(), 1);
        let node = &doc.instances[0];
        assert_eq!(node.id, 0);
        assert_eq!(node.prototype, 0);
        assert_eq!(node.origin, [30.0, 40.0]);
        // Uniform scale from entity size (200) vs drawing bbox (10) = 20.
        assert_eq!(node.axis_u, [20.0, 0.0]);
        assert_eq!(node.axis_v, [0.0, 20.0]);
        assert_eq!(node.property_values["threshold"], json!(75));
        assert_eq!(node.hotspot_values["pointer"], [3.5, 4.5]);
        assert_eq!(doc.next_instance_id, 1);
        assert_eq!(doc.edit_context, None);

        // And a migrated v2 document re-saves as a valid v3 file.
        let path = std::env::temp_dir().join("firecanvas_test_v2_resave.fcx");
        save_document(&doc, &path).unwrap();
        let raw: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(raw["version"], crate::DOCUMENT_VERSION);
        assert_eq!(raw["document"]["nextInstanceId"], json!(1));
        assert_eq!(raw["document"]["instances"][0]["origin"], json!([30.0, 40.0]));
        std::fs::remove_file(&path).ok();
    }

    /// v2 → v3 migration falls back to identity axes when the prototype
    /// drawing bbox is unknown/empty or the scale is not usable.
    #[test]
    fn v2_migration_identity_axes_when_scale_not_derivable() {
        let mut v2 = json!({
            "magic": "firecanvas",
            "version": 2,
            "document": {
                "version": 2,
                "next_id": 1,
                "entities": [
                    {
                        "id": 1, "kind": "Scripted",
                        "anchor": { "x": 5.0, "y": 6.0 },
                        "size": { "width": 100.0, "height": 50.0 },
                        "rotation_deg": 0.0,
                        "style": { "fill": null, "stroke": null, "stroke_width": 2.0,
                                   "opacity": 1.0, "font_family": "Zed Plex Sans",
                                   "font_size": 16.0, "font_weight": 400,
                                   "text_color": null },
                        "text": null, "script": null, "data": null,
                        "prototype": { "prototype": 9 }
                    }
                ],
                "camera": { "pan_x": 0.0, "pan_y": 0.0, "zoom": 1.0 },
                "prototypes": [],
                "next_prototype_id": 0
            }
        });
        let migrated = migrate_v2_json_to_v3(&mut v2);
        assert_eq!(migrated, 1);
        let inst = &v2["document"]["instances"][0];
        assert_eq!(inst["origin"], json!([5.0, 6.0]));
        // Unknown prototype (9) → no drawing bbox → identity axes.
        assert_eq!(inst["axisU"], json!([1.0, 0.0]));
        assert_eq!(inst["axisV"], json!([0.0, 1.0]));
        assert_eq!(inst["id"], json!(0));
        assert_eq!(v2["document"]["nextInstanceId"], json!(1));
        assert_eq!(v2["document"]["entities"], json!([]));
    }

    /// v1 compatibility: a `.fcx` written before M14 (no `prototypes` field,
    /// no prototype refs, `version: 1`) must load unchanged and be migrated
    /// to the current version in memory.
    #[test]
    fn v1_document_loads_via_serde_defaults() {
        // Hand-written v1 wire shape (exactly what pre-M14 save_document
        // produced — no prototypes/next_prototype_id, plain Scripted entity).
        let v1 = json!({
            "magic": "firecanvas",
            "version": 1,
            "document": {
                "version": 1,
                "next_id": 2,
                "entities": [
                    {
                        "id": 1, "kind": "Scripted",
                        "anchor": { "x": 5.0, "y": 6.0 },
                        "size": { "width": 100.0, "height": 50.0 },
                        "rotation_deg": 0.0,
                        "style": { "fill": null, "stroke": null, "stroke_width": 2.0,
                                   "opacity": 1.0, "font_family": "Zed Plex Sans",
                                   "font_size": 16.0, "font_weight": 400,
                                   "text_color": null },
                        "text": null,
                        "script": { "source": "class K {}", "class_name": "K" },
                        "data": null
                    }
                ],
                "camera": { "pan_x": 1.0, "pan_y": 2.0, "zoom": 3.0 }
            }
        });
        let path = std::env::temp_dir().join("firecanvas_test_v1.fcx");
        std::fs::write(&path, serde_json::to_string_pretty(&v1).unwrap()).unwrap();
        let doc = load_document(&path).unwrap();
        std::fs::remove_file(&path).ok();

        // Migrated version, prototypes/instances defaulted to empty.
        assert_eq!(doc.version, crate::DOCUMENT_VERSION);
        assert!(doc.prototypes.is_empty());
        assert!(doc.instances.is_empty());
        assert_eq!(doc.next_prototype_id, 0);
        assert_eq!(doc.next_instance_id, 0);
        assert_eq!(doc.edit_context, None);
        // Entity loads without a prototype field (the field no longer
        // exists); script intact.
        let e = &doc.entities[0];
        assert_eq!(e.script.as_ref().unwrap().source, "class K {}");

        // And a v1 document re-saves as a valid current-version file.
        let path = std::env::temp_dir().join("firecanvas_test_v1_resave.fcx");
        save_document(&doc, &path).unwrap();
        let raw: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(raw["version"], crate::DOCUMENT_VERSION);
        assert_eq!(raw["document"]["prototypes"], json!([]));
        assert_eq!(raw["document"]["instances"], json!([]));
        assert_eq!(raw["document"]["editContext"], json!(null));
        std::fs::remove_file(&path).ok();
    }

}
