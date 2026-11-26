//! Editor state: document, camera, tool state machine, script engine wiring.

use std::collections::HashMap;

use firecanvas_core::{
    load_document, save_document, Camera, Document, DrawList, Entity, EntityId,
    EntityKind, Point, Rect, ScriptData, Size, Style, TextData,
};
use firecanvas_script::{Hook, HookArgs, ScriptEngine, ScriptError};

use crate::textfield::TextEditor;

use gpui::Entity as UiEntity;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tool {
    Select,
    Pan,
    Rect,
    Ellipse,
    Line,
    Ink,
    Text,
    Script,
}

impl Tool {
    #[allow(dead_code)]
    pub const ALL: [Tool; 8] = [
        Tool::Select,
        Tool::Pan,
        Tool::Rect,
        Tool::Ellipse,
        Tool::Line,
        Tool::Ink,
        Tool::Text,
        Tool::Script,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Tool::Select => "V Select",
            Tool::Pan => "H Pan",
            Tool::Rect => "R Rect",
            Tool::Ellipse => "E Ellipse",
            Tool::Line => "L Line",
            Tool::Ink => "I Ink",
            Tool::Text => "T Text",
            Tool::Script => "S Script",
        }
    }
}

/// In-progress drag state.
#[derive(Clone, Debug, Default)]
pub enum Drag {
    #[default]
    None,
    /// Panning: last screen (canvas-local) position.
    Panning { last: Point },
    /// Drafting a new entity: canvas-local start point.
    Drafting { start: Point, kind: EntityKind },
    /// Dragging selected entities by a world-space delta.
    Moving {
        grab_world: Point,
        /// per-entity anchor at grab time
        origins: Vec<(EntityId, Point)>,
    },
    /// Rubber-band marquee in world coordinates.
    Marquee { start: Point, current: Point },
    /// Resizing entity `id`: the fixed (opposite) corner in world coords.
    Resizing { id: EntityId, fixed: Point },
    /// Rotating entity `id` about `center`; angle at grab + rotation at grab.
    Rotating { id: EntityId, center: Point, start_angle: f32, rotation0: f32 },
    /// Freehand ink capture.
    Inking { last: Point },
}

/// Per-scripted-entity script runtime state.
pub struct ScriptState {
    pub engine: Option<ScriptEngine>,
    pub engine_error: Option<ScriptError>,
    pub source_used: String,
    pub draw_list: DrawList,
    pub error: Option<String>,
    pub ran_create: bool,
}

impl ScriptState {
    fn new() -> Self {
        let (engine, engine_error) = match ScriptEngine::new() {
            Ok(e) => (Some(e), None),
            Err(e) => (None, Some(e)),
        };
        Self {
            engine,
            engine_error,
            source_used: String::new(),
            draw_list: DrawList::default(),
            error: None,
            ran_create: false,
        }
    }
}

#[derive(Clone, Debug)]
pub struct DocSnapshot {
    pub entities: Vec<Entity>,
    pub next_id: EntityId,
}

pub struct Editor {
    pub doc: Document,
    pub tool: Tool,
    pub drag: Drag,
    pub selected: Option<EntityId>, // primary (last picked)
    /// All selected entities (marquee multi-select).
    pub selection: Vec<EntityId>,
    /// Undo/redo stacks of document snapshots.
    pub undo_stack: Vec<DocSnapshot>,
    pub redo_stack: Vec<DocSnapshot>,
    /// Internal clipboard for copy/paste.
    pub paste_clip: Vec<Entity>,
    /// Grid snapping enabled.
    pub snapping: bool,
    /// Canvas element bounds in window coordinates, captured at prepaint.
    pub canvas_bounds: gpui::Bounds<gpui::Pixels>,
    pub path: String,
    pub status: String,
    pub engines: HashMap<EntityId, ScriptState>,
    /// Live text-content editor bound to the selected Text entity (if any).
    pub text_content_editor: Option<UiEntity<TextEditor>>,
    /// Script source editor bound to the selected Scripted entity.
    pub script_editor: Option<UiEntity<TextEditor>>,
    /// Editor entity for the .fcx path field.
    pub path_editor: Option<UiEntity<TextEditor>>,
    /// Inspector style fields (fill hex, stroke hex, stroke width).
    pub fill_field: Option<UiEntity<TextEditor>>,
    pub stroke_field: Option<UiEntity<TextEditor>>,
    pub width_field: Option<UiEntity<TextEditor>>,
    /// Inspector font fields (text entities).
    pub font_size_field: Option<UiEntity<TextEditor>>,
    pub font_family_field: Option<UiEntity<TextEditor>>,
    pub font_weight_field: Option<UiEntity<TextEditor>>,
    /// Whether the edit sync already applied the editor content this frame.
    pub script_dirty: bool,
    /// Current mouse position in world coordinates (for draft previews).
    pub mouse_world: Point,
}

