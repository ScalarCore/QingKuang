use crate::{ffi::Wide, gdi};
use std::{ptr, slice};
use windows_sys::{
    core::w,
    Win32::{
        Foundation::{POINT, RECT},
        Graphics::{
            Gdi::{HDC, HRGN},
            GdiPlus::*,
        },
    },
};

const RECTANGLE: i32 = 1;
const ELLIPSE: i32 = 2;
const ARROW: i32 = 3;
const PEN: i32 = 4;
const MOSAIC: i32 = 5;
const TEXT: i32 = 6;

#[repr(C)]
pub(crate) struct Mark {
    pub(crate) tool: i32,
    pub(crate) color: u32,
    pub(crate) size: i32,
    pub(crate) font_px: f32,
    pub(crate) points: *const POINT,
    pub(crate) count: usize,
    pub(crate) text: Wide,
    pub(crate) text_pos: POINT,
    pub(crate) bounds: RECT,
}

impl Mark {
    unsafe fn points(&self) -> &[POINT] {
        if self.count == 0 {
            &[]
        } else {
            unsafe { slice::from_raw_parts(self.points, self.count) }
        }
    }
    fn stroke(&self) -> i32 {
        [2, 4, 7][self.size.clamp(0, 2) as usize]
    }
    fn rgb(&self) -> (u32, u32) {
        let [r, g, b, _] = self.color.to_le_bytes();
        let color = 0xff000000 | (u32::from(r) << 16) | (u32::from(g) << 8) | u32::from(b);
        let lum = (299 * u32::from(r) + 587 * u32::from(g) + 114 * u32::from(b)) / 1000;
        (color, lum)
    }
}

#[repr(C)]
pub(crate) struct Source {
    pub(crate) pixels: *const u32,
    pub(crate) w: i32,
    pub(crate) h: i32,
}

#[repr(C)]
pub(crate) struct Draw {
    pub(crate) dc: HDC,
    pub(crate) source: Source,
    pub(crate) origin: POINT,
    pub(crate) clip: *const RECT,
    pub(crate) region: HRGN,
    pub(crate) zoom: f32,
    pub(crate) preview: bool,
}

fn area(a: POINT, b: POINT) -> RECT {
    RECT {
        left: a.x.min(b.x),
        top: a.y.min(b.y),
        right: a.x.max(b.x),
        bottom: a.y.max(b.y),
    }
}

fn dist(p: POINT, a: POINT, b: POINT) -> f64 {
    let (dx, dy) = (
        f64::from(b.x) - f64::from(a.x),
        f64::from(b.y) - f64::from(a.y),
    );
    let (x, y) = (
        f64::from(p.x) - f64::from(a.x),
        f64::from(p.y) - f64::from(a.y),
    );
    let len = dx * dx + dy * dy;
    if len < 1e-6 {
        return x.hypot(y);
    }
    let t = ((x * dx + y * dy) / len).clamp(0.0, 1.0);
    (x - t * dx).hypot(y - t * dy)
}

fn inside(rect: RECT, pt: POINT) -> bool {
    rect.left <= pt.x && pt.x < rect.right && rect.top <= pt.y && pt.y < rect.bottom
}
fn expanded(rect: RECT, n: i32) -> RECT {
    RECT {
        left: rect.left - n,
        top: rect.top - n,
        right: rect.right + n,
        bottom: rect.bottom + n,
    }
}

fn hit(mark: &Mark, points: &[POINT], pt: POINT, tolerance: i32) -> bool {
    if mark.tool == TEXT {
        return inside(expanded(mark.bounds, 5), pt);
    }
    if points.len() < 2 {
        return false;
    }
    let a = points[0];
    let b = *points.last().unwrap();
    let r = area(a, b);
    let tolerance = tolerance + mark.stroke() / 2;
    match mark.tool {
        MOSAIC => inside(r, pt),
        RECTANGLE => inside(expanded(r, tolerance), pt) && !inside(expanded(r, -tolerance), pt),
        ELLIPSE => {
            let rx = f64::from(r.right - r.left) * 0.5;
            let ry = f64::from(r.bottom - r.top) * 0.5;
            if rx < 2.0 || ry < 2.0 {
                return false;
            }
            let dx = f64::from(pt.x - r.left) - rx;
            let dy = f64::from(pt.y - r.top) - ry;
            let tol = f64::from(tolerance);
            let scaled = |x: f64, y: f64| dx * dx / (x * x) + dy * dy / (y * y);
            if scaled(rx + tol, ry + tol) > 1.0 {
                return false;
            }
            rx - tol <= 1.0 || ry - tol <= 1.0 || scaled(rx - tol, ry - tol) >= 1.0
        }
        ARROW => dist(pt, a, b) <= f64::from(tolerance) + 4.0,
        PEN => points
            .windows(2)
            .any(|path| dist(pt, path[0], path[1]) <= f64::from(tolerance) + 2.0),
        _ => false,
    }
}

