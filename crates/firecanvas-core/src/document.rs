use serde::{Deserialize, Serialize};

use crate::instance::InstanceNode;
use crate::connections::ConnectionDef;
use crate::databases::DocumentDatabase;
use crate::links::Link;
use crate::prototype::{Prototype, PrototypeId};
use crate::{Entity, EntityId, Point, Rect, Size};

/// Current `.fcx` document version. **v3** (M16, D-025): object instances are
/// an [`InstanceNode`] tree (`instances` / `next_instance_id` /
/// `edit_context`, `Prototype.children`) instead of `PrototypeRef` entities.
/// v2 documents migrate on load (see `persistence::migrate_v2_json_to_v3`);
/// v1 documents load unchanged — the new fields are `#[serde(default)]` (see
/// `load_document` for the in-memory version migration).
pub const DOCUMENT_VERSION: u32 = 3;

/// The in-memory document. Serialised into `.fcx` files (see `persistence`).
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Document {
    pub version: u32,
    pub next_id: EntityId,
    /// Paint order == z-order.
    pub entities: Vec<Entity>,
    pub camera: Camera,
    /// Object prototypes (DESIGN §5.3 / §5.4). Serde-defaulted so v1
    /// documents (which lack the field) load unchanged.
    #[serde(default)]
    pub prototypes: Vec<Prototype>,
    /// Allocator for [`PrototypeId`]s (same pattern as `next_id`).
    #[serde(default)]
    pub next_prototype_id: PrototypeId,
    /// Root-scene placements (DESIGN §5.4) — replaces the v2 `PrototypeRef`
    /// entities (removed; migrated on load).
    #[serde(default)]
    pub instances: Vec<InstanceNode>,
    /// Allocator for instance ids. v3 wire name is camelCase per §5.4
    /// (`nextInstanceId`); pre-v3 fields keep their historical snake_case
    /// names (renaming them would break v1/v2 documents' serde defaults).
    #[serde(default, rename = "nextInstanceId")]
    pub next_instance_id: u64,
    /// In-place definition editing (M16): `Some(prototype)` while the user
    /// edits that prototype's definition in place.
    #[serde(default, rename = "editContext")]
    pub edit_context: Option<PrototypeId>,
    /// Database connections scripts may name in `db.query` (no secrets).
    #[serde(default)]
    pub connections: Vec<ConnectionDef>,
    /// Databases kept in the document, data included (#141). Versions before
    /// them ignore the field and drop it when they save.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub databases: Vec<DocumentDatabase>,
    /// Slot links between instances (D-028).
    #[serde(default)]
    pub links: Vec<Link>,
    /// Last allocated link id.
    #[serde(default, rename = "nextLinkId")]
    pub next_link_id: u64,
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

    /// A fresh id, unused by any entity **or** instance: scripts of both are
    /// addressed by this number.
    pub fn allocate_id(&mut self) -> EntityId {
        let id = self.next_id.max(self.next_instance_id);
        self.next_id = id + 1;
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
    /// caller's concern (the backend ops layer deletes them recursively —
    /// see `src-tauri` ops for the binding choice). Note: placements of this
    /// prototype inside other definitions count as occurrences
    /// (`Document::occurrences_of`).
    pub fn remove_prototype(&mut self, id: PrototypeId) -> Option<Prototype> {
        let pos = self.prototypes.iter().position(|p| p.id == id)?;
        Some(self.prototypes.remove(pos))
    }
}
