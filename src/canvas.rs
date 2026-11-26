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

use crate::state::{Drag, Editor, ShotMode, Tool};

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
    tool_is_select: bool,
    drag: Drag,
    mouse_world: WPoint,
    scripted: std::collections::HashMap<EntityId, (DrawList, Option<String>)>,
    images: std::collections::HashMap<EntityId, std::sync::Arc<gpui::RenderImage>>,
    freeform: Vec<WPoint>,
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
                    tool_is_select: st.tool == crate::state::Tool::Select,
                    drag: st.drag.clone(),
                    mouse_world: st.mouse_world,
                    scripted: st
                        .engines
                        .iter()
                        .map(|(id, ss)| (*id, (ss.draw_list.clone(), ss.error.clone())))
                        .collect(),
                    images: {
                        let mut m = std::collections::HashMap::new();
                        for e in &st.doc.entities {
                            if matches!(e.kind, EntityKind::Image | EntityKind::Screenshot) {
                                if let Some(img) = st.rendered_image(e) {
                                    m.insert(e.id, img);
                                }
                            }
                        }
                        m
                    },
                    freeform: st.freeform_pts.clone(),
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
            let img = snap.images.get(&e.id);
            paint_entity(e, &cam, window, cx, img);
        }
    }

    // draft preview
    if let Drag::Drafting { start, kind } = snap.drag {
        let ghost = preview_entity(kind, start, snap.mouse_world);
        paint_entity(&ghost, &cam, window, cx, None);
    }

    // freeform capture path preview
    if let Drag::Drafting { kind: EntityKind::Screenshot, .. } = snap.drag {
        if snap.freeform.len() >= 2 {
            let screen: Vec<WPoint> = snap
                .freeform
                .iter()
                .map(|p| WPoint::new(p.x, p.y))
                .collect();
            paint_polyline(window, &screen, &cam, &Style { stroke: Some([80, 130, 255, 255]), stroke_width: 1.5, ..Style::default() }, 0.);
        }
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
            if Some(*id) == snap.selected && snap.tool_is_select {
                // corner resize handles
                for hp in handle_points(b) {
                    window.paint_quad(fill(
                        Bounds {
                            origin: point(hp.x - px(HANDLE_PX / 2.), hp.y - px(HANDLE_PX / 2.)),
                            size: gpui::Size { width: px(HANDLE_PX), height: px(HANDLE_PX) },
                        },
                        col(0xfffffffe),
                    ));
                }
                // rotation handle above top-center
                let top_c = point((b.left() + b.right()) / 2., b.top());
                window.paint_quad(fill(
                    Bounds {
                        origin: point(top_c.x - px(HANDLE_PX / 2.), top_c.y - px(14. + HANDLE_PX / 2.)),
                        size: gpui::Size { width: px(HANDLE_PX), height: px(HANDLE_PX) },
                    },
                    col(0x3794ffff),
                ));
            }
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
/// Rotate screen point `p` about `c` by `rad` (screen y-down: positive = clockwise).
fn rot_about(p: Point<Pixels>, c: (f32, f32), rad: f32) -> Point<Pixels> {
    let (dx, dy) = (pxv(p.x) - c.0, pxv(p.y) - c.1);
    let (co, si) = (rad.cos(), rad.sin());
    point(px(c.0 + dx * co - dy * si), px(c.1 + dx * si + dy * co))
}

fn paint_entity(
    e: &Entity,
    cam: &Cam,
    window: &mut Window,
    cx: &mut App,
    img: Option<&std::sync::Arc<gpui::RenderImage>>,
) {
    let rot = e.rotation_deg.to_radians();
    if e.rotation_deg.abs() < 1e-6 {
        let style = &e.style;
        match e.kind {
            EntityKind::Image | EntityKind::Screenshot if img.is_some() => {
                let b = cam.tx_rect(e.bounds());
                let _ = window.paint_image(b, gpui::Corners::default(), img.unwrap().clone(), 0, false);
                if let Some(sc) = style.stroke {
                    let mut q = fill(b, gpui::transparent_black())
                        .border_widths(Edges::all(px(style.stroke_width.max(1.))))
                        .border_color(col_from(sc));
                    q = q.border_color(col_from(sc));
                    window.paint_quad(q);
                }
                return;
            }
            EntityKind::Table => {
                let b = cam.tx_rect(e.bounds());
                paint_table(window, cx, e, b, cam);
                return;
            }
            _ => {}
        }
    }
    let style = &e.style;
    match e.kind {
        EntityKind::Rect | EntityKind::Image | EntityKind::Table | EntityKind::Screenshot => {
            let b = cam.tx_rect(e.bounds());
            paint_rect_shape(window, b, style, rot);
            if e.kind != EntityKind::Rect {
                paint_kind_placeholder(window, cx, b, e.kind);
            }
        }
        EntityKind::Ellipse => {
            paint_ellipse(window, e.bounds(), cam, style, rot);
        }
        EntityKind::Line | EntityKind::Ink => {
            if let Some(pts) = e.line_points() {
                paint_polyline(window, &pts, cam, style, rot);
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

fn paint_rect_shape(window: &mut Window, b: Bounds<Pixels>, style: &Style, rot_rad: f32) {
    let fillc = style.fill.map(col_from).unwrap_or_else(gpui::black);
    let q = fill(b, fillc)
        .border_widths(Edges::all(px((style.stroke_width * 1.).max(1.))));
    let q = match style.stroke {
        Some(sc) => q.border_color(col_from(sc)),
        None => q,
    };
    if rot_rad.abs() <= 1e-6 {
        window.paint_quad(q);
        return;
    }
    // rotated rect: paint as a path (fill + stroke) from rotated corners
    let c = (pxv(b.origin.x) + pxv(b.size.width) / 2., pxv(b.origin.y) + pxv(b.size.height) / 2.);
    let corners = [
        point(b.origin.x, b.origin.y),
        point(b.right(), b.origin.y),
        point(b.right(), b.bottom()),
        point(b.origin.x, b.bottom()),
    ];
    let rp: Vec<Point<Pixels>> = corners.iter().map(|p| rot_about(*p, c, rot_rad)).collect();
    if let Some(fc) = style.fill {
        let mut pb = PathBuilder::fill();
        pb.move_to(rp[0]);
        for p in &rp[1..] { pb.line_to(*p); }
        pb.close();
        if let Ok(path) = pb.build() {
            window.paint_path(path, col_from(fc));
        }
    }
    if let Some(sc) = style.stroke {
        let mut pb = PathBuilder::stroke(px(style.stroke_width.max(1.)));
        pb.move_to(rp[0]);
        for p in &rp[1..] { pb.line_to(*p); }
        pb.close();
        if let Ok(path) = pb.build() {
            window.paint_path(path, col_from(sc));
        }
    }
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

/// Paint a Table entity: background, grid, cell texts.
fn paint_table(window: &mut Window, cx: &mut App, e: &Entity, b: Bounds<Pixels>, cam: &Cam) {
    let style = &e.style;
    let (rows, cols) = e.table_shape();
    if rows == 0 || cols == 0 {
        let _ = paint_text_at(window, cx, "[table]", b.origin, 12.0, col(0x888888ff), "monospace", 400);
        return;
    }
    // background
    let bgc = match style.fill {
        Some(c) => col_from(c),
        None => col(0xffffffff),
    };
    window.paint_quad(fill(b, bgc));
    // grid lines
    let linec = match style.stroke {
        Some(c) => col_from(c),
        None => col(0x5a5a6eff),
    };
    let x0 = pxv(b.origin.x);
    let y0 = pxv(b.origin.y);
    let w = pxv(b.size.width);
    let h = pxv(b.size.height);
    for r in 1..rows {
        let y = y0 + h * (r as f32) / (rows as f32);
        window.paint_quad(fill(
            Bounds { origin: point(px(x0), px(y)), size: gpui::Size { width: px(w), height: px(1.) } },
            linec,
        ));
    }
    for c_ in 1..cols {
        let x = x0 + w * (c_ as f32) / (cols as f32);
        window.paint_quad(fill(
            Bounds { origin: point(px(x), px(y0)), size: gpui::Size { width: px(1.), height: px(h) } },
            linec,
        ));
    }
    // outer border
    window.paint_quad(
        fill(b, gpui::transparent_black())
            .border_widths(Edges::all(px(style.stroke_width.max(1.))))
            .border_color(linec),
    );
    // cell texts
    let cells = e.table_cells();
    let size = style.font_size.max(8.) * cam.zoom;
    if size < 3. {
        return;
    }
    let tcol = match style.text_color {
        Some(c) => col_from(c),
        None => col(0x222226ff),
    };
    let cw = w / cols as f32;
    let chh = h / rows as f32;
    let pad = 4. * cam.zoom.max(0.5);
    for (i, text) in cells.iter().enumerate() {
        if text.is_empty() || text.len() > 64 {
            continue;
        }
        let r = i / cols;
        let c_ = i % cols;
        let ox = x0 + cw * c_ as f32 + pad;
        let oy = y0 + chh * r as f32 + pad;
        let _ = paint_text_at(window, cx, text, point(px(ox), px(oy)), size, tcol, &style.font_family, style.font_weight);
    }
}

fn paint_ellipse(window: &mut Window, r: Rect, cam: &Cam, style: &Style, rot_radians: f32) {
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
    let rot_rad = rot_radians;
    let cxw = r.origin.x + r.size.width / 2.;
    let cyw = r.origin.y + r.size.height / 2.;
    let rx = r.size.width / 2.;
    let ry = r.size.height / 2.;
    let sc = cam.tx(WPoint::new(cxw, cyw));
    let cs = (pxv(sc.x), pxv(sc.y));
    let mut sample = |i: usize| -> Point<Pixels> {
        let t = (i as f32 / N as f32) * std::f32::consts::TAU;
        let p = cam.tx(WPoint::new(cxw + rx * t.cos(), cyw + ry * t.sin()));
        if rot_rad.abs() > 1e-6 { rot_about(p, cs, rot_rad) } else { p }
    };
    let mut pb = PathBuilder::stroke(px(style.stroke_width.max(1.)));
    for i in 0..=N {
        let s = sample(i);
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
            let s = sample(i);
            if i == 0 { pb.move_to(s); } else { pb.line_to(s); }
        }
        pb.close();
        if let Ok(path) = pb.build() {
            window.paint_path(path, col_from(fc));
        }
    }
}

fn paint_polyline(window: &mut Window, pts: &[WPoint], cam: &Cam, style: &Style, rot_rad: f32) {
    if pts.len() < 2 {
        return;
    }
    let (mut minx, mut miny, mut maxx, mut maxy) = (f32::INFINITY, f32::INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY);
    for p in pts {
        minx = minx.min(p.x); miny = miny.min(p.y);
        maxx = maxx.max(p.x); maxy = maxy.max(p.y);
    }
    let pc = cam.tx(WPoint::new((minx + maxx) / 2., (miny + maxy) / 2.));
    let cs = (pxv(pc.x), pxv(pc.y));
    let sp: Vec<Point<Pixels>> = pts
        .iter()
        .map(|p| {
            let s = cam.tx(*p);
            if rot_rad.abs() > 1e-6 { rot_about(s, cs, rot_rad) } else { s }
        })
        .collect();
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
                    0.,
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
                paint_ellipse(window, r, cam, &st, 0.);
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
                paint_polyline(window, &world, cam, &st, 0.);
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

const HANDLE_PX: f32 = 5.0; // half-size of the grab square in screen px

/// Screen-space corner handle points of a selection's bounds.
fn handle_points(b: Bounds<Pixels>) -> [Point<Pixels>; 4] {
    [
        b.origin,                                    // TL
        point(b.right(), b.top()),                   // TR
        point(b.right(), b.bottom()),                // BR
        point(b.left(), b.bottom()),                 // BL
    ]
}

fn world_to_local(st: &Editor, w: WPoint) -> Point<Pixels> {
    st.world_to_canvas_local(w)
}

fn st_canvas_bounds_px(st: &Editor, e: &Entity) -> Bounds<Pixels> {
    let cam = Cam::new(&st.doc.camera, st.canvas_bounds.origin);
    cam.tx_rect(e.bounds())
}

fn st_canvas_bounds_world(st: &Editor, e: &Entity) -> Rect {
    e.bounds()
}


fn _done(cx: &mut gpui::Context<Editor>) {
    cx.notify();
}
#[allow(non_snake_case)]
fn i_unused() {}


pub(crate) fn canvas_left_down(st: &mut Editor, e: &MouseDownEvent, _window: &mut Window, _cx: &mut gpui::Context<Editor>) {
    let local = local_of(&st.canvas_bounds, e.position);
    let world = st.screen_to_world(local);

    match st.tool {
        Tool::Pan => {
            st.drag = Drag::Panning { last: gp_pt(local) };
        }
        Tool::Select => {
            // corner handles of the primary selection first
            if let Some(id) = st.selected {
                let hit_info = st.doc.get(id).map(|en| {
                    (st_canvas_bounds_px(st, en), en.bounds(), en.rotation_deg)
                });
                if let Some((bpx, bw, rot0)) = hit_info {
                    let mouse = e.position;
                    // rotate handle: above top-center (matches the painted handle)
                    let top_mid = point((bpx.left() + bpx.right()) / 2., bpx.top());
                    let rot_c = point(top_mid.x, top_mid.y - px(14.));
                    if (pxv(mouse.x) - pxv(rot_c.x)).abs() <= HANDLE_PX
                        && (pxv(mouse.y) - pxv(rot_c.y)).abs() <= HANDLE_PX
                    {
                        st.push_undo();
                        let c = bw.center();
                        st.drag = Drag::Rotating {
                            id,
                            center: c,
                            start_angle: (world.y - c.y).atan2(world.x - c.x),
                            rotation0: rot0,
                        };
                        return _done(_cx);
                    }
                    // corner resize handles
                    for (i, hp) in handle_points(bpx).iter().enumerate() {
                        if (pxv(mouse.x) - pxv(hp.x)).abs() <= HANDLE_PX
                            && (pxv(mouse.y) - pxv(hp.y)).abs() <= HANDLE_PX
                        {
                            st.push_undo();
                            let fixed = bw.corners()[(i + 2) % 4];
                            st.drag = Drag::Resizing { id, fixed };
                            return _done(_cx);
                        }
                    }
                }
            }
            let hit = st
                .doc
                .entities
                .iter()
                .rev()
                .find(|en| en.hit_test(world))
                .map(|en| (en.id, en.anchor));
            if let Some((id, anchor0)) = hit {
                st.push_undo();
                st.selected = Some(id);
                st.selection = vec![id];
                st.drag = Drag::Moving { grab_world: world, origins: vec![(id, anchor0)] };
                st.sync_editors_now();
            } else {
                st.selected = None;
                st.selection.clear();
                st.sync_editors_now();
                st.drag = Drag::Marquee { start: world, current: world };
            }
        }
        Tool::Rect => st.drag = Drag::Drafting { start: world, kind: EntityKind::Rect },
        Tool::Ellipse => st.drag = Drag::Drafting { start: world, kind: EntityKind::Ellipse },
        Tool::Line => st.drag = Drag::Drafting { start: world, kind: EntityKind::Line },
        Tool::Screenshot => {
            st.freeform_pts.clear();
            if st.shot_mode == ShotMode::Freeform {
                st.freeform_pts.push(WPoint::new(pxv(local.x), pxv(local.y)));
            }
            st.drag = Drag::Drafting { start: world, kind: EntityKind::Screenshot };
        }
        Tool::Ink => {
            st.push_undo();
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
            let (dx, dy) = if st.snapping { (st.snap(dx), st.snap(dy)) } else { (dx, dy) };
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
        Drag::Resizing { id, fixed } => {
            if let Some(en) = st.doc.get_mut(id) {
                let r = Rect::from_corners(fixed, world);
                en.anchor = r.origin;
                en.size = r.size;
            }
        }
        Drag::Rotating { id, center, start_angle, rotation0 } => {
            let angle = (world.y - center.y).atan2(world.x - center.x) - start_angle;
            if let Some(en) = st.doc.get_mut(id) {
                en.rotation_deg = rotation0 + angle.to_degrees();
            }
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
            if kind == EntityKind::Screenshot {
                // map the dragged region to root-window (desktop) coordinates
                let cam = Cam::new(&st.doc.camera, st.canvas_bounds.origin);
                let win_org = _window.bounds().origin;
                let (a, b) = if start.x <= world.x {
                    (start, world)
                } else {
                    (world, start)
                };
                let s1 = cam.tx(a);
                let s2 = cam.tx(b);
                let (dw, dh) = ((pxv(s2.x) - pxv(s1.x)) as f64, (pxv(s2.y) - pxv(s1.y)) as f64);
                let desk = (
                    (pxv(win_org.x) + pxv(s1.x)) as f64,
                    (pxv(win_org.y) + pxv(s1.y)) as f64,
                    dw.max(2.),
                    dh.max(2.),
                );
                let poly = if st.shot_mode == ShotMode::Freeform {
                    let pts: Vec<(f64, f64)> = st
                        .freeform_pts
                        .iter()
                        .map(|p| {
                            let sp = cam.tx(WPoint::new(p.x, p.y));
                            ((pxv(win_org.x) + pxv(sp.x)) as f64, (pxv(win_org.y) + pxv(sp.y)) as f64)
                        })
                        .collect();
                    Some(pts)
                } else {
                    None
                };
                let (ax, ay) = (a.x, a.y);
                st.freeform_pts.clear();
                st.capture_screenshot(st.shot_mode, desk, poly, WPoint::new(ax, ay), (dw as f32 / cam.zoom, dh as f32 / cam.zoom));
                st.tool = Tool::Select;
            } else {
                st.commit_draft(kind, start, world);
            }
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
        Drag::Resizing { id, .. } | Drag::Rotating { id, .. } => {
            st.update_scripted(id);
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
