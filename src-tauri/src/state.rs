//! Shared application state: exactly one open `Document` (M5 skeleton).

use std::path::PathBuf;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use firecanvas_core::{Camera, Document, EntityId};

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

/// Snapshot handed to the front-end for painting (`document.get`).
/// (Response DTO only — no JsonSchema derive needed; schemas are for args.)
#[derive(Debug, Clone, Serialize)]
pub struct DocumentSnapshot {
    pub document: Document,
    pub selection: Vec<EntityId>,
    pub path: Option<String>,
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
    /// Replaces the text content (text entities only).
    pub text: Option<String>,
}