#[no_mangle]
unsafe extern "C" fn qk_mark_hit(mark: &Mark, point: POINT, tolerance: i32) -> bool {
    hit(mark, unsafe { mark.points() }, point, tolerance)
}

fn at(x: f32, y: f32) -> PointF {
    PointF { X: x, Y: y }
}

fn draw_arrow(graphics: *mut GpGraphics, a: PointF, b: PointF, color: u32, stroke: f32) {
    let (dx, dy) = (b.X - a.X, b.Y - a.Y);
    let len = dx.hypot(dy);
    if len < 3.0 {
        return;
    }
    let (ux, uy) = (dx / len, dy / len);
    let (px, py) = (-uy, ux);
    let head = (stroke * 5.0 + 10.0).max(15.0).min(len * 0.45);
    let wide = head * 0.36;
    let neck = (stroke * 0.92).max(1.8);
    let base = at(b.X - ux * head, b.Y - uy * head);
    let notch = at(b.X - ux * (head * 0.80), b.Y - uy * (head * 0.80));
    let poly = [
        a,
        at(notch.X + px * neck, notch.Y + py * neck),
        at(base.X + px * wide, base.Y + py * wide),
        b,
        at(base.X - px * wide, base.Y - py * wide),
        at(notch.X - px * neck, notch.Y - py * neck),
    ];
    if let Some(brush) = gdi::solid(color) {
        unsafe {
            GdipFillPolygon(
                graphics,
                brush.ptr(),
                poly.as_ptr(),
                poly.len() as i32,
                FillModeAlternate,
            );
        }
    }
}

fn draw_mosaic(graphics: *mut GpGraphics, rect: RECT, draw: &Draw, draft: bool) {
    let image = &draw.source;
    if image.pixels.is_null() || image.w <= 0 || image.h <= 0 {
        return;
    }
    let valid = RECT {
        left: rect.left.max(0),
        top: rect.top.max(0),
        right: rect.right.min(image.w),
        bottom: rect.bottom.min(image.h),
    };
    if valid.right <= valid.left || valid.bottom <= valid.top {
        return;
    }
    let pixels =
        unsafe { slice::from_raw_parts(image.pixels, image.w as usize * image.h as usize) };
    const BLOCK: i32 = 14;
    let mut smooth = SmoothingModeAntiAlias;
    unsafe {
        GdipGetSmoothingMode(graphics, &mut smooth);
        GdipSetSmoothingMode(graphics, SmoothingModeNone);
    }
    let Some(brush) = gdi::solid(0xff000000) else {
        unsafe {
            GdipSetSmoothingMode(graphics, smooth);
        }
        return;
    };
    for by in valid.top / BLOCK..=(valid.bottom - 1) / BLOCK {
        let (y0, y1) = (
            valid.top.max(by * BLOCK),
            valid.bottom.min((by + 1) * BLOCK),
        );
        for bx in valid.left / BLOCK..=(valid.right - 1) / BLOCK {
            let (x0, x1) = (
                valid.left.max(bx * BLOCK),
                valid.right.min((bx + 1) * BLOCK),
            );
            let mut sums = [0u32; 3];
            for y in y0..y1 {
                let start = y as usize * image.w as usize;
                for &pixel in &pixels[start + x0 as usize..start + x1 as usize] {
                    let [b, g, r, _] = pixel.to_le_bytes();
                    sums[0] += u32::from(r);
                    sums[1] += u32::from(g);
                    sums[2] += u32::from(b);
                }
            }
            let count = ((x1 - x0) * (y1 - y0)) as u32;
            let [r, g, b] = sums.map(|sum| sum / count);
            unsafe {
                GdipSetSolidFillColor(brush.ptr().cast(), 0xff000000 | r << 16 | g << 8 | b);
                GdipFillRectangleI(
                    graphics,
                    brush.ptr(),
                    x0 - draw.origin.x,
                    y0 - draw.origin.y,
                    x1 - x0,
                    y1 - y0,
                );
            }
        }
    }
    if draft {
        if let Some(pen) = gdi::pen(0xdc1677ff, 1.0) {
            unsafe {
                GdipDrawRectangleI(
                    graphics,
                    pen.ptr(),
                    valid.left - draw.origin.x,
                    valid.top - draw.origin.y,
                    (valid.right - valid.left - 1).max(1),
                    (valid.bottom - valid.top - 1).max(1),
                );
            }
        }
    }
    unsafe {
        GdipSetSmoothingMode(graphics, smooth);
    }
}