impl Editor {
    #[allow(dead_code)] // API surface for later milestones
    pub fn new() -> Self {
        let mut doc = Document::new();
        doc.camera = Camera::new();
        Self {
            doc,
            tool: Tool::Select,
            drag: Drag::None,
            selected: None,
            canvas_bounds: gpui::Bounds::default(),
            path: String::from("untitled.fcx"),
            status: String::from("Ready — pick a tool and drag on the canvas"),
            engines: HashMap::new(),
            text_content_editor: None,
            script_editor: None,
            path_editor: None,
            fill_field: None,
            stroke_field: None,
            width_field: None,
            font_size_field: None,
            font_family_field: None,
            font_weight_field: None,
            script_dirty: false,
            selection: Vec::new(),
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            paste_clip: Vec::new(),
            snapping: true,
            mouse_world: Point::new(0.0, 0.0),
        }
    }

    #[allow(dead_code)]
    pub fn camera(&self) -> &Camera {
        &self.doc.camera
    }

    /// Window position (canvas-local) → world point.
    pub fn screen_to_world(&self, canvas_local: gpui::Point<gpui::Pixels>) -> Point {
        self.doc
            .camera
            .screen_to_world(Point::new(
                canvas_local.x.to_f64() as f32,
                canvas_local.y.to_f64() as f32,
            ))
    }

    #[allow(dead_code)]
    pub fn world_to_canvas_local(&self, p: Point) -> gpui::Point<gpui::Pixels> {
        let s = self.doc.camera.world_to_screen(p);
        gpui::point(gpui::px(s.x), gpui::px(s.y))
    }

    /// Zoom keeping the world point under `canvas_local` fixed.
    pub fn zoom_at(&mut self, canvas_local: gpui::Point<gpui::Pixels>, factor: f32) {
        let cx = canvas_local.x.to_f64() as f32;
        let cy = canvas_local.y.to_f64() as f32;
        let world = self.doc.camera.screen_to_world(Point::new(cx, cy));
        let new_zoom = (self.doc.camera.zoom * factor).clamp(0.05, 32.0);
        self.doc.camera.zoom = new_zoom;
        self.doc.camera.pan_x = cx / new_zoom - world.x;
        self.doc.camera.pan_y = cy / new_zoom - world.y;
    }

    pub fn pan_by(&mut self, dx: f32, dy: f32) {
        self.doc.camera.pan_x += dx;
        self.doc.camera.pan_y += dy;
    }

    pub fn set_tool(&mut self, tool: Tool) {
        self.tool = tool;
        self.drag = Drag::None;
        self.status = format!("Tool: {}", tool.label());
    }

    pub fn delete_selected(&mut self) {
        let ids = self.selection.clone();
        if ids.is_empty() {
            self.status = "Nothing selected".into();
            return;
        }
        self.push_undo();
        let count = ids.len();
        for id in ids {
            self.doc.remove(id);
            self.engines.remove(&id);
        }
        self.selected = None;
        self.selection.clear();
        self.status = format!("Deleted {} entities", count);
        self.sync_editors_now();
    }

