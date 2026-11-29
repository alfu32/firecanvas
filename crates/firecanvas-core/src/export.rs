//! Exporters (DESIGN §8.2). A document and the latest script frames flatten
//! into a **scene** of primitives, each with its transform; SVG/HTML and
//! vector PDF are written from that scene, headless and testable. Raster
//! images are rendered by the application's own canvas renderer; this module
//! only re-encodes them ([`write_raster`]).

use std::collections::HashMap;
use std::fmt::Write as _;
use std::io::Cursor;
use std::path::Path;

use base64::Engine as _;

use crate::draw_list::DrawCmd;
use crate::instance::{apply_hotspot_operators, InstanceNode, Placement};
use crate::{Document, Entity, EntityKind, InstanceId, EntityId, Rgba};

/// Padding around exported content, in document units.
const PAD: f32 = 20.0;
/// Deepest nesting followed (cycles end here).
const MAX_DEPTH: u32 = 64;

/// A 2D affine transform `[a b c d e f]`: `x' = a·x + c·y + e`,
/// `y' = b·x + d·y + f` (the order SVG and PDF use).
pub type Matrix = [f32; 6];
const IDENTITY: Matrix = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

#[derive(Debug, Clone, PartialEq)]
pub enum Primitive {
    /// Text is placed at the left end of its baseline.
    Draw(DrawCmd),
    /// A base64 PNG stretched over a box.
    Image { x: f32, y: f32, w: f32, h: f32, png: String },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Shape {
    pub transform: Matrix,
    pub opacity: f32,
    pub primitive: Primitive,
}

/// Latest script output, per scripted entity and per object instance.
#[derive(Debug, Default)]
pub struct Frames {
    pub entities: HashMap<EntityId, Vec<DrawCmd>>,
    pub instances: HashMap<InstanceId, Vec<DrawCmd>>,
}

// ------------------------------------------------------------------ scene

/// Everything the root scene shows, in paint order.
pub fn scene(doc: &Document, frames: &Frames) -> Vec<Shape> {
    let mut out = Vec::new();
    for e in &doc.entities {
        match frames.entities.get(&e.id) {
            Some(cmds) if e.kind == EntityKind::Scripted => {
                let at = [1.0, 0.0, 0.0, 1.0, e.anchor.x, e.anchor.y];
                out.extend(cmds.iter().map(|c| drawn(at, 1.0, c.clone())));
            }
            _ => entity_shapes(e, &mut out),
        }
    }
    for node in &doc.instances {
        instance_shapes(doc, node, &Placement::identity(), frames, 0, &mut out);
    }
    out
}

fn instance_shapes(
    doc: &Document,
    node: &InstanceNode,
    parent: &Placement,
    frames: &Frames,
    depth: u32,
    out: &mut Vec<Shape>,
) {
    let Some(proto) = doc.prototype(node.prototype).filter(|_| depth < MAX_DEPTH) else { return };
    let world = parent.compose(&node.placement());
    let matrix = [
        world.axis_u[0], world.axis_u[1], world.axis_v[0], world.axis_v[1], world.origin[0], world.origin[1],
    ];
    let mut drawing = proto.drawing.clone();
    apply_hotspot_operators(&proto.hotspots, &node.hotspot_values, &mut drawing);
    for e in &drawing {
        let from = out.len();
        entity_shapes(e, out);
        for shape in &mut out[from..] {
            shape.transform = compose(matrix, shape.transform);
        }
    }
    if let Some(cmds) = frames.instances.get(&node.id) {
        out.extend(cmds.iter().map(|c| drawn(matrix, 1.0, c.clone())));
    }
    for child in &proto.children {
        instance_shapes(doc, child, &world, frames, depth + 1, out);
    }
}

/// `outer ∘ inner`.
fn compose(o: Matrix, i: Matrix) -> Matrix {
    [
        o[0] * i[0] + o[2] * i[1],
        o[1] * i[0] + o[3] * i[1],
        o[0] * i[2] + o[2] * i[3],
        o[1] * i[2] + o[3] * i[3],
        o[0] * i[4] + o[2] * i[5] + o[4],
        o[1] * i[4] + o[3] * i[5] + o[5],
    ]
}

fn apply(m: Matrix, x: f32, y: f32) -> (f32, f32) {
    (m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5])
}

