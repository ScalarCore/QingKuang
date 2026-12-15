//! Software rendering of annotation marks (Linux). Mirrors the GDI+ painter in
//! `annotations.rs`: same stroke widths, arrow outline, 14 px mosaic blocks and
//! text shadow.
use crate::marks::{Mark, Pt, Rect, Tool};
use ab_glyph::{Font, FontVec, PxScale, ScaleFont};
use std::{fs, process::Command};
use tiny_skia::{
    FillRule, LineCap, LineJoin, Paint, PathBuilder, Pixmap, PremultipliedColorU8, Stroke,
    Transform,
};

const MOSAIC_BLOCK: i32 = 14;

pub(crate) fn paint_color(rgb: u32, alpha: u8) -> Paint<'static> {
    let mut paint = Paint::default();
    paint.set_color_rgba8((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8, alpha);
    paint.anti_alias = true;
    paint
}

fn round_stroke(width: f32) -> Stroke {
    Stroke {
        width,
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        ..Stroke::default()
    }
}

fn luma(rgb: u32) -> u32 {
    let (r, g, b) = ((rgb >> 16) & 255, (rgb >> 8) & 255, rgb & 255);
    (299 * r + 587 * g + 114 * b) / 1000
}

/// A CJK-capable system font, found with fontconfig, or common paths.
fn system_font() -> Option<FontVec> {
    let mut candidates: Vec<(String, u32)> = Vec::new();
    for pattern in ["sans-serif:lang=zh-cn", "sans-serif"] {
        if let Ok(o) = Command::new("fc-match")
            .args(["-f", "%{file}\n%{index}", pattern])
            .output()
        {
            let out = String::from_utf8_lossy(&o.stdout).into_owned();
            let mut lines = out.lines();
            if let (true, Some(file)) = (o.status.success(), lines.next()) {
                let index = lines
                    .next()
                    .and_then(|i| i.trim().parse().ok())
                    .unwrap_or(0);
                candidates.push((file.to_owned(), index));
            }
        }
    }
    for path in [
        "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/google-noto-cjk/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/truetype/wqy/wqy-microhei.ttc",
        "/usr/share/fonts/truetype/wqy/wqy-zenhei.ttc",
        "/usr/share/fonts/wenquanyi/wqy-zenhei/wqy-zenhei.ttc",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
    ] {
        candidates.push((path.into(), 0));
    }
    candidates
        .into_iter()
        .find_map(|(path, index)| FontVec::try_from_vec_and_index(fs::read(path).ok()?, index).ok())
}

pub(crate) struct Painter {
    font: Option<FontVec>,
}

impl Painter {
    pub(crate) fn new() -> Self {
        Self {
            font: system_font(),
        }
    }
    #[cfg(test)]
    pub(crate) fn without_font() -> Self {
        Self { font: None }
    }
    pub(crate) fn has_font(&self) -> bool {
        self.font.is_some()
    }

    /// `px` is the em size, like a GDI+ font size in pixels.
    fn scale(font: &FontVec, px: f32) -> PxScale {
        let em = font.units_per_em().unwrap_or(1000.0);
        PxScale::from(px * font.height_unscaled() / em)
    }

    fn line_width(font: &FontVec, px: f32, line: &str) -> f32 {
        let f = font.as_scaled(Self::scale(font, px));
        let mut width = 0.0;
        let mut prev = None;
        for c in line.chars() {
            let id = f.glyph_id(c);
            if let Some(p) = prev {
                width += f.kern(p, id);
            }
            width += f.h_advance(id);
            prev = Some(id);
        }
        width
    }

    pub(crate) fn line_height(&self, px: f32) -> f32 {
        self.font.as_ref().map_or(px * 1.3, |font| {
            let f = font.as_scaled(Self::scale(font, px));
            f.ascent() - f.descent() + f.line_gap()
        })
    }

