//! Document/entity operations — the single mutation layer over
//! `firecanvas-core`. Both the typed Tauri commands and the command-registry
//! handlers call these, so semantics never fork.

use std::path::Path;

use serde::Deserialize;
use serde_json::{json, Value};

use firecanvas_core::{export, 
    load_document, save_document as save_document_file, Camera, Document, Entity, EntityKind, InstanceNode,
    EntityId, Point, ScriptData, SelectionTarget, Size, Style, TextData, Node, PathData};

use crate::state::{AppState, EntityPatch, ViewportSize};

/// Zoom clamp (M5 sanity bound; UI may offer looser limits later).
const ZOOM_MIN: f32 = 0.05;
const ZOOM_MAX: f32 = 64.0;

/// Sanitize a camera coming from a fresh/loaded document:
/// `Document::new()` (core) leaves `Camera::default()` (zoom 0.0), and a
/// corrupt `.fcx` could carry zoom ≤ 0 — both would poison zoom math.
fn sanitize_camera(doc: &mut Document) {
    if doc.camera.zoom <= 0.0 || !doc.camera.zoom.is_finite() {
        doc.camera.zoom = 1.0;
    }
}

// ---------------------------------------------------------------- documents

/// Replace the open document with a fresh, empty one.
pub fn new_document(state: &AppState) {
    let mut doc = Document::new();
    sanitize_camera(&mut doc);
    *state.doc.lock().expect("document mutex poisoned") = doc;
    *state.file_path.lock().expect("path mutex poisoned") = None;
    state.selection.lock().expect("selection mutex poisoned").clear();
    state.script_frames.lock().expect("frames mutex poisoned").clear();
    *state.slots.lock().expect("slots mutex poisoned") = Default::default();
    state.permissions.lock().expect("permissions mutex poisoned").open(None);
    *state.opened.lock().expect("library mutex poisoned") = Default::default();
    state.history.lock().expect("history mutex poisoned").clear();
}

/// Load a `.fcx` file into the open document (core persistence).
pub fn open_document(state: &AppState, path: &Path) -> Result<(), String> {
    let mut loaded = load_document(path)
        .map_err(|e| format!("failed to open {}: {e}", path.display()))?;
    sanitize_camera(&mut loaded);
    // untouched copies of earlier library boxes take the current ones; part of
    // reading the file, so neither an undo step nor an unsaved change (D-064)
    let opened = crate::prototypes::upgrade::on_open(&mut loaded);
    *state.opened.lock().expect("library mutex poisoned") = opened;
    *state.doc.lock().expect("document mutex poisoned") = loaded;
    *state.file_path.lock().expect("path mutex poisoned") = Some(path.to_path_buf());
    state.selection.lock().expect("selection mutex poisoned").clear();
    state.script_frames.lock().expect("frames mutex poisoned").clear();
    // objects start with the results the file kept
    let seeded = crate::prototypes::cache::seeded(&state.doc.lock().expect("document mutex poisoned"));
    *state.slots.lock().expect("slots mutex poisoned") = seeded;
    state.permissions.lock().expect("permissions mutex poisoned").open(Some(path));
    state.history.lock().expect("history mutex poisoned").clear();
    Ok(())
}

/// Save the open document. With `path: None`, saves back to the file it was
/// opened from (error if there is none — the caller should ask for a path).
pub fn save_document(state: &AppState, path: Option<&Path>) -> Result<String, String> {
    let target = match path {
        Some(p) => p.to_path_buf(),
        None => state
            .file_path
            .lock()
            .expect("path mutex poisoned")
            .clone()
            .ok_or_else(|| "no path given and document was never saved".to_string())?,
    };
    crate::prototypes::cache::keep(state);
    let doc = state.doc.lock().expect("document mutex poisoned");
    save_document_file(&doc, &target)
        .map_err(|e| format!("failed to save {}: {e}", target.display()))?;
    // while the document is held: a write made from here on stays unsaved
    state.history.lock().expect("history mutex poisoned").saved();
    // grants given while the document was unsaved (or under another name) follow it
    if let Err(e) = state.permissions.lock().expect("permissions mutex poisoned").persist(Some(&target)) {
        eprintln!("[firecanvas] {e}");
    }
    drop(doc);
    *state.file_path.lock().expect("path mutex poisoned") = Some(target.clone());
    Ok(target.display().to_string())
}

// ----------------------------------------------------------------- entities

/// Parse the wire name of an entity kind (subset creatable in M5).
pub fn parse_entity_kind(kind: &str) -> Result<EntityKind, String> {
    parse_entity_kind_all(kind)
}

/// Parse the lowercase wire name of **any** core entity kind — the full
/// surface the script `model.create` op (DESIGN §5.2) may target.
pub fn parse_entity_kind_all(kind: &str) -> Result<EntityKind, String> {
    match kind {
        "rect" => Ok(EntityKind::Rect),
        "ellipse" => Ok(EntityKind::Ellipse),
        "line" => Ok(EntityKind::Line),
        "ink" => Ok(EntityKind::Ink),
        "text" => Ok(EntityKind::Text),
        "image" => Ok(EntityKind::Image),
        "table" => Ok(EntityKind::Table),
        "screenshot" => Ok(EntityKind::Screenshot),
        "scripted" => Ok(EntityKind::Scripted),
        "path" => Ok(EntityKind::Path),
        other => Err(format!("unsupported entity kind: {other}")),
    }
}

