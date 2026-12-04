//! FireCanvas core domain model: geometry, entities, document, `.fcx` persistence.
//! No UI dependencies.

pub mod connections;
pub mod databases;
pub mod document;
pub mod draw_list;
pub mod entity;
pub mod export;
pub mod geometry;
pub mod instance;
pub mod links;
pub mod path;
pub mod persistence;
pub mod prototype;

pub use connections::{ConnectionDef, DbDriver};
pub use databases::DocumentDatabase;
pub use document::{Camera, Document, DOCUMENT_VERSION};
pub use draw_list::{DrawCmd, DrawList};
pub use entity::{Entity, EntityKind, Rgba, ScriptData, Style, TextData};
pub use geometry::{Point, Rect, Size};
pub use links::{Link, OutputValues, SlotRef};
pub use path::{Node, PathData};
pub use instance::{Capture, 
    explode_instance, resolve_definition, resolve_instance, resolved_bounds, AddInstanceError,
    DroppedScriptDrawable, ExplodeOutcome, InstanceId, InstanceNode, InstanceOwner,
    OperatorTransform, Placement, ResolveError, ResolvedDefinition, ResolvedInstance,
    SelectionTarget, TreeError, MAX_TREE_DEPTH,
};
pub use persistence::{load_document, save_document};
pub use prototype::{
    Construction, ConstructionBase, HotspotDef, HotspotMode, HotspotOperation, HotspotShape,
    Prototype, PrototypeId, PrototypeProperty, PropKind, PropertyScope, SlotDef, SlotDirection,
    series_count, series_index, series_key, MAX_SERIES, PENDING,
};

pub type EntityId = u64;

pub const DEFAULT_FILL: [u8; 4] = [0x88, 0x88, 0x88, 0x40];
pub const DEFAULT_STROKE: [u8; 4] = [0x20, 0x20, 0x20, 0xff];
