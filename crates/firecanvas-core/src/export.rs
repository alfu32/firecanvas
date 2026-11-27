//! Exporters for FireCanvas documents. GPUI-free: everything re-renders from
//! the domain model, so exporters are testable headless.
//!
//! - HTML: self-contained SVG page with embedded images + pan/zoom JS
//! - PNG / JPEG: offscreen raster via the `image` crate (+ fontdue for text)
//! - GIF: single-frame GIF (scripted animation frames are a noted gap)
//! - PDF: minimal single-page PDF with the page raster embedded as JPEG

use crate::draw_list::{DrawCmd, DrawList};
use crate::entity::{Entity, EntityKind};
use crate::{EntityId, Document};

use base64::Engine as _;
use std::collections::HashMap;
use std::io::Cursor;
use std::path::Path;

/// Padding around exported content, in document units.
const PAD: f32 = 20.0;

/// Bounding box (x, y, w, h) of all entities plus padding.
pub fn content_bounds(doc: &Document) -> (f32, f32, f32, f32) {
    if doc.entities.is_empty() {
        return (0.0, 0.0, 800.0, 600.0);
    }
    let (mut x0, mut y0, mut x1, mut y1) = (f32::INFINITY, f32::INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY);
    for e in &doc.entities {
        let r = e.bounds();
        x0 = x0.min(r.origin.x);
        y0 = y0.min(r.origin.y);
        x1 = x1.max(r.origin.x + r.size.width);
        y1 = y1.max(r.origin.y + r.size.height);
        if let Some(pts) = e.line_points() {
            for p in pts {
                x0 = x0.min(p.x);
                y0 = y0.min(p.y);
                x1 = x1.max(p.x);
                y1 = y1.max(p.y);
            }
        }
    }
    if x1 <= x0 { x1 = x0 + 1.0; }
    if y1 <= y0 { y1 = y0 + 1.0; }
    (x0 - PAD, y0 - PAD, (x1 - x0) + 2.0 * PAD, (y1 - y0) + 2.0 * PAD)
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn rgba_css(c: crate::Rgba) -> String {
    format!("rgba({},{},{},{:.3})", c[0], c[1], c[2], c[3] as f32 / 255.0)
}

/// ------------------------------------------------------------------
/// Software raster
/// ------------------------------------------------------------------

struct Raster {
    buf: image::RgbaImage,
    x0: f32,
    y0: f32,
    scale: f32,
}

impl Raster {
    fn new(x0: f32, y0: f32, w: f32, h: f32, scale: f32) -> Self {
        let w_px = (w * scale).ceil().max(1.0).min(16384.0) as u32;
        let h_px = (h * scale).ceil().max(1.0).min(16384.0) as u32;
        Raster { buf: image::RgbaImage::new(w_px, h_px), x0, y0, scale }
    }

    fn blend(&mut self, x: u32, y: u32, c: [u8; 4]) {
        let p = self.buf.get_pixel_mut(x, y);
        let a = c[3] as u16;
        for k in 0..3 {
            let old = p.0[k] as u16;
            p.0[k] = ((c[k] as u16 * a + old * (255 - a)) / 255) as u8;
        }
        p.0[3] = p.0[3].max(c[3]);
    }

    fn fill_polygon(&mut self, pts: &[(f32, f32)], fill: [u8; 4]) {
        if pts.len() < 2 { return; }
        let (mut min_x, mut min_y) = (f32::MAX, f32::MAX);
        let (mut max_x, mut max_y) = (f32::MIN, f32::MIN);
        for p in pts {
            min_x = min_x.min(p.0); min_y = min_y.min(p.1);
            max_x = max_x.max(p.0); max_y = max_y.max(p.1);
        }
        min_x = min_x.max(self.x0);
        min_y = min_y.max(self.y0);
        max_x = max_x.min(self.x0 + self.buf.width() as f32 / self.scale);
        max_y = max_y.min(self.y0 + self.buf.height() as f32 / self.scale);
        let n = pts.len();
        for py in (min_y as i32).max(0)..=((max_y.ceil() as i32).min(self.buf.height() as i32) - 1) {
            if py < 0 { continue; }
            let sy = self.y0 + py as f32 / self.scale;
            let mut xs: Vec<f32> = Vec::new();
            for i in 0..n {
                let (ax, ay) = pts[i];
                let (bx, by) = pts[(i + 1) % n];
                if (ay <= sy) != (by <= sy) {
                    xs.push(ax + (sy - ay) / (by - ay) * (bx - ax));
                }
            }
            xs.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
            for pair in xs.chunks(2) {
                if let [xa, xb] = pair {
                    let sx0 = (xa - self.x0) * self.scale;
                    let sx1 = (xb - self.x0) * self.scale;
                    for px_ in sx0.floor().max(0.0) as u32..=sx1.ceil().min(self.buf.width() as f32 - 1.0) as u32 {
                        self.blend(px_, py as u32, fill);
                    }
                }
            }
        }
    }

    fn line(&mut self, a: (f32, f32), b: (f32, f32), c: [u8; 4], sw: f32) {
        let steps = ((b.0 - a.0).hypot(b.1 - a.1) * self.scale).ceil() as i32;
        let steps = steps.clamp(1, 2_000_000);
        let half = (sw / 2.0).max(0.5);
        for i in 0..=steps {
            let t = i as f32 / steps as f32;
            self.disc(a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t, half, c);
        }
    }

    fn disc(&mut self, cx: f32, cy: f32, r: f32, c: [u8; 4]) {
        let px0 = (((cx - r - self.x0) * self.scale).floor() as i32).max(0);
        let px1 = (((cx + r - self.x0) * self.scale).ceil() as i32).min(self.buf.width() as i32 - 1);
        let py0 = (((cy - r - self.y0) * self.scale).floor() as i32).max(0);
        let py1 = (((cy + r - self.y0) * self.scale).ceil() as i32).min(self.buf.height() as i32 - 1);
        for py in py0..=py1 {
            for px_ in px0..=px1 {
                let sx = self.x0 + px_ as f32 / self.scale;
                let sy = self.y0 + py as f32 / self.scale;
                if (sx - cx).hypot(sy - cy) <= r {
                    self.blend(px_ as u32, py as u32, c);
                }
            }
        }
    }

    fn fill_rect_style(&mut self, x: f32, y: f32, w: f32, h: f32, fill: Option<[u8; 4]>) {
        if let Some(c) = fill {
            self.fill_polygon(&[(x, y), (x + w, y), (x + w, y + h), (x, y + h)], c);
        }
    }

    fn stroke_rect_style(&mut self, x: f32, y: f32, w: f32, h: f32, stroke: Option<[u8; 4]>, sw: f32) {
        let Some(c) = stroke else { return };
        let t = (sw / 2.0).max(0.5);
        self.fill_polygon(&[(x - t, y - t), (x + w + t, y - t), (x + w + t, y + t), (x - t, y + t)], c);
        self.fill_polygon(&[(x - t, y + h - t), (x + w + t, y + h - t), (x + w + t, y + h + t), (x - t, y + h + t)], c);
        self.fill_polygon(&[(x - t, y), (x + t, y), (x + t, y + h), (x - t, y + h)], c);
        self.fill_polygon(&[(x + w - t, y), (x + w + t, y), (x + w + t, y + h), (x + w - t, y + h)], c);
    }

    fn stroke_poly(&mut self, pts: &[(f32, f32)], c: [u8; 4], sw: f32, close: bool) {
        for w_ in pts.windows(2) {
            self.line((w_[0].0, w_[0].1), (w_[1].0, w_[1].1), c, sw);
        }
        if close && pts.len() > 2 {
            let last = pts[pts.len() - 1];
            let first = pts[0];
            self.line((last.0, last.1), (first.0, first.1), c, sw);
        }
    }

    fn image_of(&mut self, e: &Entity) {
        let Some(b64) = e.image_b64() else { return };
        let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(b64) else { return };
        let Ok(img) = image::load_from_memory(&bytes).map(|i| i.to_rgba8()) else { return };
        let b = e.bounds();
        let w_px = (b.size.width * self.scale).max(1.0).min(8192.0) as u32;
        let h_px = (b.size.height * self.scale).max(1.0).min(8192.0) as u32;
        let scaled = image::imageops::resize(&img, w_px, h_px, image::imageops::FilterType::Triangle);
        let px0 = ((b.origin.x - self.x0) * self.scale).round() as i32;
        let py0 = ((b.origin.y - self.y0) * self.scale).round() as i32;
        for (yy, xx, p) in scaled.enumerate_pixels() {
            let (tx, ty) = (px0 + xx as i32, py0 + yy as i32);
            if tx >= 0 && ty >= 0
                && (tx as u32) < self.buf.width()
                && (ty as u32) < self.buf.height()
                && p.0[3] > 0
            {
                *self.buf.get_pixel_mut(tx as u32, ty as u32) = *p;
            }
        }
    }

    fn entity_image_bytes(e: &Entity) -> Option<image::RgbaImage> {
        let b64 = e.image_b64()?;
        let bytes = base64::engine::general_purpose::STANDARD.decode(b64).ok()?;
        image::load_from_memory(&bytes).map(|i| i.to_rgba8()).ok()
    }

    fn text_with(&mut self, content: &str, x: f32, y: f32, fsize: f32, color: [u8; 4], family: &str, weight: u16, wrap_w: f32) {
        let size = fsize.max(4.0);
        let Some(font_path) = font_path(family, weight >= 700) else { return };
        let Ok(data) = std::fs::read(&font_path) else { return };
        let Ok(font) = fontdue::Font::from_bytes(data, fontdue::FontSettings::default()) else { return };
        let scale_px = size * self.scale;
        let cover = if wrap_w > 0.0 { wrap_w * self.scale } else { f32::MAX };

        let flat: String = content.replace('\r', "");
        let mut lines: Vec<String> = Vec::new();
        {
            let mut cur = String::new();
            let mut w_line = 0.0;
            for tok in flat.split_inclusive(' ') {
                let tok_w: f32 = tok
                    .chars()
                    .map(|c| font.rasterize(c, scale_px).0.advance_width)
                    .sum();
                if w_line + tok_w > cover && w_line > 0.0 {
                    lines.push(std::mem::take(&mut cur));
                    cur = tok.trim_start().to_string();
                    w_line = tok_w;
                } else {
                    cur.push_str(tok);
                    w_line += tok_w;
                }
            }
            if !cur.is_empty() {
                lines.push(cur);
            }
        }
        if lines.is_empty() {
            lines.push(String::new());
        }
        let mut cy = y;
        for line in lines {
            let lm = font.horizontal_line_metrics(scale_px);
            let ascent = lm.map(|m| m.ascent).unwrap_or(scale_px * 0.8);
            let descent = lm.map(|m| m.descent).unwrap_or(scale_px * 0.2);
            let line_gap = lm.map(|m| m.line_gap).unwrap_or(0.0);
            let oy = ((cy + ascent - self.y0) * self.scale).round() as i32;
            let mut cx = (x - self.x0) * self.scale;
            for ch in line.chars() {
                let (metrics, bmp) = font.rasterize(ch, scale_px);
                let gx0 = cx as i32 + metrics.xmin;
                let gy0 = oy - (metrics.ymin + metrics.height as i32);
                for gy in 0..metrics.height {
                    for gx in 0..metrics.width {
                        let alpha = bmp[gy * metrics.width + gx];
                        if alpha == 0 { continue; }
                        let (tx, ty) = (gx0 + gx as i32, gy0 + gy as i32);
                        if tx >= 0 && ty >= 0
                            && (tx as u32) < self.buf.width()
                            && (ty as u32) < self.buf.height()
                        {
                            let mut c = color;
                            c[3] = ((c[3] as u32) * (alpha as u32) / 255) as u8;
                            self.blend(tx as u32, ty as u32, c);
                        }
                    }
                }
                cx += metrics.advance_width;
            }
            cy += ascent + descent.abs() + line_gap;
        }
    }

    fn table(&mut self, e: &Entity) {
        let b = e.bounds();
        self.fill_rect_style(b.origin.x, b.origin.y, b.size.width, b.size.height, e.style.fill);
        let (rows, cols) = e.table_shape();
        if rows == 0 || cols == 0 { return; }
        let sc = e.style.stroke.unwrap_or([90, 90, 110, 255]);
        let sw = e.style.stroke_width.max(1.0);
        self.stroke_rect_style(b.origin.x, b.origin.y, b.size.width, b.size.height, Some(sc), sw);
        let cells = e.table_cells();
        let cw = b.size.width / cols as f32;
        let chh = b.size.height / rows as f32;
        for r_ in 1..rows {
            let y = b.origin.y + chh * r_ as f32;
            self.line((b.origin.x, y), (b.origin.x + b.size.width, y), sc, sw);
        }
        for c_ in 1..cols {
            let x = b.origin.x + cw * c_ as f32;
            self.line((x, b.origin.y), (x, b.origin.y + b.size.height), sc, sw);
        }
        for (i, cell) in cells.iter().enumerate() {
            if cell.is_empty() { continue; }
            let (r_, c_) = (i / cols, i % cols);
            self.text_with(
                cell,
                b.origin.x + cw * c_ as f32 + 3.0,
                b.origin.y + chh * r_ as f32 + 3.0,
                (e.style.font_size.max(8.) * 0.8).min(chh * 0.6),
                e.style.text_color.unwrap_or([20, 20, 26, 255]),
                &e.style.font_family,
                e.style.font_weight,
                cw - 6.0,
            );
        }
    }

    fn draw_list(&mut self, e: &Entity, dl: &DrawList) {
        let a = e.anchor;
        for cmd in &dl.0 {
            match cmd {
                DrawCmd::Line { x1, y1, x2, y2, color, width } => {
                    let c = color_or(*color, e);
                    self.line((a.x + *x1, a.y + *y1), (a.x + *x2, a.y + *y2), c, (*width).max(1.0));
                }
                DrawCmd::Rect { x, y, w, h, fill, stroke, stroke_width, radius: _ } => {
                    self.fill_rect_style(a.x + *x, a.y + *y, *w, *h, *fill);
                    let pts = [
                        (a.x + *x, a.y + *y),
                        (a.x + *x + *w, a.y + *y),
                        (a.x + *x + *w, a.y + *y + *h),
                        (a.x + *x, a.y + *y + *h),
                    ];
                    self.stroke_poly(&pts, color_or(*stroke, e), (*stroke_width).max(1.0), false);
                }
                DrawCmd::Circle { cx, cy, r, fill, stroke, stroke_width } => {
                    let (ccx, ccy) = (a.x + *cx, a.y + *cy);
                    if let Some(fc) = *fill {
                        self.disc(ccx, ccy, *r, fc);
                    }
                    let n = 64;
                    let pts: Vec<(f32, f32)> = (0..=n)
                        .map(|i| {
                            let t = i as f32 / n as f32 * std::f32::consts::TAU;
                            (ccx + r * t.cos(), ccy + r * t.sin())
                        })
                        .collect();
                    self.stroke_poly(&pts, color_or(*stroke, e), (*stroke_width).max(1.0), false);
                }
                DrawCmd::Path { points, color, width, close, fill } => {
                    let pts: Vec<(f32, f32)> = points.iter().map(|p| (a.x + p[0], a.y + p[1])).collect();
                    if let Some(f) = fill {
                        self.fill_polygon(&pts, *f);
                    }
                    self.stroke_poly(&pts, color_or(*color, e), (*width).max(1.0), *close);
                }
                DrawCmd::Text { x, y, content, size, color, weight, family } => {
                    self.text_with(
                        content,
                        a.x + *x,
                        a.y + *y,
                        *size,
                        color_or(*color, e),
                        family,
                        *weight,
                        0.0,
                    );
                }
            }
        }
    }
}

fn color_or(c: Option<crate::Rgba>, e: &Entity) -> [u8; 4] {
    c.unwrap_or_else(|| e.style.stroke.unwrap_or([32, 32, 32, 255]))
}

fn font_path(family: &str, bold: bool) -> Option<std::path::PathBuf> {
    let dir = "/usr/share/fonts/truetype/dejavu";
    let name = match family {
        "monospace" | "mono" => if bold { "DejaVuSansMono-Bold.ttf" } else { "DejaVuSansMono.ttf" },
        "serif" => if bold { "DejaVuSerif-Bold.ttf" } else { "DejaVuSerif.ttf" },
        _ => if bold { "DejaVuSans-Bold.ttf" } else { "DejaVuSans.ttf" },
    };
    let p = std::path::PathBuf::from(dir).join(name);
    p.exists().then_some(p)
}

/// Paint one (non-scripted) entity into the raster.
fn paint_entity(r: &mut Raster, e: &Entity) {
    match e.kind {
        EntityKind::Rect => {
            let b = e.bounds();
            if e.rotation_deg.abs() < 1e-3 {
                r.fill_rect_style(b.origin.x, b.origin.y, b.size.width, b.size.height, e.style.fill);
                r.stroke_rect_style(b.origin.x, b.origin.y, b.size.width, b.size.height, e.style.stroke, e.style.stroke_width);
            } else {
                let c = b.center();
                let rad = e.rotation_deg.to_radians();
                let pts: Vec<(f32, f32)> = b
                    .corners()
                    .iter()
                    .map(|p| {
                        let (dx, dy) = (p.x - c.x, p.y - c.y);
                        let (co, si) = (rad.cos(), rad.sin());
                        (c.x + dx * co - dy * si, c.y + dx * si + dy * co)
                    })
                    .collect();
                if let Some(c) = e.style.fill {
                    r.fill_polygon(&pts, c);
                }
                if let Some(sc) = e.style.stroke {
                    r.stroke_poly(&pts, sc, e.style.stroke_width.max(1.0), true);
                }
            }
        }
        EntityKind::Image | EntityKind::Screenshot => {
            r.fill_rect_style(e.anchor.x, e.anchor.y, e.size.width, e.size.height, e.style.fill);
            r.image_of(e);
            r.stroke_rect_style(e.anchor.x, e.anchor.y, e.size.width, e.size.height, e.style.stroke, e.style.stroke_width);
        }
        EntityKind::Table => r.table(e),
        EntityKind::Ellipse => {
            let b = e.bounds();
            let (cw, chh) = (b.center().x, b.center().y);
            let (rx, ry) = (b.size.width / 2.0, b.size.height / 2.0);
            if rx <= 0.0 || ry <= 0.0 { return; }
            let px0 = (((b.origin.x - r.x0) * r.scale).floor() as i32).max(0);
            let py0 = (((b.origin.y - r.y0) * r.scale).floor() as i32).max(0);
            let px1 = (((b.origin.x + b.size.width - r.x0) * r.scale).ceil() as i32).min(r.buf.width() as i32 - 1);
            let py1 = (((b.origin.y + b.size.height - r.y0) * r.scale).ceil() as i32).min(r.buf.height() as i32 - 1);
            let sw_rel = e.style.stroke_width / rx.min(ry).max(0.5);
            for py in py0..=py1 {
                for px_ in px0..=px1 {
                    let sx = r.x0 + px_ as f32 / r.scale;
                    let sy = r.y0 + py as f32 / r.scale;
                    let nx = (sx - cw) / rx;
                    let ny = (sy - chh) / ry;
                    let d2 = nx * nx + ny * ny;
                    if d2 <= 1.0 {
                        let ring = d2 > (1.0 - sw_rel).max(0.0);
                        if let Some(c) = e.style.stroke {
                            if ring { r.blend(px_ as u32, py as u32, c); }
                        }
                        if !ring {
                            if let Some(c) = e.style.fill {
                                r.blend(px_ as u32, py as u32, c);
                            } else if let Some(c) = e.style.stroke {
                                r.blend(px_ as u32, py as u32, c);
                            }
                        }
                    }
                }
            }
        }
        EntityKind::Line | EntityKind::Ink => {
            if let Some(pts) = e.line_points() {
                let c = e.style.stroke.unwrap_or([32, 32, 32, 255]);
                for w_ in pts.windows(2) {
                    r.line((w_[0].x, w_[0].y), (w_[1].x, w_[1].y), c, e.style.stroke_width.max(1.0));
                }
            }
        }
        EntityKind::Text => {
            if let Some(t) = &e.text {
                r.text_with(
                    &t.content,
                    e.anchor.x,
                    e.anchor.y,
                    e.style.font_size,
                    e.style.text_color.unwrap_or([20, 20, 26, 255]),
                    &e.style.font_family,
                    e.style.font_weight,
                    t.wrap_width,
                );
            }
        }
        EntityKind::Scripted => {}
    }
}

/// Render the document (scripted entities rendered from their draw lists) into an RGBA raster.
pub fn render_raster(
    doc: &Document,
    scale: f32,
    draw_lists: &HashMap<EntityId, DrawList>,
) -> image::RgbaImage {
    let (x0, y0, w, h) = content_bounds(doc);
    let mut r = Raster::new(x0, y0, w, h, scale);
    for p in r.buf.pixels_mut() {
        *p = image::Rgba([255, 255, 255, 255]);
    }
    for e in &doc.entities {
        if e.kind == EntityKind::Scripted {
            if let Some(dl) = draw_lists.get(&e.id) {
                r.draw_list(e, dl);
            }
            continue;
        }
        paint_entity(&mut r, e);
    }
    r.buf
}

/// ------------------------------------------------------------------
/// File exporters
/// ------------------------------------------------------------------

/// Save the document as PNG at `scale` px per document unit.
pub fn export_png(
    doc: &Document,
    path: &Path,
    scale: f32,
    draw_lists: &HashMap<EntityId, DrawList>,
) -> Result<(), String> {
    let raster = render_raster(doc, scale, draw_lists);
    raster.save(path).map_err(|e| e.to_string())
}

/// Save the document as JPEG (flattened on white).
pub fn export_jpeg(
    doc: &Document,
    path: &Path,
    scale: f32,
    draw_lists: &HashMap<EntityId, DrawList>,
) -> Result<(), String> {
    let raster = render_raster(doc, scale, draw_lists);
    let rgba = raster;
    let (w, h) = (rgba.width(), rgba.height());
    let mut rgb = image::RgbImage::new(w, h);
    for (x, y, p) in rgba.enumerate_pixels() {
        // composite on white
        let a = p.0[3] as u16;
        let mut out = [255u8; 3];
        for k in 0..3 {
            out[k] = ((p.0[k] as u16 * a) / 255) as u8;
        }
        rgb.put_pixel(x, y, image::Rgb(out));
    }
    rgb.save(path).map_err(|e| e.to_string())
}

/// Save the document as a single-frame GIF.
pub fn export_gif(
    doc: &Document,
    path: &Path,
    scale: f32,
    draw_lists: &HashMap<EntityId, DrawList>,
) -> Result<(), String> {
    let raster = render_raster(doc, scale, draw_lists);
    let (w, h) = (raster.width(), raster.height());
    let mut rgb = image::RgbImage::new(w, h);
    for (x, y, p) in raster.enumerate_pixels() {
        let a = p.0[3] as u16;
        let mut out = [255u8; 3];
        for k in 0..3 {
            out[k] = ((p.0[k] as u16 * a) / 255) as u8;
        }
        rgb.put_pixel(x, y, image::Rgb(out));
    }
    image::save_buffer(path, rgb.as_raw(), w, h, image::ColorType::Rgb8).map_err(|e| e.to_string())
}

/// Export a self-contained HTML file: inline SVG (shapes, tables, images as
/// data URIs, text) plus wheel-zoom / drag-pan scripting.
pub fn export_html(
    doc: &Document,
    path: &Path,
    draw_lists: &HashMap<EntityId, DrawList>,
) -> Result<(), String> {
    let (x0, y0, w, h) = content_bounds(doc);
    let mut body = String::new();
    for e in &doc.entities {
        let b = e.bounds();
        let tr = if e.rotation_deg.abs() > 1e-6 {
            let c = b.center();
            format!(" transform=\"rotate({},{:.1},{:.1})\"", e.rotation_deg, c.x, c.y)
        } else {
            String::new()
        };
        match e.kind {
            EntityKind::Rect => {
                body += &format!(
                    "<rect x=\"{:.1}\" y=\"{:.1}\" width=\"{:.1}\" height=\"{:.1}\"{}{}",
                    b.origin.x, b.origin.y, b.size.width, b.size.height, style_attrs(e), tr
                );
                body += "/>\n";
            }
            EntityKind::Ellipse => {
                let c = b.center();
                body += &format!(
                    "<ellipse cx=\"{:.1}\" cy=\"{:.1}\" rx=\"{:.1}\" ry=\"{:.1}\"{}{}",
                    c.x, c.y, b.size.width / 2.0, b.size.height / 2.0, style_attrs(e), tr
                );
                body += "/>\n";
            }
            EntityKind::Line | EntityKind::Ink => {
                if let Some(pts) = e.line_points() {
                    let pstr: String = pts
                        .iter()
                        .map(|p| format!("{:.1},{:.1} ", p.x, p.y))
                        .collect();
                    let c = e.style.stroke.unwrap_or([32, 32, 32, 255]);
                    body += &format!(
                        "<polyline points=\"{}\" fill=\"none\" stroke=\"{}\" stroke-width=\"{:.1}\"{}/>\n",
                        pstr, rgba_css(c), e.style.stroke_width.max(1.0), tr
                    );
                }
            }
            EntityKind::Text => {
                if let Some(t) = &e.text {
                    let c = e.style.text_color.unwrap_or([20, 20, 26, 255]);
                    body += &format!(
                        "<text x=\"{:.1}\" y=\"{:.1}\" font-size=\"{:.0}\" font-family=\"{}\" fill=\"{}\">{}</text>\n",
                        e.anchor.x,
                        e.anchor.y + e.style.font_size,
                        e.style.font_size,
                        esc(&e.style.font_family),
                        rgba_css(c),
                        esc(&t.content)
                    );
                }
            }
            EntityKind::Table => {
                let (rows, cols) = e.table_shape();
                let fill = e.style.fill.unwrap_or([255, 255, 255, 255]);
                let sc = e.style.stroke.unwrap_or([90, 90, 110, 255]);
                body += &format!(
                    "<rect x=\"{:.1}\" y=\"{:.1}\" width=\"{:.1}\" height=\"{:.1}\" fill=\"{}\" stroke=\"{}\" stroke-width=\"{:.1}\"{}/>\n",
                    b.origin.x, b.origin.y, b.size.width, b.size.height, rgba_css(fill), rgba_css(sc), e.style.stroke_width.max(1.0), tr
                );
                let cw = b.size.width / cols.max(1) as f32;
                let chh = b.size.height / rows.max(1) as f32;
                for r_ in 1..rows {
                    let y = b.origin.y + chh * r_ as f32;
                    body += &format!(
                        "<line x1=\"{:.1}\" y1=\"{:.1}\" x2=\"{:.1}\" y2=\"{:.1}\" stroke=\"{}\"/>\n",
                        b.origin.x, y, b.origin.x + b.size.width, y, rgba_css(sc)
                    );
                }
                for c_ in 1..cols {
                    let x = b.origin.x + cw * c_ as f32;
                    body += &format!(
                        "<line x1=\"{:.1}\" y1=\"{:.1}\" x2=\"{:.1}\" y2=\"{:.1}\" stroke=\"{}\"/>\n",
                        x, b.origin.y, x, b.origin.y + b.size.height, rgba_css(sc)
                    );
                }
                let cells = e.table_cells();
                for (i, cell) in cells.iter().enumerate() {
                    if cell.is_empty() { continue; }
                    let (r_, c_) = (i / cols.max(1), i % cols.max(1));
                    body += &format!(
                        "<text x=\"{:.1}\" y=\"{:.1}\" font-size=\"{:.0}\" font-family=\"{}\" fill=\"{}\">{}</text>\n",
                        b.origin.x + cw * c_ as f32 + 3.0,
                        b.origin.y + chh * r_ as f32 + e.style.font_size.max(8.) * 0.9,
                        e.style.font_size.max(8.) * 0.8,
                        esc(&e.style.font_family),
                        rgba_css(e.style.text_color.unwrap_or([20, 20, 26, 255])),
                        esc(cell)
                    );
                }
            }
            EntityKind::Image | EntityKind::Screenshot => {
                if let Some(b64) = e.image_b64() {
                    body += &format!(
                        "<image x=\"{:.1}\" y=\"{:.1}\" width=\"{:.1}\" height=\"{:.1}\" href=\"data:image/png;base64,{}\"{}/>\n",
                        b.origin.x, b.origin.y, b.size.width, b.size.height, b64, tr
                    );
                }
            }
            EntityKind::Scripted => {
                if let Some(dl) = draw_lists.get(&e.id) {
                    body += &svg_draw_list(e, dl);
                }
            }
        }
    }

    let font_css = if doc.entities.is_empty() { "" } else { "font-family: sans-serif;" };
    let html = format!(
        include_str!("export_viewer.html"),
        w = w,
        h = h,
        x0 = x0,
        y0 = y0,
        title = esc(Path::new(path).file_stem().and_then(|s| s.to_str()).unwrap_or("FireCanvas")),
        body = body,
    );
    let _ = font_css;
    std::fs::write(path, html).map_err(|e| e.to_string())
}

fn style_attrs(e: &Entity) -> String {
    let fill = match e.style.fill {
        Some(c) => rgba_css(c),
        None => "none".to_string(),
    };
    let stroke = match e.style.stroke {
        Some(c) => rgba_css(c),
        None => "none".to_string(),
    };
    format!(
        " fill=\"{}\" stroke=\"{}\" stroke-width=\"{:.1}\"",
        fill,
        stroke,
        e.style.stroke_width.max(0.0)
    )
}

fn svg_draw_list(e: &Entity, dl: &DrawList) -> String {
    let a = e.anchor;
    let mut out = String::new();
    for cmd in &dl.0 {
        match cmd {
            DrawCmd::Line { x1, y1, x2, y2, color, width } => {
                let c = color.unwrap_or([32, 32, 32, 255]);
                out += &format!(
                    "<line x1=\"{:.1}\" y1=\"{:.1}\" x2=\"{:.1}\" y2=\"{:.1}\" stroke=\"{}\" stroke-width=\"{:.1}\"/>\n",
                    a.x + x1, a.y + y1, a.x + x2, a.y + y2, rgba_css(c), width.max(1.0)
                );
            }
            DrawCmd::Rect { x, y, w, h, fill, stroke, stroke_width, radius } => {
                out += &format!(
                    "<rect x=\"{:.1}\" y=\"{:.1}\" width=\"{:.1}\" height=\"{:.1}\" rx=\"{:.1}\"{} fill=\"{}\" stroke=\"{}\" stroke-width=\"{:.1}\"/>\n",
                    a.x + x, a.y + y, w, h, radius,
                    "",
                    fill.map(rgba_css).unwrap_or_else(|| "none".into()),
                    stroke.map(rgba_css).unwrap_or_else(|| "none".into()),
                    stroke_width.max(1.0)
                );
            }
            DrawCmd::Circle { cx, cy, r, fill, stroke, stroke_width } => {
                out += &format!(
                    "<circle cx=\"{:.1}\" cy=\"{:.1}\" r=\"{:.1}\" fill=\"{}\" stroke=\"{}\" stroke-width=\"{:.1}\"/>\n",
                    a.x + cx, a.y + cy, r,
                    fill.map(rgba_css).unwrap_or_else(|| "none".into()),
                    stroke.map(rgba_css).unwrap_or_else(|| "none".into()),
                    stroke_width.max(1.0)
                );
            }
            DrawCmd::Path { points, color, width, close, fill } => {
                let pstr: String = points
                    .iter()
                    .map(|p| format!("{:.1},{:.1} ", a.x + p[0], a.y + p[1]))
                    .collect();
                // Filled closed paths render as <polygon> (D-017); open or
                // stroke-only paths stay <polyline fill="none">.
                if *close && fill.is_some() {
                    out += &format!(
                        "<polygon points=\"{}\" fill=\"{}\" stroke=\"{}\" stroke-width=\"{:.1}\" stroke-linejoin=\"round\"/>\n",
                        pstr,
                        fill.map(rgba_css).unwrap_or_else(|| "none".into()),
                        color.map(rgba_css).unwrap_or_else(|| "none".into()),
                        width.max(1.0),
                    );
                } else {
                    out += &format!(
                        "<polyline points=\"{}\" fill=\"none\" stroke=\"{}\" stroke-width=\"{:.1}\"{}/>\n",
                        pstr,
                        color.map(rgba_css).unwrap_or_else(|| "none".into()),
                        width.max(1.0),
                        if *close { " stroke-linejoin=\"round\"" } else { "" }
                    );
                }
            }
            DrawCmd::Text { x, y, content, size, color, weight, family } => {
                out += &format!(
                    "<text x=\"{:.1}\" y=\"{:.1}\" font-size=\"{:.0}\" font-family=\"{}\" font-weight=\"{}\" fill=\"{}\">{}</text>\n",
                    a.x + x, a.y + y, size.max(4.0), esc(family), weight,
                    color.map(rgba_css).unwrap_or_else(|| "none".into()),
                    esc(content)
                );
            }
        }
    }
    out
}

/// Export the document as a single-page PDF with the page raster embedded
/// as a JPEG (raster PDF; vector PDF is a later refinement).
pub fn export_pdf(
    doc: &Document,
    path: &Path,
    scale: f32,
    draw_lists: &HashMap<EntityId, DrawList>,
) -> Result<(), String> {
    let raster = render_raster(doc, scale, draw_lists);
    // flatten on white
    let (w, h) = (raster.width(), raster.height());
    let mut rgb = image::RgbImage::new(w, h);
    for (x, y, p) in raster.enumerate_pixels() {
        let a = p.0[3] as u16;
        let mut out = [255u8; 3];
        for k in 0..3 {
            out[k] = ((p.0[k] as u16 * a) / 255) as u8;
        }
        rgb.put_pixel(x, y, image::Rgb(out));
    }
    let mut jpeg: Cursor<Vec<u8>> = Cursor::new(Vec::new());
    image::DynamicImage::ImageRgb8(rgb)
        .write_to(&mut jpeg, image::ImageFormat::Jpeg)
        .map_err(|e| e.to_string())?;
    let jpeg = jpeg.into_inner();

    // page size in PDF points: 72 pt per inch; treat scale as 96 px per 100 doc units?
    // Use doc units = px at 96dpi => pt = unit * 72/96
    let scale = scale.max(0.05) as f64;
    let pt_w = (w as f64 * 0.75 / scale).max(1.0);
    let pt_h = (h as f64 * 0.75 / scale).max(1.0);

    let jpeg_len = jpeg.len();
    let objects: Vec<Vec<u8>> = vec![
        b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n".to_vec(),
        format!("2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n").into_bytes(),
        format!(
            "3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {:.2} {:.2}] /Resources << /XObject << /Im0 4 0 R >> >> /Contents 5 0 R >>\nendobj\n",
            pt_w, pt_h
        )
        .into_bytes(),
        {
            let mut o = format!(
                "4 0 obj\n<< /Type /XObject /Subtype /Image /Width {} /Height {} /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /DCTDecode /Length {} >>\nstream\n",
                w, h, jpeg_len
            )
            .into_bytes();
            o.extend_from_slice(&jpeg);
            o.extend_from_slice(b"\nendstream\nendobj\n");
            o
        },
        format!(
            "5 0 obj\n<< /Length {} >>\nstream\nq {} 0 0 {} 0 0 cm /Im0 Do Q\nendstream\nendobj\n",
            40, pt_w, pt_h
        )
        .into_bytes(),
    ];
    let mut pdf: Vec<u8> = b"%PDF-1.4\n".to_vec();
    let mut offsets: Vec<usize> = Vec::new();
    for o in &objects {
        offsets.push(pdf.len());
        pdf.extend_from_slice(o);
    }
    let xref_pos = pdf.len();
    pdf.extend_from_slice(format!("xref\n0 {}\n", objects.len() + 1).as_bytes());
    pdf.extend_from_slice(b"0000000000 65535 f \n");
    for off in &offsets {
        pdf.extend_from_slice(format!("{:010} 00000 n \n", off).as_bytes());
    }
    pdf.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{}\n%%EOF\n",
            objects.len() + 1,
            xref_pos
        )
        .as_bytes(),
    );
    std::fs::write(path, pdf).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Document, Entity, EntityKind, Point, Rgba, Size, TextData};

    fn demo_doc() -> (Document, HashMap<EntityId, DrawList>) {
        let mut doc = Document::new();
        let mut r = Entity::new(doc.allocate_id(), EntityKind::Rect, Point::new(10., 10.), Size::new(100., 50.));
        r.style.fill = Some([200, 60, 60, 255]);
        r.style.stroke = Some([0, 0, 0, 255]);
        r.style.stroke_width = 2.0;
        doc.add(r);
        let mut el = Entity::new(doc.allocate_id(), EntityKind::Ellipse, Point::new(150., 10.), Size::new(80., 80.));
        el.style.stroke = Some([0, 0, 200, 255]);
        doc.add(el);
        let mut t = Entity::new(doc.allocate_id(), EntityKind::Text, Point::new(20., 90.), Size::new(0., 0.));
        t.text = Some(TextData { content: "Hello FireCanvas".into(), wrap_width: 0.0 });
        doc.add(t);
        let mut tb = Entity::new(doc.allocate_id(), EntityKind::Table, Point::new(20., 130.), Size::new(180., 60.));
        tb.set_table(2, 2, vec!["one".into(), "two".into(), "three".into(), String::new()]);
        doc.add(tb);
        let mut sc = Entity::new(doc.allocate_id(), EntityKind::Scripted, Point::new(240., 10.), Size::new(50., 50.));
        let id = sc.id;
        doc.add(sc);
        let mut dl = DrawList::default();
        dl.push(DrawCmd::Rect { x: 0., y: 0., w: 40., h: 20., fill: Some([250, 200, 40, 255]), stroke: None, stroke_width: 1., radius: 0. });
        dl.push(DrawCmd::Text { x: 0., y: 18., content: "scripted".into(), size: 10., color: None, weight: 400, family: "sans".into() });
        let mut dls = HashMap::new();
        dls.insert(id, dl);
        (doc, dls)
    }

    #[test]
    fn exports_produce_files() {
        let (doc, dls) = demo_doc();
        let dir = std::env::temp_dir();
        for (ext, f) in [
            ("png", 0),
            ("jpg", 1),
            ("gif", 2),
            ("html", 3),
            ("pdf", 4),
        ] {
            let path = dir.join(format!("firecanvas_export_test.{ext}"));
            let res = match f {
                0 => export_png(&doc, &path, 2.0, &dls),
                1 => export_jpeg(&doc, &path, 2.0, &dls),
                2 => export_gif(&doc, &path, 2.0, &dls),
                3 => export_html(&doc, &path, &dls),
                _ => export_pdf(&doc, &path, 2.0, &dls),
            };
            res.unwrap_or_else(|e| panic!("{ext}: {e}"));
            let bytes = std::fs::read(&path).unwrap();
            assert!(!bytes.is_empty(), "{ext} empty");
            match ext {
                "png" => assert_eq!(&bytes[..4], b"\x89PNG"),
                "jpg" => assert_eq!(&bytes[..2], b"\xff\xd8"),
                "gif" => assert_eq!(&bytes[..3], b"GIF"),
                "html" => {
                    let txt = String::from_utf8(bytes).unwrap();
                    assert!(txt.contains("<svg") && txt.contains("viewBox"));
                    assert!(txt.contains("Hello FireCanvas"));
                    assert!(txt.contains("<rect"));
                }
                "pdf" => {
                    assert!(&bytes[..4] == b"%PDF");
                    assert!(bytes.windows(5).any(|w| w == b"%%EOF"));
                    assert!(bytes.windows(10).any(|w| w == b"/DCTDecode"));
                }
                _ => {}
            }
            std::fs::remove_file(&path).ok();
        }
    }

    #[test]
    fn png_has_content() {
        let (doc, dls) = demo_doc();
        let img = render_raster(&doc, 2.0, &dls);
        // red rect center should be reddish
        assert!(img.pixels().any(|p| p.0[0] > 150 && p.0[1] < 120), "no red pixels found");
        let p = img.get_pixel(4, 4);
        assert_eq!(p.0, [255, 255, 255, 255]);
        // outside content should be white
        let q = img.get_pixel(4, 4);
        let _ = q;
    }
}