fn draw_text(graphics: *mut GpGraphics, mark: &Mark, origin: POINT) -> Option<()> {
    let text = unsafe { mark.text.read() };
    let len = text.iter().position(|&c| c == 0).unwrap_or(text.len());
    if len == 0 {
        return Some(());
    }
    let size = if mark.font_px >= 10.0 {
        mark.font_px
    } else {
        [36.0, 54.0, 78.0][mark.size.clamp(0, 2) as usize]
    };
    let family = gdi::family(w!("Microsoft YaHei UI"))?;
    let font = gdi::font(&family, size, false)?;
    let format = gdi::typographic(true)?;
    let (color, luma) = mark.rgb();
    let shadow = gdi::solid(if luma > 180 { 0x64000000 } else { 0x3cffffff })?;
    let brush = gdi::solid(color)?;
    let (x, y) = (
        (mark.text_pos.x - origin.x) as f32,
        (mark.text_pos.y - origin.y) as f32,
    );
    unsafe {
        GdipSetTextRenderingHint(graphics, TextRenderingHintAntiAliasGridFit);
        GdipDrawString(
            graphics,
            text.as_ptr(),
            len as i32,
            font.ptr(),
            &gdi::rect(x + 1.0, y + 1.0, 0.0, 0.0),
            format.ptr(),
            shadow.ptr(),
        );
        GdipDrawString(
            graphics,
            text.as_ptr(),
            len as i32,
            font.ptr(),
            &gdi::rect(x, y, 0.0, 0.0),
            format.ptr(),
            brush.ptr(),
        );
    }
    Some(())
}

fn paint(graphics: *mut GpGraphics, mark: &Mark, draw: &Draw, draft: bool) {
    if mark.tool == TEXT {
        draw_text(graphics, mark, draw.origin);
        return;
    }
    let points = unsafe { mark.points() };
    let Some(&first) = points.first() else { return };
    let last = *points.last().unwrap();
    let r = area(first, last);
    if mark.tool == MOSAIC {
        if points.len() > 1 {
            draw_mosaic(graphics, r, draw, draft);
        }
        return;
    }
    let point = |p: POINT| at((p.x - draw.origin.x) as f32, (p.y - draw.origin.y) as f32);
    let color = mark.rgb().0;
    let stroke = mark.stroke() as f32;
    if mark.tool == ARROW {
        if points.len() > 1 {
            draw_arrow(graphics, point(first), point(last), color, stroke);
        }
        return;
    }
    if mark.tool == PEN && points.len() == 1 {
        if let Some(brush) = gdi::solid(color) {
            let p = point(first);
            unsafe {
                GdipFillEllipse(
                    graphics,
                    brush.ptr(),
                    p.X - stroke / 2.0,
                    p.Y - stroke / 2.0,
                    stroke,
                    stroke,
                );
            }
        }
        return;
    }
    if points.len() < 2 {
        return;
    }
    let Some(pen) = gdi::pen(color, stroke) else {
        return;
    };
    unsafe {
        GdipSetPenLineJoin(pen.ptr(), LineJoinRound);
        GdipSetPenStartCap(pen.ptr(), LineCapRound);
        GdipSetPenEndCap(pen.ptr(), LineCapRound);
        let (x, y, w, h) = (
            (r.left - draw.origin.x) as f32,
            (r.top - draw.origin.y) as f32,
            (r.right - r.left) as f32,
            (r.bottom - r.top) as f32,
        );
        match mark.tool {
            RECTANGLE => {
                GdipDrawRectangle(graphics, pen.ptr(), x, y, w, h);
            }
            ELLIPSE => {
                GdipDrawEllipse(graphics, pen.ptr(), x, y, w, h);
            }
            PEN => {
                let points: Vec<_> = points.iter().copied().map(point).collect();
                GdipDrawLines(graphics, pen.ptr(), points.as_ptr(), points.len() as i32);
            }
            _ => {}
        }
    }
}

unsafe fn paint_pass(draw: &Draw, draft: *const Mark, draw_all: impl FnOnce(*mut GpGraphics)) {
    let Some(graphics) = gdi::canvas(draw.dc) else {
        return;
    };
    paint_graphics(graphics.ptr(), draw, draft, draw_all);
}

