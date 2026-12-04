//! UI-agnostic command registry (DESIGN.md §8.1, DECISIONS.md D-009).
//!
//! Every action the app can perform is a registered command: id, human
//! title, icon-sheet name (§4.1), JSON Schema for its args (schemars) and a
//! category. Buttons, keybindings, the command palette, MCP and headless CLI
//! all dispatch the same commands via `commands.run(id, args)`; args are
//! validated against the schema before the handler runs.

use std::sync::OnceLock;

use schemars::schema_for;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::state::EntityPatch;

/// One registry entry. Metadata only — behavior lives in `dispatch`.
#[derive(Debug, Clone, Serialize)]
pub struct Command {
    /// Stable id, e.g. `"entity.delete"`.
    pub id: String,
    /// Human label for palette / tooltips.
    pub title: String,
    /// Icon-sheet name (§4.1) — same icon in button, palette and MCP listing.
    pub icon: String,
    /// Grouping for the command panel.
    pub category: String,
    /// JSON Schema of the args object (schemars-derived).
    pub args: Value,
}

// ------------------------------------------------------------- arg structs
//
// Flat, primitive-only fields keep the schemars output free of `$ref`s, so
// the tiny validator in `validate.rs` covers everything.

/// `document.open` / `document.save`.
#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct PathArgs {
    /// Absolute file path. Omitted when the UI wants a native dialog /
    /// implicit save-to-current-file.
    pub path: Option<String>,
}

/// `entity.create.*` — world-space position and size.
#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct EntityCreateArgs {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    /// Initial text content (`entity.create.text`).
    pub text: Option<String>,
    /// World-space points (`entity.create.line` / `entity.create.ink`).
    pub points: Option<Vec<[f32; 2]>>,
}

/// `entity.delete`.
#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct EntityIdArgs {
    pub id: u64,
}

/// `selection.set` — M16: the selection addresses entities **and** prototype
/// placements (core `SelectionTarget` wire: `{"type":"entity","id":1}` /
/// `{"type":"instance","id":3}`). No `schemars` derive: `SelectionTarget`
/// lives in core (D-016) — the schema is hand-built (permissive item
/// objects; the handler's serde deserialization is the real validation).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SelectionSetArgs {
    pub targets: Vec<firecanvas_core::SelectionTarget>,
}

/// Lenient arg shape for `selection.set` (M16 integration fix): the canonical
/// wire is `{targets: [{type, id}]}`, but the M14 UI shipped `{ids: [n]}`
/// (entity ids). Accept both — `ids` maps to entity targets — so older
/// clients and scripts keep working.
#[derive(Debug, Clone, serde::Deserialize)]
#[serde(untagged)]
pub enum SelectionSetArgsCompat {
    Targets(SelectionSetArgs),
    /// M14 legacy: plain entity ids.
    LegacyIds { ids: Vec<u64> },
}

impl SelectionSetArgsCompat {
    pub fn into_targets(self) -> Vec<firecanvas_core::SelectionTarget> {
        match self {
            Self::Targets(a) => a.targets,
            Self::LegacyIds { ids } => ids
                .into_iter()
                .map(|id| firecanvas_core::SelectionTarget::Entity { id })
                .collect(),
        }
    }
}

/// Hand-built schema for [`SelectionSetArgs`] (core type, no schemars).
fn selection_set_schema() -> Value {
    serde_json::json!({
        "type": "object",
        "properties": {
            "targets": {
                "type": "array",
                "items": { "type": "object" },
                "description": "SelectionTarget objects: {\"type\":\"entity\"|\"instance\",\"id\":n}"
            },
            "ids": {
                "type": "array",
                "items": { "type": "integer", "minimum": 0 },
                "description": "Legacy (M14): entity ids; same as entity targets"
            }
        },
        "anyOf": [ { "required": ["targets"] }, { "required": ["ids"] } ]
    })
}

/// `script.run` / `script.stop` — (re-)run or stop one scripted entity's
/// script. `script.run` re-dispatches the host (`onCreate` on first send,
/// `onUpdate` on repeats); `script.stop` drops the instance.
#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct ScriptIdArgs {
    /// Entity id of the scripted entity.
    pub id: u64,
}

/// `component.create(templateId)` — scaffold a `Scripted` entity from a
/// component template (D-012: `script-runtime/templates/*.ts`).
#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ComponentCreateArgs {
    /// Template id (file stem): blank | chart | table | kpi-card | data-panel.
    pub template_id: String,
    /// World-space position of the new entity.
    pub x: f32,
    pub y: f32,
    /// Size; defaults to 300 × 200.
    pub w: Option<f32>,
    pub h: Option<f32>,
}