/// Create an entity of `kind` at world position (`x`, `y`) sized `w` × `h`.
/// For `line`/`ink`, `points` (world coords) define the geometry; for `text`,
/// `text` is the initial content.
pub fn create_entity(
    state: &AppState,
    kind: &str,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    text: Option<String>,
    points: Option<Vec<[f32; 2]>>,
) -> Result<EntityId, String> {
    let kind = parse_entity_kind(kind)?;
    let mut doc = state.doc.lock().expect("document mutex poisoned");

    let mut entity = Entity::new(0, kind, Point::new(x, y), Size::new(w.max(1.0), h.max(1.0)));
    match kind {
        EntityKind::Line | EntityKind::Ink => {
            let pts = points
                .ok_or_else(|| format!("{kind:?} entities require points"))?;
            if pts.is_empty() {
                return Err("line/ink entities require at least one point".into());
            }
            // Bounding box drives `anchor`/`size`; data holds raw points.
            let mut min = pts[0];
            let mut max = pts[0];
            for p in &pts {
                min[0] = min[0].min(p[0]);
                min[1] = min[1].min(p[1]);
                max[0] = max[0].max(p[0]);
                max[1] = max[1].max(p[1]);
            }
            entity.anchor = Point::new(min[0], min[1]);
            entity.size = Size::new((max[0] - min[0]).max(1.0), (max[1] - min[1]).max(1.0));
            entity.data = json!(pts);
        }
        EntityKind::Text => {
            entity.text = Some(TextData {
                content: text.unwrap_or_else(|| "Text".into()),
                wrap_width: 0.0,
            });
            if w <= 1.0 || h <= 1.0 {
                entity.size = Size::new(160.0, 40.0);
            }
        }
        _ => {}
    }

    let id = commit_new_entity(&mut doc, entity);
    Ok(id)
}

/// The `data` of a path entity from its wire nodes.
fn path_data(nodes: &[Value], closed: bool) -> Result<Value, String> {
    let nodes = nodes
        .iter()
        .map(|n| serde_json::from_value::<Node>(n.clone()).map_err(|e| format!("invalid path node: {e}")))
        .collect::<Result<Vec<_>, _>>()?;
    if nodes.len() < 2 {
        return Err("a path needs at least two nodes".into());
    }
    Ok(json!(PathData { nodes, closed }))
}

/// Create a Bézier path from nodes `{p: [x, y], in?, out?}` in world coords.
pub fn create_path(state: &AppState, nodes: &[Value], closed: bool) -> Result<EntityId, String> {
    let mut entity = Entity::new(0, EntityKind::Path, Point::default(), Size::default());
    entity.data = path_data(nodes, closed)?;
    entity.fit_to_points();
    Ok(commit_new_entity(&mut state.doc.lock().expect("document mutex poisoned"), entity))
}

/// Insert a freshly built entity. While an **edit context** is active (M16
/// §5.4), new entities are routed into the edited prototype's drawing with
/// the coordinates as given — the UI sends **definition-local** coordinates
/// while editing in place (the drawing id space continues past the current
/// max, same convention core's explode uses); otherwise the entity is added
/// to the root scene via `Document::add`.
fn commit_new_entity(doc: &mut Document, mut entity: Entity) -> EntityId {
    if let Some(ctx) = doc.edit_context {
        let next = doc
            .prototype(ctx)
            .and_then(|p| p.drawing.iter().map(|e| e.id).max())
            .unwrap_or(0)
            + 1;
        entity.id = next;
        if let Some(p) = doc.prototype_mut(ctx) {
            p.drawing.push(entity);
        }
        next
    } else {
        doc.add(entity)
    }
}

/// Full-fidelity entity creation: every field the script `model.create` op
/// (DESIGN §5.2 / D-018) may set — kind, anchor, size, style, data, script —
/// in one ops-layer call. Used by `model.create` and `component.create`.
pub fn create_entity_full(
    state: &AppState,
    kind_wire: &str,
    anchor: Point,
    size: Size,
    style: Option<Style>,
    data: Value,
    script: Option<ScriptData>,
) -> Result<EntityId, String> {
    // `kind_wire` is the EntityKind variant name ("Rect", …) — the wire form
    // PROTOCOL.md §2.7.2 binds for model.create.
    let kind: EntityKind = serde_json::from_value(json!(kind_wire))
        .map_err(|_| format!("unsupported entity kind: '{kind_wire}' (expected the EntityKind variant name, e.g. \"Rect\")"))?;
    let mut doc = state.doc.lock().expect("document mutex poisoned");

    let mut entity = Entity::new(0, kind, anchor, Size::new(size.width.max(1.0), size.height.max(1.0)));
    if let Some(style) = style {
        entity.style = style;
    }
    if !data.is_null() {
        entity.data = data;
    }
    entity.script = script;

    let id = commit_new_entity(&mut doc, entity);
    Ok(id)
}

/// Largest picture kept in a document, as base64 characters.
const MAX_PICTURE: usize = 24 * 1024 * 1024;
/// How wide a new picture appears; its pixels are all kept.
const PICTURE_WIDTH: f32 = 800.0;

