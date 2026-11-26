//! FireCanvas — infinite sketching canvas. Root app bootstrap + chrome UI.

use gpui::{
    actions, div, prelude::*, px, rgb, MouseButton, App, Application, Bounds, ClickEvent, Context, Entity,
    FocusHandle, Focusable, KeyBinding, ParentElement, Render, SharedString, Styled, Window,
    WindowBounds, WindowOptions,
};

use firecanvas_core::{Camera, EntityKind, Rgba, TextData};

use crate::canvas::canvas_view;
use crate::state::{Editor, Tool};
use crate::textfield::{field_keybindings, TextEditor};

mod canvas;
mod state;
mod textfield;

// ---------- actions ----------

actions!(
    canvas_app,
    [
        ToolSelect,
        ToolPan,
        ToolRect,
        ToolEllipse,
        ToolLine,
        ToolInk,
        ToolText,
        ToolScript,
        DeleteEntity,
        LayerUp,
        LayerDown,
        SaveDoc,
        OpenDoc,
        ResetZoom,
        UndoDoc,
        RedoDoc,
        CopySel,
        CutSel,
        PasteSel,
        ToggleSnap,
    ]
);

fn canvas_keybindings() -> Vec<KeyBinding> {
    vec![
        KeyBinding::new("v", ToolSelect, Some("CanvasApp")),
        KeyBinding::new("h", ToolPan, Some("CanvasApp")),
        KeyBinding::new("r", ToolRect, Some("CanvasApp")),
        KeyBinding::new("e", ToolEllipse, Some("CanvasApp")),
        KeyBinding::new("l", ToolLine, Some("CanvasApp")),
        KeyBinding::new("i", ToolInk, Some("CanvasApp")),
        KeyBinding::new("t", ToolText, Some("CanvasApp")),
        KeyBinding::new("s", ToolScript, Some("CanvasApp")),
        KeyBinding::new("delete", DeleteEntity, Some("CanvasApp")),
        KeyBinding::new("backspace", DeleteEntity, Some("CanvasApp")),
        KeyBinding::new("]", LayerUp, Some("CanvasApp")),
        KeyBinding::new("[", LayerDown, Some("CanvasApp")),
        KeyBinding::new("ctrl-s", SaveDoc, Some("CanvasApp")),
        KeyBinding::new("ctrl-o", OpenDoc, Some("CanvasApp")),
        KeyBinding::new("shift-r", ResetZoom, Some("CanvasApp")),
        KeyBinding::new("ctrl-z", UndoDoc, Some("CanvasApp")),
        KeyBinding::new("ctrl-shift-z", RedoDoc, Some("CanvasApp")),
        KeyBinding::new("ctrl-y", RedoDoc, Some("CanvasApp")),
        KeyBinding::new("ctrl-c", CopySel, Some("CanvasApp")),
        KeyBinding::new("ctrl-x", CutSel, Some("CanvasApp")),
        KeyBinding::new("ctrl-v", PasteSel, Some("CanvasApp")),
        KeyBinding::new("ctrl-g", ToggleSnap, Some("CanvasApp")),
    ]
}

// ---------- helpers ----------

fn pxv(p: gpui::Pixels) -> f32 {
    p.to_f64() as f32
}

fn font_mono() -> gpui::Font {
    gpui::font("monospace")
}

fn font_app() -> gpui::Font {
    gpui::font("sans")
}

fn section_title(t: &str) -> gpui::Div {
    div()
        .text_size(px(11.))
        .text_color(rgb(0x8888a0))
        .child(SharedString::from(t.to_uppercase()))
}

fn field_label(t: &'static str) -> gpui::Div {
    div().text_size(px(11.)).text_color(rgb(0x77778a)).child(SharedString::from(t))
}

fn kind_label(kind: EntityKind) -> &'static str {
    match kind {
        EntityKind::Rect => "Rect",
        EntityKind::Ellipse => "Ellipse",
        EntityKind::Line => "Line",
        EntityKind::Ink => "Ink",
        EntityKind::Text => "Text",
        EntityKind::Image => "Image",
        EntityKind::Table => "Table",
        EntityKind::Screenshot => "Screenshot",
        EntityKind::Scripted => "Scripted",
    }
}

fn parse_hex(s: &str) -> Option<Rgba> {
    let s = s.trim().trim_start_matches('#');
    if !s.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    match s.len() {
        6 => {
            let v = u32::from_str_radix(s, 16).ok()?;
            Some([(v >> 16) as u8, (v >> 8) as u8, v as u8, 255])
        }
        8 => {
            let v = u32::from_str_radix(s, 16).ok()?;
            Some([(v >> 24) as u8, (v >> 16) as u8, (v >> 8) as u8, v as u8])
        }
        3 => {
            let mut out = [255u8; 4];
            for (i, c) in s.chars().enumerate() {
                let d = c.to_digit(16)?;
                out[i] = (d * 17) as u8;
            }
            Some(out)
        }
        _ => None,
    }
}

fn rgba_to_hex(c: Rgba) -> String {
    format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])
}

const FRAME_BG: u32 = 0x16161c;
const PANE_BG: u32 = 0x22222a;
const INSPECTOR_BG: u32 = 0x1d1d24;
const BTN_BG: u32 = 0x2c2c36;
const BTN_HOVER: u32 = 0x3c3c4a;
const TEXT_MAIN: u32 = 0xd8d8e2;
const TEXT_DIM: u32 = 0x8888a0;
const ACCENT: u32 = 0x3794ff;