    /// Bring primary selection forward/backward in z-order.
    pub fn reorder_selected(&mut self, up: bool) {
        self.push_undo();
        if let Some(id) = self.selected {
            if let Some(pos) = self.doc.entities.iter().position(|e| e.id == id) {
                let desired = if up { pos + 1 } else { pos.saturating_sub(1) };
                if pos < self.doc.entities.len() && desired < self.doc.entities.len() {
                    let e = self.doc.entities.remove(pos);
                    self.doc
                        .entities
                        .insert(desired.min(self.doc.entities.len()), e);
                }
            }
        }
    }

    pub fn save(&mut self) {
        match save_document(&self.doc, std::path::Path::new(&self.path)) {
            Ok(()) => self.status = format!("Saved {}", self.path),
            Err(e) => self.status = format!("Save failed: {e}"),
        }
    }

    pub fn open(&mut self) {
        match load_document(std::path::Path::new(&self.path)) {
            Ok(doc) => {
                self.engines.clear();
                for e in &doc.entities {
                    if e.kind == EntityKind::Scripted {
                        self.ensure_engine(e);
                    }
                }
                self.doc = doc;
                self.selected = None;
                self.selection.clear();
                self.sync_editors_now();
                self.status = format!("Opened {}", self.path);
            }
            Err(e) => self.status = format!("Open failed: {e}"),
        }
    }

    /// Style used when creating new entities.
    #[allow(dead_code)]
    fn new_style(&self) -> Style {
        Style::default()
    }

    #[allow(dead_code)]
    pub fn add_entity(&mut self, mut e: Entity) -> EntityId {
        e.style = self.new_style();
        let id = self.doc.add(e);
        self.selected = Some(id);
        self.after_add_entity(id);
        id
    }

    fn after_add_entity(&mut self, id: EntityId) {
        let Some(ent) = self.doc.get(id).cloned() else {
            return;
        };
        self.selected = Some(id);
        self.selection = vec![id];
        if ent.kind == EntityKind::Scripted {
            self.ensure_engine(&ent);
            self.run_script_hooks_for(id, Hook::Create);
        }
        self.sync_editors_now();
    }

    pub fn ensure_engine(&mut self, entity: &Entity) {
        let state = self
            .engines
            .entry(entity.id)
            .or_insert_with(ScriptState::new);
        if state.source_used
            != entity
                .script
                .as_ref()
                .map(|s| s.source.clone())
                .unwrap_or_default()
        {
            state.ran_create = false;
            let source = entity
                .script
                .as_ref()
                .map(|s| s.source.clone())
                .unwrap_or_default();
            match state.engine.as_mut().map(|e| e.eval_class(&source)) {
                // None when the engine failed to boot
                None => {
                    state.error = Some(format!(
                        "script engine failed to start: {}",
                        state
                            .engine_error
                            .as_ref()
                            .map(|e| e.0.clone())
                            .unwrap_or_default()
                    ));
                    state.source_used = source;
                }
                Some(Ok(())) => {
                    state.error = None;
                    state.source_used = source;
                }
                Some(Err(e)) => {
                    state.error = Some(format!("class init: {e}"));
                    state.source_used = source;
                }
            }
        }
    }

    /// Run onCreate or onUpdate for a scripted entity and cache its DrawList.
    pub fn run_script_hooks_for(&mut self, id: EntityId, hook: Hook) {
        let Some(entity) = self.doc.get(id).cloned() else {
            return;
        };
        if entity.kind != EntityKind::Scripted {
            return;
        }
        self.ensure_engine(&entity);
        let Some(state) = self.engines.get_mut(&id) else {
            return;
        };
        let Some(engine) = state.engine.take() else {
            return;
        };
        let args = HookArgs {
            width: entity.size.width as f64,
            height: entity.size.height as f64,
            data: entity.data.clone(),
            init_args: serde_json::Value::Null,
            entity_meta: serde_json::json!({
                "id": entity.id,
                "anchor": {"x": entity.anchor.x, "y": entity.anchor.y},
            }),
        };
        let run_result = engine.run_hook(hook, &args);
        state.engine.replace(engine);
        let hook_name = match hook {
            Hook::Create => {
                state.ran_create = true;
                "onCreate"
            }
            Hook::Update => "onUpdate",
        };
        match run_result {
            Ok(list) => {
                state.error = None;
                state.draw_list = list;
            }
            Err(e) => {
                state.error = Some(format!("{}: {e}", hook_name));
            }
        }
    }

