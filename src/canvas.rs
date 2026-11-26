//! Canvas element: document painting + pointer interactions.
//!
//! screen(canvas-local px) = (world + pan) * zoom.

use gpui::{
    prelude::*, canvas, div, fill, point, px, App, Bounds, Corners, Edges, FontStyle,
    FontWeight, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PathBuilder, Pixels,
    Point, ScrollWheelEvent, SharedString, Styled, Window,
};
use firecanvas_core::{DrawCmd, DrawList, Document, Entity, EntityId, EntityKind, Point as WPoint, Rect, Rgba, Size, Style};

use firecanvas_core::Camera;

use crate::state::{Drag, Editor, Tool};

const GRID_STEP: f32 = 100.0;

pub fn col_from(c: Rgba) -> gpui::Hsla {
    gpui::Rgba { r: c[0] as f32 / 255., g: c[1] as f32 / 255., b: c[2] as f32 / 255., a: c[3] as f32 / 255. }.into()
}

pub fn col(u: u32) -> gpui::Hsla {
    gpui::Rgba {
        r: ((u >> 24) & 0xff) as f32 / 255.,
        g: ((u >> 16) & 0xff) as f32 / 255.,
        b: ((u >> 8) & 0xff) as f32 / 255.,
        a: (u & 0xff) as f32 / 255.,
    }.into()
}

fn pxv(p: Pixels) -> f32 {
    p.to_f64() as f32
}

fn gp_pt(p: Point<Pixels>) -> WPoint {
    WPoint::new(pxv(p.x), pxv(p.y))
}

// ---------- paint-time transform ----------

#[derive(Clone, Copy)]
struct Cam {
    zoom: f32,
    pan_x: f32,
    pan_y: f32,
    /// window position of the canvas viewport origin
    ox: f32,
    oy: f32,
}

impl Cam {
    fn new(c: &Camera, origin: Point<Pixels>) -> Self {
        Self {
            zoom: c.zoom,
            pan_x: c.pan_x,
            pan_y: c.pan_y,
            ox: pxv(origin.x),
            oy: pxv(origin.y),
        }
    }
    /// world → window coordinates inside the canvas viewport
    fn tx(&self, p: WPoint) -> Point<Pixels> {
        point(
            px(((p.x + self.pan_x) * self.zoom) + self.ox),
            px(((p.y + self.pan_y) * self.zoom) + self.oy),
        )
    }
    fn tx_rect(&self, r: Rect) -> Bounds<Pixels> {
        Bounds {
            origin: self.tx(r.origin),
            size: gpui::Size {
                width: px(r.size.width * self.zoom),
                height: px(r.size.height * self.zoom),
            },
        }
    }
}

// ---------- snapshot taken at paint time (avoids borrowing cx) ----------

struct Snapshot {
    doc: Document,
    selected: Option<EntityId>,
    selection: Vec<EntityId>,
    drag: Drag,
    mouse_world: WPoint,
    scripted: std::collections::HashMap<EntityId, (DrawList, Option<String>)>,
}

// ---------- element ----------

