use serde::{Deserialize, Serialize};

use crate::prototype::{Prototype, PrototypeId};
use crate::{Entity, EntityId, Point, Rect, Size};

/// Current `.fcx` document version. **v2** (M14): documents may carry object
/// prototypes (`prototypes` / `next_prototype_id`) and `Scripted` entities
/// may be prototype instances (`Entity.prototype`). v1 documents load
/// unchanged — the new fields are `#[serde(default)]` (see `load_document`
/// for the in-memory version migration).
pub const DOCUMENT_VERSION: u32 = 2;

/// The in-memory document. Serialised into `.fcx` files (see `persistence`).
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Document {
    pub version: u32,
    pub next_id: EntityId,
    /// Paint order == z-order.
    pub entities: Vec<Entity>,
    pub camera: Camera,
    /// Object prototypes (DESIGN §5.3 / D-019). Serde-defaulted so v1
    /// documents (which lack the field) load unchanged.
    #[serde(default)]
    pub prototypes: Vec<Prototype>,
    /// Allocator for [`PrototypeId`]s (same pattern as `next_id`).
    #[serde(default)]
    pub next_prototype_id: PrototypeId,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Camera {
    pub pan_x: f32,
    pub pan_y: f32,
    pub zoom: f32,
}

impl Default for Camera {
    /// Identity camera: zoom 1.0 (the derived `Default` would yield zoom 0,
    /// an invalid camera; zoom 0 broke v2 consumers before this fix).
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
            version: DOCUMENT_VERSION,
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

    // -------------------------------------------------------------- prototypes
    // (DESIGN §5.3 — same access pattern as the entity helpers above.)

    /// Look up a prototype by id.
    pub fn prototype(&self, id: PrototypeId) -> Option<&Prototype> {
        self.prototypes.iter().find(|p| p.id == id)
    }

    /// Mutable lookup of a prototype by id.
    pub fn prototype_mut(&mut self, id: PrototypeId) -> Option<&mut Prototype> {
        self.prototypes.iter_mut().find(|p| p.id == id)
    }

    /// Insert a prototype, assigning it a fresh [`PrototypeId`] (overwriting
    /// any `id` it carried). Returns the assigned id.
    pub fn add_prototype(&mut self, mut prototype: Prototype) -> PrototypeId {
        let id = self.allocate_prototype_id();
        prototype.id = id;
        self.prototypes.push(prototype);
        id
    }

    /// Allocate the next free [`PrototypeId`] (does not touch `prototypes`).
    pub fn allocate_prototype_id(&mut self) -> PrototypeId {
        let id = self.next_prototype_id;
        self.next_prototype_id += 1;
        id
    }

    /// Remove a prototype (and return it). Instances referencing it are the
    /// caller's concern (the backend ops layer deletes them — see
    /// `src-tauri` ops for the binding choice).
    pub fn remove_prototype(&mut self, id: PrototypeId) -> Option<Prototype> {
        let pos = self.prototypes.iter().position(|p| p.id == id)?;
        Some(self.prototypes.remove(pos))
    }

    /// Ids of all entities instantiating prototype `id` (document order).
    pub fn instances_of(&self, id: PrototypeId) -> Vec<EntityId> {
        self.entities
            .iter()
            .filter(|e| e.prototype.as_ref().is_some_and(|r| r.prototype == id))
            .map(|e| e.id)
            .collect()
    }
}
