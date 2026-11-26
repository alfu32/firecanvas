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
}