/// Put a PNG picture on the canvas, centred on `(x, y)`.
pub fn insert_picture(state: &AppState, name: &str, b64: &str, x: f32, y: f32) -> Result<EntityId, String> {
    use base64::{engine::general_purpose::STANDARD, Engine};
    if b64.len() > MAX_PICTURE {
        return Err("the picture is larger than 18 MB".into());
    }
    let bytes = STANDARD.decode(b64).map_err(|e| format!("invalid picture: {e}"))?;
    let (width, height) = image::ImageReader::with_format(std::io::Cursor::new(bytes), image::ImageFormat::Png)
        .into_dimensions()
        .map_err(|e| format!("the picture is not a PNG: {e}"))?;
    let scale = (PICTURE_WIDTH / width as f32).min(1.0);
    let size = Size::new(width as f32 * scale, height as f32 * scale);
    let anchor = Point::new(x - size.width / 2.0, y - size.height / 2.0);
    let name: String = name.chars().take(200).collect();
    create_entity_full(state, "Screenshot", anchor, size, None, json!({ "name": name, "b64": b64 }), None)
}

/// Create a `Scripted` entity carrying `script` (used by `component.create`).
pub fn create_scripted_entity(
    state: &AppState,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    script: ScriptData,
) -> Result<EntityId, String> {
    create_entity_full(
        state,
        "Scripted",
        Point::new(x, y),
        Size::new(w.max(1.0), h.max(1.0)),
        None,
        Value::Null,
        Some(script),
    )
}

/// The `model.update` patch (DESIGN §5.2): partial `EntityView` fields —
/// `anchor`, `size`, `rotation`, `style`, `data`; **never `kind`** (and never
/// `id`). Absent fields are left untouched; `style` merges key-wise over the
/// existing style so a script can patch a single property.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct ModelPatch {
    /// `{ x, y }`.
    pub anchor: Option<Point>,
    /// `{ width, height }`.
    pub size: Option<Size>,
    /// Degrees (core `rotation_deg`).
    pub rotation: Option<f32>,
    /// Partial or full core `Style` object — merged key-wise.
    pub style: Option<Value>,
    /// Replaces the per-kind payload when present.
    pub data: Option<Value>,
}

/// Apply a [`ModelPatch`] (the single mutation path for script-side updates,
/// so semantics never fork from the command surface). While an edit context
/// is active (M16 §5.4) the patch is confined to the edited prototype's
/// drawing entities; outside targets are rejected with a clear error.
pub fn apply_model_patch(
    state: &AppState,
    id: EntityId,
    patch: &ModelPatch,
) -> Result<(), String> {
    let mut doc = state.doc.lock().expect("document mutex poisoned");
    let entity = mutable_entity_target(&mut doc, id)?;

    // new points first, so that a box given with them places them
    if let Some(data) = &patch.data {
        entity.data = data.clone();
        entity.fit_to_points();
    }
    if patch.anchor.is_some() || patch.size.is_some() {
        entity.set_box(patch.anchor.unwrap_or(entity.anchor), patch.size.unwrap_or(entity.size));
    }
    if let Some(rotation) = patch.rotation {
        entity.rotation_deg = rotation;
    }
    if let Some(style_patch) = &patch.style {
        entity.style = merge_style(&entity.style, style_patch)
            .map_err(|e| format!("model.update: invalid style patch: {e}"))?;
    }
    Ok(())
}

/// The style fields a `model.update` style patch may set (core `Style` serde).
const STYLE_FIELDS: [&str; 8] = [
    "fill", "stroke", "stroke_width", "opacity",
    "font_family", "font_size", "font_weight", "text_color",
];

/// Merge a (partial) style object over an existing style: serialize the
/// current style, overlay the patch keys, deserialize back. Unknown keys are
/// rejected with a clear error (core `Style` is serde-lenient by default; we
/// are the validation boundary — a script typo must not be silently dropped).
fn merge_style(current: &Style, patch: &Value) -> Result<Style, String> {
    let patch_obj = patch
        .as_object()
        .ok_or_else(|| "style patch must be an object".to_string())?;
    for k in patch_obj.keys() {
        if !STYLE_FIELDS.contains(&k.as_str()) {
            return Err(format!(
                "unknown style field '{k}' (allowed: {})",
                STYLE_FIELDS.join(", ")
            ));
        }
    }
    let mut merged = serde_json::to_value(current).map_err(|e| e.to_string())?;
    if let Some(merged_obj) = merged.as_object_mut() {
        for (k, v) in patch_obj {
            merged_obj.insert(k.clone(), v.clone());
        }
    }
    serde_json::from_value(merged).map_err(|e| e.to_string())
}

