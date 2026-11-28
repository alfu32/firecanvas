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
    let file: FcxFile = serde_json::from_str(&raw)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    if file.magic != MAGIC {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "not a firecanvas file",
        ));
    }
    let mut doc = file.document;
    // In-memory version migration: a successfully loaded v1 document is now
    // a v2 document (the new prototype fields are serde-defaulted; the next
    // save writes them). Forward compatibility is serde's job — unknown
    // future versions are NOT rejected here (lenient by design).
    if doc.version < crate::DOCUMENT_VERSION {
        doc.version = crate::DOCUMENT_VERSION;
    }
    Ok(doc)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Entity, EntityKind, HotspotDef, HotspotMode, Point, Prototype, PrototypeProperty,
        PrototypeRef, PropKind, PropertyScope, Size,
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

    /// A v2 document with a prototype, an instance entity (prototype ref with
    /// instance property values + memorized hotspot currents), round-tripped
    /// through the real `.fcx` file format.
    #[test]
    fn round_trip_prototypes_instances_and_hotspot_currents() {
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
                },
                PrototypeProperty {
                    key: "unit".into(),
                    label: "Unit".into(),
                    kind: PropKind::Enum { options: vec!["C".into(), "F".into()] },
                    default: json!("C"),
                    scope: PropertyScope::Prototype,
                },
            ],
            hotspots: vec![
                HotspotDef {
                    key: "pointer".into(),
                    label: "Pointer".into(),
                    reference: [5.0, 0.0],
                    mode: HotspotMode::Instance,
                },
                HotspotDef {
                    key: "pivot".into(),
                    label: "Pivot".into(),
                    reference: [0.0, 5.0],
                    mode: HotspotMode::Prototype,
                },
            ],
        };
        let proto_id = doc.add_prototype(prototype);
        assert_eq!(proto_id, 0);

        // Instance entity with overrides + hotspot currents.
        let mut e = Entity::new(
            doc.allocate_id(),
            EntityKind::Scripted,
            Point::new(30.0, 40.0),
            Size::new(200.0, 120.0),
        );
        e.prototype = Some(PrototypeRef {
            prototype: proto_id,
            property_values: [("threshold".to_string(), json!(75))].into_iter().collect(),
            hotspot_current: [("pointer".to_string(), [3.5, 4.5])].into_iter().collect(),
        });
        doc.add(e);
        // A second instance without overrides (all defaults).
        let mut e2 = Entity::new(
            doc.allocate_id(),
            EntityKind::Scripted,
            Point::new(300.0, 40.0),
            Size::new(200.0, 120.0),
        );
        e2.prototype = Some(PrototypeRef { prototype: proto_id, ..Default::default() });
        doc.add(e2);

        let path = std::env::temp_dir().join("firecanvas_test_proto.fcx");
        save_document(&doc, &path).unwrap();
        let loaded = load_document(&path).unwrap();

        assert_eq!(loaded.version, crate::DOCUMENT_VERSION);
        assert_eq!(loaded.prototypes.len(), 1);
        assert_eq!(loaded.next_prototype_id, 1);
        let proto = loaded.prototype(proto_id).unwrap();
        assert_eq!(proto.name, "gauge");
        assert_eq!(proto.properties.len(), 2);
        assert_eq!(proto.hotspots.len(), 2);
        assert_eq!(proto.hotspots[0].reference, [5.0, 0.0]);

        assert_eq!(loaded.instances_of(proto_id).len(), 2);
        let inst = loaded.entities[0].prototype.as_ref().unwrap();
        assert_eq!(inst.property_values["threshold"], json!(75));
        assert_eq!(inst.hotspot_current["pointer"], [3.5, 4.5]);
        let resolved_props = inst.resolved_properties(proto);
        assert_eq!(resolved_props["threshold"], json!(75));
        assert_eq!(resolved_props["unit"], json!("C"));
        let resolved_hotspots = inst.resolved_hotspots(proto);
        assert_eq!(resolved_hotspots["pointer"], [3.5, 4.5]);
        assert_eq!(resolved_hotspots["pivot"], [0.0, 5.0]);
        // Default instance resolves prototype defaults everywhere.
        let inst2 = loaded.entities[1].prototype.as_ref().unwrap();
        assert_eq!(inst2.resolved_properties(proto)["threshold"], json!(40));
        assert_eq!(inst2.resolved_hotspots(proto)["pointer"], [5.0, 0.0]);

        std::fs::remove_file(&path).ok();
    }

    /// v1 compatibility: a `.fcx` written before M14 (no `prototypes` field,
    /// no `prototype` on entities, `version: 1`) must load unchanged and be
    /// migrated to the current version in memory.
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

        // Migrated version, prototypes defaulted to empty.
        assert_eq!(doc.version, crate::DOCUMENT_VERSION);
        assert!(doc.prototypes.is_empty());
        assert_eq!(doc.next_prototype_id, 0);
        // Entity loads without the prototype field → None; script intact.
        let e = &doc.entities[0];
        assert!(e.prototype.is_none());
        assert!(!e.is_prototype_instance());
        assert_eq!(e.script.as_ref().unwrap().source, "class K {}");

        // And a v1 document re-saves as a valid current-version file.
        let path = std::env::temp_dir().join("firecanvas_test_v1_resave.fcx");
        save_document(&doc, &path).unwrap();
        let raw: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(raw["version"], crate::DOCUMENT_VERSION);
        assert_eq!(raw["document"]["prototypes"], json!([]));
        std::fs::remove_file(&path).ok();
    }
}
