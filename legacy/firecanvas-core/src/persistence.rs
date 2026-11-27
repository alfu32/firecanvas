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
    Ok(file.document)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Entity, EntityKind, Point, Size};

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
}