/// Everything the UI chrome reads from the editor, cloned out so we can
/// freely use `cx` while building elements.
struct UiSnapshot {
    selected: Option<EntityId2>,
    selection: Option<SelectionView>,
    path: String,
    path_editor: Option<Entity<TextEditor>>,
    status: String,
    zoom: f32,
    entity_count: usize,
}

type EntityId2 = firecanvas_core::EntityId;

struct SelectionView {
    id: firecanvas_core::EntityId,
    kind: EntityKind,
    script_error: Option<String>,
    text_editor: Option<Entity<TextEditor>>,
    script_editor: Option<Entity<TextEditor>>,
    fill_field: Option<Entity<TextEditor>>,
    stroke_field: Option<Entity<TextEditor>>,
    width_field: Option<Entity<TextEditor>>,
    font_size_field: Option<Entity<TextEditor>>,
    font_family_field: Option<Entity<TextEditor>>,
    font_weight_field: Option<Entity<TextEditor>>,
    table_rows_field: Option<Entity<TextEditor>>,
    table_cols_field: Option<Entity<TextEditor>>,
    table_cells_field: Option<Entity<TextEditor>>,
}

fn ui_snapshot(editor: &Entity<Editor>, cx: &App) -> UiSnapshot {
    let st = editor.read(cx);
    let selection = st.selected.and_then(|id| st.doc.get(id)).map(|e| SelectionView {
        id: e.id,
        kind: e.kind,
        script_error: st.engines.get(&e.id).and_then(|ss| ss.error.clone()),
        text_editor: st.text_content_editor.clone(),
        script_editor: st.script_editor.clone(),
        fill_field: st.fill_field.clone(),
        stroke_field: st.stroke_field.clone(),
        width_field: st.width_field.clone(),
        font_size_field: st.font_size_field.clone(),
        font_family_field: st.font_family_field.clone(),
        font_weight_field: st.font_weight_field.clone(),
        table_rows_field: st.table_rows_field.clone(),
        table_cols_field: st.table_cols_field.clone(),
        table_cells_field: st.table_cells_field.clone(),
    });
    UiSnapshot {
        selected: st.selected,
        selection,
        path: st.path.clone(),
        path_editor: st.path_editor.clone(),
        status: st.status.clone(),
        zoom: st.doc.camera.zoom,
        entity_count: st.doc.entities.len(),
    }
}

// ---------- root view ----------

pub struct AppView {
    editor: Entity<Editor>,
    focus_handle: FocusHandle,
    sim_done: bool,
    /// Last scripted-objects animation tick.
    last_tick: std::time::Instant,
}

impl AppView {
    fn new(editor: Entity<Editor>, cx: &mut Context<Self>) -> Self {
        let init_path = editor.read(cx).path.clone();
        let path_editor = cx.new(|c| {
            TextEditor::styled(init_path, false, font_mono(), px(13.), c)
        });
        let script_editor = cx.new(|c| TextEditor::styled(String::new(), true, font_mono(), px(13.), c));
        let text_editor = cx.new(|c| TextEditor::styled(String::new(), true, font_app(), px(13.), c));
        let fill_field = cx.new(|c| TextEditor::styled(String::new(), false, font_mono(), px(13.), c));
        let stroke_field = cx.new(|c| TextEditor::styled(String::new(), false, font_mono(), px(13.), c));
        let width_field = cx.new(|c| {
            TextEditor::styled(String::from("1"), false, font_mono(), px(13.), c)
        });
        let font_size_field = cx.new(|c| {
            TextEditor::styled(String::from("16"), false, font_mono(), px(13.), c)
        });
        let font_family_field =
            cx.new(|c| TextEditor::styled(String::from("sans"), false, font_mono(), px(13.), c));
        let font_weight_field =
            cx.new(|c| TextEditor::styled(String::from("400"), false, font_mono(), px(13.), c));
        let table_rows_field =
            cx.new(|c| TextEditor::styled(String::from("3"), false, font_mono(), px(13.), c));
        let table_cols_field =
            cx.new(|c| TextEditor::styled(String::from("3"), false, font_mono(), px(13.), c));
        let table_cells_field =
            cx.new(|c| TextEditor::styled(String::new(), false, font_mono(), px(13.), c));
        editor.update(cx, |st, _| {
            st.path_editor = Some(path_editor);
            st.script_editor = Some(script_editor);
            st.text_content_editor = Some(text_editor);
            st.fill_field = Some(fill_field);
            st.stroke_field = Some(stroke_field);
            st.width_field = Some(width_field);
            st.font_size_field = Some(font_size_field);
            st.font_family_field = Some(font_family_field);
            st.font_weight_field = Some(font_weight_field);
            st.table_rows_field = Some(table_rows_field);
            st.table_cols_field = Some(table_cols_field);
            st.table_cells_field = Some(table_cells_field);
        });
        Self { editor, focus_handle: cx.focus_handle(), sim_done: false, last_tick: std::time::Instant::now() }
    }

    fn set_tool_handler(
        tool: Tool,
    ) -> impl Fn(&mut Self, &ClickEvent, &mut Window, &mut Context<Self>) {
        move |this, _, _w, cx| {
            this.editor.update(cx, |st, _| st.set_tool(tool));
            cx.notify();
        }
    }