/// `prototype.create_from_selection` — turn the current selection into a new
/// prototype's base drawing, replaced by one instance (DESIGN §5.3).
#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct PrototypeCreateArgs {
    /// Prototype name (defaults to "Prototype" when omitted).
    pub name: Option<String>,
}

/// `prototype.library.import` — copy a built-in definition into the document.
#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct LibraryImportArgs {
    /// Built-in key, as returned by `prototype.library.list`.
    pub key: String,
}

/// `prototype.instantiate` — place a new instance of a prototype.
#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct PrototypeInstantiateArgs {
    /// Prototype id.
    pub id: u64,
    /// World-space anchor of the new instance.
    pub x: f32,
    pub y: f32,
}

/// `prototype.property.set` — scope-aware property write (DESIGN §5.3/§5.4):
/// the scope comes from the property's declaration. Address the instance OR
/// the prototype: with `instanceId` (an **InstanceId** — M16, was an entity
/// id) both scopes are allowed (resolved through the placement); with only
/// `prototypeId` the property must be `Prototype`-scoped.
#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct PropertySetArgs {
    /// Instance placement id (alternative to `prototypeId`).
    pub instance_id: Option<u64>,
    /// Prototype id (alternative to `instanceId`; Prototype-scope only).
    pub prototype_id: Option<u64>,
    /// Declared property key.
    pub key: String,
    /// New value (validated against the declared `PropKind`).
    pub value: serde_json::Value,
}

/// `prototype.hotspot.set` — hotspot position write (DESIGN §5.3/§5.4): with
/// `instanceId` (an **InstanceId** — M16) this moves the placement's current
/// point (Instance-mode hotspots only — the canvas-drag path); with
/// `prototypeId` it moves the prototype's reference point (prototype-editor
/// path).
#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct HotspotSetArgs {
    /// Instance placement id (alternative to `prototypeId`).
    pub instance_id: Option<u64>,
    /// Prototype id (alternative to `instanceId`).
    pub prototype_id: Option<u64>,
    /// Declared hotspot key.
    pub key: String,
    /// New position: instance-local (instance path) or prototype-local
    /// (prototype path).
    pub x: f32,
    pub y: f32,
}

// ---- data access (DESIGN §5.6, D-029) ------------------------------------

/// `connection.delete` / `connection.test`.
#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct ConnectionNameArgs {
    pub name: String,
}

/// `permission.*`: the grant, as listed in the snapshot.
fn grant_schema() -> serde_json::Value {
    serde_json::json!({
        "type": "object",
        "properties": { "grant": { "type": "object" } },
        "required": ["grant"]
    })
}

// ---- slots, links, construction (DESIGN §5.5, D-028) ----------------------

/// `prototype.slot.set` — set an input slot by hand.
#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct SlotSetArgs {
    pub instance_id: u64,
    pub key: String,
    pub value: serde_json::Value,
}

/// One end of a link.
#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
#[schemars(inline)]
pub struct SlotEndArgs {
    pub instance: u64,
    pub slot: String,
}

/// `link.create`.
#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct LinkCreateArgs {
    /// The output to read.
    pub from: SlotEndArgs,
    /// The input to feed.
    pub to: SlotEndArgs,
}

/// `link.delete`.
#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct LinkDeleteArgs {
    pub link_id: u64,
}

/// `instance.configure` — transform, property values and hotspot points of
/// one placement in a single update.
#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct InstanceConfigureArgs {
    pub instance_id: u64,
    pub origin: Option<[f32; 2]>,
    pub axis_u: Option<[f32; 2]>,
    pub axis_v: Option<[f32; 2]>,
    #[serde(default)]
    pub properties: serde_json::Map<String, serde_json::Value>,
    #[serde(default)]
    pub hotspots: std::collections::HashMap<String, [f32; 2]>,
}

// ---- M16 (DESIGN §5.4, TASKS 16.2) ---------------------------------------

/// `prototype.tree` — read; takes no args (`{}`).
///
/// `instance.transform {instanceId, origin?, axisU?, axisV?}` — re-transform
/// a placement (parent-context coordinates; absent parts untouched).
#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct InstanceTransformArgs {
    pub instance_id: u64,
    /// New origin `[x, y]` (parent context); absent = untouched.
    pub origin: Option<[f32; 2]>,
    /// New U basis column `[x, y]`; absent = untouched.
    pub axis_u: Option<[f32; 2]>,
    /// New V basis column `[x, y]`; absent = untouched.
    pub axis_v: Option<[f32; 2]>,
}