unsafe fn paint_graphics(
    g: *mut GpGraphics,
    draw: &Draw,
    draft: *const Mark,
    draw_all: impl FnOnce(*mut GpGraphics),
) {
    unsafe {
        GdipSetSmoothingMode(g, SmoothingModeAntiAlias);
        GdipSetPixelOffsetMode(g, PixelOffsetModeHighQuality);
        if !draw.region.is_null() {
            if let Some(region) = gdi::Owned::make(GdipDeleteRegion, |out| {
                GdipCreateRegionHrgn(draw.region, out)
            }) {
                GdipSetClipRegion(g, region.ptr(), CombineModeReplace);
            }
        }
        if let Some(clip) = draw.clip.as_ref() {
            GdipSetClipRectI(
                g,
                clip.left,
                clip.top,
                clip.right - clip.left,
                clip.bottom - clip.top,
                CombineModeIntersect,
            );
        }
        if draw.zoom != 1.0 {
            GdipScaleWorldTransform(g, draw.zoom, draw.zoom, MatrixOrderPrepend);
        }
        draw_all(g);
        if let Some(draft) = draft.as_ref() {
            paint(g, draft, draw, draw.preview);
        }
    }
}

#[no_mangle]
unsafe extern "C" fn qk_paint_marks(
    draw: &Draw,
    marks: *const Mark,
    count: usize,
    draft: *const Mark,
) {
    paint_pass(draw, draft, |g| {
        if count != 0 {
            for mark in slice::from_raw_parts(marks, count) {
                paint(g, mark, draw, false);
            }
        }
    });
}

fn handles(r: RECT) -> [POINT; 8] {
    let (mx, my) = ((r.left + r.right) / 2, (r.top + r.bottom) / 2);
    let p = |x, y| POINT { x, y };
    [
        p(r.left, r.top),
        p(mx, r.top),
        p(r.right, r.top),
        p(r.right, my),
        p(r.right, r.bottom),
        p(mx, r.bottom),
        p(r.left, r.bottom),
        p(r.left, my),
    ]
}

#[no_mangle]
pub(crate) unsafe extern "C" fn qk_mark_handles(mark: &Mark, output: *mut POINT) -> usize {
    let points = unsafe { mark.points() };
    if points.len() < 2 {
        return 0;
    }
    let endpoints = [points[0], *points.last().unwrap()];
    match mark.tool {
        ARROW => {
            unsafe {
                ptr::copy_nonoverlapping(endpoints.as_ptr(), output, 2);
            }
            2
        }
        RECTANGLE | ELLIPSE | MOSAIC => {
            let positions = handles(area(endpoints[0], endpoints[1]));
            unsafe {
                ptr::copy_nonoverlapping(positions.as_ptr(), output, positions.len());
            }
            positions.len()
        }
        _ => 0,
    }
}

#[no_mangle]
pub(crate) extern "C" fn qk_selection_edges(r: RECT, p: POINT, margin: i32) -> i32 {
    if r.right <= r.left || r.bottom <= r.top || !inside(expanded(r, margin), p) {
        return 0;
    }
    let inner = margin.min((r.right - r.left).min(r.bottom - r.top) / 3);
    let x = if p.x <= r.left + inner {
        1
    } else if p.x >= r.right - inner {
        2
    } else {
        0
    };
    let y = if p.y <= r.top + inner {
        4
    } else if p.y >= r.bottom - inner {
        8
    } else {
        0
    };
    x | y
}

#[no_mangle]
extern "C" fn qk_constrain_shape(tool: i32, start: POINT, end: POINT) -> POINT {
    let (dx, dy) = (end.x - start.x, end.y - start.y);
    match tool {
        RECTANGLE | ELLIPSE => {
            let side = dx.abs().max(dy.abs());
            POINT {
                x: start.x + if dx >= 0 { side } else { -side },
                y: start.y + if dy >= 0 { side } else { -side },
            }
        }
        ARROW => {
            let (dx, dy) = (f64::from(dx), f64::from(dy));
            let step = std::f64::consts::FRAC_PI_4;
            let angle = (dy.atan2(dx) / step).round() * step;
            let len = dx.hypot(dy);
            POINT {
                x: start.x + (angle.cos() * len).round() as i32,
                y: start.y + (angle.sin() * len).round() as i32,
            }
        }
        _ => end,
    }
}

#[no_mangle]
pub(crate) extern "C" fn qk_pin_image_point(point: POINT, zoom: f64, w: i32, h: i32) -> POINT {
    POINT {
        x: ((f64::from(point.x) / zoom).round() as i32).clamp(0, (w - 1).max(0)),
        y: ((f64::from(point.y) / zoom).round() as i32).clamp(0, (h - 1).max(0)),
    }
}

#[repr(C)]
struct Endpoints {
    a: POINT,
    b: POINT,
}