/// Mutable access to the entity an update targets, honoring the edit
/// context (§5.4): with `edit_context` set, only the edited prototype's
/// drawing entities are mutable; root-scene targets are rejected with a
/// clear error. Without an edit context the root scene is the target.
fn mutable_entity_target<'a>(
    doc: &'a mut Document,
    id: EntityId,
) -> Result<&'a mut Entity, String> {
    match doc.edit_context {
        None => doc.get_mut(id).ok_or_else(|| format!("no entity with id {id}")),
        Some(ctx) => {
            if doc.get(id).is_some() {
                return Err(format!(
                    "entity {id} is outside the edit context (prototype {ctx}) — while \
                     editing in place, only the edited prototype's drawing is mutable"
                ));
            }
            if !doc.is_entity_within_edit_context(id, ctx) {
                return Err(format!("no entity with id {id}"));
            }
            Ok(doc
                .prototype_mut(ctx)
                .expect("edit context prototype exists")
                .drawing
                .iter_mut()
                .find(|e| e.id == id)
                .expect("drawing entity existed (checked above)"))
        }
    }
}

/// Apply a (partial) patch to one entity. While an edit context is active
/// (M16 §5.4) the patch is confined to the edited prototype's drawing.
pub fn update_entity(state: &AppState, id: EntityId, patch: &EntityPatch) -> Result<(), String> {
    let mut doc = state.doc.lock().expect("document mutex poisoned");
    let entity = mutable_entity_target(&mut doc, id)?;

    if patch.nodes.is_some() || patch.closed.is_some() {
        let path = entity.path().ok_or_else(|| format!("entity {id} is not a path"))?;
        let closed = patch.closed.unwrap_or(path.closed);
        entity.data = match &patch.nodes {
            Some(nodes) => path_data(nodes, closed)?,
            None => json!(PathData { nodes: path.nodes, closed }),
        };
        entity.fit_to_points();
    }
    if let Some(points) = &patch.points {
        if entity.kind != EntityKind::Line {
            return Err(format!("entity {id} is not a line"));
        }
        if points.len() != 2 || points.iter().flatten().any(|v| !v.is_finite()) {
            return Err("a line has two points [x, y]".into());
        }
        entity.data = json!(points);
        entity.fit_to_points();
    }
    if patch.x.is_some() || patch.y.is_some() || patch.w.is_some() || patch.h.is_some() {
        let anchor = Point::new(patch.x.unwrap_or(entity.anchor.x), patch.y.unwrap_or(entity.anchor.y));
        let size = Size::new(patch.w.unwrap_or(entity.size.width), patch.h.unwrap_or(entity.size.height));
        entity.set_box(anchor, size);
    }
    if let Some(rot) = patch.rotation_deg {
        entity.rotation_deg = rot;
    }
    if let Some(fill) = &patch.fill {
        entity.style.fill = *fill;
    }
    if let Some(stroke) = &patch.stroke {
        entity.style.stroke = *stroke;
    }
    if let Some(sw) = patch.stroke_width {
        entity.style.stroke_width = sw;
    }
    if let Some(op) = patch.opacity {
        entity.style.opacity = op.clamp(0.0, 1.0);
    }
    if let Some(fs) = patch.font_size {
        entity.style.font_size = fs;
    }
    if let Some(fw) = patch.font_weight {
        entity.style.font_weight = fw;
    }
    if let Some(tc) = &patch.text_color {
        entity.style.text_color = *tc;
    }
    if let Some(text) = &patch.text {
        match entity.text.as_mut() {
            Some(t) => t.content = text.clone(),
            None => entity.text = Some(TextData { content: text.clone(), wrap_width: 0.0 }),
        }
    }
    Ok(())
}

/// Delete an entity; returns whether it existed. While an edit context is
/// active (M16 §5.4), deletion is confined to the edited prototype's drawing
/// (drawing entities are removed from the drawing; root-scene targets are
/// rejected).
pub fn delete_entity(state: &AppState, id: EntityId) -> Result<bool, String> {
    let mut doc = state.doc.lock().expect("document mutex poisoned");
    let removed = match doc.edit_context {
        Some(ctx) if doc.is_entity_within_edit_context(id, ctx) => {
            let p = doc.prototype_mut(ctx).expect("edit context prototype exists");
            let before = p.drawing.len();
            p.drawing.retain(|e| e.id != id);
            p.drawing.len() != before
        }
        Some(ctx) => {
            if doc.get(id).is_some() {
                return Err(format!(
                    "entity {id} is outside the edit context (prototype {ctx}) — while \
                     editing in place, only the edited prototype's drawing is mutable"
                ));
            }
            false
        }
        None => doc.remove(id).is_some(),
    };
    if removed {
        let mut sel = state.selection.lock().expect("selection mutex poisoned");
        sel.retain(|s| *s != SelectionTarget::Entity { id });
    }
    Ok(removed)
}

// ---------------------------------------------------------------- selection

/// Replace the selection with `targets` (entities and/or instance placements
/// — M16; unknown ids are dropped).
pub fn set_selection(state: &AppState, targets: Vec<SelectionTarget>) {
    let doc = state.doc.lock().expect("document mutex poisoned");
    let known: Vec<SelectionTarget> = targets
        .into_iter()
        .filter(|t| match t {
            SelectionTarget::Entity { id } => doc.get(*id).is_some(),
            SelectionTarget::Instance { id } => doc.find_instance(*id).is_some(),
        })
        .collect();
    drop(doc);
    *state.selection.lock().expect("selection mutex poisoned") = known;
}

/// Drop selected targets that no longer exist.
pub fn prune_selection(state: &AppState) {
    let selected = state.selection.lock().expect("selection mutex poisoned").clone();
    set_selection(state, selected);
}