    /// Width and height of the text box; empty text still has one line.
    pub(crate) fn measure(&self, text: &str, px: f32) -> (i32, i32) {
        let lines = text.split('\n').count().max(1) as f32;
        let height = (self.line_height(px) * lines).ceil() as i32;
        let width = self.font.as_ref().map_or(0.0, |font| {
            text.split('\n')
                .map(|l| Self::line_width(font, px, l))
                .fold(0.0, f32::max)
        });
        (width.ceil() as i32, height)
    }

    /// Caret position (x offset, line index) after `prefix`.
    pub(crate) fn caret(&self, prefix: &str, px: f32) -> (f32, usize) {
        let line = prefix.rsplit('\n').next().unwrap_or("");
        let x = self
            .font
            .as_ref()
            .map_or(0.0, |f| Self::line_width(f, px, line));
        (x, prefix.matches('\n').count())
    }

    fn fill_text(
        &self,
        canvas: &mut Pixmap,
        text: &str,
        px: f32,
        (x, y): (f32, f32),
        (rgb, alpha): (u32, u8),
    ) {
        let Some(font) = &self.font else { return };
        let f = font.as_scaled(Self::scale(font, px));
        let line_height = f.ascent() - f.descent() + f.line_gap();
        let (w, h) = (canvas.width() as i32, canvas.height() as i32);
        let pixels = canvas.pixels_mut();
        let rgba = [(rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8];
        for (row, line) in text.split('\n').enumerate() {
            let baseline = y + f.ascent() + line_height * row as f32;
            let mut pen = x;
            let mut prev = None;
            for c in line.chars() {
                let id = f.glyph_id(c);
                if let Some(p) = prev {
                    pen += f.kern(p, id);
                }
                prev = Some(id);
                let glyph = id.with_scale_and_position(f.scale(), ab_glyph::point(pen, baseline));
                pen += f.h_advance(id);
                let Some(outline) = font.outline_glyph(glyph) else {
                    continue;
                };
                let b = outline.px_bounds();
                outline.draw(|gx, gy, cov| {
                    let (px_, py_) = (b.min.x as i32 + gx as i32, b.min.y as i32 + gy as i32);
                    if px_ < 0 || py_ < 0 || px_ >= w || py_ >= h {
                        return;
                    }
                    let a = cov.clamp(0.0, 1.0) * f32::from(alpha) / 255.0;
                    if a <= 0.0 {
                        return;
                    }
                    let dst = &mut pixels[(py_ * w + px_) as usize];
                    let mix =
                        |s: u8, d: u8| (f32::from(s) * a + f32::from(d) * (1.0 - a)).round() as u8;
                    let out_a = mix(255, dst.alpha());
                    let ch = |s: u8, d: u8| mix(s, d).min(out_a);
                    if let Some(c) = PremultipliedColorU8::from_rgba(
                        ch(rgba[0], dst.red()),
                        ch(rgba[1], dst.green()),
                        ch(rgba[2], dst.blue()),
                        out_a,
                    ) {
                        *dst = c;
                    }
                });
            }
        }
    }

    pub(crate) fn draw_text(&self, canvas: &mut Pixmap, text: &str, pos: Pt, px: f32, rgb: u32) {
        let shadow = if luma(rgb) > 180 {
            (0x000000, 0x64)
        } else {
            (0xffffff, 0x3c)
        };
        let (x, y) = (pos.x as f32, pos.y as f32);
        self.fill_text(canvas, text, px, (x + 1.0, y + 1.0), shadow);
        self.fill_text(canvas, text, px, (x, y), (rgb, 255));
    }

    /// Draws one mark in image coordinates. `source` is the unannotated image,
    /// sampled by the mosaic tool; `draft` outlines a mosaic still being drawn.
    pub(crate) fn paint(&self, canvas: &mut Pixmap, source: &Pixmap, mark: &Mark, draft: bool) {
        if mark.tool == Tool::Text {
            self.draw_text(
                canvas,
                &mark.text,
                mark.text_pos,
                mark.text_px(),
                mark.color,
            );
            return;
        }
        let Some((&first, &last)) = mark.points.first().zip(mark.points.last()) else {
            return;
        };
        let at = |p: Pt| (p.x as f32, p.y as f32);
        let stroke = mark.stroke() as f32;
        let paint = paint_color(mark.color, 255);
        let id = Transform::identity();
        match mark.tool {
            Tool::Mosaic if mark.points.len() > 1 => {
                mosaic(canvas, source, Rect::span(first, last), draft)
            }
            Tool::Arrow if mark.points.len() > 1 => {
                if let Some(path) = arrow(at(first), at(last), stroke) {
                    canvas.fill_path(&path, &paint, FillRule::EvenOdd, id, None);
                }
            }
            Tool::Pen if mark.points.len() == 1 => {
                let (x, y) = at(first);
                if let Some(path) = PathBuilder::from_circle(x, y, stroke / 2.0) {
                    canvas.fill_path(&path, &paint, FillRule::Winding, id, None);
                }
            }
            Tool::Pen => {
                let mut pb = PathBuilder::new();
                let (x, y) = at(first);
                pb.move_to(x, y);
                for &p in &mark.points[1..] {
                    let (x, y) = at(p);
                    pb.line_to(x, y);
                }
                if let Some(path) = pb.finish() {
                    canvas.stroke_path(&path, &paint, &round_stroke(stroke), id, None);
                }
            }
            Tool::Rectangle | Tool::Ellipse if mark.points.len() > 1 => {
                let r = Rect::span(first, last);
                let Some(rect) = tiny_skia::Rect::from_ltrb(
                    r.left as f32,
                    r.top as f32,
                    r.right.max(r.left + 1) as f32,
                    r.bottom.max(r.top + 1) as f32,
                ) else {
                    return;
                };
                let path = if mark.tool == Tool::Rectangle {
                    Some(PathBuilder::from_rect(rect))
                } else {
                    PathBuilder::from_oval(rect)
                };
                if let Some(path) = path {
                    canvas.stroke_path(&path, &paint, &round_stroke(stroke), id, None);
                }
            }
            _ => {}
        }
    }

    /// The image with every mark drawn on it, for copying or saving.
    pub(crate) fn render(&self, base: &Pixmap, marks: &[Mark]) -> Pixmap {
        let mut out = base.clone();
        for mark in marks {
            self.paint(&mut out, base, mark, false);
        }
        out
    }
}

/// Same outline as the GDI+ arrow: tapered shaft with a notched head.
fn arrow(a: (f32, f32), b: (f32, f32), stroke: f32) -> Option<tiny_skia::Path> {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len = dx.hypot(dy);
    if len < 3.0 {
        return None;
    }
    let (ux, uy) = (dx / len, dy / len);
    let (px, py) = (-uy, ux);
    let head = (stroke * 5.0 + 10.0).max(15.0).min(len * 0.45);
    let wide = head * 0.36;
    let neck = (stroke * 0.92).max(1.8);
    let base = (b.0 - ux * head, b.1 - uy * head);
    let notch = (b.0 - ux * head * 0.80, b.1 - uy * head * 0.80);
    let mut pb = PathBuilder::new();
    pb.move_to(a.0, a.1);
    pb.line_to(notch.0 + px * neck, notch.1 + py * neck);
    pb.line_to(base.0 + px * wide, base.1 + py * wide);
    pb.line_to(b.0, b.1);
    pb.line_to(base.0 - px * wide, base.1 - py * wide);
    pb.line_to(notch.0 - px * neck, notch.1 - py * neck);
    pb.close();
    pb.finish()
}

/// 14 px blocks aligned to the image, each filled with its average colour.
fn mosaic(canvas: &mut Pixmap, source: &Pixmap, r: Rect, draft: bool) {
    let (w, h) = (source.width() as i32, source.height() as i32);
    if canvas.width() as i32 != w || canvas.height() as i32 != h {
        return;
    }
    let valid = Rect::new(r.left.max(0), r.top.max(0), r.right.min(w), r.bottom.min(h));
    if valid.is_empty() {
        return;
    }
    let src = source.pixels();
    let dst = canvas.pixels_mut();
    for by in valid.top / MOSAIC_BLOCK..=(valid.bottom - 1) / MOSAIC_BLOCK {
        let (y0, y1) = (
            valid.top.max(by * MOSAIC_BLOCK),
            valid.bottom.min((by + 1) * MOSAIC_BLOCK),
        );
        for bx in valid.left / MOSAIC_BLOCK..=(valid.right - 1) / MOSAIC_BLOCK {
            let (x0, x1) = (
                valid.left.max(bx * MOSAIC_BLOCK),
                valid.right.min((bx + 1) * MOSAIC_BLOCK),
            );
            let mut sums = [0u32; 3];
            for y in y0..y1 {
                for p in &src[(y * w + x0) as usize..(y * w + x1) as usize] {
                    // Screenshots are opaque, so premultiplied equals straight colour.
                    let c = p.demultiply();
                    sums[0] += u32::from(c.red());
                    sums[1] += u32::from(c.green());
                    sums[2] += u32::from(c.blue());
                }
            }
            let n = ((x1 - x0) * (y1 - y0)) as u32;
            let [r, g, b] = sums.map(|s| (s / n) as u8);
            let fill = PremultipliedColorU8::from_rgba(r, g, b, 255).expect("opaque colour");
            for y in y0..y1 {
                dst[(y * w + x0) as usize..(y * w + x1) as usize].fill(fill);
            }
        }
    }
    if draft {
        if let Some(rect) = tiny_skia::Rect::from_ltrb(
            valid.left as f32 + 0.5,
            valid.top as f32 + 0.5,
            (valid.right as f32 - 0.5).max(valid.left as f32 + 1.5),
            (valid.bottom as f32 - 0.5).max(valid.top as f32 + 1.5),
        ) {
            let stroke = Stroke {
                width: 1.0,
                ..Stroke::default()
            };
            canvas.stroke_path(
                &PathBuilder::from_rect(rect),
                &paint_color(0x1677ff, 0xdc),
                &stroke,
                Transform::identity(),
                None,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::marks::pt;

    fn image(w: u32, h: u32) -> Pixmap {
        let mut p = Pixmap::new(w, h).unwrap();
        // Left half black, right half white, to give the mosaic something to average.
        for (i, px) in p.pixels_mut().iter_mut().enumerate() {
            let v = if (i as u32 % w) < w / 2 { 0 } else { 255 };
            *px = PremultipliedColorU8::from_rgba(v, v, v, 255).unwrap();
        }
        p
    }

    fn rgb(p: &Pixmap, x: u32, y: u32) -> (u8, u8, u8) {
        let c = p.pixel(x, y).unwrap();
        (c.red(), c.green(), c.blue())
    }

    fn shape(tool: Tool, a: Pt, b: Pt, color: u32) -> Mark {
        let mut m = Mark::shape(tool, color, 1, a);
        m.points.push(b);
        m.bounds = Rect::span(a, b);
        m
    }

    #[test]
    fn shapes_paint_their_outline_only() {
        let base = image(100, 80);
        let p = Painter::without_font();
        let out = p.render(
            &base,
            &[shape(Tool::Rectangle, pt(10, 10), pt(40, 60), 0xf53f3f)],
        );
        assert_eq!(rgb(&out, 10, 30), (0xf5, 0x3f, 0x3f));
        assert_eq!(rgb(&out, 25, 30), (0, 0, 0), "inside stays untouched");
        assert_eq!(rgb(&out, 90, 70), (255, 255, 255));
        let out = p.render(
            &base,
            &[shape(Tool::Ellipse, pt(10, 10), pt(40, 60), 0x00b42a)],
        );
        assert_eq!(rgb(&out, 25, 10), (0x00, 0xb4, 0x2a));
        assert_eq!(
            rgb(&out, 10, 10),
            (0, 0, 0),
            "corner is outside the ellipse"
        );
    }

    #[test]
    fn arrows_fill_the_head_and_pens_follow_points() {
        let base = image(120, 60);
        let p = Painter::without_font();
        let out = p.render(
            &base,
            &[shape(Tool::Arrow, pt(10, 30), pt(110, 30), 0x1677ff)],
        );
        assert_eq!(rgb(&out, 100, 30), (0x16, 0x77, 0xff));
        // Head spans x 80..110 and is 21.6 px wide at its base.
        assert_eq!(
            rgb(&out, 90, 35),
            (0x16, 0x77, 0xff),
            "head is wider than the shaft"
        );
        assert_eq!(rgb(&out, 50, 35), (0, 0, 0), "the shaft is thin");
        assert_eq!(rgb(&out, 30, 40), (0, 0, 0));
        let mut pen = shape(Tool::Pen, pt(10, 10), pt(50, 10), 0xffaa00);
        pen.points.push(pt(50, 50));
        let out = p.render(&base, &[pen]);
        assert_eq!(rgb(&out, 30, 10), (0xff, 0xaa, 0x00));
        assert_eq!(rgb(&out, 50, 30), (0xff, 0xaa, 0x00));
        assert_eq!(rgb(&out, 30, 30), (0, 0, 0));
        let dot = Mark::shape(Tool::Pen, 0xffaa00, 2, pt(20, 20));
        assert_eq!(rgb(&p.render(&base, &[dot]), 20, 20), (0xff, 0xaa, 0x00));
    }

    #[test]
    fn mosaic_averages_aligned_blocks_from_the_source() {
        // Block 4 spans x 56..70, half black (56..60) and half white (60..70).
        let base = image(120, 28);
        let p = Painter::without_font();
        let out = p.render(&base, &[shape(Tool::Mosaic, pt(50, 0), pt(80, 14), 0)]);
        let (r, g, b) = rgb(&out, 58, 5);
        assert_eq!((r, g, b), (182, 182, 182), "10 white of 14 columns");
        assert_eq!(
            rgb(&out, 52, 5),
            (0, 0, 0),
            "an all-black block stays black"
        );
        assert_eq!(rgb(&out, 58, 20), (0, 0, 0), "outside the drawn area");
        // Painting over an earlier mark still samples the original pixels.
        let red = shape(Tool::Rectangle, pt(0, 0), pt(119, 27), 0xff0000);
        let out = p.render(&base, &[red, shape(Tool::Mosaic, pt(0, 0), pt(14, 14), 0)]);
        assert_eq!(rgb(&out, 1, 1), (0, 0, 0));
    }

    #[test]
    fn text_uses_a_system_font_when_one_exists() {
        let p = Painter::new();
        if !p.has_font() {
            eprintln!("no system font; skipped");
            return;
        }
        let (w, h) = p.measure("你好\nab", 36.0);
        assert!(w > 50 && h > 70, "{w}x{h}");
        assert_eq!(p.measure("", 36.0).1, p.measure("a", 36.0).1);
        assert!(p.caret("你好\na", 36.0).0 < p.caret("你好", 36.0).0);
        let base = image(200, 100);
        let mut mark = Mark::shape(Tool::Text, 0xf53f3f, 1, pt(110, 10));
        mark.text = "字".into();
        let out = p.render(&base, &[mark]);
        let red = out
            .pixels()
            .iter()
            .filter(|c| c.red() > 200 && c.green() < 100)
            .count();
        assert!(red > 50, "{red} red pixels");
    }
}