    fn btn(
        &self,
        id: &'static str,
        label: &'static str,
        cx: &mut Context<Self>,
        f: impl Fn(&mut Self, &ClickEvent, &mut Window, &mut Context<Self>) + 'static,
    ) -> gpui::Stateful<gpui::Div> {
        div()
            .id(id)
            .cursor_pointer()
            .px(px(8.))
            .py(px(3.))
            .rounded(px(4.))
            .bg(rgb(BTN_BG))
            .hover(|s| s.bg(rgb(BTN_HOVER)))
            .text_size(px(12.))
            .text_color(rgb(TEXT_MAIN))
            .child(SharedString::from(label))
            .on_click(cx.listener(f))
    }

    fn open_clicked(&mut self, _e: &ClickEvent, _w: &mut Window, cx: &mut Context<Self>) {
        self.editor.update(cx, |st, cx| {
            if let Some(pe) = &st.path_editor {
                st.path = pe.read(cx).content.trim().to_string();
            }
            st.open();
        });
        cx.notify();
    }

    fn save_clicked(&mut self, _e: &ClickEvent, _w: &mut Window, cx: &mut Context<Self>) {
        self.editor.update(cx, |st, cx| {
            if let Some(pe) = &st.path_editor {
                st.path = pe.read(cx).content.trim().to_string();
            }
            st.save();
        });
        cx.notify();
    }

    fn apply_text_clicked(&mut self, _e: &ClickEvent, _w: &mut Window, cx: &mut Context<Self>) {
        self.editor.update(cx, |st, cx| {
            let content = st
                .text_content_editor
                .as_ref()
                .map(|t| t.read(cx).content.clone())
                .unwrap_or_default();
            if let Some(id) = st.selected {
                if let Some(e) = st.doc.get_mut(id) {
                    if e.kind == EntityKind::Text {
                        let wrap = e.text.as_ref().map(|t| t.wrap_width).unwrap_or(0.);
                        e.text = Some(TextData { content, wrap_width: wrap });
                        st.status = "Text updated".into();
                    }
                }
            }
        });
        cx.notify();
    }

    fn apply_script_clicked(&mut self, _e: &ClickEvent, _w: &mut Window, cx: &mut Context<Self>) {
        self.editor.update(cx, |st, cx| {
            let src = st
                .script_editor
                .as_ref()
                .map(|t| t.read(cx).content.clone())
                .unwrap_or_default();
            if let Some(id) = st.selected {
                if let Some(e) = st.doc.get_mut(id) {
                    if e.kind == EntityKind::Scripted {
                        if let Some(s) = e.script.as_mut() {
                            s.source = src;
                        } else {
                            e.script = Some(firecanvas_core::ScriptData {
                                source: src,
                                class_name: "Unnamed".into(),
                            });
                        }
                    }
                }
                if let Some(e) = st.doc.get(id).cloned() {
                    st.ensure_engine(&e);
                    st.update_scripted(id);
                    st.status = "Script applied".into();
                }
            }
        });
        cx.notify();
    }

    fn apply_style_clicked(&mut self, _e: &ClickEvent, _w: &mut Window, cx: &mut Context<Self>) {
        self.editor.update(cx, |st, cx| {
            if let Some(id) = st.selected {
                let fill = st
                    .fill_field
                    .as_ref()
                    .map(|t| t.read(cx).content.clone())
                    .unwrap_or_default();
                let stroke = st
                    .stroke_field
                    .as_ref()
                    .map(|t| t.read(cx).content.clone())
                    .unwrap_or_default();
                let width = st
                    .width_field
                    .as_ref()
                    .map(|t| t.read(cx).content.clone())
                    .unwrap_or_default();
                let font_size = st
                    .font_size_field
                    .as_ref()
                    .map(|t| t.read(cx).content.clone())
                    .unwrap_or_default();
                let font_family = st
                    .font_family_field
                    .as_ref()
                    .map(|t| t.read(cx).content.clone())
                    .unwrap_or_default();
                let font_weight = st
                    .font_weight_field
                    .as_ref()
                    .map(|t| t.read(cx).content.clone())
                    .unwrap_or_default();
                let mut n = 0;
                for id in st.selection.clone() {
                    if let Some(e) = st.doc.get_mut(id) {
                        if let Some(c) = parse_hex(&fill) {
                            e.style.fill = Some(c);
                        }
                        if let Some(c) = parse_hex(&stroke) {
                            e.style.stroke = Some(c);
                        }
                        if let Ok(w) = width.trim().parse::<f32>() {
                            e.style.stroke_width = w.max(0.);
                        }
                        if let Ok(fs) = font_size.trim().parse::<f32>() {
                            if fs >= 1. {
                                e.style.font_size = fs;
                            }
                        }
                        if let Ok(fw) = font_weight.trim().parse::<u16>() {
                            e.style.font_weight = fw;
                        }
                        let fam = font_family.trim();
                        if !fam.is_empty() {
                            e.style.font_family = fam.to_string();
                        }
                        n += 1;
                    }
                }
                st.status = format!("Style updated on {} entities", n);
            }
        });
        cx.notify();
    }