/// `instance.delete {instanceId}` — remove one placement.
#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct InstanceDeleteArgs {
    pub instance_id: u64,
}

/// `instance.add_child {parentInstanceId | prototypeId, childPrototypeId, x, y}` —
/// add a child placement under a parent instance (appended to its
/// prototype's definition, shared by all instances of it) or directly under
/// a prototype (the in-place edit path). Bbox-fit at (`x`, `y`); cycle
/// guard rejects placements that would nest a prototype inside itself.
#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct InstanceAddChildArgs {
    /// Parent placement (its prototype's definition receives the child).
    pub parent_instance_id: Option<u64>,
    /// Parent prototype (alternative to `parentInstanceId`; with an active
    /// edit context this must be the edited prototype).
    pub prototype_id: Option<u64>,
    /// The prototype the new child placement instantiates.
    pub child_prototype_id: u64,
    /// Placement position (bbox-fit; parent-local coordinates).
    pub x: f32,
    pub y: f32,
}

/// `prototype.edit.enter {prototypeId}` — enter in-place definition editing.
#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct PrototypeEditEnterArgs {
    pub prototype_id: u64,
}

/// `prototype.explode {instanceId}` — bake the placement's resolved content
/// into the parent context (children recursively; script drawables are
/// reported as dropped in the result, not baked).
#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct PrototypeExplodeArgs {
    pub instance_id: u64,
}

/// Schema for `prototype.update`'s args, built by hand: the patch embeds
/// core types (`Entity`, `PrototypeProperty`, `HotspotDef`) which carry no
/// `schemars` derives (core must stay free of the schemars dependency,
/// D-016). Shallow-typed where the wire shape is primitive; permissive
/// `object` for the embedded core types (the handler's serde
/// deserialization is the real validation). The tiny validator handles
/// nested object/required/items — everything deeper passes.
fn prototype_update_schema() -> Value {
    serde_json::json!({
        "type": "object",
        "properties": {
            "id": { "type": "integer" },
            "name": { "type": "string" },
            "source": { "type": "string" },
            "drawing": { "type": "array", "items": { "type": "object" } },
            "properties": { "type": "array", "items": { "type": "object" } },
            "hotspots": { "type": "array", "items": { "type": "object" } },
            "slots": { "type": "array", "items": { "type": "object" } }
        },
        "required": ["id"]
    })
}

/// `entity.update` reuses [`EntityPatch`]; schema generated from it.
/// `zoom.*` take no args (`{}` accepts anything — permissive by design).

// ---------------------------------------------------------------- registry

/// Arguments of `ai.account.save`.
#[derive(Debug, Clone, serde::Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct AiAccountArgs {
    pub name: String,
    /// `anthropic`, `openai` or `openai-compatible`.
    pub provider: String,
    pub base_url: Option<String>,
    /// The API key; omit to keep the stored one.
    pub key: Option<String>,
}

#[derive(Debug, Clone, serde::Deserialize, schemars::JsonSchema)]
pub struct AiAccountNameArgs {
    pub name: String,
}

/// Arguments of `apikey.save`.
#[derive(Debug, Clone, serde::Deserialize, schemars::JsonSchema)]
pub struct ApiKeyArgs {
    pub name: String,
    /// The host the key is for, e.g. `places.googleapis.com`.
    pub host: String,
    /// The request header that carries it.
    pub header: String,
    /// The key; omit to keep the stored one.
    pub key: Option<String>,
}

/// Arguments of `mail.account.save`.
#[derive(Debug, Clone, serde::Deserialize, schemars::JsonSchema)]
pub struct MailAccountArgs {
    pub name: String,
    /// `imap` (default, with a password), `google` or `microsoft` (signed in).
    pub provider: Option<String>,
    /// The client ID of your app registration (signed-in accounts).
    #[serde(rename = "clientId")]
    pub client_id: Option<String>,
    /// Google's client secret; omit to keep the stored one.
    #[serde(rename = "clientSecret")]
    pub client_secret: Option<String>,
    /// Microsoft directory ID or domain; empty: any account.
    pub tenant: Option<String>,
    /// The IMAP server (TLS).
    #[serde(default)]
    pub host: String,
    pub port: Option<u16>,
    #[serde(default)]
    pub user: String,
    /// Password or app password; omit to keep the stored one.
    pub password: Option<String>,
    /// The sending server (SMTP); empty: `smtp.` for an `imap.` server.
    #[serde(rename = "smtpHost")]
    pub smtp_host: Option<String>,
    /// 465 (TLS) unless set; another port must offer STARTTLS.
    #[serde(rename = "smtpPort")]
    pub smtp_port: Option<u16>,
    /// The sender address, when the user name is not one.
    pub address: Option<String>,
}