pub fn canvas_view(editor: gpui::Entity<Editor>) -> impl gpui::IntoElement {
    let d_down_l = editor.clone();
    let d_down_m = editor.clone();
    let d_move = editor.clone();
    let d_up_l = editor.clone();
    let d_up_m = editor.clone();
    let d_scroll = editor.clone();
    let d_pre = editor.clone();

    let surface = canvas(
        move |bounds, _window, cx| {
            d_pre.update(cx, |st, _| st.canvas_bounds = bounds);
        },
        move |bounds, _, window, cx| {
            let snap = {
                let st = editor.read(cx);
                Snapshot {
                    doc: st.doc.clone(),
                    selected: st.selected,
                    selection: st.selection.clone(),
                    drag: st.drag.clone(),
                    mouse_world: st.mouse_world,
                    scripted: st
                        .engines
                        .iter()
                        .map(|(id, ss)| (*id, (ss.draw_list.clone(), ss.error.clone())))
                        .collect(),
                }
            };
            let cam = Cam::new(&snap.doc.camera, bounds.origin);
            paint_document(bounds, &snap, cam, window, cx);
        },
    )
    .size_full()
    .flex_1()
    .overflow_hidden();

    div()
        .id("canvas-surface")
        .size_full()
        .flex_1()
        .overflow_hidden()
        .child(surface)
        .on_mouse_down(MouseButton::Left, move |e: &MouseDownEvent, window, cx| {
        d_down_l.update(cx, |st, cx| canvas_left_down(st, e, window, cx));
    })
    .on_mouse_down(MouseButton::Middle, move |e: &MouseDownEvent, _w, cx| {
        d_down_m.update(cx, |st, _| {
            st.drag = Drag::Panning {
                last: gp_pt(local_of(&st.canvas_bounds, e.position)),
            };
        });
    })
    .on_mouse_move(move |e: &MouseMoveEvent, window, cx| {
        d_move.update(cx, |st, cx| canvas_mouse_move(st, e, window, cx));
    })
    .on_mouse_up(MouseButton::Left, move |e: &MouseUpEvent, window, cx| {
        d_up_l.update(cx, |st, cx| canvas_left_up(st, e, window, cx));
    })
    .on_mouse_up(MouseButton::Middle, move |_: &MouseUpEvent, _w, cx| {
        d_up_m.update(cx, |st, _| {
            if matches!(st.drag, Drag::Panning { .. }) {
                st.drag = Drag::None;
            }
        });
    })
    .on_scroll_wheel(move |e: &ScrollWheelEvent, window, cx| {
        d_scroll.update(cx, |st, cx| canvas_scroll(st, e, window, cx));
    })
}

fn local_of(bounds: &Bounds<Pixels>, p: Point<Pixels>) -> Point<Pixels> {
    point(px(pxv(p.x) - pxv(bounds.origin.x)), px(pxv(p.y) - pxv(bounds.origin.y)))
}

// ---------- painting ----------

fn paint_document(
    _bounds: Bounds<Pixels>,
    snap: &Snapshot,
    cam: Cam,
    window: &mut Window,
    cx: &mut App,
) {
    window.paint_quad(fill(_bounds, col(0xf7f7f9_ff)));

    // Grid lines every GRID_STEP world units, hidden below zoom 0.05.
    if cam.zoom >= 0.05 {
        let gc = col(0xdcdce4_ff);
        let major = col(0xc4c4ce_ff);
        let tl = WPoint::new(-cam.pan_x, -cam.pan_y);
        let w = pxv(_bounds.size.width) / cam.zoom;
        let h = pxv(_bounds.size.height) / cam.zoom;
        let x0 = (tl.x / GRID_STEP).floor() * GRID_STEP;
        let y0 = (tl.y / GRID_STEP).floor() * GRID_STEP;
        let lw = px(1.);
        let mut wy = y0;
        while wy <= tl.y + h {
            let py = cam.tx(WPoint::new(0., wy)).y;
            let c = if (wy / GRID_STEP).round().abs() % 5. == 0. { major } else { gc };
            window.paint_quad(fill(
                Bounds { origin: point(px(cam.ox), py), size: gpui::Size { width: _bounds.size.width, height: lw } },
                c,
            ));
            wy += GRID_STEP;
        }
        let mut wx = x0;
        while wx <= tl.x + w {
            let px_ = cam.tx(WPoint::new(wx, 0.)).x;
            let c = if (wx / GRID_STEP).round().abs() % 5. == 0. { major } else { gc };
            window.paint_quad(fill(
                Bounds { origin: point(px_, px(cam.oy)), size: gpui::Size { width: lw, height: _bounds.size.height } },
                c,
            ));
            wx += GRID_STEP;
        }
    }

    // entities in z-order
    for e in &snap.doc.entities {
        if e.kind == EntityKind::Scripted {
            let dl = snap
                .scripted
                .get(&e.id)
                .map(|(dl, _)| dl.clone())
                .unwrap_or_default();
            paint_draw_list(&e, &dl, &cam, window, cx);
            if let Some((_, Some(err))) = snap.scripted.get(&e.id) {
                let b = cam.tx_rect(e.bounds());
                if pxv(b.origin.y) >= 14.0 {
                    paint_text_at(
                        window,
                        cx,
                        &format!("[script error: {err}]"),
                        point(b.origin.x, b.origin.y - px(14.0)),
                        11.0,
                        col(0xff6060_ff),
                        "monospace",
                        400,
                    );
                }
            }
        } else {
            paint_entity(e, &cam, window, cx);
        }
    }

    // draft preview
    if let Drag::Drafting { start, kind } = snap.drag {
        let ghost = preview_entity(kind, start, snap.mouse_world);
        paint_entity(&ghost, &cam, window, cx);
    }

    // outlines for all selected entities
    for id in &snap.selection {
        if let Some(e) = snap.doc.entities.iter().find(|e| e.id == *id) {
            let b = cam.tx_rect(e.bounds());
            window.paint_quad(
                fill(b, gpui::transparent_black())
                    .border_widths(Edges::all(px(1.)))
                    .border_color(col(if Some(*id) == snap.selected { 0x3794ffff } else { 0x3794ff88 })),
            );
        }
    }
}