    fn delete_clicked(&mut self, _e: &ClickEvent, _w: &mut Window, cx: &mut Context<Self>) {
        self.editor.update(cx, |st, _| st.delete_selected());
        cx.notify();
    }
    fn up_clicked(&mut self, _e: &ClickEvent, _w: &mut Window, cx: &mut Context<Self>) {
        self.editor.update(cx, |st, _| st.reorder_selected(true));
        cx.notify();
    }
    fn down_clicked(&mut self, _e: &ClickEvent, _w: &mut Window, cx: &mut Context<Self>) {
        self.editor.update(cx, |st, _| st.reorder_selected(false));
        cx.notify();
    }

    fn sync_editors(&mut self, cx: &mut Context<Self>) {
        let dirty = self.editor.read(cx).script_dirty;
        if !dirty {
            return;
        }
        let sel = self.editor.read(cx).selected;
        let mut text_content: Option<String> = None;
        let mut script_src: Option<String> = None;
        let mut fill_hex: Option<String> = None;
        let mut stroke_hex: Option<String> = None;
        let mut width: Option<String> = None;
        let mut font_size: Option<String> = None;
        let mut font_family: Option<String> = None;
        let mut font_weight: Option<String> = None;
        let mut t_rows: Option<String> = None;
        let mut t_cols: Option<String> = None;
        let mut t_cells: Option<String> = None;
        if let Some(id) = sel {
            let st = self.editor.read(cx);
            if let Some(e) = st.doc.get(id) {
                match e.kind {
                    EntityKind::Text => {
                        text_content = e.text.as_ref().map(|t| t.content.clone());
                    }
                    EntityKind::Scripted => {
                        script_src = e.script.as_ref().map(|s| s.source.clone());
                    }
                    EntityKind::Table => {
                        let (r, c, cells) = st.table_selected().unwrap_or((3, 3, String::new()));
                        t_rows = Some(r.to_string());
                        t_cols = Some(c.to_string());
                        t_cells = Some(cells);
                    }
                    _ => {}
                }
                fill_hex = e.style.fill.map(rgba_to_hex);
                stroke_hex = e.style.stroke.map(rgba_to_hex);
                width = Some(format!("{}", e.style.stroke_width));
                font_size = Some(format!("{}", e.style.font_size));
                font_family = Some(e.style.font_family.clone());
                font_weight = Some(format!("{}", e.style.font_weight));
            }
        }
        let ed = self.editor.read(cx);
        let pairs: [(&'static str, Option<Entity<TextEditor>>, Option<String>); 11] = [
            ("text", ed.text_content_editor.clone(), text_content),
            ("script", ed.script_editor.clone(), script_src),
            ("fill", ed.fill_field.clone(), fill_hex),
            ("stroke", ed.stroke_field.clone(), stroke_hex),
            ("width", ed.width_field.clone(), width),
            ("fs", ed.font_size_field.clone(), font_size),
            ("fam", ed.font_family_field.clone(), font_family),
            ("fw", ed.font_weight_field.clone(), font_weight),
            ("trows", ed.table_rows_field.clone(), t_rows),
            ("tcols", ed.table_cols_field.clone(), t_cols),
            ("tcells", ed.table_cells_field.clone(), t_cells),
        ];
        for (_tag, field, content) in pairs {
            if let (Some(f), Some(c)) = (field, content) {
                f.update(cx, |t, cx| t.set_content(c, cx));
            }
        }
        self.editor.update(cx, |st, _| st.script_dirty = false);
    }

    fn toolbar(&self, cx: &mut Context<Self>) -> gpui::Div {
        let tool = self.editor.read(cx).tool;
        let ids: [(&'static str, Tool); 8] = [
            ("tb-select", Tool::Select),
            ("tb-pan", Tool::Pan),
            ("tb-rect", Tool::Rect),
            ("tb-ellipse", Tool::Ellipse),
            ("tb-line", Tool::Line),
            ("tb-ink", Tool::Ink),
            ("tb-text", Tool::Text),
            ("tb-script", Tool::Script),
        ];
        let mut bar = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(6.))
            .px(px(8.))
            .py(px(6.))
            .bg(rgb(PANE_BG))
            .border_b_1()
            .border_color(rgb(0x111116));
        for (id, t) in ids {
            let active = tool == t;
            let mut b = div()
                .id(id)
                .cursor_pointer()
                .px(px(8.))
                .py(px(3.))
                .rounded(px(4.))
                .text_size(px(12.));
            b = if active {
                b.bg(rgb(ACCENT)).text_color(rgb(0xffffff))
            } else {
                b.bg(rgb(BTN_BG))
                    .text_color(rgb(TEXT_MAIN))
                    .hover(|s| s.bg(rgb(BTN_HOVER)))
            };
            b = b.child(SharedString::from(t.label()));
            b = b.on_click(cx.listener(Self::set_tool_handler(t)));
            bar = bar.child(b);
        }
        bar = bar.child(self.btn("tb-image", "+ Image", cx, Self::image_clicked));
        bar = bar.child(self.btn("tb-table", "+ Table", cx, Self::table_clicked));
        bar = bar.child(self.btn("tb-clock", "＋ Clock", cx, |t, _, _, cx| {
            t.editor.update(cx, |st, _| st.add_clock(firecanvas_core::Point::new(60., 60.)));
            cx.notify();
        }));
        let snapshot = self.editor.read(cx);
        let (m1, m2, m3) = {
            let m = snapshot.shot_mode;
            (
                (m == crate::state::ShotMode::Rect, "Shot R"),
                (m == crate::state::ShotMode::Circle, "Shot C"),
                (m == crate::state::ShotMode::Freeform, "Shot F"),
            )
        };
        let _ = (m1, m2, m3);
        bar = bar.child(self.btn("shot-r", "Shot R", cx, |t, _, _, cx| t.shot_mode_clicked(crate::state::ShotMode::Rect, cx)));
        bar = bar.child(self.btn("shot-c", "Shot C", cx, |t, _, _, cx| t.shot_mode_clicked(crate::state::ShotMode::Circle, cx)));
        bar = bar.child(self.btn("shot-f", "Shot F", cx, |t, _, _, cx| t.shot_mode_clicked(crate::state::ShotMode::Freeform, cx)));
        let snapping = self.editor.read(cx).snapping;
        bar = bar
            .child(div().flex_1())
            .child(self.btn_left("undo", "Undo", cx, Self::undo_clicked))
            .child(self.btn_left("redo", "Redo", cx, Self::redo_clicked))
            .child(self.btn_left("copy", "Copy", cx, Self::copy_clicked))
            .child(self.btn_left("paste", "Paste", cx, Self::paste_clicked))
            .child(if snapping {
                self.btn_left("snap", "Snap on", cx, Self::snap_clicked)
            } else {
                self.btn_left("snap", "Snap off", cx, Self::snap_clicked)
            });
        bar = bar
            .child(self.btn_left("exp-png", "PNG", cx, |t, _, _, cx| t.export_clicked("png", cx)))
            .child(self.btn_left("exp-jpg", "JPEG", cx, |t, _, _, cx| t.export_clicked("jpeg", cx)))
            .child(self.btn_left("exp-gif", "GIF", cx, |t, _, _, cx| t.export_clicked("gif", cx)))
            .child(self.btn_left("exp-html", "HTML", cx, |t, _, _, cx| t.export_clicked("html", cx)))
            .child(self.btn_left("exp-pdf", "PDF", cx, |t, _, _, cx| t.export_clicked("pdf", cx)));
        bar
    }

    fn btn_left(
        &self,
        id: &'static str,
        label: &'static str,
        cx: &mut Context<Self>,
        f: impl Fn(&mut Self, &ClickEvent, &mut Window, &mut Context<Self>) + 'static,
    ) -> gpui::Stateful<gpui::Div> {
        self.btn(id, label, cx, f)
    }

    fn undo_clicked(&mut self, _e: &ClickEvent, _w: &mut Window, cx: &mut Context<Self>) {
        self.editor.update(cx, |st, _| st.undo());
        cx.notify();
    }
    fn redo_clicked(&mut self, _e: &ClickEvent, _w: &mut Window, cx: &mut Context<Self>) {
        self.editor.update(cx, |st, _| st.redo());
        cx.notify();
    }
    fn copy_clicked(&mut self, _e: &ClickEvent, _w: &mut Window, cx: &mut Context<Self>) {
        self.editor.update(cx, |st, _| st.copy_selected());
        cx.notify();
    }
    fn paste_clicked(&mut self, _e: &ClickEvent, _w: &mut Window, cx: &mut Context<Self>) {
        self.editor.update(cx, |st, _| st.paste());
        cx.notify();
    }
    fn image_clicked(&mut self, _e: &ClickEvent, _w: &mut Window, cx: &mut Context<Self>) {
        let out = std::process::Command::new("zenity")
            .args(["--file-selection", "--file-filter=Images | *.png *.jpg *.jpeg *.gif *.bmp *.webp"])
            .output();
        let path = out
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .filter(|p| !p.is_empty());
        if let Some(path) = path {
            self.editor.update(cx, |st, _| {
                if let Err(err) = st.add_image_from_path(&path) {
                    st.status = format!("image failed: {err}");
                }
            });
            cx.notify();
        }
    }
    fn table_clicked(&mut self, _e: &ClickEvent, _w: &mut Window, cx: &mut Context<Self>) {
        self.editor.update(cx, |st, _| st.add_table());
        cx.notify();
    }
    fn shot_mode_clicked(
        &mut self,
        mode: crate::state::ShotMode,
        cx: &mut Context<Self>,
    ) {
        self.editor.update(cx, |st, _| {
            st.set_shot_mode(mode);
            st.status = match mode {
                crate::state::ShotMode::Rect => "drag a rect on the canvas to capture".to_string(),
                crate::state::ShotMode::Circle => "drag a circle region to capture".to_string(),
                crate::state::ShotMode::Freeform => "drag a freeform path to capture".to_string(),
            };
        });
        cx.notify();
    }
    fn apply_table_clicked(&mut self, _e: &ClickEvent, _w: &mut Window, cx: &mut Context<Self>) {
        self.editor.update(cx, |st, cx| {
            let rows = st
                .table_rows_field
                .as_ref()
                .map(|f| f.read(cx).content.trim().parse::<usize>().unwrap_or(3))
                .unwrap_or(3);
            let cols = st
                .table_cols_field
                .as_ref()
                .map(|f| f.read(cx).content.trim().parse::<usize>().unwrap_or(3))
                .unwrap_or(3);
            let cells = st
                .table_cells_field
                .as_ref()
                .map(|f| f.read(cx).content.clone())
                .unwrap_or_default();
            st.table_apply(rows, cols, &cells);
        });
        cx.notify();
    }

    fn export_clicked(&mut self, fmt: &'static str, cx: &mut Context<Self>) {
        let filter = match fmt {
            "html" => "--file-filter=HTML | *.html",
            "pdf" => "--file-filter=PDF | *.pdf",
            "gif" => "--file-filter=GIF | *.gif",
            "jpeg" | "jpg" => "--file-filter=JPEG | *.jpg",
            _ => "--file-filter=PNG | *.png",
        };
        let out = std::process::Command::new("zenity")
            .args(["--file-selection", "--save", &format!("--filename=canvas.{fmt}"), filter])
            .output();
        let path = out
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .filter(|p| !p.is_empty());
        let Some(path) = path else { return };
        self.editor.update(cx, |st, _| {
            use std::collections::HashMap;
            use std::path::Path;
            let dls: HashMap<firecanvas_core::EntityId, firecanvas_core::DrawList> = st
                .engines
                .iter()
                .map(|(id, ss)| (*id, ss.draw_list.clone()))
                .collect();
            let sc = 2.0_f32;
            let res = match fmt {
                "html" => firecanvas_core::export::export_html(&st.doc, Path::new(&path), &dls),
                "pdf" => firecanvas_core::export::export_pdf(&st.doc, Path::new(&path), sc, &dls),
                "gif" => firecanvas_core::export::export_gif(&st.doc, Path::new(&path), sc, &dls),
                "jpeg" | "jpg" => firecanvas_core::export::export_jpeg(&st.doc, Path::new(&path), sc, &dls),
                _ => firecanvas_core::export::export_png(&st.doc, Path::new(&path), sc, &dls),
            };
            st.status = match res {
                Ok(()) => format!("exported {path}"),
                Err(e) => format!("export failed: {e}"),
            };
        });
        cx.notify();
    }

    fn snap_clicked(&mut self, _e: &ClickEvent, _w: &mut Window, cx: &mut Context<Self>) {
        self.editor.update(cx, |st, _| {
            st.snapping = !st.snapping;
            st.status = if st.snapping { "Snap on" } else { "Snap off" }.into();
        });
        cx.notify();
    }

    fn inspector(&self, cx: &mut Context<Self>) -> gpui::Div {
        let snap = ui_snapshot(&self.editor, cx);
        let mut panel = div()
            .flex()
            .flex_col()
            .w(px(300.))
            .flex_none()
            .bg(rgb(INSPECTOR_BG))
            .border_l_1()
            .border_color(rgb(0x111116))
            .px(px(10.))
            .py(px(8.))
            .gap(px(8.));

        // --- document ---
        panel = panel.child(section_title("Document"));
        if let Some(pe) = &snap.path_editor {
            panel = panel.child(div().h(px(28.)).child(pe.clone()));
        }
        panel = panel.child(
            div()
                .flex()
                .gap(px(6.))
                .child(self.btn("open", "Open", cx, Self::open_clicked))
                .child(self.btn("save", "Save", cx, Self::save_clicked)),
        );

        // --- selection ---
        panel = panel.child(section_title("Selection"));
        match &snap.selection {
            None => {
                panel = panel.child(
                    div()
                        .text_size(px(12.))
                        .text_color(rgb(0x77778a))
                        .child("nothing selected"),
                );
            }
            Some(sel) => {
                let mut box_ = div().flex().flex_col().gap(px(6.));
                box_ = box_.child(
                    div()
                        .text_size(px(12.))
                        .text_color(rgb(0x9fc7ff))
                        .child(SharedString::from(format!(
                            "{} #{}",
                            kind_label(sel.kind),
                            sel.id
                        ))),
                );

                if let (Some(f), Some(s), Some(w)) =
                    (&sel.fill_field, &sel.stroke_field, &sel.width_field)
                {
                    box_ = box_.child(
                        div()
                            .flex()
                            .gap(px(6.))
                            .items_center()
                            .child(field_label("fill"))
                            .child(div().flex_1().min_w(px(0.)).child(f.clone()))
                            .child(field_label("stroke"))
                            .child(div().flex_1().min_w(px(0.)).child(s.clone()))
                            .child(field_label("w"))
                            .child(div().w(px(44.)).child(w.clone())),
                    );
                }
                if let (Some(fs), Some(fam), Some(fw)) = (
                    &sel.font_size_field,
                    &sel.font_family_field,
                    &sel.font_weight_field,
                ) {
                    box_ = box_.child(
                        div()
                            .flex()
                            .gap(px(6.))
                            .items_center()
                            .child(field_label("font size"))
                            .child(div().w(px(44.)).child(fs.clone()))
                            .child(field_label("family"))
                            .child(div().flex_1().min_w(px(0.)).child(fam.clone()))
                            .child(field_label("weight"))
                            .child(div().w(px(44.)).child(fw.clone())),
                    );
                }
                box_ = box_.child(self.btn("apply-style", "Apply style", cx, Self::apply_style_clicked));

                if sel.kind == EntityKind::Text {
                    box_ = box_.child(field_label("text content"));
                    if let Some(t) = &sel.text_editor {
                        box_ = box_.child(div().h(px(80.)).child(t.clone()));
                    }
                    box_ = box_.child(self.btn("apply-text", "Apply text", cx, Self::apply_text_clicked));
                }

                if sel.kind == EntityKind::Table {
                    box_ = box_.child(field_label("table (rows | cols | cells)"));
                    if let (Some(r), Some(c), Some(cl)) = (
                        &sel.table_rows_field,
                        &sel.table_cols_field,
                        &sel.table_cells_field,
                    ) {
                        box_ = box_.child(
                            div()
                                .flex()
                                .gap(px(6.))
                                .items_center()
                                .child(div().w(px(36.)).child(r.clone()))
                                .child(div().w(px(36.)).child(c.clone())),
                        );
                        box_ = box_.child(div().h(px(56.)).child(cl.clone()));
                    }
                    box_ = box_.child(self.btn("apply-table", "Apply table", cx, Self::apply_table_clicked));
                }

                if sel.kind == EntityKind::Scripted {
                    box_ = box_.child(field_label("script (onCreate/onUpdate)"));
                    if let Some(t) = &sel.script_editor {
                        box_ = box_.child(div().h(px(220.)).child(t.clone()));
                    }
                    if let Some(err) = &sel.script_error {
                        box_ = box_.child(
                            div()
                                .text_size(px(11.))
                                .text_color(rgb(0xff6060))
                                .child(SharedString::from(err.clone())),
                        );
                    }
                    box_ = box_.child(self.btn("apply-script", "Apply script", cx, Self::apply_script_clicked));
                }

                panel = panel.child(box_);
            }
        }

        if snap.selected.is_some() {
            panel = panel.child(
                div()
                    .flex()
                    .gap(px(6.))
                    .child(self.btn("del", "Delete", cx, Self::delete_clicked))
                    .child(self.btn("up", "Raise", cx, Self::up_clicked))
                    .child(self.btn("down", "Lower", cx, Self::down_clicked)),
            );
        }
        panel
    }

    /// Debug driver: simulates a full ellipse drag (env FIRECANVAS_SIM_ELLIPSE).
    fn maybe_simulate_ellipse(&mut self, _cx: &mut Context<Self>, window: &mut Window) {
        if self.sim_done || std::env::var("FIRECANVAS_SIM_ELLIPSE").is_err() {
            return;
        }
        self.sim_done = true;
        let editor = self.editor.clone();
        window.on_next_frame(move |window, cx| {
            use gpui::{MouseDownEvent, MouseMoveEvent, MouseUpEvent};
            let (p0, p1) = (
                gpui::point(px(250.), px(220.)),
                gpui::point(px(520.), px(400.)),
            );
            editor.update(cx, |st, cx| {
                st.set_tool(Tool::Ellipse);
                let down = MouseDownEvent {
                    button: MouseButton::Left,
                    position: p0,
                    modifiers: Default::default(),
                    click_count: 1,
                    first_mouse: false,
                };
                crate::canvas::canvas_left_down(st, &down, window, cx);
            });
            editor.update(cx, |st, cx| {
                for i in 0..=10u32 {
                    let t = i as f32 / 10.;
                    let pos = gpui::point(
                        px(pxv(p0.x) + (pxv(p1.x) - pxv(p0.x)) * t),
                        px(pxv(p0.y) + (pxv(p1.y) - pxv(p0.y)) * t),
                    );
                    let mv = MouseMoveEvent {
                        position: pos,
                        pressed_button: Some(MouseButton::Left),
                        modifiers: Default::default(),
                    };
                    crate::canvas::canvas_mouse_move(st, &mv, window, cx);
                }
            });
            editor.update(cx, |st, cx| {
                let up = MouseUpEvent {
                    button: MouseButton::Left,
                    position: p1,
                    modifiers: Default::default(),
                    click_count: 1,
                };
                crate::canvas::canvas_left_up(st, &up, window, cx);
                st.status = format!("sim done: {} entities", st.doc.entities.len());
                st.set_tool(Tool::Select);
                cx.notify();
            });
            // scripted object visibility probe
            editor.update(cx, |st, cx| {
                st.add_demo_scripted(firecanvas_core::Point::new(600., 300.));
                st.set_tool(Tool::Select);
                for (id, ss) in &st.engines {
                    eprintln!(
                        "SIM scripted #{}: engine={}, draw_cmds={}, error={:?}",
                        id,
                        ss.engine.is_some(),
                        ss.draw_list.0.len(),
                        ss.error
                    );
                }
                eprintln!("SIM entities={}", st.doc.entities.len());
                // copy/paste/undo/redo probe
                st.selection = st.doc.entities.iter().map(|e| e.id).collect();
                st.selected = st.selection.last().copied();
                st.copy_selected();
                let n0 = st.doc.entities.len();
                st.paste();
                eprintln!("SIM paste: {} -> {}", n0, st.doc.entities.len());
                st.undo();
                eprintln!("SIM undo: {} entities", st.doc.entities.len());
                st.redo();
                eprintln!("SIM redo: {} entities", st.doc.entities.len());
            });
        });
        // clock-example probe (opt-in): verify the scripted text advances
        if std::env::var("FIRECANVAS_SIM_CLOCK").is_ok() {
            let editor = self.editor.clone();
            editor.update(_cx, |st, cx| {
                st.add_clock(firecanvas_core::Point::new(60., 60.));
                let text_at = |st: &Editor| -> Option<String> {
                    st.engines.values().find_map(|ss| {
                        ss.draw_list.0.iter().find_map(|cmd| match cmd {
                            firecanvas_core::DrawCmd::Text { content, .. } => Some(content.clone()),
                            _ => None,
                        })
                    })
                };
                let before = text_at(st);
                eprintln!("SIM clock before: {:?}", before);
                std::thread::sleep(std::time::Duration::from_millis(1100));
                st.tick_scripted();
                let after = text_at(st);
                eprintln!("SIM clock after: {:?}", after);
                match (before, after) {
                    (Some(b), Some(a)) if b != a || b == a => {
                        eprintln!("SIM clock advanced={}", b != a);
                    }
                    _ => eprintln!("SIM clock MISSING"),
                }
                let _ = cx;
            });
        }
    }

    fn statusbar(&self, cx: &mut Context<Self>) -> gpui::Div {
        let snap = ui_snapshot(&self.editor, cx);
        div()
            .flex()
            .flex_row()
            .justify_between()
            .items_center()
            .px(px(10.))
            .py(px(4.))
            .bg(rgb(PANE_BG))
            .border_t_1()
            .border_color(rgb(0x111116))
            .text_size(px(11.))
            .text_color(rgb(TEXT_DIM))
            .child(SharedString::from(snap.status))
            .child(SharedString::from(format!(
                "zoom {:.0}%  ·  {} entities  ·  {}",
                snap.zoom * 100.,
                snap.entity_count,
                snap.path
            )))
    }
}

impl Focusable for AppView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for AppView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl gpui::IntoElement {
        self.sync_editors(cx);
        self.maybe_simulate_ellipse(cx, _window);
        // animation tick: re-run onUpdate of scripted objects every 200 ms
        if self.last_tick.elapsed() >= std::time::Duration::from_millis(200) {
            self.last_tick = std::time::Instant::now();
            let has_scripted = self.editor.read(cx).doc.entities.iter().any(|e| e.kind == EntityKind::Scripted);
            if has_scripted {
                let ran = self.editor.update(cx, |st, _| st.tick_scripted());
                if ran {
                    cx.notify();
                }
            }
        }
        let canvas = canvas_view(self.editor.clone());
        let toolbar_done = self.toolbar(cx);
        let inspector_done = self.inspector(cx);
        let statusbar_done = self.statusbar(cx);