// ------------------------------------------------------- arrange / duplicate

/// World offset of a duplicate from its source.
const DUPLICATE_OFFSET: f32 = 25.0;

/// Give `node` and its descendants fresh instance ids.
fn reassign_instance_ids(doc: &mut Document, node: &mut InstanceNode) {
    node.id = doc.allocate_instance_id();
    for child in &mut node.children {
        reassign_instance_ids(doc, child);
    }
}

/// Duplicate the root-scene `targets` (entities and root instances), offset
/// down-right; the copies become the selection. Returns the new targets.
/// Targets that are not in the root scene are skipped.
pub fn duplicate(state: &AppState, targets: &[SelectionTarget]) -> Vec<SelectionTarget> {
    let mut doc = state.doc.lock().expect("document mutex poisoned");
    let mut created = Vec::new();
    for target in targets {
        match *target {
            SelectionTarget::Entity { id } => {
                let Some(mut e) = doc.get(id).cloned() else { continue };
                e.map_points(|p| Point::new(p.x + DUPLICATE_OFFSET, p.y + DUPLICATE_OFFSET));
                e.anchor = Point::new(e.anchor.x + DUPLICATE_OFFSET, e.anchor.y + DUPLICATE_OFFSET);
                created.push(SelectionTarget::Entity { id: doc.add(e) });
            }
            SelectionTarget::Instance { id } => {
                let Some(mut node) = doc.instances.iter().find(|n| n.id == id).cloned() else {
                    continue;
                };
                node.origin[0] += DUPLICATE_OFFSET;
                node.origin[1] += DUPLICATE_OFFSET;
                reassign_instance_ids(&mut doc, &mut node);
                created.push(SelectionTarget::Instance { id: node.id });
                doc.instances.push(node);
            }
        }
    }
    drop(doc);
    *state.selection.lock().expect("selection mutex poisoned") = created.clone();
    created
}

/// Move the root-scene `targets` to the front (painted last) or the back of
/// their layer, keeping their relative order.
pub fn reorder(state: &AppState, targets: &[SelectionTarget], to_front: bool) {
    let mut doc = state.doc.lock().expect("document mutex poisoned");
    let picked_entity = |id| targets.contains(&SelectionTarget::Entity { id });
    let (picked, rest): (Vec<_>, Vec<_>) =
        std::mem::take(&mut doc.entities).into_iter().partition(|e| picked_entity(e.id));
    doc.entities = if to_front { [rest, picked].concat() } else { [picked, rest].concat() };
    let picked_instance = |id| targets.contains(&SelectionTarget::Instance { id });
    let (picked, rest): (Vec<_>, Vec<_>) =
        std::mem::take(&mut doc.instances).into_iter().partition(|n| picked_instance(n.id));
    doc.instances = if to_front { [rest, picked].concat() } else { [picked, rest].concat() };
}

// ------------------------------------------------------------------ export

/// Write the document to `path`, in the format its extension names. `html` and
/// `pdf` (vector) are built from the document; `png`, `jpg` and `gif` need
/// `image`, the base64 PNG the application rendered.
pub fn export_document(state: &AppState, path: &Path, image: Option<&str>) -> Result<(), String> {
    use base64::Engine as _;
    let extension = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase();
    if matches!(extension.as_str(), "png" | "jpg" | "jpeg" | "gif") {
        let image = image.ok_or_else(|| format!("exporting {extension} needs a rendered image"))?;
        let png = base64::engine::general_purpose::STANDARD
            .decode(image)
            .map_err(|e| format!("the rendered image is not base64: {e}"))?;
        return export::write_raster(&png, path);
    }
    let scene = {
        let doc = state.doc.lock().expect("document mutex poisoned");
        let mut frames = export::Frames::default();
        for f in state.script_frames.lock().expect("frames mutex poisoned").values() {
            let Some(draw) = f.draw.clone() else { continue };
            match (f.entity_id, f.script_id.parse()) {
                (Some(id), _) => frames.entities.insert(id, draw),
                (None, Ok(id)) => frames.instances.insert(id, draw),
                _ => None,
            };
        }
        export::scene(&doc, &frames)
    };
    let bytes = match extension.as_str() {
        "html" | "htm" => {
            let title = path.file_stem().and_then(|n| n.to_str()).unwrap_or("FireCanvas");
            export::html(&scene, title).into_bytes()
        }
        "pdf" => export::pdf(&scene),
        other => return Err(format!("unknown export format '{other}' (png, jpg, gif, pdf, html)")),
    };
    std::fs::write(path, bytes).map_err(|e| format!("cannot write {}: {e}", path.display()))
}

// ------------------------------------------------------------- connections