fn preview_entity(kind: EntityKind, a: WPoint, b: WPoint) -> Entity {
    let mut e = match kind {
        EntityKind::Line => {
            let mut e = Entity::new(0, EntityKind::Line, WPoint::new(0., 0.), Size::new(0., 0.));
            e.data = serde_json::json!([[a.x, a.y], [b.x, b.y]]);
            e
        }
        _ => {
            let r = Rect::from_corners(a, b);
            Entity::new(0, kind, r.origin, r.size)
        }
    };
    e.style = Style {
        fill: Some([0x5f, 0x94, 0xff, 0x3f]),
        stroke: Some([0x37, 0x94, 0xff, 0xff]),
        ..Default::default()
    };
    e
}

fn font_of(family: &str, weight: u16) -> gpui::Font {
    gpui::Font {
        family: SharedString::from(family.to_string()),
        features: Default::default(),
        weight: FontWeight(weight as f32),
        style: FontStyle::Normal,
        fallbacks: None,
    }
}

/// Level with the selection-outline alpha for shape fills.
fn paint_entity(e: &Entity, cam: &Cam, window: &mut Window, cx: &mut App) {
    let style = &e.style;
    match e.kind {
        EntityKind::Rect | EntityKind::Image | EntityKind::Table | EntityKind::Screenshot => {
            let b = cam.tx_rect(e.bounds());
            paint_rect_shape(window, b, style);
            if e.kind != EntityKind::Rect {
                paint_kind_placeholder(window, cx, b, e.kind);
            }
        }
        EntityKind::Ellipse => {
            paint_ellipse(window, e.bounds(), cam, style);
        }
        EntityKind::Line | EntityKind::Ink => {
            if let Some(pts) = e.line_points() {
                paint_polyline(window, &pts, cam, style);
            }
        }
        EntityKind::Text => {
            if let Some(t) = &e.text {
                let size = style.font_size * cam.zoom;
                if size < 3. {
                    return;
                }
                let color = match style.text_color {
                    Some(c) => col_from(c),
                    None => col(0x222226ff),
                };
                paint_text_at(
                    window,
                    cx,
                    &t.content,
                    cam.tx(e.anchor),
                    size,
                    color,
                    &style.font_family,
                    style.font_weight,
                );
            }
        }
        EntityKind::Scripted => unreachable!(),
    }
}

fn paint_rect_shape(window: &mut Window, b: Bounds<Pixels>, style: &Style) {
    let fillc = style.fill.map(col_from).unwrap_or_else(gpui::black);
    let mut q = fill(b, fillc);
    if let Some(sc) = style.stroke {
        q = q
            .border_widths(Edges::all(px((style.stroke_width * 1.).max(1.))))
            .border_color(col_from(sc));
    }
    window.paint_quad(q);
}

