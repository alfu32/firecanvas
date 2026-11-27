use serde::{Deserialize, Serialize};

use crate::{Entity, EntityId, Point, Rect, Size};

/// The in-memory document. Serialised into `.fcx` files (see `persistence`).
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Document {
    pub version: u32,
    pub next_id: EntityId,
    /// Paint order == z-order.
    pub entities: Vec<Entity>,
    pub camera: Camera,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
pub struct Camera {
    pub pan_x: f32,
    pub pan_y: f32,
    pub zoom: f32,
}

impl Default for Camera {
    /// Identity camera: zoom 1.0 (the derived `Default` would yield zoom 0,
    /// an invalid camera — see `sanitize`-style consumers; D-016-era fix).
    fn default() -> Self {
        Self::new()
    }
}

impl Camera {
    pub fn new() -> Self {
        Self {
            pan_x: 0.0,
            pan_y: 0.0,
            zoom: 1.0,
        }
    }

    pub fn world_to_screen(&self, p: Point) -> Point {
        Point::new((p.x + self.pan_x) * self.zoom, (p.y + self.pan_y) * self.zoom)
    }

    pub fn screen_to_world(&self, p: Point) -> Point {
        Point::new(p.x / self.zoom - self.pan_x, p.y / self.zoom - self.pan_y)
    }

    pub fn visible_world_rect(&self, viewport_size: Size) -> Rect {
        let tl = self.screen_to_world(Point::new(0.0, 0.0));
        let br = self.screen_to_world(Point::new(viewport_size.width, viewport_size.height));
        Rect::from_corners(tl, br)
    }
}

impl Document {
    pub fn new() -> Self {
        Self {
            version: 1,
            ..Default::default()
        }
    }

    pub fn allocate_id(&mut self) -> EntityId {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    pub fn add(&mut self, mut entity: Entity) -> EntityId {
        let id = self.allocate_id();
        entity.id = id;
        self.entities.push(entity);
        id
    }

    pub fn get(&self, id: EntityId) -> Option<&Entity> {
        self.entities.iter().find(|e| e.id == id)
    }

    pub fn get_mut(&mut self, id: EntityId) -> Option<&mut Entity> {
        self.entities.iter_mut().find(|e| e.id == id)
    }

    pub fn remove(&mut self, id: EntityId) -> Option<Entity> {
        let pos = self.entities.iter().position(|e| e.id == id)?;
        Some(self.entities.remove(pos))
    }

    /// Topmost entity under a world-space point.
    pub fn hit_test(&self, world_p: Point) -> Option<EntityId> {
        self.entities
            .iter()
            .rev()
            .find(|e| e.hit_test(world_p))
            .map(|e| e.id)
    }

    pub fn bring_to_front(&mut self, id: EntityId) {
        if let Some(pos) = self.entities.iter().position(|e| e.id == id) {
            let e = self.entities.remove(pos);
            self.entities.push(e);
        }
    }
}