/// Add a connection, or replace the one named `replaces`. Names are unique.
pub fn save_connection(
    state: &AppState,
    def: firecanvas_core::ConnectionDef,
    replaces: Option<&str>,
) -> Result<(), String> {
    if def.name.trim().is_empty() {
        return Err("a connection needs a name".into());
    }
    if def.database.trim().is_empty() {
        return Err("a connection needs a database (for SQLite: the file path)".into());
    }
    if !def.secret_ref.is_empty() && !def.secret_ref.starts_with("env:") && !def.secret_ref.starts_with("file:") {
        return Err("the password reference must be env:VARIABLE or file:/path — never the password itself".into());
    }
    let mut doc = state.doc.lock().expect("document mutex poisoned");
    if doc.databases.iter().any(|d| d.name == def.name) {
        return Err(format!("there is already a database named '{}'", def.name));
    }
    let old = replaces.unwrap_or(&def.name).to_string();
    if def.name != old && doc.connections.iter().any(|c| c.name == def.name) {
        return Err(format!("there is already a connection named '{}'", def.name));
    }
    match doc.connections.iter_mut().find(|c| c.name == old) {
        Some(existing) => *existing = def,
        None => doc.connections.push(def),
    }
    Ok(())
}

pub fn delete_connection(state: &AppState, name: &str) -> Result<(), String> {
    let mut doc = state.doc.lock().expect("document mutex poisoned");
    let before = doc.connections.len();
    doc.connections.retain(|c| c.name != name);
    if doc.connections.len() == before {
        return Err(format!("no connection named '{name}'"));
    }
    Ok(())
}

// --------------------------------------------------------------- databases

/// Databases one document can keep.
const MAX_DATABASES: usize = 4;

/// Add an empty database kept inside the document (#141).
pub fn create_database(state: &AppState, name: &str) -> Result<(), String> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 64 {
        return Err("a database needs a name of at most 64 characters".into());
    }
    let mut doc = state.doc.lock().expect("document mutex poisoned");
    if doc.databases.iter().any(|d| d.name == name) || doc.connections.iter().any(|c| c.name == name) {
        return Err(format!("there is already a database or connection named '{name}'"));
    }
    if doc.databases.len() >= MAX_DATABASES {
        return Err(format!("a document keeps at most {MAX_DATABASES} databases"));
    }
    doc.databases.push(firecanvas_core::DocumentDatabase { name: name.into(), image: "".into() });
    Ok(())
}

/// Remove a database and its data (an undo brings both back).
pub fn delete_database(state: &AppState, name: &str) -> Result<(), String> {
    let mut doc = state.doc.lock().expect("document mutex poisoned");
    let before = doc.databases.len();
    doc.databases.retain(|d| d.name != name);
    if doc.databases.len() == before {
        return Err(format!("no database named '{name}'"));
    }
    Ok(())
}

// ------------------------------------------------------------------ camera

/// Store the camera + viewport size as reported by the front-end.
pub fn set_camera(state: &AppState, camera: Camera, viewport: Option<ViewportSize>) {
    state.doc.lock().expect("document mutex poisoned").camera = camera;
    if let Some(vp) = viewport {
        *state.viewport.lock().expect("viewport mutex poisoned") = vp;
    }
}

/// Multiply zoom by `factor`, keeping the world point under the viewport
/// center stationary. Camera semantics (core): `screen = (world + pan) * zoom`.
pub fn zoom_by(state: &AppState, factor: f32) -> f32 {
    let mut doc = state.doc.lock().expect("document mutex poisoned");
    let vp = *state.viewport.lock().expect("viewport mutex poisoned");
    let cx = vp.width / 2.0;
    let cy = vp.height / 2.0;
    let zoom2 = (doc.camera.zoom * factor).clamp(ZOOM_MIN, ZOOM_MAX);

    // world under center: w = c / zoom - pan  ⇒  pan' = c / zoom2 - w
    let wx = cx / doc.camera.zoom - doc.camera.pan_x;
    let wy = cy / doc.camera.zoom - doc.camera.pan_y;
    doc.camera.pan_x = cx / zoom2 - wx;
    doc.camera.pan_y = cy / zoom2 - wy;
    doc.camera.zoom = zoom2;
    zoom2
}