/// Arguments of `report.export`.
#[derive(Debug, Clone, serde::Deserialize, schemars::JsonSchema)]
pub struct ReportArgs {
    /// Where to write; ends in `.pdf`, `.png` or `.md`.
    pub path: String,
    /// The file, base64, as the window draws it.
    pub b64: String,
}

/// Arguments of `webapp.export`.
#[derive(Debug, Clone, serde::Deserialize, schemars::JsonSchema)]
pub struct WebAppArgs {
    /// Where to write; ends in `.html`.
    pub path: String,
    /// The page, as the window builds it.
    pub html: String,
}

/// Arguments of `capture.insert`.
#[derive(Debug, Clone, serde::Deserialize, schemars::JsonSchema)]
pub struct PictureArgs {
    #[serde(default)]
    pub name: String,
    /// The PNG, base64.
    pub b64: String,
    /// The centre, in world coordinates.
    #[serde(default)]
    pub x: f32,
    #[serde(default)]
    pub y: f32,
}

/// Arguments of `entity.create.path`.
#[derive(Debug, Clone, serde::Deserialize, schemars::JsonSchema)]
pub struct PathCreateArgs {
    /// Nodes `{p: [x, y], in?: [x, y], out?: [x, y]}` in world coordinates.
    pub nodes: Vec<serde_json::Value>,
    #[serde(default)]
    pub closed: bool,
}