fn drawn(transform: Matrix, opacity: f32, cmd: DrawCmd) -> Shape {
    Shape { transform, opacity, primitive: Primitive::Draw(cmd) }
}

fn entity_shapes(e: &Entity, out: &mut Vec<Shape>) {
    let (x, y, w, h) = (e.anchor.x, e.anchor.y, e.size.width, e.size.height);
    let transform = if e.rotation_deg.abs() < 1e-6 {
        IDENTITY
    } else {
        let (sin, cos) = e.rotation_deg.to_radians().sin_cos();
        let (cx, cy) = (x + w / 2.0, y + h / 2.0);
        [cos, sin, -sin, cos, cx - cos * cx + sin * cy, cy - sin * cx - cos * cy]
    };
    let s = &e.style;
    let mut push = |cmd| out.push(drawn(transform, s.opacity, cmd));
    let frame = |fill: Option<Rgba>| DrawCmd::Rect {
        x, y, w, h, fill, stroke: s.stroke, stroke_width: s.stroke_width, radius: 0.0,
    };
    match e.kind {
        EntityKind::Rect => push(frame(s.fill)),
        EntityKind::Ellipse => push(DrawCmd::Path {
            points: (0..72)
                .map(|i| {
                    let a = i as f32 / 72.0 * std::f32::consts::TAU;
                    [x + w / 2.0 * (1.0 + a.cos()), y + h / 2.0 * (1.0 + a.sin())]
                })
                .collect(),
            color: s.stroke,
            width: s.stroke_width,
            close: true,
            fill: s.fill,
        }),
        EntityKind::Line | EntityKind::Ink => {
            if let Some(points) = e.line_points() {
                push(DrawCmd::Path {
                    points: points.iter().map(|p| [p.x, p.y]).collect(),
                    color: s.stroke,
                    width: s.stroke_width.max(1.0),
                    close: false,
                    fill: None,
                });
            }
        }
        EntityKind::Path => {
            if let Some(path) = e.path() {
                push(DrawCmd::Path {
                    points: path.outline().iter().map(|p| [p.x, p.y]).collect(),
                    color: s.stroke,
                    width: s.stroke_width,
                    close: path.closed,
                    fill: if path.closed { s.fill } else { None },
                });
            }
        }
        EntityKind::Text => {
            if let Some(t) = &e.text {
                let color = s.text_color.or(s.stroke).or(Some([31, 41, 55, 255]));
                for (i, line) in t.content.split('\n').enumerate() {
                    push(DrawCmd::Text {
                        x,
                        y: y + s.font_size * (0.8 + 1.3 * i as f32),
                        content: line.to_string(),
                        size: s.font_size,
                        color,
                        weight: s.font_weight,
                        family: s.font_family.clone(),
                    });
                }
            }
        }
        EntityKind::Table => {
            push(frame(s.fill));
            let rows = e.data.get("rows").and_then(|v| v.as_u64()).unwrap_or(0);
            let cols = e.data.get("cols").and_then(|v| v.as_u64()).unwrap_or(0);
            let grid = |x1, y1, x2, y2| DrawCmd::Line { x1, y1, x2, y2, color: s.stroke, width: 1.0 };
            for r in 1..rows {
                let at = y + h * r as f32 / rows as f32;
                push(grid(x, at, x + w, at));
            }
            for c in 1..cols {
                let at = x + w * c as f32 / cols as f32;
                push(grid(at, y, at, y + h));
            }
        }
        EntityKind::Image | EntityKind::Screenshot => {
            if let Some(png) = e.data.get("b64").and_then(|v| v.as_str()) {
                out.push(Shape {
                    transform,
                    opacity: s.opacity,
                    primitive: Primitive::Image { x, y, w, h, png: png.to_string() },
                });
            } else {
                push(frame(s.fill));
            }
        }
        // a scripted entity without output yet: nothing to show
        EntityKind::Scripted => {}
    }
}