    /// Update-hook for each scripted entity whose instance data changed.
    pub fn update_scripted(&mut self, id: EntityId) {
        self.run_script_hooks_for(id, Hook::Update);
    }

    /// Create the default demo script entity.
    pub fn demo_script_source() -> String {
        r##"// Scripted object class. Body runs once at class init.
let base = { fill: "#ff7700cc", stroke: "#202020" };
function onCreate(args) {
    args.canvas.rect(8, 8, args.width - 16, args.height - 16,
        { fill: base.fill, stroke: base.stroke, strokeWidth: 2, radius: 8 });
    args.canvas.text(12, 26, "scripted!", { size: 15, color: "#ffffff" });
    args.canvas.circle(args.width / 2, (args.height * 2) / 3, 14,
        { stroke: "#ffffff", strokeWidth: 2 });
}
function onUpdate(args) {
    args.canvas.rect(8, 8, args.width - 16, args.height - 16,
        { fill: base.fill, stroke: base.stroke, strokeWidth: 2, radius: 8 });
    args.canvas.text(12, 26, "updated: " + Math.round(args.width) + "×" + Math.round(args.height),
        { size: 14, color: "#ffffff" });
}
"##
        .to_string()
    }

    pub fn add_demo_scripted(&mut self, anchor: Point) {
        let mut e = Entity::new(
            self.doc.allocate_id(),
            EntityKind::Scripted,
            anchor,
            Size::new(220.0, 100.0),
        );
        e.script = Some(ScriptData {
            class_name: "Demo".into(),
            source: Self::demo_script_source(),
        });
        let id = self.doc.add(e);
        self.after_add_entity(id);
    }

    /// Create a Text entity at a world anchor.
    pub fn add_text_entity(&mut self, anchor: Point) {
        self.push_undo();
        let mut e = Entity::new(
            0,
            EntityKind::Text,
            anchor,
            Size::new(240.0, 44.0),
        );
        e.text = Some(TextData {
            content: String::from("Text"),
            wrap_width: 240.0,
        });
        let id = self.doc.add(e);
        self.after_add_entity(id);
    }

    /// Commit a drafting drag into an entity (Rect / Ellipse / Line / Ink).
    pub fn commit_draft(&mut self, kind: EntityKind, start: Point, end: Point) {
        self.push_undo();
        let start = Point::new(self.snap(start.x), self.snap(start.y));
        let end = Point::new(self.snap(end.x), self.snap(end.y));
        match kind {
            EntityKind::Line | EntityKind::Ink => {
                // to be filled by the specific flows in the canvas handlers
                let mut e = Entity::new(
                    self.doc.allocate_id(),
                    kind,
                    Point::new(0.0, 0.0),
                    Size::new(0.0, 0.0),
                );
                e.data = serde_json::json!([[start.x, start.y], [end.x, end.y]]);
                let id = self.doc.add(e);
                self.after_add_entity(id);
            }
            _ => {
                let rect = Rect::from_corners(start, end);
                if rect.size.width < 2.0 && rect.size.height < 2.0 {
                    return;
                }
                let e = Entity::new(0, kind, rect.origin, rect.size);
                let id = self.doc.add(e);
                self.after_add_entity(id);
            }
        }
    }

    pub fn append_ink_point(&mut self, id: EntityId, p: Point) {
        if let Some(e) = self.doc.get_mut(id) {
            match e.data.as_array_mut() {
                Some(arr) => arr.push(serde_json::json!([p.x, p.y])),
                None => e.data = serde_json::json!([[p.x, p.y]]),
            }
        }
    }

    /// Snapshot the current document contents for undo.
    pub fn push_undo(&mut self) {
        self.undo_stack.push(DocSnapshot {
            entities: self.doc.entities.clone(),
            next_id: self.doc.next_id,
        });
        self.redo_stack.clear();
    }