#[no_mangle]
extern "C" fn qk_resize_mark(
    tool: i32,
    a: POINT,
    b: POINT,
    handle: i32,
    point: POINT,
    limits: RECT,
) -> Endpoints {
    let point = if limits.right <= limits.left || limits.bottom <= limits.top {
        point
    } else {
        POINT {
            x: point.x.clamp(limits.left, limits.right - 1),
            y: point.y.clamp(limits.top, limits.bottom - 1),
        }
    };
    if tool == ARROW {
        return Endpoints {
            a: if handle == 0 { point } else { a },
            b: if handle == 1 { point } else { b },
        };
    }
    let mut r = area(a, b);
    if matches!(handle, 0 | 6 | 7) {
        r.left = point.x;
    }
    if matches!(handle, 2..=4) {
        r.right = point.x;
    }
    if matches!(handle, 0..=2) {
        r.top = point.y;
    }
    if matches!(handle, 4..=6) {
        r.bottom = point.y;
    }
    let (left, right) = (r.left.min(r.right), r.left.max(r.right));
    let (top, bottom) = (r.top.min(r.bottom), r.top.max(r.bottom));
    Endpoints {
        a: POINT { x: left, y: top },
        b: POINT {
            x: right.max(left + 4),
            y: bottom.max(top + 4),
        },
    }
}

#[cfg(test)]
#[path = "../tests/rust/annotations_cases.rs"]
mod tests;

#[repr(C)]
pub(crate) struct TextScale {
    pub(crate) pixels: f32,
    pub(crate) pos: POINT,
}
#[no_mangle]
pub(crate) extern "C" fn qk_text_scale(
    f: RECT,
    pt: POINT,
    pos: POINT,
    original: f32,
    corner: i32,
    limits: RECT,
    zoom: f64,
) -> TextScale {
    let width = ((f.right - f.left) as f32).max(16.);
    let height = ((f.bottom - f.top) as f32).max(16.);
    let ratio = match corner {
        2 => ((pt.x - f.left) as f32 / width).max((pt.y - f.top) as f32 / height),
        3 => ((f.right - pt.x) as f32 / width).max((pt.y - f.top) as f32 / height),
        0 => ((f.right - pt.x) as f32 / width).max((f.bottom - pt.y) as f32 / height),
        _ => 1.,
    };
    let pixels = (original * ratio.max(0.25)).clamp(14., 240.);
    let factor = pixels / original.max(1.);
    let bound = |value: i32, min: i32, max: i32| {
        (f64::from(value) / zoom)
            .round()
            .clamp(f64::from(min), f64::from(max.max(min))) as i32
    };
    let mut pos = pos;
    if corner == 0 || corner == 3 {
        pos.x = bound(
            f.right - (width * factor).round() as i32 + 7,
            limits.left,
            limits.right,
        );
    }
    if corner == 0 {
        pos.y = bound(
            f.bottom - (height * factor).round() as i32 + 4,
            limits.top,
            limits.bottom,
        );
    }
    TextScale { pixels, pos }
}

#[no_mangle]
extern "C" fn qk_annotated_draft_result(tool: i32, count: usize) -> i32 {
    if tool == PEN || count > 1 {
        if matches!(tool, RECTANGLE | ELLIPSE | ARROW | MOSAIC) {
            2
        } else {
            1
        }
    } else {
        0
    }
}

#[no_mangle]
pub(crate) extern "C" fn qk_mark_drag_started(pt: POINT, origin: POINT, threshold: i32) -> bool {
    pt.x.abs_diff(origin.x) >= threshold as u32 || pt.y.abs_diff(origin.y) >= threshold as u32
}

#[no_mangle]
pub(crate) extern "C" fn qk_command_key(key: usize, ctrl: bool, pin: bool, tool_keys: bool) -> u32 {
    if tool_keys && (49..=54).contains(&key) {
        return (key - 48) as u32;
    }
    match (key, ctrl, pin) {
        (13, _, false) | (67, true, false) => 11,
        (67, true, true) => 12,
        (83, true, _) => 8,
        (90, true, _) => 7,
        (84, false, false) => 9,
        (76, false, false) => 13,
        (79, false, false) => 14,
        (70, false, false) => 17,
        _ => 0,
    }
}

