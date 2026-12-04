//! Shared application state: exactly one open `Document` (M5 skeleton).

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use firecanvas_core::{Camera, Document, DrawCmd, EntityId, InstanceId, SelectionTarget};

use crate::capabilities::permissions::{PermissionList, Permissions};
use crate::history::History;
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
    /// Currently selected targets — entities **and** instance placements
    /// (M16, D-025; wire shape = core `SelectionTarget`:
    /// `{"type":"entity","id":1}` / `{"type":"instance","id":3}`).
    pub selection: Mutex<Vec<SelectionTarget>>,
    /// Last reported viewport size (for zoom-around-center).
    pub viewport: Mutex<ViewportSize>,
    /// Latest script-host output per scripted entity, keyed by script id
    /// (the entity id or — M16 — the instance id as string — PROTOCOL.md
    /// §2.2/§2.12). Filled by the script supervisor (M6): latest
    /// `draw_list_frame`/`ui_frame`, panel placement and per-target error
    /// state. Exposed in the document snapshot and via the `script-frames`
    /// event; the UI paints scripted drawables from it (instances' frames are
    /// keyed/painted by instance id).
    pub script_frames: Mutex<HashMap<String, ScriptFrameState>>,
    /// Undo / redo steps of the open document (D-032).
    pub history: Mutex<History>,
    /// The user's AI accounts (D-037): of this computer, not of a document.
    pub ai: Mutex<crate::capabilities::ai::Accounts>,
    /// The user's mail accounts (D-038), likewise of this computer.
    pub mail: std::sync::Arc<Mutex<crate::capabilities::mail::Accounts>>,
    /// Reports asked of the window (D-052).
    pub reports: crate::capabilities::report::Waiting,
    /// Messages sent lately (D-046).
    pub sent: crate::capabilities::send::Sent,
    /// API keys for web requests (D-043).
    pub keys: Mutex<crate::capabilities::keys::ApiKeys>,
    /// What the open document's scripts are allowed to do (D-029).
    pub permissions: Mutex<Permissions>,
    /// What opening the document did to its library copies (D-064).
    pub opened: Mutex<crate::prototypes::upgrade::Opened>,
    /// Slot output values (D-028) — runtime state of the open document.
    pub slots: Mutex<SlotState>,
}

/// Runtime slot values: what instances offer, and what each script last
/// reported (so a stale copy of a shared value is not taken for a change).
#[derive(Debug, Default)]
pub struct SlotState {
    pub outputs: firecanvas_core::OutputValues,
    pub reported: firecanvas_core::OutputValues,
    /// Outputs that said something since the document was opened.
    pub fresh: std::collections::HashSet<(firecanvas_core::InstanceId, String)>,
    /// Empty results set aside in favour of kept ones.
    pub held: HashMap<(firecanvas_core::InstanceId, String), serde_json::Value>,
    /// Objects the user changed since then.
    pub edited: std::collections::HashSet<firecanvas_core::InstanceId>,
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
            slots: Mutex::new(SlotState::default()),
            permissions: Mutex::new(Permissions::default()),
            opened: Default::default(),
            ai: Default::default(),
            mail: Default::default(),
            keys: Default::default(),
            sent: Default::default(),
            reports: Default::default(),
            history: Mutex::new(History::default()),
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
    /// Script id (entity id — or, for prototype placements, the `InstanceId`
    /// as string, M16).
    pub script_id: String,
    /// The owning entity, when the id addresses a `Scripted` entity.
    pub entity_id: Option<EntityId>,
    /// The owning prototype placement, when the id addresses an
    /// [`InstanceNode`] (M16 — the UI paints script_frames by instance id).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instance_id: Option<InstanceId>,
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
    /// Long-running asynchronous operations (requests, files, queries, mail,
    /// AI) this object has in flight; the canvas shows a loader while > 0.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub busy: u32,
    /// How many times a user abort stopped this object's calls (#139); the
    /// canvas drops the waiting ring without a check mark when it grows.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub aborted: u32,
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

/// Snapshot handed to the front-end for painting (`document.get`).
/// The `document` payload carries the M16 instance tree (`instances`,
/// `nextInstanceId`, `editContext` — core serde, camelCase for the new
/// fields). (Response DTO only — no JsonSchema derive needed; schemas are
/// for args.)
#[derive(Debug, Clone, Serialize)]
pub struct DocumentSnapshot {
    /// Without the data of its databases (see `databases`).
    pub document: Document,
    /// The databases kept in the document (#141).
    pub databases: Vec<DatabaseInfo>,
    /// Selected targets (entities and/or instance placements — M16).
    pub selection: Vec<SelectionTarget>,
    pub path: Option<String>,
    /// Per-scripted-entity latest drawables / UI trees / errors, ordered by
    /// entity id for stable diffs on the front-end.
    pub script_frames: Vec<ScriptFrameState>,
    /// Changed since the document was created, opened or saved.
    pub unsaved: bool,
    /// What opening did to library copies, and which were left alone (D-064).
    pub library: crate::prototypes::upgrade::LibraryState,
    /// Whether there is a step to undo / redo.
    pub can_undo: bool,
    pub can_redo: bool,
    /// Granted and requested script permissions.
    pub permissions: PermissionList,
    /// Current input and output values of every instance that has slots.
    pub slot_values: HashMap<InstanceId, InstanceSlots>,
}

#[derive(Debug, Clone, Serialize)]
pub struct DatabaseInfo {
    pub name: String,
    /// Size of its data in the file.
    pub bytes: usize,
}

/// One instance's slot values, as the UI shows them.
#[derive(Debug, Clone, Serialize)]
pub struct InstanceSlots {
    pub inputs: serde_json::Map<String, serde_json::Value>,
    pub outputs: serde_json::Map<String, serde_json::Value>,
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
    /// Replaces the nodes `{p: [x, y], in?, out?}` (paths only).
    pub nodes: Option<Vec<serde_json::Value>>,
    /// Opens or closes a path.
    pub closed: Option<bool>,
    /// Replaces the end points `[[x, y], [x, y]]` (lines only).
    pub points: Option<Vec<[f32; 2]>>,
}