/// Bounding box (x, y, w, h) of the scene plus padding. Text width is
/// estimated at 0.6 em per character.
pub fn bounds(scene: &[Shape]) -> (f32, f32, f32, f32) {
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for shape in scene {
        let corners: Vec<(f32, f32)> = match &shape.primitive {
            Primitive::Image { x, y, w, h, .. } => boxed(*x, *y, *w, *h),
            Primitive::Draw(cmd) => match cmd {
                DrawCmd::Line { x1, y1, x2, y2, .. } => vec![(*x1, *y1), (*x2, *y2)],
                DrawCmd::Rect { x, y, w, h, .. } => boxed(*x, *y, *w, *h),
                DrawCmd::Circle { cx, cy, r, .. } => boxed(cx - r, cy - r, 2.0 * r, 2.0 * r),
                DrawCmd::Path { points, .. } => points.iter().map(|p| (p[0], p[1])).collect(),
                DrawCmd::Text { x, y, content, size, .. } => {
                    boxed(*x, y - size, content.chars().count() as f32 * size * 0.6, *size * 1.25)
                }
            },
        };
        for (x, y) in corners {
            let (x, y) = apply(shape.transform, x, y);
            if x.is_finite() && y.is_finite() {
                (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
            }
        }
    }
    if x0 > x1 {
        return (0.0, 0.0, 800.0, 600.0);
    }
    (x0 - PAD, y0 - PAD, (x1 - x0).max(1.0) + 2.0 * PAD, (y1 - y0).max(1.0) + 2.0 * PAD)
}

fn boxed(x: f32, y: f32, w: f32, h: f32) -> Vec<(f32, f32)> {
    vec![(x, y), (x + w, y), (x + w, y + h), (x, y + h)]
}

// ------------------------------------------------------------------ SVG / HTML

fn escape(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_control() || matches!(c, '\t' | '\n'))
        .collect::<String>()
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn paint(c: Option<Rgba>) -> String {
    match c {
        Some([r, g, b, a]) => format!("rgba({r},{g},{b},{:.3})", f32::from(a) / 255.0),
        None => "none".into(),
    }
}

fn svg_element(shape: &Shape) -> String {
    let body = match &shape.primitive {
        // only base64 characters reach the attribute
        Primitive::Image { x, y, w, h, png } => {
            let data: String = png.chars().filter(|c| c.is_ascii_alphanumeric() || "+/=".contains(*c)).collect();
            format!(r#"<image x="{x}" y="{y}" width="{w}" height="{h}" preserveAspectRatio="none" href="data:image/png;base64,{data}"/>"#)
        }
        Primitive::Draw(cmd) => match cmd {
            DrawCmd::Line { x1, y1, x2, y2, color, width } => format!(
                r#"<line x1="{x1}" y1="{y1}" x2="{x2}" y2="{y2}" stroke="{}" stroke-width="{width}" stroke-linecap="round"/>"#,
                paint(*color)
            ),
            DrawCmd::Rect { x, y, w, h, fill, stroke, stroke_width, radius } => format!(
                r#"<rect x="{x}" y="{y}" width="{w}" height="{h}" rx="{radius}" fill="{}" stroke="{}" stroke-width="{stroke_width}"/>"#,
                paint(*fill),
                paint(stroke.filter(|_| *stroke_width > 0.0)),
            ),
            DrawCmd::Circle { cx, cy, r, fill, stroke, stroke_width } => format!(
                r#"<circle cx="{cx}" cy="{cy}" r="{r}" fill="{}" stroke="{}" stroke-width="{stroke_width}"/>"#,
                paint(*fill),
                paint(stroke.filter(|_| *stroke_width > 0.0)),
            ),
            DrawCmd::Path { points, color, width, close, fill } => {
                let list: Vec<String> = points.iter().map(|p| format!("{},{}", p[0], p[1])).collect();
                let element = if *close { "polygon" } else { "polyline" };
                format!(
                    r#"<{element} points="{}" fill="{}" stroke="{}" stroke-width="{width}" stroke-linejoin="round" stroke-linecap="round"/>"#,
                    list.join(" "),
                    paint(fill.filter(|_| *close)),
                    paint(color.filter(|_| *width > 0.0)),
                )
            }
            DrawCmd::Text { x, y, content, size, color, weight, family } => {
                let family = if family.is_empty() { "sans-serif".to_string() } else { format!("{}, sans-serif", escape(family)) };
                format!(
                    r#"<text x="{x}" y="{y}" font-size="{size}" font-family="{family}" font-weight="{weight}" fill="{}" xml:space="preserve">{}</text>"#,
                    paint(color.or(Some([0, 0, 0, 255]))),
                    escape(content),
                )
            }
        },
    };
    let [a, b, c, d, e, f] = shape.transform;
    if shape.transform == IDENTITY && shape.opacity >= 1.0 {
        body
    } else {
        format!(r#"<g transform="matrix({a} {b} {c} {d} {e} {f})" opacity="{}">{body}</g>"#, shape.opacity)
    }
}

/// A self-contained page: inline SVG with wheel zoom and drag panning.
pub fn html(scene: &[Shape], title: &str) -> String {
    let (x, y, w, h) = bounds(scene);
    let body: String = scene.iter().map(|s| svg_element(s) + "\n").collect();
    format!(
        r##"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{}</title>
<style>html,body{{margin:0;height:100%;background:#fff}}svg{{width:100%;height:100%;cursor:grab;touch-action:none}}</style>
</head>
<body>
<svg xmlns="http://www.w3.org/2000/svg" viewBox="{x} {y} {w} {h}">
{body}</svg>
<script>
const svg = document.querySelector("svg"), box = svg.viewBox.baseVal;
const at = (e) => new DOMPoint(e.clientX, e.clientY).matrixTransform(svg.getScreenCTM().inverse());
svg.addEventListener("wheel", (e) => {{
  e.preventDefault();
  const p = at(e), k = Math.exp(e.deltaY * 0.0015);
  box.x = p.x - (p.x - box.x) * k; box.y = p.y - (p.y - box.y) * k; box.width *= k; box.height *= k;
}}, {{ passive: false }});
let from = null;
svg.addEventListener("pointerdown", (e) => {{ from = at(e); svg.setPointerCapture(e.pointerId); }});
svg.addEventListener("pointermove", (e) => {{ if (from) {{ const p = at(e); box.x += from.x - p.x; box.y += from.y - p.y; }} }});
svg.addEventListener("pointerup", () => (from = null));
</script>
</body>
</html>
"##,
        escape(title)
    )
}

// ------------------------------------------------------------------ PDF

/// Document units to PDF points (units are CSS pixels).
const PT: f32 = 0.75;
/// Control-point distance of a quarter circle drawn as a Bézier curve.
const KAPPA: f32 = 0.552_284_8;

/// WinAnsi bytes of a PDF literal string; other characters become `?`.
fn pdf_text(s: &str) -> Vec<u8> {
    let mut out = Vec::new();
    for c in s.chars() {
        let byte = match c {
            ' '..='~' | '\u{a0}'..='\u{ff}' => c as u32 as u8,
            '€' => 0x80,
            '…' => 0x85,
            '–' => 0x96,
            '—' => 0x97,
            '▲' => b'^',
            '▼' => b'v',
            _ => b'?',
        };
        if matches!(byte, b'(' | b')' | b'\\') {
            out.push(b'\\');
        }
        out.push(byte);
    }
    out
}

fn rect_path(out: &mut String, x: f32, y: f32, w: f32, h: f32, radius: f32) {
    let r = radius.min(w.abs() / 2.0).min(h.abs() / 2.0).max(0.0);
    if r == 0.0 {
        let _ = writeln!(out, "{x} {y} {w} {h} re");
        return;
    }
    let k = r * (1.0 - KAPPA);
    let (x1, y1) = (x + w, y + h);
    let _ = writeln!(out, "{} {y} m {} {y} l", x + r, x1 - r);
    let _ = writeln!(out, "{} {y} {x1} {} {x1} {} c {x1} {} l", x1 - k, y + k, y + r, y1 - r);
    let _ = writeln!(out, "{x1} {} {} {y1} {} {y1} c {} {y1} l", y1 - k, x1 - k, x1 - r, x + r);
    let _ = writeln!(out, "{} {y1} {x} {} {x} {} c {x} {} l", x + k, y1 - k, y1 - r, y + r);
    let _ = writeln!(out, "{x} {} {} {y} {} {y} c h", y + k, x + k, x + r);
}

fn circle_path(out: &mut String, cx: f32, cy: f32, r: f32) {
    let k = r * KAPPA;
    let _ = writeln!(out, "{} {cy} m", cx + r);
    let _ = writeln!(out, "{} {} {} {} {cx} {} c", cx + r, cy + k, cx + k, cy + r, cy + r);
    let _ = writeln!(out, "{} {} {} {} {} {cy} c", cx - k, cy + r, cx - r, cy + k, cx - r);
    let _ = writeln!(out, "{} {} {} {} {cx} {} c", cx - r, cy - k, cx - k, cy - r, cy - r);
    let _ = writeln!(out, "{} {} {} {} {} {cy} c h", cx + k, cy - r, cx + r, cy - k, cx + r);
}

fn color_op(c: Rgba, op: &str) -> String {
    format!("{:.3} {:.3} {:.3} {op}\n", f32::from(c[0]) / 255.0, f32::from(c[1]) / 255.0, f32::from(c[2]) / 255.0)
}

/// Collects page resources while the content stream is written.
#[derive(Default)]
struct Page {
    content: Vec<u8>,
    /// Distinct (fill alpha, stroke alpha) pairs, 0–255.
    alphas: Vec<(u8, u8)>,
    /// JPEG images with their pixel sizes.
    images: Vec<(Vec<u8>, u32, u32)>,
}

impl Page {
    fn alpha(&mut self, fill: u8, stroke: u8) -> usize {
        match self.alphas.iter().position(|a| *a == (fill, stroke)) {
            Some(i) => i,
            None => {
                self.alphas.push((fill, stroke));
                self.alphas.len() - 1
            }
        }
    }

    /// Fill and/or stroke the path `path`.
    fn paint_path(&mut self, path: &str, fill: Option<Rgba>, stroke: Option<Rgba>, width: f32, opacity: f32) {
        let stroke = stroke.filter(|_| width > 0.0);
        if fill.is_none() && stroke.is_none() {
            return;
        }
        let scaled = |c: Option<Rgba>| c.map_or(255, |c| (f32::from(c[3]) * opacity) as u8);
        let gs = self.alpha(scaled(fill), scaled(stroke));
        let mut ops = format!("/G{gs} gs 1 J 1 j\n");
        if let Some(c) = fill {
            ops += &color_op(c, "rg");
        }
        if let Some(c) = stroke {
            ops += &color_op(c, "RG");
            let _ = writeln!(ops, "{width} w");
        }
        ops += path;
        ops += match (fill.is_some(), stroke.is_some()) {
            (true, true) => "B\n",
            (true, false) => "f\n",
            _ => "S\n",
        };
        self.content.extend_from_slice(ops.as_bytes());
    }

    fn shape(&mut self, shape: &Shape) {
        let [a, b, c, d, e, f] = shape.transform;
        self.content.extend_from_slice(format!("q {a} {b} {c} {d} {e} {f} cm\n").as_bytes());
        let opacity = shape.opacity.clamp(0.0, 1.0);
        match &shape.primitive {
            Primitive::Image { x, y, w, h, png } => {
                if let Some(image) = jpeg_of(png) {
                    let gs = self.alpha((255.0 * opacity) as u8, 255);
                    let n = self.images.len();
                    // images are defined bottom-up: flip back inside the box
                    self.content.extend_from_slice(
                        format!("/G{gs} gs {w} 0 0 {} {x} {} cm /I{n} Do\n", -h, y + h).as_bytes(),
                    );
                    self.images.push(image);
                }
            }
            Primitive::Draw(cmd) => {
                let mut path = String::new();
                match cmd {
                    DrawCmd::Line { x1, y1, x2, y2, color, width } => {
                        let _ = writeln!(path, "{x1} {y1} m {x2} {y2} l");
                        self.paint_path(&path, None, *color, *width, opacity);
                    }
                    DrawCmd::Rect { x, y, w, h, fill, stroke, stroke_width, radius } => {
                        rect_path(&mut path, *x, *y, *w, *h, *radius);
                        self.paint_path(&path, *fill, *stroke, *stroke_width, opacity);
                    }
                    DrawCmd::Circle { cx, cy, r, fill, stroke, stroke_width } => {
                        circle_path(&mut path, *cx, *cy, *r);
                        self.paint_path(&path, *fill, *stroke, *stroke_width, opacity);
                    }
                    DrawCmd::Path { points, color, width, close, fill } => {
                        for (i, p) in points.iter().enumerate() {
                            let _ = writeln!(path, "{} {} {}", p[0], p[1], if i == 0 { "m" } else { "l" });
                        }
                        if *close {
                            path += "h\n";
                        }
                        if !points.is_empty() {
                            self.paint_path(&path, fill.filter(|_| *close), *color, *width, opacity);
                        }
                    }
                    DrawCmd::Text { x, y, content, size, color, weight, .. } => {
                        let color = color.unwrap_or([0, 0, 0, 255]);
                        let gs = self.alpha((f32::from(color[3]) * opacity) as u8, 255);
                        let font = if *weight >= 600 { "F2" } else { "F1" };
                        let head = format!(
                            "/G{gs} gs {}BT /{font} {size} Tf 1 0 0 -1 {x} {y} Tm (",
                            color_op(color, "rg")
                        );
                        self.content.extend_from_slice(head.as_bytes());
                        self.content.extend_from_slice(&pdf_text(content));
                        self.content.extend_from_slice(b") Tj ET\n");
                    }
                }
            }
        }
        self.content.extend_from_slice(b"Q\n");
    }
}

/// A base64 PNG as JPEG bytes on white, with its size.
fn jpeg_of(png: &str) -> Option<(Vec<u8>, u32, u32)> {
    let bytes = base64::engine::general_purpose::STANDARD.decode(png).ok()?;
    let rgb = on_white(&image::load_from_memory(&bytes).ok()?);
    let (w, h) = rgb.dimensions();
    let mut jpeg = Cursor::new(Vec::new());
    rgb.write_to(&mut jpeg, image::ImageFormat::Jpeg).ok()?;
    Some((jpeg.into_inner(), w, h))
}

fn stream(head: &str, body: &[u8]) -> Vec<u8> {
    let mut out = format!("<< {head} /Length {} >>\nstream\n", body.len()).into_bytes();
    out.extend_from_slice(body);
    out.extend_from_slice(b"\nendstream");
    out
}

/// A single-page vector PDF the size of the content. Text uses the standard
/// Helvetica fonts (characters outside WinAnsi print as `?`).
pub fn pdf(scene: &[Shape]) -> Vec<u8> {
    let (x, y, w, h) = bounds(scene);
    let mut page = Page::default();
    // y grows downwards in the document, upwards on the page
    page.content.extend_from_slice(
        format!("{PT} 0 0 {} {} {} cm\n", -PT, -x * PT, (y + h) * PT).as_bytes(),
    );
    for shape in scene {
        page.shape(shape);
    }
    let font = |name: &str| {
        format!("<< /Type /Font /Subtype /Type1 /BaseFont /{name} /Encoding /WinAnsiEncoding >>").into_bytes()
    };
    let states: String = page
        .alphas
        .iter()
        .enumerate()
        .map(|(i, (fill, stroke))| {
            format!("/G{i} << /ca {:.3} /CA {:.3} >> ", f32::from(*fill) / 255.0, f32::from(*stroke) / 255.0)
        })
        .collect();
    // objects 1 catalog, 2 pages, 3 page, 4 content, 5-6 fonts, 7.. images
    let images: String = (0..page.images.len()).map(|i| format!("/I{i} {} 0 R ", 7 + i)).collect();
    let mut objects: Vec<Vec<u8>> = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {:.2} {:.2}] /Contents 4 0 R /Resources << /Font << /F1 5 0 R /F2 6 0 R >> /ExtGState << {states}>> /XObject << {images}>> >> >>",
            w * PT,
            h * PT
        )
        .into_bytes(),
        stream("", &page.content),
        font("Helvetica"),
        font("Helvetica-Bold"),
    ];
    for (jpeg, iw, ih) in &page.images {
        objects.push(stream(
            &format!("/Type /XObject /Subtype /Image /Width {iw} /Height {ih} /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /DCTDecode"),
            jpeg,
        ));
    }

    let mut out = b"%PDF-1.4\n".to_vec();
    let mut offsets = Vec::new();
    for (i, object) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n", i + 1).as_bytes());
        out.extend_from_slice(object);
        out.extend_from_slice(b"\nendobj\n");
    }
    let xref = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes());
    for at in offsets {
        out.extend_from_slice(format!("{at:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(
        format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", objects.len() + 1).as_bytes(),
    );
    out
}

// ------------------------------------------------------------------ raster

fn on_white(image: &image::DynamicImage) -> image::RgbImage {
    let rgba = image.to_rgba8();
    image::RgbImage::from_fn(rgba.width(), rgba.height(), |x, y| {
        let p = rgba.get_pixel(x, y).0;
        let a = u16::from(p[3]);
        image::Rgb([0, 1, 2].map(|k| ((u16::from(p[k]) * a + 255 * (255 - a)) / 255) as u8))
    })
}

/// Save a rendered PNG as `path`, in the format its extension names
/// (`png`, `jpg`/`jpeg`, `gif`).
pub fn write_raster(png: &[u8], path: &Path) -> Result<(), String> {
    let extension = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase();
    let image = image::load_from_memory_with_format(png, image::ImageFormat::Png)
        .map_err(|e| format!("the rendered image is not a PNG: {e}"))?;
    let result = match extension.as_str() {
        "png" => std::fs::write(path, png).map_err(|e| e.to_string()),
        "jpg" | "jpeg" | "gif" => on_white(&image).save(path).map_err(|e| e.to_string()),
        other => return Err(format!("not an image format: '{other}'")),
    };
    result.map_err(|e| format!("cannot write {}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Point, Prototype, Size, TextData};

    fn demo() -> (Document, Frames) {
        let mut doc = Document::new();
        let mut rect = Entity::new(0, EntityKind::Rect, Point::new(10., 10.), Size::new(100., 50.));
        rect.style.fill = Some([200, 60, 60, 128]);
        rect.rotation_deg = 90.0;
        doc.add(rect);
        let mut text = Entity::new(0, EntityKind::Text, Point::new(20., 90.), Size::new(0., 0.));
        text.text = Some(TextData { content: "Hello (PDF) <svg>\nsecond".into(), wrap_width: 0.0 });
        doc.add(text);
        let proto = doc.add_prototype(Prototype::default());
        let id = doc.add_root_instance(proto, [300.0, 40.0]);
        let mut frames = Frames::default();
        frames.instances.insert(
            id,
            vec![DrawCmd::Rect { x: 0., y: 0., w: 40., h: 20., fill: Some([1, 2, 3, 255]), stroke: None, stroke_width: 0., radius: 6. }],
        );
        (doc, frames)
    }

    #[test]
    fn the_scene_holds_entities_and_objects_in_world_space() {
        let (doc, frames) = demo();
        let scene = scene(&doc, &frames);
        assert_eq!(scene.len(), 4, "rect, two text lines, the object's rect");
        assert_eq!(scene[3].transform, [1.0, 0.0, 0.0, 1.0, 300.0, 40.0]);
        // the rotated rect spans 50 x 100 around its centre (60, 35)
        let (x, y, ..) = bounds(&scene[..1]);
        assert!((x - (35.0 - PAD)).abs() < 0.01 && (y - (-15.0 - PAD)).abs() < 0.01, "{x} {y}");
        let (.., w, _) = bounds(&scene);
        assert!(w > 300.0);
    }

    #[test]
    fn html_escapes_text_and_places_objects() {
        let (doc, frames) = demo();
        let page = html(&scene(&doc, &frames), "a <title>");
        assert!(page.contains("Hello (PDF) &lt;svg&gt;"));
        assert!(page.contains("<title>a &lt;title&gt;</title>"));
        assert!(page.contains("matrix(1 0 0 1 300 40)"));
    }

    #[test]
    fn pdf_is_vector_with_a_consistent_cross_reference() {
        let (doc, frames) = demo();
        let bytes = pdf(&scene(&doc, &frames));
        let text = String::from_utf8_lossy(&bytes);
        assert!(text.starts_with("%PDF-1.4") && text.ends_with("%%EOF\n"));
        assert!(text.contains("(Hello \\(PDF\\) <svg>) Tj"));
        assert!(text.contains(" c h") && !text.contains("/DCTDecode"), "curves, no page raster");
        // every offset in the table points at its object
        let xref: usize = text.rsplit("startxref\n").next().unwrap().lines().next().unwrap().parse().unwrap();
        assert!(bytes[xref..].starts_with(b"xref"));
        for (i, line) in String::from_utf8_lossy(&bytes[xref..]).lines().skip(3).take(6).enumerate() {
            let at: usize = line[..10].parse().unwrap();
            assert!(bytes[at..].starts_with(format!("{} 0 obj", i + 1).as_bytes()));
        }
    }

    #[test]
    fn rasters_are_re_encoded_by_extension() {
        let mut png = Cursor::new(Vec::new());
        image::RgbaImage::from_pixel(4, 4, image::Rgba([255, 0, 0, 255]))
            .write_to(&mut png, image::ImageFormat::Png)
            .unwrap();
        let png = png.into_inner();
        for (extension, magic) in [("png", &b"\x89PNG"[..]), ("jpg", b"\xff\xd8"), ("gif", b"GIF8")] {
            let path = std::env::temp_dir().join(format!("fc-raster-{}.{extension}", std::process::id()));
            write_raster(&png, &path).unwrap();
            assert!(std::fs::read(&path).unwrap().starts_with(magic), "{extension}");
            std::fs::remove_file(path).ok();
        }
        assert!(write_raster(&png, Path::new("/tmp/x.bmp")).is_err());
        assert!(write_raster(b"junk", Path::new("/tmp/x.png")).is_err());
    }
}