#[derive(Clone)]
pub(crate) struct StoredMark {
    pub(crate) tool: i32,
    pub(crate) color: u32,
    pub(crate) size: i32,
    pub(crate) font_px: f32,
    pub(crate) points: Vec<POINT>,
    pub(crate) text: Vec<u16>,
    pub(crate) text_pos: POINT,
    pub(crate) bounds: RECT,
}
impl StoredMark {
    unsafe fn own(m: &Mark) -> Self {
        Self {
            tool: m.tool,
            color: m.color,
            size: m.size,
            font_px: m.font_px,
            points: m.points().to_vec(),
            text: m.text.read().to_vec(),
            text_pos: m.text_pos,
            bounds: m.bounds,
        }
    }
    pub(crate) fn view(&self) -> Mark {
        Mark {
            tool: self.tool,
            color: self.color,
            size: self.size,
            font_px: self.font_px,
            points: self.points.as_ptr(),
            count: self.points.len(),
            text: Wide::borrowed(&self.text),
            text_pos: self.text_pos,
            bounds: self.bounds,
        }
    }
}

struct MarkEdit {
    mark: StoredMark,
    index: usize,
    anchor: POINT,
    handle: i32,
    moved: bool,
}
#[derive(Default)]
pub(crate) struct MarkStore(
    pub(crate) Vec<StoredMark>,
    Option<StoredMark>,
    Option<MarkEdit>,
);

#[no_mangle]
extern "C" fn qk_mark_store_new() -> *mut MarkStore {
    Box::into_raw(Box::new(MarkStore(Vec::new(), None, None)))
}
#[no_mangle]
unsafe extern "C" fn qk_mark_store_free(store: *mut MarkStore) {
    drop(Box::from_raw(store));
}
#[no_mangle]
extern "C" fn qk_mark_store_len(store: &MarkStore) -> usize {
    store.0.len()
}
#[no_mangle]
extern "C" fn qk_mark_store_clear(store: &mut MarkStore) {
    store.0.clear();
}
#[no_mangle]
extern "C" fn qk_mark_store_erase(store: &mut MarkStore, index: usize) {
    if index < store.0.len() {
        store.0.remove(index);
    }
}
#[no_mangle]
unsafe extern "C" fn qk_mark_store_push(store: &mut MarkStore, mark: &Mark) {
    store.0.push(StoredMark::own(mark));
}
#[no_mangle]
unsafe extern "C" fn qk_mark_store_set(store: &mut MarkStore, index: usize, mark: &Mark) {
    if let Some(value) = store.0.get_mut(index) {
        *value = StoredMark::own(mark);
    }
}
#[no_mangle]
extern "C" fn qk_mark_store_get(
    store: &MarkStore,
    index: usize,
    context: *mut std::ffi::c_void,
    receive: extern "C" fn(*mut std::ffi::c_void, &Mark),
) {
    if let Some(mark) = store.0.get(index) {
        receive(context, &mark.view());
    }
}
#[no_mangle]
pub(crate) extern "C" fn qk_mark_store_find(
    store: &MarkStore,
    point: POINT,
    tolerance: i32,
    text_only: bool,
) -> i32 {
    store
        .0
        .iter()
        .rposition(|m| {
            if text_only {
                m.tool == TEXT && inside(expanded(m.bounds, tolerance), point)
            } else {
                hit(&m.view(), &m.points, point, tolerance)
            }
        })
        .map_or(-1, |i| i as i32)
}
#[no_mangle]
pub(crate) unsafe extern "C" fn qk_mark_store_paint(store: &MarkStore, draw: &Draw, pending: bool) {
    let view = store.1.as_ref().filter(|_| pending).map(StoredMark::view);
    let draft = view.as_ref().map_or(ptr::null(), ptr::from_ref);

    paint_pass(draw, draft, |g| {
        for mark in &store.0 {
            paint(g, &mark.view(), draw, false);
        }
    });
}

// Draw directly into a premultiplied bitmap so antialiased strokes retain
// their alpha over a moving background.
pub(crate) unsafe fn paint_live_marks(
    store: &MarkStore,
    draw: &Draw,
    pending: bool,
    pixels: *mut u32,
) -> Option<()> {
    let image = gdi::pargb(pixels, draw.source.w, draw.source.h)?;
    let graphics = gdi::Owned::make(GdipDeleteGraphics, |out| {
        GdipGetImageGraphicsContext(image.ptr(), out)
    })?;
    let view = store.1.as_ref().filter(|_| pending).map(StoredMark::view);
    paint_graphics(
        graphics.ptr(),
        draw,
        view.as_ref().map_or(ptr::null(), ptr::from_ref),
        |g| {
            for mark in &store.0 {
                paint(g, &mark.view(), draw, false);
            }
        },
    );
    Some(())
}

fn draft_padding(tool: i32, size: i32) -> i32 {
    let stroke = [2, 4, 7][size.clamp(0, 2) as usize];
    match tool {
        ARROW => stroke * 6 + 24,
        MOSAIC => 26,
        _ => stroke + 8,
    }
}