fn paint_kind_placeholder(window: &mut Window, cx: &mut App, b: Bounds<Pixels>, kind: EntityKind) {
    let label = match kind {
        EntityKind::Image => "[image]",
        EntityKind::Table => "[table]",
        EntityKind::Screenshot => "[screenshot]",
        _ => return,
    };
    let _ = paint_text_at(window, cx, label, point(b.origin.x, b.origin.y), 12.0, col(0x888888_ff), "monospace", 400);
}

fn paint_ellipse(window: &mut Window, r: Rect, cam: &Cam, style: &Style) {
    let pw = r.size.width * cam.zoom;
    let ph = r.size.height * cam.zoom;
    if pw <= 1. || ph <= 1. {
        // too small to stroke reliably — draw a 1px dot instead
        if let Some(sc) = style.stroke {
            let o = cam.tx(r.origin);
            window.paint_quad(fill(
                Bounds {
                    origin: o,
                    size: gpui::Size { width: px(1.), height: px(1.) },
                },
                col_from(sc),
            ));
        }
        return;
    }
    const N: usize = 48;
    let cxw = r.origin.x + r.size.width / 2.;
    let cyw = r.origin.y + r.size.height / 2.;
    let rx = r.size.width / 2.;
    let ry = r.size.height / 2.;
    let mut pb = PathBuilder::stroke(px(style.stroke_width.max(1.)));
    for i in 0..=N {
        let t = (i as f32 / N as f32) * std::f32::consts::TAU;
        let w = WPoint::new(cxw + rx * t.cos(), cyw + ry * t.sin());
        let s = cam.tx(w);
        if i == 0 {
            pb.move_to(s);
        } else {
            pb.line_to(s);
        }
    }
    pb.close();
    if let Ok(path) = pb.build() {
        if let Some(sc) = style.stroke {
            window.paint_path(path, col_from(sc));
        }
    }
    if let Some(fc) = style.fill {
        let mut pb = PathBuilder::fill();
        for i in 0..=N {
            let t = (i as f32 / N as f32) * std::f32::consts::TAU;
            let s = cam.tx(WPoint::new(cxw + rx * t.cos(), cyw + ry * t.sin()));
            if i == 0 { pb.move_to(s); } else { pb.line_to(s); }
        }
        pb.close();
        if let Ok(path) = pb.build() {
            window.paint_path(path, col_from(fc));
        }
    }
}

fn paint_polyline(window: &mut Window, pts: &[WPoint], cam: &Cam, style: &Style) {
    if pts.len() < 2 {
        return;
    }
    let sp: Vec<Point<Pixels>> = pts.iter().map(|p| cam.tx(*p)).collect();
    let mut pb = PathBuilder::stroke(px(style.stroke_width.max(1.) * cam.zoom.max(0.6)));
    pb.move_to(sp[0]);
    for p in &sp[1..] {
        pb.line_to(*p);
    }
    if let Ok(path) = pb.build() {
        window.paint_path(path, col_from(style.stroke.unwrap_or([32, 32, 32, 255])));
    }
}

