//! Shared application state: exactly one open `Document` (M5 skeleton).

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use firecanvas_core::{Camera, Document, DrawCmd, EntityId};

use crate::script::protocol::{UiNode, UiPlacement};

/// Size of the canvas viewport in screen pixels. Reported by the front-end
/// so backend-side `zoom.*` commands can zoom around the viewport center.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct ViewportSize {
    pub width: f32,
    pub height: f32,
}

impl Default for ViewportSize {
    fn default() -> Self {
        Self {
            width: 1280.0,
            height: 800.0,
        }
    }
}

/// The single open document plus UI-shared facets (selection, current file).
/// All fields are behind mutexes because Tauri hands out `State<AppState>`
/// shared across command invocations on arbitrary threads.
pub struct AppState {
    pub doc: Mutex<Document>,
    /// Path the document was opened from / last saved to (for implicit save).
    pub file_path: Mutex<Option<PathBuf>>,
    /// Currently selected entity ids (paint order irrelevant).
    pub selection: Mutex<Vec<EntityId>>,
    /// Last reported viewport size (for zoom-around-center).
    pub viewport: Mutex<ViewportSize>,
    /// Latest script-host output per scripted entity, keyed by script id
    /// (the entity id as string — PROTOCOL.md §2.2). Filled by the script
    /// supervisor (M6): latest `draw_list_frame`/`ui_frame`, panel placement
    /// and per-entity error state. Exposed in the document snapshot and via
    /// the `script-frames` event; the UI paints scripted drawables from it.
    pub script_frames: Mutex<HashMap<String, ScriptFrameState>>,
}

impl AppState {
    pub fn new() -> Self {
        // `Document::new()` leaves Camera::default() (zoom 0.0); start from a
        // proper camera (see ops::sanitize_camera for loaded documents).
        let mut doc = Document::new();
        doc.camera = Camera::new();
        Self {
            doc: Mutex::new(doc),
            file_path: Mutex::new(None),
            selection: Mutex::new(Vec::new()),
            viewport: Mutex::new(ViewportSize::default()),
            script_frames: Mutex::new(HashMap::new()),
        }
    }

    /// Convenience: the current camera (copy).
    pub fn camera(&self) -> Camera {
        self.doc.lock().expect("document mutex poisoned").camera
    }
}

impl Default for AppState {
    fn default() -> Self {
        Self::new()
    }
}

/// Per-entity script-host failure state (error badge data, M6.9).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct ScriptErrorState {
    /// PROTOCOL.md §2.10 `kind`: script | timeout | worker_crash | protocol | host.
    pub kind: String,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

/// Latest script-host output for one scripted entity — everything the UI
/// needs to paint the draw surface, mount the component panel and show the
/// error badge. Stored per script id in [`AppState::script_frames`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct ScriptFrameState {
    /// Script id (entity id as string).
    pub script_id: String,
    /// The owning entity, when the id is numeric (it always is today).
    pub entity_id: Option<EntityId>,
    /// Latest draw surface (`DrawList` body); `null` = no draw update yet /
    /// `canvas.done()` was returned.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub draw: Option<Vec<DrawCmd>>,
    pub draw_revision: u64,
    /// Latest component-UI tree (`UiNode`), when the script mounts a panel.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ui: Option<UiNode>,
    pub ui_revision: u64,
    /// Panel placement declared by the script (DESIGN §5.1).
    pub placement: UiPlacement,
    /// Last host-side structural-diff verdict (D-010; false on first frames).
    pub last_changed: bool,
    /// Current failure state, if any (error badge).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<ScriptErrorState>,
}

/// Snapshot handed to the front-end for painting (`document.get`).
/// (Response DTO only — no JsonSchema derive needed; schemas are for args.)
#[derive(Debug, Clone, Serialize)]
pub struct DocumentSnapshot {
    pub document: Document,
    pub selection: Vec<EntityId>,
    pub path: Option<String>,
    /// Per-scripted-entity latest drawables / UI trees / errors, ordered by
    /// entity id for stable diffs on the front-end.
    pub script_frames: Vec<ScriptFrameState>,
}

/// Patch applied to an entity by `entity.update`. Absent fields are left
/// untouched; explicit `null` on color fields clears them (serde double
/// Option). Geometry uses flat numbers for simple JSON round-trips.
#[derive(Debug, Clone, Default, Deserialize, schemars::JsonSchema)]
#[serde(default)]
pub struct EntityPatch {
    pub x: Option<f32>,
    pub y: Option<f32>,
    pub w: Option<f32>,
    pub h: Option<f32>,
    pub rotation_deg: Option<f32>,
    /// `null` clears the fill; array `[r,g,b,a]` sets it.
    pub fill: Option<Option<firecanvas_core::Rgba>>,
    pub stroke: Option<Option<firecanvas_core::Rgba>>,
    pub stroke_width: Option<f32>,
    pub opacity: Option<f32>,
    pub font_size: Option<f32>,
    /// Font weight (100–900-ish; u16 per core `Style.font_weight`).
    pub font_weight: Option<u16>,
    /// Text color — `null` clears it; array `[r,g,b,a]` sets it.
    pub text_color: Option<Option<firecanvas_core::Rgba>>,
    /// Replaces the text content (text entities only).
    pub text: Option<String>,
}
