//! FireCanvas core domain model: geometry, entities, document, `.fcx` persistence.
//! No UI dependencies.

pub mod connections;
pub mod document;
pub mod export;
pub mod draw_list;
pub mod entity;
pub mod geometry;
pub mod persistence;

pub use connections::{ConnectionDef, DbDriver};
pub use document::{Camera, Document};
pub use draw_list::{DrawCmd, DrawList};
pub use entity::{Entity, EntityKind, Rgba, ScriptData, Style, TextData};
pub use geometry::{Point, Rect, Size};
pub use persistence::{load_document, save_document};

pub type EntityId = u64;

pub const DEFAULT_FILL: [u8; 4] = [0x88, 0x88, 0x88, 0x40];
pub const DEFAULT_STROKE: [u8; 4] = [0x20, 0x20, 0x20, 0xff];