    pub fn undo(&mut self) {
        let Some(snap) = self.undo_stack.pop() else {
            self.status = "Nothing to undo".into();
            return;
        };
        self.redo_stack.push(DocSnapshot {
            entities: self.doc.entities.clone(),
            next_id: self.doc.next_id,
        });
        self.doc.entities = snap.entities;
        self.doc.next_id = snap.next_id;
        let live: Vec<EntityId> = self.doc.entities.iter().map(|e| e.id).collect();
        self.engines.retain(|id, _| live.contains(id));
        self.selected = self
            .selection
            .last()
            .copied()
            .filter(|id| live.contains(id));
        self.selection.retain(|id| live.contains(id));
        self.status = "Undo".into();
        self.sync_editors_now();
    }

    pub fn redo(&mut self) {
        let Some(snap) = self.redo_stack.pop() else {
            self.status = "Nothing to redo".into();
            return;
        };
        self.undo_stack.push(DocSnapshot {
            entities: self.doc.entities.clone(),
            next_id: self.doc.next_id,
        });
        self.doc.entities = snap.entities;
        self.doc.next_id = snap.next_id;
        let live: Vec<EntityId> = self.doc.entities.iter().map(|e| e.id).collect();
        self.engines.retain(|id, _| live.contains(id));
        self.selected = self
            .selection
            .last()
            .copied()
            .filter(|id| live.contains(id));
        self.selection.retain(|id| live.contains(id));
        self.status = "Redo".into();
        self.sync_editors_now();
    }

    pub(crate) fn snap(&self, x: f32) -> f32 {
        if self.snapping {
            (x / 10.0).round() * 10.0
        } else {
            x
        }
    }

    /// Copy current selection into the internal clipboard.
    pub fn copy_selected(&mut self) {
        self.paste_clip = self
            .selection
            .iter()
            .filter_map(|id| self.doc.get(*id).cloned())
            .collect();
        if self.paste_clip.is_empty() {
            self.status = "Nothing to copy".into();
        } else {
            self.status = format!("Copied {} entities", self.paste_clip.len());
        }
        self.sync_editors_now();
    }

    /// Paste clipboard entities offset by (+40, +40) repeatedly.
    pub fn paste(&mut self) {
        if self.paste_clip.is_empty() {
            self.status = "Clipboard is empty".into();
            return;
        }
        self.push_undo();
        let mut pasted = Vec::new();
        for e in self.paste_clip.clone() {
            let mut e = e;
            e.anchor = Point::new(e.anchor.x + 40.0, e.anchor.y + 40.0);
            let id = self.doc.add(e);
            pasted.push(id);
        }
        if let Some(e) = &mut self.paste_clip.first_mut() {
            // net offset accumulates on repeated pastes
            let _ = e;
        }
        // offset the clipboard so next paste lands further
        for e in self.paste_clip.iter_mut() {
            e.anchor = Point::new(e.anchor.x + 40.0, e.anchor.y + 40.0);
        }
        let primary = pasted.last().copied();
        self.selection = pasted;
        self.selected = primary;
        for id in self.selection.clone() {
            let ent = self.doc.get(id).cloned();
            if let Some(e) = ent {
                if e.kind == EntityKind::Scripted {
                    self.ensure_engine(&e);
                    self.run_script_hooks_for(id, Hook::Create);
                }
            }
        }
        self.sync_editors_now();
        self.status = format!("Pasted {} entities", self.selection.len());
    }

    /// Se the marquee selection: every entity whose bounds intersects rect.
    pub fn select_marquee(&mut self, rect: Rect) {
        let ids = self
            .doc
            .entities
            .iter()
            .filter(|e| e.bounds().intersects(&rect))
            .map(|e| e.id)
            .collect::<Vec<_>>();
        self.selection = ids;
        self.selected = self.selection.last().copied();
        self.sync_editors_now();
    }

    /// Current entity data for the selected entity (for inspector edit).
    pub fn sync_editors_now(&mut self) {
        self.script_dirty = true;
    }
}

impl Default for Editor {
    fn default() -> Self {
        Self::new()
    }
}