/// Paint a scripted entity's draw list (anchor-relative world units).
fn paint_draw_list(
    e: &Entity,
    dl: &DrawList,
    cam: &Cam,
    window: &mut Window,
    cx: &mut App,
) {
    let a = e.anchor;
    for cmd in &dl.0 {
        match cmd {
            DrawCmd::Line { x1, y1, x2, y2, color, width } => {
                let st = Style {
                    stroke: (*color).or(e.style.stroke),
                    stroke_width: *width,
                    ..Default::default()
                };
                paint_polyline(
                    window,
                    &[WPoint::new(a.x + x1, a.y + y1), WPoint::new(a.x + x2, a.y + y2)],
                    cam,
                    &st,
                );
            }
            DrawCmd::Rect { x, y, w, h, fill: d_fill, stroke: d_stroke, stroke_width, radius } => {
                let origin = cam.tx(WPoint::new(a.x + x, a.y + y));
                let b = Bounds {
                    origin,
                    size: gpui::Size { width: px(w * cam.zoom), height: px(h * cam.zoom) },
                };
                let fillc = (*d_fill).map(col_from).unwrap_or_else(gpui::black);
                let mut q = fill(b, fillc);
                if let Some(sc) = d_stroke {
                    q = q
                        .border_widths(Edges::all(px((*stroke_width).max(1.))))
                        .border_color(col_from(*sc));
                }
                if *radius > 0. {
                    q = q.corner_radii(Corners::all(px(radius * cam.zoom)));
                }
                window.paint_quad(q);
            }
            DrawCmd::Circle { cx, cy, r, fill, stroke, stroke_width } => {
                let r = Rect::new(
                    WPoint::new(a.x + cx - r, a.y + cy - r),
                    Size::new(2. * r, 2. * r),
                );
                let st = Style {
                    fill: *fill,
                    stroke: *stroke,
                    stroke_width: *stroke_width,
                    ..Default::default()
                };
                paint_ellipse(window, r, cam, &st);
            }
            DrawCmd::Path { points, color, width, close } => {
                let st = Style {
                    stroke: (*color).or(e.style.stroke),
                    stroke_width: *width,
                    ..Default::default()
                };
                let world: Vec<WPoint> = points
                    .iter()
                    .map(|p| WPoint::new(a.x + p[0], a.y + p[1]))
                    .collect();
                paint_polyline(window, &world, cam, &st);
                let _ = close;
            }
            DrawCmd::Text { x, y, content, size, color, weight, family } => {
                paint_text_at(
                    window,
                    cx,
                    content,
                    cam.tx(WPoint::new(a.x + x, a.y + y)),
                    size.max(3.) * cam.zoom,
                    (*color).map(col_from).unwrap_or_else(|| col(0x222226ff)),
                    family,
                    *weight,
                );
            }
        }
    }
}

pub fn paint_text_at(
    window: &mut Window,
    cx: &mut App,
    text: &str,
    origin: Point<Pixels>,
    size: f32,
    color: gpui::Hsla,
    family: &str,
    weight: u16,
) {
    if text.is_empty() {
        return;
    }
    let line = window.text_system().shape_line(
        SharedString::from(text.to_string()),
        px(size),
        &[gpui::TextRun {
            len: text.len(),
            font: font_of(family, weight),
            color,
            background_color: None,
            underline: None,
            strikethrough: None,
        }],
        None,
    );
    let _ = line.paint(origin, px(size * 1.25), window, cx);
}

// ---------- interaction ----------

pub(crate) fn canvas_left_down(st: &mut Editor, e: &MouseDownEvent, _window: &mut Window, _cx: &mut gpui::Context<Editor>) {
    let local = local_of(&st.canvas_bounds, e.position);
    let world = st.screen_to_world(local);

    match st.tool {
        Tool::Pan => {
            st.drag = Drag::Panning { last: gp_pt(local) };
        }
        Tool::Select => {
            match st.doc.entities.iter().rev().find(|en| en.hit_test(world)) {
                Some(hit) => {
                    st.selected = Some(hit.id);
                    st.selection = vec![hit.id];
                    let origins = st
                        .selection
                        .clone()
                        .into_iter()
                        .filter_map(|id| st.doc.get(id).map(|en| (id, en.anchor)))
                        .collect();
                    st.drag = Drag::Moving { grab_world: world, origins };
                    st.sync_editors_now();
                }
                None => {
                    st.selected = None;
                    st.selection.clear();
                    st.sync_editors_now();
                    st.drag = Drag::Marquee { start: world, current: world };
                }
            }
        }
        Tool::Rect => st.drag = Drag::Drafting { start: world, kind: EntityKind::Rect },
        Tool::Ellipse => st.drag = Drag::Drafting { start: world, kind: EntityKind::Ellipse },
        Tool::Line => st.drag = Drag::Drafting { start: world, kind: EntityKind::Line },
        Tool::Ink => {
            let start = world;
            let mut ed = Entity::new(
                0,
                EntityKind::Ink,
                WPoint::new(0., 0.),
                Size::new(0., 0.),
            );
            ed.data = serde_json::json!([[start.x, start.y]]);
            let id = st.doc.add(ed);
            st.selected = Some(id);
            st.drag = Drag::Inking { last: world };
        }
        Tool::Text => {
            st.add_text_entity(world);
        }
        Tool::Script => {
            st.add_demo_scripted(world);
        }
    }
    _cx.notify();
}

