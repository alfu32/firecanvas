//! Bézier paths (`EntityKind::Path`): nodes with optional control points, in
//! the same absolute coordinates as the points of lines and ink.

use serde::{Deserialize, Serialize};

use crate::geometry::Point;

/// One node. A segment is straight when neither of its ends has a control
/// point on that side.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Node {
    pub p: [f32; 2],
    /// Control point of the segment arriving here.
    #[serde(default, rename = "in", skip_serializing_if = "Option::is_none")]
    pub arrive: Option<[f32; 2]>,
    /// Control point of the segment leaving here.
    #[serde(default, rename = "out", skip_serializing_if = "Option::is_none")]
    pub leave: Option<[f32; 2]>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct PathData {
    pub nodes: Vec<Node>,
    #[serde(default)]
    pub closed: bool,
}

/// Points per curved segment when a path is flattened.
const STEPS: usize = 24;

impl PathData {
    /// The path as a polyline (a closed path ends where it starts).
    pub fn outline(&self) -> Vec<Point> {
        let Some(first) = self.nodes.first() else { return Vec::new() };
        let mut out = vec![Point::new(first.p[0], first.p[1])];
        let wrap = (self.closed && self.nodes.len() > 1).then_some(first);
        for (a, b) in self.nodes.iter().zip(self.nodes.iter().skip(1).chain(wrap)) {
            if a.leave.is_none() && b.arrive.is_none() {
                out.push(Point::new(b.p[0], b.p[1]));
                continue;
            }
            let (c1, c2) = (a.leave.unwrap_or(a.p), b.arrive.unwrap_or(b.p));
            for i in 1..=STEPS {
                let t = i as f32 / STEPS as f32;
                let u = 1.0 - t;
                let at = |k: usize| {
                    u * u * u * a.p[k] + 3.0 * u * u * t * c1[k] + 3.0 * u * t * t * c2[k] + t * t * t * b.p[k]
                };
                out.push(Point::new(at(0), at(1)));
            }
        }
        out
    }

    /// Apply a point mapping to every node and control point (exact for any
    /// affine mapping).
    pub fn map(&mut self, f: impl Fn(Point) -> Point) {
        let g = |q: [f32; 2]| {
            let r = f(Point::new(q[0], q[1]));
            [r.x, r.y]
        };
        for n in &mut self.nodes {
            n.p = g(n.p);
            n.arrive = n.arrive.map(g);
            n.leave = n.leave.map(g);
        }
    }
}

/// Whether `p` lies inside the polygon (even-odd rule).
pub fn inside(p: Point, polygon: &[Point]) -> bool {
    let mut within = false;
    let mut previous = match polygon.last() {
        Some(last) => *last,
        None => return false,
    };
    for &q in polygon {
        if (q.y > p.y) != (previous.y > p.y)
            && p.x < (previous.x - q.x) * (p.y - q.y) / (previous.y - q.y) + q.x
        {
            within = !within;
        }
        previous = q;
    }
    within
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::{Entity, EntityKind};
    use crate::geometry::Size;

    #[test]
    fn curves_flatten_and_follow_their_box() {
        let curve = PathData {
            nodes: vec![
                Node { p: [0.0, 0.0], leave: Some([0.0, 40.0]), arrive: None },
                Node { p: [40.0, 0.0], arrive: Some([40.0, 40.0]), leave: None },
            ],
            closed: false,
        };
        let outline = curve.outline();
        assert_eq!(outline.len(), STEPS + 1);
        assert_eq!(outline[STEPS / 2], Point::new(20.0, 30.0));

        let mut e = Entity::new(1, EntityKind::Path, Point::default(), Size::default());
        e.data = serde_json::to_value(&curve).unwrap();
        e.fit_to_points();
        assert_eq!(e.size, Size::new(40.0, 30.0));
        assert!(e.hit_test(Point::new(20.0, 30.0)) && !e.hit_test(Point::new(20.0, 10.0)));
        e.set_box(Point::new(100.0, 0.0), Size::new(80.0, 30.0));
        let moved = e.path().unwrap();
        assert_eq!(moved.nodes[1].p, [180.0, 0.0]);
        assert_eq!(moved.nodes[0].leave, Some([100.0, 40.0]));
        // a closed, filled path is hit inside too
        let mut closed = moved;
        closed.closed = true;
        e.data = serde_json::to_value(closed).unwrap();
        e.style.fill = Some([0, 0, 0, 255]);
        assert!(e.hit_test(Point::new(140.0, 10.0)));
    }
}