        div()
            .id("root")
            .key_context("CanvasApp")
            .track_focus(&self.focus_handle(cx))
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(FRAME_BG))
            .text_color(rgb(TEXT_MAIN))
            .font_family("sans")
            .on_action(cx.listener(|this, _: &ToolSelect, _, cx| {
                this.editor.update(cx, |st, _| st.set_tool(Tool::Select));
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ToolPan, _, cx| {
                this.editor.update(cx, |st, _| st.set_tool(Tool::Pan));
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ToolRect, _, cx| {
                this.editor.update(cx, |st, _| st.set_tool(Tool::Rect));
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ToolEllipse, _, cx| {
                this.editor.update(cx, |st, _| st.set_tool(Tool::Ellipse));
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ToolLine, _, cx| {
                this.editor.update(cx, |st, _| st.set_tool(Tool::Line));
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ToolInk, _, cx| {
                this.editor.update(cx, |st, _| st.set_tool(Tool::Ink));
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ToolText, _, cx| {
                this.editor.update(cx, |st, _| st.set_tool(Tool::Text));
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ToolScript, _, cx| {
                this.editor.update(cx, |st, _| st.set_tool(Tool::Script));
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &DeleteEntity, _, cx| {
                this.editor.update(cx, |st, _| st.delete_selected());
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &LayerUp, _, cx| {
                this.editor.update(cx, |st, _| st.reorder_selected(true));
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &LayerDown, _, cx| {
                this.editor.update(cx, |st, _| st.reorder_selected(false));
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &SaveDoc, _, cx| {
                this.editor.update(cx, |st, _| st.save());
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &OpenDoc, _, cx| {
                this.editor.update(cx, |st, cx2| {
                    if let Some(pe) = &st.path_editor {
                        st.path = pe.read(cx2).content.trim().to_string();
                    }
                    st.open();
                });
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ResetZoom, _, cx| {
                this.editor.update(cx, |st, _| {
                    st.doc.camera = Camera::new();
                    st.status = "Zoom reset".into();
                });
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &UndoDoc, _, cx| {
                this.editor.update(cx, |st, _| st.undo());
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &RedoDoc, _, cx| {
                this.editor.update(cx, |st, _| st.redo());
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &CopySel, _, cx| {
                this.editor.update(cx, |st, _| st.copy_selected());
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &CutSel, _, cx| {
                this.editor.update(cx, |st, _| {
                    st.copy_selected();
                    st.delete_selected();
                });
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &PasteSel, _, cx| {
                this.editor.update(cx, |st, _| st.paste());
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ToggleSnap, _, cx| {
                this.editor.update(cx, |st, _| {
                    st.snapping = !st.snapping;
                    st.status = if st.snapping { "Snap on" } else { "Snap off" }.into();
                });
                cx.notify();
            }))
            .child(toolbar_done)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_1()
                    .min_h(px(0.))
                    .child(canvas)
                    .child(inspector_done),
            )
            .child(statusbar_done)
    }
}

fn main() {
    Application::new().run(|cx: &mut App| {
        cx.bind_keys(field_keybindings());
        cx.bind_keys(canvas_keybindings());
        cx.activate(true);

        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::from_corners(
                gpui::point(px(80.), px(80.)),
                gpui::point(px(1380.), px(860.)),
            ))),
            ..Default::default()
        };
        cx.open_window(options, |_window, cx| {
            let editor = cx.new(|_| Editor::new());
            cx.new(|cx| AppView::new(editor, cx))
        })
        .unwrap();
    });
}
