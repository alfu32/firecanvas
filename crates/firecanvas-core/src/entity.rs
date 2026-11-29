use crate::{EntityId, Point, Rect, Size};
use crate::path::PathData;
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
    /// Bézier path (`data`: [`PathData`]).
    Path,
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

    /// Move and resize the entity. Lines and ink are drawn from their points,
    /// so those follow the box.
    pub fn set_box(&mut self, anchor: Point, size: Size) {
        {
            let scale = |new: f32, old: f32| if old > f32::EPSILON { new / old } else { 1.0 };
            let (sx, sy) = (scale(size.width, self.size.width), scale(size.height, self.size.height));
            let from = self.anchor;
            self.map_points(|p| Point::new(anchor.x + (p.x - from.x) * sx, anchor.y + (p.y - from.y) * sy));
        }
        self.anchor = anchor;
        self.size = size;
    }

    /// Set the box of a line, stroke or path to the extent of its geometry.
    pub fn fit_to_points(&mut self) {
        let Some(points) = self.outline().filter(|p| !p.is_empty()) else { return };
        let (mut min, mut max) = (points[0], points[0]);
        for p in &points {
            min = Point::new(min.x.min(p.x), min.y.min(p.y));
            max = Point::new(max.x.max(p.x), max.y.max(p.y));
        }
        self.anchor = min;
        // a flat stroke still has a box to grab
        self.size = Size::new((max.x - min.x).max(1.0), (max.y - min.y).max(1.0));
    }

    /// The polyline of an entity whose geometry is its points (lines, ink and
    /// paths); `None` for box shapes.
    pub fn outline(&self) -> Option<Vec<Point>> {
        match self.kind {
            EntityKind::Line | EntityKind::Ink => self.line_points(),
            EntityKind::Path => self.path().map(|p| p.outline()),
            _ => None,
        }
    }

    pub fn path(&self) -> Option<PathData> {
        (self.kind == EntityKind::Path).then(|| serde_json::from_value(self.data.clone()).ok()).flatten()
    }

    /// Map the geometry of a line, stroke or path; box shapes are untouched.
    pub fn map_points(&mut self, f: impl Fn(Point) -> Point) {
        match self.kind {
            EntityKind::Line | EntityKind::Ink => {
                if let Some(points) = self.line_points() {
                    self.data = serde_json::json!(points
                        .into_iter()
                        .map(|p| {
                            let q = f(p);
                            [q.x, q.y]
                        })
                        .collect::<Vec<_>>());
                }
            }
            EntityKind::Path => {
                if let Some(mut path) = self.path() {
                    path.map(f);
                    self.data = serde_json::json!(path);
                }
            }
            _ => {}
        }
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
            EntityKind::Path => self.path().is_some_and(|path| {
                let outline = path.outline();
                point_near_polyline(p, &outline, (self.style.stroke_width / 2.0).max(4.0))
                    || (path.closed && self.style.fill.is_some() && crate::path::inside(p, &outline))
            }),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stroke_follows_its_box() {
        let mut e = Entity::new(1, EntityKind::Line, Point::default(), Size::default());
        e.data = serde_json::json!([[10.0, 20.0], [30.0, 20.0]]);
        e.fit_to_points();
        assert_eq!((e.anchor, e.size), (Point::new(10.0, 20.0), Size::new(20.0, 1.0)));
        e.set_box(Point::new(110.0, 120.0), e.size);
        assert_eq!(e.line_points().unwrap(), [Point::new(110.0, 120.0), Point::new(130.0, 120.0)]);
        e.set_box(e.anchor, Size::new(40.0, 1.0));
        assert_eq!(e.line_points().unwrap()[1], Point::new(150.0, 120.0));
    }
}