pub(crate) fn canvas_mouse_move(st: &mut Editor, e: &MouseMoveEvent, _window: &mut Window, _cx: &mut gpui::Context<Editor>) {
    let local = local_of(&st.canvas_bounds, e.position);
    let world = st.screen_to_world(local);
    st.mouse_world = world;

    match st.drag.clone() {
        Drag::Panning { last } => {
            let dl = gp_pt(local);
            st.pan_by(-(dl.x - last.x), -(dl.y - last.y));
            st.drag = Drag::Panning { last: dl };
        }
        Drag::Moving { grab_world, ref origins } => {
            let dx = world.x - grab_world.x;
            let dy = world.y - grab_world.y;
            for (id, a0) in origins.iter() {
                if let Some(en) = st.doc.get_mut(*id) {
                    match en.kind {
                        EntityKind::Line | EntityKind::Ink => {
                            let delta = WPoint::new(dx, dy);
                            if let Some(pts) = en.line_points() {
                                en.data = serde_json::Value::Array(
                                    pts.iter()
                                        .map(|p| serde_json::json!([p.x + delta.x, p.y + delta.y]))
                                        .collect(),
                                );
                            }
                        }
                        _ => en.anchor = WPoint::new(a0.x + dx, a0.y + dy),
                    }
                }
            }
        }
        Drag::Marquee { start, .. } => {
            st.select_marquee(Rect::from_corners(start, world));
            st.drag = Drag::Marquee { start, current: world };
        }
        Drag::Inking { last } => {
            if (world.x - last.x).hypot(world.y - last.y) > 2. {
                if let Some(id) = st.selected {
                    st.append_ink_point(id, world);
                }
                st.drag = Drag::Inking { last: world };
            }
        }
        _ => {}
    }
    _cx.notify();
}

pub(crate) fn canvas_left_up(st: &mut Editor, e: &MouseUpEvent, _window: &mut Window, _cx: &mut gpui::Context<Editor>) {
    let local = local_of(&st.canvas_bounds, e.position);
    let world = st.screen_to_world(local);
    match st.drag.clone() {
        Drag::Drafting { start, kind } => {
            st.commit_draft(kind, start, world);
            st.drag = Drag::None;
        }
        Drag::Moving { origins, .. } => {
            for (id, _) in origins.iter() {
                st.update_scripted(*id);
            }
            st.drag = Drag::None;
        }
        Drag::Inking { .. } => {
            if let Some(id) = st.selected {
                st.update_scripted(id);
            }
            st.drag = Drag::None;
        }
        Drag::Marquee { .. } => {
            st.drag = Drag::None;
            st.status = format!("selected {} entities", st.selection.len());
        }
        _ => st.drag = Drag::None,
    }
    _cx.notify();
}

fn canvas_scroll(st: &mut Editor, e: &ScrollWheelEvent, _window: &mut Window, _cx: &mut gpui::Context<Editor>) {
    let local = local_of(&st.canvas_bounds, e.position);
    let d = e.delta.pixel_delta(px(20.));
    let dy = pxv(d.y);
    if dy.abs() >= 1. {
        // wheel up = zoom in
        let factor = if dy > 0. { 1. + dy.clamp(0., 40.) / 60. } else { 1. / (1. + (-dy).clamp(0., 40.) / 60.) };
        st.zoom_at(local, factor);
        _cx.notify();
    }
}
