use crate::prototype::PrototypeRef;
use crate::{EntityId, Point, Rect, Size};
use serde::{Deserialize, Serialize};

/// RGBA, 0–255 per channel.
pub type Rgba = [u8; 4];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum EntityKind {
    Rect,
    Ellipse,
    Line,
    Ink,
    Text,
    Image,
    Table,
    Screenshot,
    Scripted,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Style {
    pub fill: Option<Rgba>,
    pub stroke: Option<Rgba>,
    pub stroke_width: f32,
    pub opacity: f32,
    pub font_family: String,
    pub font_size: f32,
    pub font_weight: u16,
    pub text_color: Option<Rgba>,
}

impl Default for Style {
    fn default() -> Self {
        Self {
            fill: Some(crate::DEFAULT_FILL),
            stroke: Some(crate::DEFAULT_STROKE),
            stroke_width: 2.0,
            opacity: 1.0,
            font_family: "Zed Plex Sans".to_string(),
            font_size: 16.0,
            font_weight: 400,
            text_color: Some([0x10, 0x10, 0x10, 0xff]),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TextData {
    pub content: String,
    /// wrap width in world units (0 = no wrap)
    pub wrap_width: f32,
}

impl Default for TextData {
    fn default() -> Self {
        Self {
            content: String::new(),
            wrap_width: 0.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ScriptData {
    /// The class script source (body evaluates once at class init; declares
    /// `onCreate` / `onUpdate` hooks and optional prototype traits).
    pub source: String,
    /// Optional human-readable class name parsed/declared by the script.
    pub class_name: String,
}

impl Default for ScriptData {
    fn default() -> Self {
        Self {
            source: String::new(),
            class_name: "Unnamed".to_string(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Entity {
    pub id: EntityId,
    pub kind: EntityKind,
    /// World-space anchor (top-left for shapes, start for Line/Ink).
    pub anchor: Point,
    pub size: Size,
    pub rotation_deg: f32,
    pub style: Style,
    pub text: Option<TextData>,
    pub script: Option<ScriptData>,
    /// Prototype link (DESIGN §5.3): `Some` when this `Scripted` entity is an
    /// **instance** of an object prototype — the script source, declared
    /// properties and hotspots then live on the referenced `Prototype`, not
    /// here. `None` for plain (own-script) scripted entities and all other
    /// kinds. Serde-defaulted so v1 documents load unchanged.
    pub prototype: Option<PrototypeRef>,
    /// Per-kind payload: ink points, table cells, image reference, …
    pub data: serde_json::Value,
}

impl Default for Entity {
    fn default() -> Self {
        Self {
            id: 0,
            kind: EntityKind::Rect,
            anchor: Point::default(),
            size: Size::default(),
            rotation_deg: 0.0,
            style: Style::default(),
            text: None,
            script: None,
            prototype: None,
            data: serde_json::Value::Null,
        }
    }
}

impl Entity {
    pub fn new(id: EntityId, kind: EntityKind, anchor: Point, size: Size) -> Self {
        Self {
            id,
            kind,
            anchor,
            size,
            ..Default::default()
        }
    }

    pub fn bounds(&self) -> Rect {
        Rect::new(self.anchor, self.size)
    }

    /// Whether this entity is an **instance** of an object prototype
    /// (DESIGN §5.3) — a `Scripted` entity carrying a [`PrototypeRef`]; the
    /// script source then resolves through the referenced `Prototype`.
    pub fn is_prototype_instance(&self) -> bool {
        self.prototype.is_some()
    }

    // ---- table payload helpers ----
    /// (rows, cols) of a Table entity; (0, 0) otherwise.
    pub fn table_shape(&self) -> (usize, usize) {
        if self.kind != EntityKind::Table {
            return (0, 0);
        }
        (
            self.data.get("rows").and_then(|v| v.as_u64()).unwrap_or(0) as usize,
            self.data.get("cols").and_then(|v| v.as_u64()).unwrap_or(0) as usize,
        )
    }

    /// Row-major cell strings of a Table entity.
    pub fn table_cells(&self) -> Vec<String> {
        self.data
            .get("cells")
            .and_then(|v| v.as_array())
            .map(|a| a.iter().map(|c| c.as_str().unwrap_or("").to_string()).collect())
            .unwrap_or_default()
    }

    /// Replace the Table payload (rows x cols, row-major cells).
    pub fn set_table(&mut self, rows: usize, cols: usize, cells: Vec<String>) {
        self.data = serde_json::json!({
            "rows": rows,
            "cols": cols,
            "cells": cells,
        });
    }

    // ---- raster payload helpers (Image / Screenshot) ----
    /// Base64 of the encoded image bytes, if this entity carries one.
    pub fn image_b64(&self) -> Option<&str> {
        if !matches!(self.kind, EntityKind::Image | EntityKind::Screenshot) {
            return None;
        }
        self.data.get("b64").and_then(|v| v.as_str())
    }

    pub fn set_image(&mut self, name: &str, b64: &str) {
        self.data = serde_json::json!({ "name": name, "b64": b64 });
    }

    /// Point hit-test in world coordinates.
    pub fn hit_test(&self, p: Point) -> bool {
        match self.kind {
            EntityKind::Rect | EntityKind::Text | EntityKind::Image | EntityKind::Table => {
                self.bounds().contains(p)
            }
            EntityKind::Ellipse => {
                let r = self.bounds();
                if r.size.width <= 0.0 || r.size.height <= 0.0 {
                    return false;
                }
                let cx = r.origin.x + r.size.width / 2.0;
                let cy = r.origin.y + r.size.height / 2.0;
                let dx = (p.x - cx) / (r.size.width / 2.0);
                let dy = (p.y - cy) / (r.size.height / 2.0);
                dx * dx + dy * dy <= 1.0
            }
            EntityKind::Line => {
                if let Some(points) = self.line_points() {
                    point_near_polyline(p, &points, (self.style.stroke_width / 2.0).max(4.0))
                } else {
                    false
                }
            }
            EntityKind::Ink => {
                if let Some(points) = self.ink_points() {
                    point_near_polyline(p, &points, (self.style.stroke_width / 2.0).max(4.0))
                } else {
                    false
                }
            }
            EntityKind::Screenshot | EntityKind::Scripted => self.bounds().contains(p),
        }
    }

    pub fn line_points(&self) -> Option<Vec<Point>> {
        let pts = self.data.as_array()?;
        Some(
            pts.iter()
                .filter_map(|v| {
                    let arr = v.as_array()?;
                    Some(Point::new(arr.first()?.as_f64()? as f32, arr.get(1)?.as_f64()? as f32))
                })
                .collect(),
        )
    }

    pub fn ink_points(&self) -> Option<Vec<Point>> {
        self.line_points()
    }
}

pub fn point_near_polyline(p: Point, points: &[Point], tolerance: f32) -> bool {
    if points.is_empty() {
        return false;
    }
    if points.len() == 1 {
        return p.distance_to(&points[0]) <= tolerance;
    }
    for w in points.windows(2) {
        if segment_distance(p, w[0], w[1]) <= tolerance {
            return true;
        }
    }
    false
}

trait Dist {
    fn distance_to(&self, other: &Point) -> f32;
}

impl Dist for Point {
    fn distance_to(&self, other: &Point) -> f32 {
        ((self.x - other.x).powi(2) + (self.y - other.y).powi(2)).sqrt()
    }
}

fn segment_distance(p: Point, a: Point, b: Point) -> f32 {
    let abx = b.x - a.x;
    let aby = b.y - a.y;
    let len2 = abx * abx + aby * aby;
    let t = if len2 == 0.0 {
        0.0
    } else {
        (((p.x - a.x) * abx + (p.y - a.y) * aby) / len2).clamp(0.0, 1.0)
    };
    let cx = a.x + t * abx;
    let cy = a.y + t * aby;
    ((p.x - cx).powi(2) + (p.y - cy).powi(2)).sqrt()
}