fn past_bounds(r: RECT, pad: i32) -> RECT {
    expanded(r, pad)
}

#[no_mangle]
extern "C" fn qk_mark_store_begin(
    store: &mut MarkStore,
    tool: i32,
    color: u32,
    size: i32,
    start: POINT,
) -> RECT {
    let bounds = RECT {
        left: start.x,
        top: start.y,
        right: start.x + 1,
        bottom: start.y + 1,
    };
    store.1 = Some(StoredMark {
        tool,
        color,
        size,
        bounds,
        points: vec![start],
        text: Vec::new(),
        font_px: 0.,
        text_pos: POINT { x: 0, y: 0 },
    });
    past_bounds(bounds, draft_padding(tool, size))
}

fn empty_bounds(r: RECT) -> bool {
    r.left >= r.right || r.top >= r.bottom
}

#[no_mangle]
pub(crate) unsafe extern "C" fn qk_mark_store_step(
    store: &mut MarkStore,
    mut point: POINT,
    limits: *const RECT,
    shift: bool,
) -> RECT {
    let empty = RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    let Some(draft) = store.1.as_mut() else {
        return empty;
    };
    let limits = limits.as_ref().filter(|&&r| !empty_bounds(r));
    let fit = |point: POINT| {
        limits.map_or(point, |r| POINT {
            x: point.x.clamp(r.left, r.right - 1),
            y: point.y.clamp(r.top, r.bottom - 1),
        })
    };
    point = fit(point);
    let dirty = if draft.tool == PEN {
        let previous = *draft.points.last().expect("draft starts with a point");
        if limits.is_some() && point.x == previous.x && point.y == previous.y {
            return empty;
        }
        draft.points.push(point);
        area(previous, point)
    } else {
        let start = draft.points[0];
        if shift {
            point = fit(qk_constrain_shape(draft.tool, start, point));
        }
        if draft.points.len() == 1 {
            draft.points.push(point);
        } else {
            draft.points[1] = point;
        }
        let next = area(start, point);
        let old = draft.bounds;
        draft.bounds = next;
        if empty_bounds(old) {
            next
        } else if empty_bounds(next) {
            old
        } else {
            RECT {
                left: old.left.min(next.left),
                top: old.top.min(next.top),
                right: old.right.max(next.right),
                bottom: old.bottom.max(next.bottom),
            }
        }
    };
    let dirty = past_bounds(dirty, draft_padding(draft.tool, draft.size));
    limits.map_or(dirty, |r| RECT {
        left: r.left.max(dirty.left),
        top: r.top.max(dirty.top),
        right: r.right.min(dirty.right),
        bottom: r.bottom.min(dirty.bottom),
    })
}

#[no_mangle]
pub(crate) extern "C" fn qk_mark_store_commit(store: &mut MarkStore) -> i32 {
    let Some(draft) = store.1.take() else {
        return 0;
    };
    let result = qk_annotated_draft_result(draft.tool, draft.points.len());
    if result != 0 {
        store.0.push(draft);
    }
    result
}
#[no_mangle]
pub(crate) extern "C" fn qk_mark_store_cancel(store: &mut MarkStore) {
    store.1 = None;
}

#[no_mangle]
extern "C" fn qk_mark_edit_begin(store: &mut MarkStore, index: usize, anchor: POINT, handle: i32) {
    store.2 = store.0.get(index).cloned().map(|mark| MarkEdit {
        mark,
        index,
        anchor,
        handle,
        moved: handle >= 0,
    });
}
#[no_mangle]
pub(crate) extern "C" fn qk_mark_edit_active(store: &MarkStore) -> bool {
    store.2.is_some()
}
#[no_mangle]
pub(crate) extern "C" fn qk_mark_edit_move(
    store: &mut MarkStore,
    point: POINT,
    limits: RECT,
    threshold: i32,
) -> bool {
    let Some(edit) = store.2.as_mut() else {
        return false;
    };
    let Some(current) = store.0.get_mut(edit.index) else {
        return false;
    };
    edit.moved |= qk_mark_drag_started(point, edit.anchor, threshold);
    if !edit.moved {
        return false;
    }
    let original = &edit.mark;
    if edit.handle >= 0 && original.points.len() >= 2 {
        let tail = original.points.len() - 1;
        let ends = qk_resize_mark(
            original.tool,
            original.points[0],
            original.points[tail],
            edit.handle,
            point,
            limits,
        );
        if original.tool == ARROW {
            current.points.clone_from(&original.points);
            current.points[0] = ends.a;
            current.points[tail] = ends.b;
        } else {
            current.points.clear();
            current.points.extend([ends.a, ends.b]);
        }
    } else {
        let (dx, dy) = (point.x - edit.anchor.x, point.y - edit.anchor.y);
        let offset = |pt: POINT| POINT {
            x: pt.x + dx,
            y: pt.y + dy,
        };
        current.clone_from(original);
        if current.tool == TEXT {
            current.text_pos = offset(original.text_pos);
            let b = original.bounds;
            current.bounds = RECT {
                left: b.left + dx,
                top: b.top + dy,
                right: b.right + dx,
                bottom: b.bottom + dy,
            };
        } else {
            current.points.iter_mut().for_each(|pt| *pt = offset(*pt));
        }
    }
    true
}
#[no_mangle]
pub(crate) extern "C" fn qk_mark_edit_end(store: &mut MarkStore) -> bool {
    store.2.take().is_some_and(|edit| edit.moved)
}