/// Build the full registry. Static first batch (M5.5); more commands are
/// appended as milestones land. Single source of truth for buttons, palette,
/// keybindings, MCP and headless invocation.
pub fn registry() -> &'static [Command] {
    static REGISTRY: OnceLock<Vec<Command>> = OnceLock::new();
    REGISTRY.get_or_init(|| {
        let shape_args = serde_json::to_value(schema_for!(EntityCreateArgs))
            .expect("EntityCreateArgs schema");
        let patch_args = serde_json::to_value(schema_for!(EntityPatch))
            .expect("EntityPatch schema");

        vec![
            // ---- document ------------------------------------------------
            Command {
                id: "document.new".into(),
                title: "New document".into(),
                icon: "new".into(),
                category: "Document".into(),
                args: serde_json::json!({}),
            },
            Command {
                id: "document.open".into(),
                title: "Open document…".into(),
                icon: "open".into(),
                category: "Document".into(),
                args: serde_json::to_value(schema_for!(PathArgs)).expect("PathArgs schema"),
            },
            Command {
                id: "document.save".into(),
                title: "Save document".into(),
                icon: "save".into(),
                category: "Document".into(),
                args: serde_json::to_value(schema_for!(PathArgs)).expect("PathArgs schema"),
            },
            // Undo / redo (D-032) and the grouping of a gesture into one step.
            Command {
                id: "document.undo".into(),
                title: "Undo".into(),
                icon: "undo".into(),
                category: "Document".into(),
                args: serde_json::json!({}),
            },
            Command {
                id: "document.redo".into(),
                title: "Redo".into(),
                icon: "redo".into(),
                category: "Document".into(),
                args: serde_json::json!({}),
            },
            Command {
                id: "history.clear".into(),
                title: "Forget the undo steps and unsaved mark".into(),
                icon: "history-clear".into(),
                category: "Edit".into(),
                args: serde_json::json!({}),
            },
            Command {
                id: "history.begin".into(),
                title: "Begin undo group".into(),
                icon: "history-begin".into(),
                category: "Document".into(),
                args: serde_json::json!({}),
            },
            Command {
                id: "history.end".into(),
                title: "End undo group".into(),
                icon: "history-end".into(),
                category: "Document".into(),
                args: serde_json::json!({}),
            },
            Command {
                id: "document.export".into(),
                title: "Export…".into(),
                icon: "export".into(),
                category: "Document".into(),
                args: serde_json::json!({
                    "type": "object",
                    "properties": { "path": { "type": "string" }, "image": { "type": "string" } },
                    "required": ["path"]
                }),
            },
            // ---- entity creation ------------------------------------------
            Command {
                id: "entity.create.rect".into(),
                title: "Create rectangle".into(),
                icon: "rect".into(),
                category: "Entity".into(),
                args: shape_args.clone(),
            },
            Command {
                id: "entity.create.ellipse".into(),
                title: "Create ellipse".into(),
                icon: "ellipse".into(),
                category: "Entity".into(),
                args: shape_args.clone(),
            },
            Command {
                id: "entity.create.line".into(),
                title: "Create line".into(),
                icon: "line".into(),
                category: "Entity".into(),
                args: shape_args.clone(),
            },
            Command {
                id: "entity.create.ink".into(),
                title: "Create ink stroke".into(),
                icon: "ink".into(),
                category: "Entity".into(),
                args: shape_args.clone(),
            },
            Command {
                id: "entity.create.path".into(),
                title: "Create path".into(),
                icon: "pen".into(),
                category: "Entity".into(),
                args: serde_json::to_value(schema_for!(PathCreateArgs)).expect("PathCreateArgs schema"),
            },
            Command {
                id: "report.export".into(),
                title: "Save a report".into(),
                icon: "report-export".into(),
                category: "Document".into(),
                args: serde_json::to_value(schema_for!(ReportArgs)).expect("ReportArgs schema"),
            },
            Command {
                id: "webapp.export".into(),
                title: "Export as a web app".into(),
                icon: "web-app".into(),
                category: "Document".into(),
                args: serde_json::to_value(schema_for!(WebAppArgs)).expect("WebAppArgs schema"),
            },
            Command {
                id: "capture.insert".into(),
                title: "Insert a picture".into(),
                icon: "picture-insert".into(),
                category: "Entity".into(),
                args: serde_json::to_value(schema_for!(PictureArgs)).expect("PictureArgs schema"),
            },
            Command {
                id: "entity.create.text".into(),
                title: "Create text box".into(),
                icon: "text".into(),
                category: "Entity".into(),
                args: shape_args,
            },
            Command {
                id: "entity.update".into(),
                title: "Update entity".into(),
                icon: "adjust".into(),
                category: "Entity".into(),
                args: patch_args,
            },
            Command {
                id: "entity.delete".into(),
                title: "Delete entity".into(),
                icon: "trash".into(),
                category: "Entity".into(),
                args: serde_json::to_value(schema_for!(EntityIdArgs))
                    .expect("EntityIdArgs schema"),
            },
            // ---- selection --------------------------------------------------
            Command {
                id: "selection.set".into(),
                title: "Set selection".into(),
                icon: "select-set".into(),
                category: "Selection".into(),
                args: selection_set_schema(),
            },
            // ---- zoom --------------------------------------------------------
            Command {
                id: "selection.duplicate".into(),
                title: "Duplicate selection".into(),
                icon: "duplicate".into(),
                category: "Selection".into(),
                args: selection_set_schema(),
            },
            Command {
                id: "selection.bring_to_front".into(),
                title: "Bring to front".into(),
                icon: "to-front".into(),
                category: "Selection".into(),
                args: selection_set_schema(),
            },
            Command {
                id: "selection.send_to_back".into(),
                title: "Send to back".into(),
                icon: "to-back".into(),
                category: "Selection".into(),
                args: selection_set_schema(),
            },
            Command {
                id: "zoom.in".into(),
                title: "Zoom in".into(),
                icon: "zoom-in".into(),
                category: "View".into(),
                args: serde_json::json!({}),
            },
            Command {
                id: "zoom.out".into(),
                title: "Zoom out".into(),
                icon: "zoom-out".into(),
                category: "View".into(),
                args: serde_json::json!({}),
            },
            Command {
                id: "zoom.reset".into(),
                title: "Reset zoom".into(),
                icon: "zoom-reset".into(),
                category: "View".into(),
                args: serde_json::json!({}),
            },
            // ---- script host (M6) -----------------------------------------
            Command {
                id: "script.run".into(),
                title: "Run / refresh script".into(),
                icon: "play".into(),
                category: "Script".into(),
                args: serde_json::to_value(schema_for!(ScriptIdArgs)).expect("ScriptIdArgs schema"),
            },
            Command {
                id: "script.stop".into(),
                title: "Stop script".into(),
                icon: "stop".into(),
                category: "Script".into(),
                args: serde_json::to_value(schema_for!(ScriptIdArgs)).expect("ScriptIdArgs schema"),
            },
            // ---- component templates (D-012) -------------------------------
            Command {
                id: "component.create".into(),
                title: "Create scripted component…".into(),
                icon: "component-add".into(),
                category: "Components".into(),
                args: serde_json::to_value(schema_for!(ComponentCreateArgs))
                    .expect("ComponentCreateArgs schema"),
            },
            Command {
                id: "component.templates".into(),
                title: "List component templates".into(),
                icon: "components".into(),
                category: "Components".into(),
                args: serde_json::json!({}),
            },
            // ---- object prototypes (M14, DESIGN §5.3 / D-019) --------------
            // Icons reuse the existing sheet entries — the ui lane should add
            // dedicated `prototype`, `instance` and `hotspot` icons (noted in
            // the M14 session summary; the sprite ids are prefixed `icon-`).
            Command {
                id: "prototype.create_from_selection".into(),
                title: "Prototype from selection".into(),
                icon: "from-selection".into(),
                category: "Prototypes".into(),
                args: serde_json::to_value(schema_for!(PrototypeCreateArgs))
                    .expect("PrototypeCreateArgs schema"),
            },
            Command {
                id: "prototype.create".into(),
                title: "New prototype".into(),
                icon: "new-prototype".into(),
                category: "Prototypes".into(),
                args: serde_json::to_value(schema_for!(PrototypeCreateArgs))
                    .expect("PrototypeCreateArgs schema"),
            },
            Command {
                id: "prototype.library.list".into(),
                title: "List built-in prototypes".into(),
                icon: "library".into(),
                category: "Prototypes".into(),
                args: serde_json::json!({}),
            },
            Command {
                id: "prototype.library.import".into(),
                title: "Add built-in prototype to document".into(),
                icon: "library-add".into(),
                category: "Prototypes".into(),
                args: serde_json::to_value(schema_for!(LibraryImportArgs))
                    .expect("LibraryImportArgs schema"),
            },
            Command {
                id: "prototype.library.update".into(),
                title: "Update a changed library copy to latest".into(),
                icon: "refresh".into(),
                category: "Prototypes".into(),
                args: serde_json::to_value(schema_for!(EntityIdArgs))
                    .expect("EntityIdArgs schema"),
            },
            Command {
                id: "prototype.list".into(),
                title: "List prototypes".into(),
                icon: "prototype-list".into(),
                category: "Prototypes".into(),
                args: serde_json::json!({}),
            },
            Command {
                id: "prototype.update".into(),
                title: "Update prototype".into(),
                icon: "prototype-save".into(),
                category: "Prototypes".into(),
                args: prototype_update_schema(),
            },
            Command {
                id: "prototype.delete".into(),
                title: "Delete prototype".into(),
                icon: "delete-prototype".into(),
                category: "Prototypes".into(),
                args: serde_json::to_value(schema_for!(EntityIdArgs))
                    .expect("EntityIdArgs schema"),
            },
            Command {
                id: "prototype.instantiate".into(),
                title: "Place prototype instance".into(),
                icon: "place".into(),
                category: "Prototypes".into(),
                args: serde_json::to_value(schema_for!(PrototypeInstantiateArgs))
                    .expect("PrototypeInstantiateArgs schema"),
            },
            Command {
                id: "prototype.property.set".into(),
                title: "Set prototype property".into(),
                icon: "property".into(),
                category: "Prototypes".into(),
                args: serde_json::to_value(schema_for!(PropertySetArgs))
                    .expect("PropertySetArgs schema"),
            },
            Command {
                id: "instance.run_selected".into(),
                title: "Run selected".into(),
                icon: "run-selected".into(),
                category: "Instances".into(),
                args: serde_json::json!({}),
            },
            Command {
                id: "instance.run_all".into(),
                title: "Run all".into(),
                icon: "run-all".into(),
                category: "Instances".into(),
                args: serde_json::json!({}),
            },
            Command {
                id: "instance.stop".into(),
                title: "Stop selected".into(),
                icon: "stop-selected".into(),
                category: "Instances".into(),
                args: serde_json::json!({}),
            },
            Command {
                id: "instance.stop_all".into(),
                title: "Stop all".into(),
                icon: "stop-all".into(),
                category: "Instances".into(),
                args: serde_json::json!({}),
            },
            Command {
                id: "prototype.hotspot.set".into(),
                title: "Move hotspot".into(),
                icon: "hotspot".into(),
                category: "Prototypes".into(),
                args: serde_json::to_value(schema_for!(HotspotSetArgs))
                    .expect("HotspotSetArgs schema"),
            },
            Command {
                id: "prototype.slot.set".into(),
                title: "Set input value".into(),
                icon: "slot-value".into(),
                category: "Prototypes".into(),
                args: serde_json::to_value(schema_for!(SlotSetArgs)).expect("SlotSetArgs schema"),
            },
            Command {
                id: "link.create".into(),
                title: "Link output to input".into(),
                icon: "link".into(),
                category: "Instances".into(),
                args: serde_json::to_value(schema_for!(LinkCreateArgs)).expect("LinkCreateArgs schema"),
            },
            Command {
                id: "link.delete".into(),
                title: "Remove link".into(),
                icon: "unlink".into(),
                category: "Instances".into(),
                args: serde_json::to_value(schema_for!(LinkDeleteArgs)).expect("LinkDeleteArgs schema"),
            },
            Command {
                id: "instance.configure".into(),
                title: "Configure instance".into(),
                icon: "configure".into(),
                category: "Instances".into(),
                args: serde_json::to_value(schema_for!(InstanceConfigureArgs))
                    .expect("InstanceConfigureArgs schema"),
            },
            // ---- data access (DESIGN §5.6, D-029) ----------------------------
            Command {
                id: "ai.account.list".into(),
                title: "List AI accounts".into(),
                icon: "ai-list".into(),
                category: "Data".into(),
                args: serde_json::json!({}),
            },
            Command {
                id: "ai.account.save".into(),
                title: "Save an AI account".into(),
                icon: "ai-save".into(),
                category: "Data".into(),
                args: serde_json::to_value(schema_for!(AiAccountArgs)).expect("AiAccountArgs schema"),
            },
            Command {
                id: "ai.account.delete".into(),
                title: "Delete an AI account".into(),
                icon: "ai-delete".into(),
                category: "Data".into(),
                args: serde_json::to_value(schema_for!(AiAccountNameArgs)).expect("AiAccountNameArgs schema"),
            },
            Command {
                id: "mail.account.list".into(),
                title: "List mail accounts".into(),
                icon: "mail-list".into(),
                category: "Data".into(),
                args: serde_json::json!({}),
            },
            Command {
                id: "mail.account.save".into(),
                title: "Save a mail account".into(),
                icon: "mail-save".into(),
                category: "Data".into(),
                args: serde_json::to_value(schema_for!(MailAccountArgs)).expect("MailAccountArgs schema"),
            },
            Command {
                id: "mail.account.signin".into(),
                title: "Sign in to a mail account".into(),
                icon: "mail-signin".into(),
                category: "Data".into(),
                args: serde_json::to_value(schema_for!(AiAccountNameArgs)).expect("AiAccountNameArgs schema"),
            },
            Command {
                id: "mail.account.delete".into(),
                title: "Delete a mail account".into(),
                icon: "mail-delete".into(),
                category: "Data".into(),
                args: serde_json::to_value(schema_for!(AiAccountNameArgs)).expect("AiAccountNameArgs schema"),
            },
            Command {
                id: "apikey.list".into(),
                title: "List API keys".into(),
                icon: "api-key-list".into(),
                category: "Data".into(),
                args: serde_json::json!({}),
            },
            Command {
                id: "apikey.save".into(),
                title: "Save an API key".into(),
                icon: "api-key-save".into(),
                category: "Data".into(),
                args: serde_json::to_value(schema_for!(ApiKeyArgs)).expect("ApiKeyArgs schema"),
            },
            Command {
                id: "apikey.delete".into(),
                title: "Delete an API key".into(),
                icon: "api-key-delete".into(),
                category: "Data".into(),
                args: serde_json::to_value(schema_for!(AiAccountNameArgs)).expect("AiAccountNameArgs schema"),
            },
            Command {
                id: "connection.save".into(),
                title: "Save database connection".into(),
                icon: "database-save".into(),
                category: "Data".into(),
                args: serde_json::json!({
                    "type": "object",
                    "properties": { "connection": { "type": "object" }, "replaces": { "type": "string" } },
                    "required": ["connection"]
                }),
            },
            Command {
                id: "database.create".into(),
                title: "Create a database in this document".into(),
                icon: "database-add".into(),
                category: "Data".into(),
                args: serde_json::to_value(schema_for!(ConnectionNameArgs)).expect("ConnectionNameArgs schema"),
            },
            Command {
                id: "database.delete".into(),
                title: "Delete a database of this document".into(),
                icon: "database-drop".into(),
                category: "Data".into(),
                args: serde_json::to_value(schema_for!(ConnectionNameArgs)).expect("ConnectionNameArgs schema"),
            },
            Command {
                id: "connection.delete".into(),
                title: "Delete database connection".into(),
                icon: "database-delete".into(),
                category: "Data".into(),
                args: serde_json::to_value(schema_for!(ConnectionNameArgs)).expect("ConnectionNameArgs schema"),
            },
            Command {
                id: "connection.test".into(),
                title: "Test database connection".into(),
                icon: "database-test".into(),
                category: "Data".into(),
                args: serde_json::to_value(schema_for!(ConnectionNameArgs)).expect("ConnectionNameArgs schema"),
            },
            Command {
                id: "permission.grant".into(),
                title: "Allow a script permission".into(),
                icon: "shield-check".into(),
                category: "Data".into(),
                args: grant_schema(),
            },
            Command {
                id: "permission.deny".into(),
                title: "Deny a script permission".into(),
                icon: "shield-off".into(),
                category: "Data".into(),
                args: grant_schema(),
            },
            Command {
                id: "permission.revoke".into(),
                title: "Revoke a script permission".into(),
                icon: "shield-minus".into(),
                category: "Data".into(),
                args: grant_schema(),
            },
            // ---- instance tree (M16, DESIGN §5.4 / D-025) -------------------
            Command {
                id: "prototype.tree".into(),
                title: "Show instance tree".into(),
                icon: "tree".into(),
                category: "Prototypes".into(),
                args: serde_json::json!({}),
            },
            Command {
                id: "instance.transform".into(),
                title: "Transform instance".into(),
                icon: "transform".into(),
                category: "Instances".into(),
                args: serde_json::to_value(schema_for!(InstanceTransformArgs))
                    .expect("InstanceTransformArgs schema"),
            },
            Command {
                id: "instance.recapture".into(),
                title: "Capture a snapshot again".into(),
                icon: "recapture".into(),
                category: "Instances".into(),
                args: serde_json::to_value(schema_for!(InstanceDeleteArgs))
                    .expect("InstanceDeleteArgs schema"),
            },
            Command {
                id: "instance.delete".into(),
                title: "Delete instance".into(),
                icon: "delete-object".into(),
                category: "Instances".into(),
                args: serde_json::to_value(schema_for!(InstanceDeleteArgs))
                    .expect("InstanceDeleteArgs schema"),
            },
            Command {
                id: "instance.add_child".into(),
                title: "Add child instance".into(),
                icon: "add-child".into(),
                category: "Instances".into(),
                args: serde_json::to_value(schema_for!(InstanceAddChildArgs))
                    .expect("InstanceAddChildArgs schema"),
            },
            Command {
                id: "prototype.edit.enter".into(),
                title: "Edit prototype in place".into(),
                icon: "edit-in-place".into(),
                category: "Prototypes".into(),
                args: serde_json::to_value(schema_for!(PrototypeEditEnterArgs))
                    .expect("PrototypeEditEnterArgs schema"),
            },
            Command {
                id: "prototype.edit.exit".into(),
                title: "Close object (exit in-place editing)".into(),
                icon: "edit-exit".into(),
                category: "Prototypes".into(),
                args: serde_json::json!({}),
            },
            Command {
                id: "prototype.explode".into(),
                title: "Explode instance".into(),
                icon: "explode".into(),
                category: "Instances".into(),
                args: serde_json::to_value(schema_for!(PrototypeExplodeArgs))
                    .expect("PrototypeExplodeArgs schema"),
            },
        ]
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_unique_and_prefixed() {
        let reg = registry();
        assert!(reg.len() >= 17);
        let mut ids: Vec<&str> = reg.iter().map(|c| c.id.as_str()).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), reg.len(), "duplicate command ids");
        for c in reg {
            assert!(c.id.contains('.'), "command id should be namespaced: {}", c.id);
            assert!(!c.title.is_empty());
            assert!(!c.icon.is_empty());
            assert!(c.args.is_object(), "args schema must be an object");
        }
    }

    #[test]
    fn schemas_have_no_refs() {
        // The tiny validator does not resolve $ref; keep arg schemas flat.
        for c in registry() {
            assert!(
                !c.args.to_string().contains("$ref"),
                "schema for {} contains $ref",
                c.id
            );
        }
    }
}

#[cfg(test)]
mod selection_compat_tests {
    use super::*;
    use firecanvas_core::SelectionTarget;
    use serde_json::json;

    #[test]
    fn compat_parses_targets_and_legacy_ids() {
        let a: SelectionSetArgsCompat = serde_json::from_value(
            json!({ "targets": [ { "type": "instance", "id": 3 } ] }),
        )
        .unwrap();
        assert_eq!(a.into_targets(), vec![SelectionTarget::Instance { id: 3 }]);
        let b: SelectionSetArgsCompat = serde_json::from_value(json!({ "ids": [1, 2] })).unwrap();
        assert_eq!(
            b.into_targets(),
            vec![SelectionTarget::Entity { id: 1 }, SelectionTarget::Entity { id: 2 }]
        );
        let c: SelectionSetArgsCompat = serde_json::from_value(json!({ "targets": [] })).unwrap();
        assert!(c.into_targets().is_empty());
        assert!(serde_json::from_value::<SelectionSetArgsCompat>(json!({})).is_err());
    }
}
