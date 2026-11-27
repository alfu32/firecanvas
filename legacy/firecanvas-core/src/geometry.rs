use serde::{Deserialize, Serialize};

/// 2D point in world (canvas) coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
pub struct Point {
    pub x: f32,
    pub y: f32,
}

impl Point {
    pub fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
pub struct Size {
    pub width: f32,
    pub height: f32,
}

impl Size {
    pub fn new(width: f32, height: f32) -> Self {
        Self { width, height }
    }
    pub fn is_zero(&self) -> bool {
        self.width.abs() < 0.5 && self.height.abs() < 0.5
    }
}

/// Axis-aligned bounding rect in world coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
pub struct Rect {
    pub origin: Point,
    pub size: Size,
}

impl Rect {
    pub fn new(origin: Point, size: Size) -> Self {
        Self { origin, size }
    }

    pub fn from_corners(a: Point, b: Point) -> Self {
        Self::new(
            Point::new(a.x.min(b.x), a.y.min(b.y)),
            Size::new((a.x - b.x).abs(), (a.y - b.y).abs()),
        )
    }

    pub fn max(&self) -> Point {
        Point::new(
            self.origin.x + self.size.width,
            self.origin.y + self.size.height,
        )
    }

    /// [TL, TR, BR, BL] corners.
    pub fn corners(&self) -> [Point; 4] {
        let m = self.max();
        [
            self.origin,
            Point::new(m.x, self.origin.y),
            m,
            Point::new(self.origin.x, m.y),
        ]
    }

    pub fn center(&self) -> Point {
        let m = self.max();
        Point::new((m.x + self.origin.x) / 2.0, (m.y + self.origin.y) / 2.0)
    }

    pub fn contains(&self, p: Point) -> bool {
        p.x >= self.origin.x
            && p.y >= self.origin.y
            && p.x <= self.max().x
            && p.y <= self.max().y
    }

    pub fn intersects(&self, other: &Rect) -> bool {
        self.origin.x < other.max().x
            && other.origin.x < self.max().x
            && self.origin.y < other.max().y
            && other.origin.y < self.max().y
    }

    /// Rect enlarged to include `p` (with a tolerance margin).
    pub fn containing_point(&self, p: Point, tolerance: f32) -> Option<Point> {
        // helper for point hit-testing of thin shapes
        let inner = self;
        if inner.contains(p) {
            return Some(p);
        }
        let grown = Rect::new(
            Point::new(self.origin.x - tolerance, self.origin.y - tolerance),
            Size::new(
                self.size.width + 2.0 * tolerance,
                self.size.height + 2.0 * tolerance,
            ),
        );
        grown.contains(p).then_some(p)
    }
}