#[no_mangle]
pub(crate) unsafe extern "C" fn qk_mark_store_crop(
    store: &MarkStore,
    source_dc: HDC,
    source: Source,
    destination: HDC,
    pixels: *mut u32,
    region: RECT,
) -> bool {
    use windows_sys::Win32::Graphics::Gdi::{BitBlt, GdiFlush, SRCCOPY};
    let (w, h) = (region.right - region.left, region.bottom - region.top);
    if w <= 0 || h <= 0 || destination.is_null() || source_dc.is_null() || pixels.is_null() {
        return false;
    }
    if BitBlt(
        destination,
        0,
        0,
        w,
        h,
        source_dc,
        region.left,
        region.top,
        SRCCOPY,
    ) == 0
    {
        return false;
    }
    GdiFlush();
    let opaque = || {
        for pixel in slice::from_raw_parts_mut(pixels, w as usize * h as usize) {
            *pixel |= 0xff00_0000;
        }
    };
    opaque();
    if !store.0.is_empty() {
        let draw = Draw {
            dc: destination,
            source,
            origin: POINT {
                x: region.left,
                y: region.top,
            },
            clip: ptr::null(),
            region: ptr::null_mut(),
            zoom: 1.,
            preview: false,
        };
        qk_mark_store_paint(store, &draw, false);
        GdiFlush();
        opaque();
    }
    true
}

#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MarkPressAction {
    None,
    MoveHandle,
    EditMark,
    StartText,
    StartDrawing,
}

#[repr(C)]
pub(crate) struct MarkPress {
    pub(crate) action: MarkPressAction,
    pub(crate) index: i32,
    pub(crate) dirty: RECT,
}

#[no_mangle]
pub(crate) extern "C" fn qk_mark_store_press(
    store: &mut MarkStore,
    point: POINT,
    selected: i32,
    handle: i32,
    tool: i32,
    color: u32,
    size: i32,
    tolerance: i32,
    inside_selection: bool,
) -> MarkPress {
    let empty = RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    if selected >= 0 && handle >= 0 {
        qk_mark_edit_begin(store, selected as usize, point, handle);
        return MarkPress {
            action: MarkPressAction::MoveHandle,
            index: selected,
            dirty: empty,
        };
    }
    if !inside_selection {
        return MarkPress {
            action: MarkPressAction::None,
            index: selected,
            dirty: empty,
        };
    }
    let hit = qk_mark_store_find(store, point, tolerance, false);
    if hit >= 0 {
        qk_mark_edit_begin(store, hit as usize, point, -1);
        return MarkPress {
            action: MarkPressAction::EditMark,
            index: hit,
            dirty: empty,
        };
    }
    if tool == TEXT {
        return MarkPress {
            action: MarkPressAction::StartText,
            index: -1,
            dirty: empty,
        };
    }
    if tool != 0 {
        let dirty = qk_mark_store_begin(store, tool, color, size, point);
        return MarkPress {
            action: MarkPressAction::StartDrawing,
            index: -1,
            dirty,
        };
    }
    MarkPress {
        action: MarkPressAction::None,
        index: -1,
        dirty: empty,
    }
}

#[no_mangle]
pub(crate) extern "C" fn qk_drag_text_point(
    position: POINT,
    start: POINT,
    point: POINT,
    zoom: f64,
    limits: RECT,
) -> POINT {
    let coord = |pos: i32, delta: i32, min: i32, max: i32| {
        ((f64::from(pos) + f64::from(delta) / zoom).round() as i32).clamp(min, max.max(min))
    };
    POINT {
        x: coord(position.x, point.x - start.x, limits.left, limits.right),
        y: coord(position.y, point.y - start.y, limits.top, limits.bottom),
    }
}