/// Reset zoom to 100% and pan to origin.
pub fn zoom_reset(state: &AppState) {
    let mut doc = state.doc.lock().expect("document mutex poisoned");
    doc.camera.zoom = 1.0;
    doc.camera.pan_x = 0.0;
    doc.camera.pan_y = 0.0;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::AppState;

    #[test]
    fn create_update_delete_roundtrip() {
        let state = AppState::new();
        let id = create_entity(&state, "rect", 10.0, 20.0, 100.0, 50.0, None, None).unwrap();
        {
            let doc = state.doc.lock().unwrap();
            assert_eq!(doc.entities.len(), 1);
            assert_eq!(doc.entities[0].anchor, Point::new(10.0, 20.0));
        }
        update_entity(
            &state,
            id,
            &EntityPatch {
                x: Some(0.0),
                fill: Some(Some([255, 0, 0, 255])),
                ..Default::default()
            },
        )
        .unwrap();
        {
            let doc = state.doc.lock().unwrap();
            assert_eq!(doc.entities[0].anchor.x, 0.0);
            assert_eq!(doc.entities[0].style.fill, Some([255, 0, 0, 255]));
        }
        assert!(delete_entity(&state, id).unwrap());
        assert!(!delete_entity(&state, id).unwrap());
    }

    #[test]
    fn create_line_and_text() {
        let state = AppState::new();
        let id = create_entity(
            &state,
            "line",
            0.0,
            0.0,
            0.0,
            0.0,
            None,
            Some(vec![[10.0, 10.0], [50.0, 40.0]]),
        )
        .unwrap();
        {
            let doc = state.doc.lock().unwrap();
            let e = doc.get(id).unwrap();
            assert_eq!(e.kind, EntityKind::Line);
            assert_eq!(e.anchor, Point::new(10.0, 10.0));
        }
        create_entity(&state, "text", 0.0, 0.0, 0.0, 0.0, Some("hi".into()), None).unwrap();
        let doc = state.doc.lock().unwrap();
        assert_eq!(doc.entities.len(), 2);
    }

    #[test]
    fn zoom_keeps_center_fixed() {
        let state = AppState::new();
        // world point visible at the center before zooming:
        let before = state.camera();
        let wx = 640.0 / before.zoom - before.pan_x;
        let z = zoom_by(&state, 2.0);
        assert!((z - 2.0).abs() < 1e-6);
        let after = state.camera();
        let wx2 = 640.0 / after.zoom - after.pan_x;
        assert!((wx - wx2).abs() < 1e-3);
    }

    #[test]
    fn save_open_roundtrip_via_ops() {
        let state = AppState::new();
        create_entity(&state, "ellipse", 1.0, 2.0, 30.0, 20.0, None, None).unwrap();
        let path = std::env::temp_dir().join("firecanvas_ops_test.fcx");
        save_document(&state, Some(&path)).unwrap();
        new_document(&state);
        assert!(state.doc.lock().unwrap().entities.is_empty());
        open_document(&state, &path).unwrap();
        assert_eq!(state.doc.lock().unwrap().entities.len(), 1);
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn full_parse_covers_every_kind() {
        for (wire, expected) in [
            ("rect", EntityKind::Rect),
            ("ellipse", EntityKind::Ellipse),
            ("line", EntityKind::Line),
            ("ink", EntityKind::Ink),
            ("text", EntityKind::Text),
            ("image", EntityKind::Image),
            ("table", EntityKind::Table),
            ("screenshot", EntityKind::Screenshot),
            ("scripted", EntityKind::Scripted),
        ] {
            assert_eq!(parse_entity_kind_all(wire).unwrap(), expected);
        }
        assert!(parse_entity_kind_all("nope").is_err());
    }

    #[test]
    fn create_entity_full_sets_style_data_script() {
        let state = AppState::new();
        let script = ScriptData { source: "class C {}".into(), class_name: "C".into() };
        let id = create_entity_full(
            &state,
            "Scripted",
            Point::new(5.0, 6.0),
            Size::new(200.0, 100.0),
            Some(Style { fill: Some([1, 2, 3, 4]), ..Style::default() }),
            json!({ "rows": [] }),
            Some(script.clone()),
        )
        .unwrap();
        let doc = state.doc.lock().unwrap();
        let e = doc.get(id).unwrap();
        assert_eq!(e.kind, EntityKind::Scripted);
        assert_eq!(e.anchor, Point::new(5.0, 6.0));
        assert_eq!(e.style.fill, Some([1, 2, 3, 4]));
        assert_eq!(e.data, json!({ "rows": [] }));
        assert_eq!(e.script.as_ref().unwrap(), &script);
    }

    #[test]
    fn create_scripted_entity_prefills_script() {
        let state = AppState::new();
        let id = create_scripted_entity(
            &state,
            1.0,
            2.0,
            300.0,
            200.0,
            ScriptData { source: "// tpl".into(), class_name: "chart".into() },
        )
        .unwrap();
        let e = state.doc.lock().unwrap().get(id).unwrap().clone();
        assert_eq!(e.kind, EntityKind::Scripted);
        assert_eq!(e.script.unwrap().class_name, "chart");
    }

    #[test]
    fn model_patch_merges_style_and_keeps_untouched_fields() {
        let state = AppState::new();
        let id = create_entity(&state, "rect", 10.0, 20.0, 100.0, 50.0, None, None).unwrap();

        apply_model_patch(
            &state,
            id,
            &ModelPatch {
                anchor: Some(Point::new(0.0, 0.0)),
                size: Some(Size::new(42.0, 24.0)),
                rotation: Some(45.0),
                style: Some(json!({ "fill": [9, 8, 7, 6], "stroke_width": 5.0 })),
                data: Some(json!({ "k": "v" })),
            },
        )
        .unwrap();

        let e = state.doc.lock().unwrap().get(id).unwrap().clone();
        assert_eq!(e.anchor, Point::new(0.0, 0.0));
        assert_eq!(e.size, Size::new(42.0, 24.0));
        assert_eq!(e.rotation_deg, 45.0);
        assert_eq!(e.style.fill, Some([9, 8, 7, 6]));
        assert_eq!(e.style.stroke_width, 5.0);
        // untouched style fields survive
        assert_eq!(e.style.opacity, 1.0);
        assert_eq!(e.style.font_family, "Zed Plex Sans");
        assert_eq!(e.data, json!({ "k": "v" }));

        // unknown id errors
        assert!(apply_model_patch(&state, 999, &ModelPatch::default()).is_err());
        // unknown style key errors clearly (not silently dropped)
        let err = apply_model_patch(
            &state,
            id,
            &ModelPatch { style: Some(json!({ "not_a_style_field": 1 })), ..Default::default() },
        )
        .unwrap_err();
        assert!(err.contains("unknown style field"), "{err}");
        // absent fields touch nothing (kind can never change)
        assert!(apply_model_patch(&state, id, &ModelPatch::default()).is_ok());
    }

    // ------------------------------------------- edit-context confinement

    /// A document with one prototype (empty drawing) whose edit context is
    /// active, plus one root rect (id 1).
    fn state_in_edit_context() -> (AppState, u64) {
        let state = AppState::new();
        // Root-scene rect BEFORE entering the context. Pinned at id 100 so it
        // can never collide with the drawing's id space (which starts at 0/1).
        {
            let mut doc = state.doc.lock().unwrap();
            doc.next_id = 100;
        }
        create_entity(&state, "rect", 0.0, 0.0, 10.0, 10.0, None, None).unwrap();
        let mut doc = state.doc.lock().unwrap();
        let proto_id = doc.add_prototype(firecanvas_core::Prototype {
            id: 0,
            name: "edited".into(),
            ..Default::default()
        });
        doc.edit_context = Some(proto_id);
        drop(doc);
        (state, proto_id)
    }

    #[test]
    fn edit_context_routes_creates_into_the_drawing() {
        let (state, proto_id) = state_in_edit_context();
        // While editing, creates land in the edited prototype's drawing with
        // the coordinates as given (definition-local — UI converts).
        let id = create_entity(&state, "rect", 5.0, 6.0, 20.0, 10.0, None, None).unwrap();
        let doc = state.doc.lock().unwrap();
        assert!(doc.get(id).is_none(), "not a root-scene entity");
        let drawing = &doc.prototype(proto_id).unwrap().drawing;
        assert_eq!(drawing.len(), 1);
        assert_eq!(drawing[0].id, 1, "drawing id space continues past the max");
        assert_eq!(drawing[0].anchor, Point::new(5.0, 6.0));
    }

    #[test]
    fn edit_context_confines_updates_and_deletes() {
        let (state, proto_id) = state_in_edit_context();
        // create a drawing entity while editing
        let drawing_id = create_entity(&state, "rect", 1.0, 1.0, 5.0, 5.0, None, None).unwrap();

        // updating the root rect (id 100) is rejected (outside the context)
        let err = update_entity(
            &state,
            100,
            &EntityPatch { x: Some(9.0), ..Default::default() },
        )
        .unwrap_err();
        assert!(err.contains("outside the edit context"), "{err}");
        assert!(delete_entity(&state, 100).is_err());
        assert!(apply_model_patch(
            &state,
            100,
            &ModelPatch { anchor: Some(Point::new(9.0, 9.0)), ..Default::default() },
        )
        .is_err());

        // updating / deleting the drawing entity works
        update_entity(&state, drawing_id, &EntityPatch { x: Some(7.0), ..Default::default() })
            .unwrap();
        assert_eq!(
            state.doc.lock().unwrap().prototype(proto_id).unwrap().drawing[0].anchor.x,
            7.0
        );
        assert!(delete_entity(&state, drawing_id).unwrap());
        assert_eq!(state.doc.lock().unwrap().prototype(proto_id).unwrap().drawing.len(), 0);

        // unknown ids still report "not found" (not a confinement error)
        assert!(delete_entity(&state, 999).is_err() || !delete_entity(&state, 999).unwrap());

        // exit → root mutations work again
        state.doc.lock().unwrap().edit_context = None;
        assert!(update_entity(&state, 100, &EntityPatch { x: Some(3.0), ..Default::default() }).is_ok());
    }

    #[test]
    fn duplicate_offsets_copies_and_selects_them() {
        let state = AppState::new();
        let a = create_entity(&state, "line", 0.0, 0.0, 1.0, 1.0, None, Some(vec![[0.0, 0.0], [10.0, 5.0]])).unwrap();
        let node = {
            let mut doc = state.doc.lock().unwrap();
            let proto = doc.add_prototype(Default::default());
            doc.add_root_instance(proto, [5.0, 5.0])
        };
        let out = duplicate(&state, &[SelectionTarget::Entity { id: a }, SelectionTarget::Instance { id: node }]);
        assert_eq!(out.len(), 2);
        assert_eq!(*state.selection.lock().unwrap(), out);
        let doc = state.doc.lock().unwrap();
        assert_eq!(doc.entities.len(), 2);
        assert_eq!(doc.entities[1].line_points().unwrap()[0], Point::new(25.0, 25.0));
        assert_eq!(doc.instances[1].origin, [30.0, 30.0]);
        assert_ne!(doc.instances[0].id, doc.instances[1].id);
    }

    #[test]
    fn reorder_moves_targets_to_either_end() {
        let state = AppState::new();
        let ids: Vec<_> = (0..3)
            .map(|_| create_entity(&state, "rect", 0.0, 0.0, 5.0, 5.0, None, None).unwrap())
            .collect();
        let order = |s: &AppState| s.doc.lock().unwrap().entities.iter().map(|e| e.id).collect::<Vec<_>>();
        reorder(&state, &[SelectionTarget::Entity { id: ids[0] }], true);
        assert_eq!(order(&state), vec![ids[1], ids[2], ids[0]]);
        reorder(&state, &[SelectionTarget::Entity { id: ids[0] }], false);
        assert_eq!(order(&state), vec![ids[0], ids[1], ids[2]]);
    }
}
