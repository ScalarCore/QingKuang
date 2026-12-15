use crate::{ffi::Wide, gdi, scroll_window::scale};
use std::{ptr, slice};
use windows_sys::{
    core::w,
    Win32::{
        Foundation::{POINT, RECT},
        Graphics::{Gdi::HDC, GdiPlus::*},
    },
};

struct TextCanvas {
    graphics: gdi::Owned<GpGraphics>,
    font: gdi::Owned<GpFont>,
    format: Option<gdi::Owned<GpStringFormat>>,
}
impl TextCanvas {
    fn new(dc: HDC, size: f32, typographic: bool) -> Option<Self> {
        let graphics = gdi::canvas(dc)?;
        let family = gdi::family(w!("Microsoft YaHei UI"))?;
        let font = gdi::font(&family, size, false)?;
        let format = if typographic {
            Some(gdi::typographic(true)?)
        } else {
            None
        };
        Some(Self {
            graphics,
            font,
            format,
        })
    }
    fn g(&self) -> *mut GpGraphics {
        self.graphics.ptr()
    }
    fn format(&self) -> *mut GpStringFormat {
        self.format.as_ref().map_or(ptr::null_mut(), |f| f.ptr())
    }
    fn measure(&self, t: &[u16]) -> RectF {
        let mut bounds = gdi::rect(0., 0., 0., 0.);
        if !t.is_empty() {
            unsafe {
                GdipMeasureString(
                    self.g(),
                    t.as_ptr(),
                    t.len() as i32,
                    self.font.ptr(),
                    &gdi::rect(0., 0., 0., 0.),
                    self.format(),
                    &mut bounds,
                    ptr::null_mut(),
                    ptr::null_mut(),
                );
            }
        }
        bounds
    }
    fn text(&self, text: &[u16], x: f32, y: f32, color: u32) -> Option<()> {
        let fill = gdi::solid(color)?;
        unsafe {
            GdipDrawString(
                self.g(),
                text.as_ptr(),
                text.len() as i32,
                self.font.ptr(),
                &gdi::rect(x, y, 0., 0.),
                self.format(),
                fill.ptr(),
            );
        }
        Some(())
    }
}

fn device_bounds(r: RectF) -> RECT {
    RECT {
        left: r.X.floor() as i32,
        top: r.Y.floor() as i32,
        right: (r.X + r.Width).ceil() as i32,
        bottom: (r.Y + r.Height).ceil() as i32,
    }
}

fn dashed(g: *mut GpGraphics, r: RectF, pat: [f32; 2], color: u32) -> Option<()> {
    let pen = gdi::pen(color, 1.)?;
    unsafe {
        GdipSetPenDashArray(pen.ptr(), pat.as_ptr(), 2);
        GdipDrawRectangle(g, pen.ptr(), r.X, r.Y, r.Width, r.Height);
    }
    Some(())
}
fn dots(g: *mut GpGraphics, points: &[(f32, f32)], radius: f32) -> Option<()> {
    let fill = gdi::solid(0xffff_ffff)?;
    let ring = gdi::pen(0xff16_77ff, 1.6)?;
    unsafe {
        for &(x, y) in points {
            GdipFillEllipse(
                g,
                fill.ptr(),
                x - radius,
                y - radius,
                radius * 2.,
                radius * 2.,
            );
            GdipDrawEllipse(
                g,
                ring.ptr(),
                x - radius,
                y - radius,
                radius * 2.,
                radius * 2.,
            );
        }
    }
    Some(())
}
fn round_line(g: *mut GpGraphics, pen: *mut GpPen, a: (f32, f32), b: (f32, f32)) {
    unsafe {
        GdipDrawLine(g, pen, a.0, a.1, b.0, b.1);
    }
}

#[no_mangle]
pub(crate) unsafe extern "C" fn qk_measure_mark_text(
    dc: HDC,
    text: Wide,
    pos: POINT,
    px: f32,
) -> RECT {
    let m =
        TextCanvas::new(dc, px, true).map_or(gdi::rect(0., 0., 0., 0.), |c| c.measure(text.read()));
    RECT {
        left: pos.x,
        top: pos.y,
        right: pos.x + 8.max(m.Width.ceil() as i32 + 4),
        bottom: pos.y + ((px * 1.25).ceil() as i32).max(m.Height.ceil() as i32 + 2),
    }
}

#[repr(C)]
pub(crate) struct Editor {
    pub(crate) text: Wide,
    pub(crate) composing: Wide,
    pub(crate) start: i32,
    pub(crate) end: i32,
    pub(crate) pos: POINT,
    pub(crate) color: u32,
    pub(crate) px: f32,
    pub(crate) caret: bool,
    pub(crate) dpi: u32,
}

fn draw_editor(canvas: &TextCanvas, e: &Editor, frame: *mut RECT, delete: *mut RECT) -> Option<()> {
    let g = canvas.g();
    unsafe {
        GdipSetSmoothingMode(g, SmoothingModeAntiAlias);
        GdipSetPixelOffsetMode(g, PixelOffsetModeHighQuality);
        GdipSetTextRenderingHint(g, TextRenderingHintAntiAliasGridFit);
    }
    let (text, composing) = unsafe { (e.text.read(), e.composing.read()) };
    let (start, end) = (
        e.start.min(e.end).clamp(0, text.len() as i32) as usize,
        e.start.max(e.end).clamp(0, text.len() as i32) as usize,
    );
    let display: Vec<_> = text[..start]
        .iter()
        .chain(composing)
        .chain(&text[start..])
        .copied()
        .collect();
    let line_h = (e.px * 1.25).max(canvas.measure(&[0x6d4b, 65, 103]).Height);
    let size = canvas.measure(&display);
    let (x, y) = (e.pos.x as f32, e.pos.y as f32);
    let (pad_x, pad_y) = (scale(7, e.dpi) as f32, scale(4, e.dpi) as f32);
    let frame_rect = gdi::rect(
        x - pad_x,
        y - pad_y,
        size.Width.max(2.) + pad_x * 2.,
        size.Height.max(line_h) + pad_y * 2.,
    );
    let prefix = canvas.measure(&text[..start]).Width;
    if end > start && composing.is_empty() {
        let fill = gdi::solid(0x4b16_77ff)?;
        let end = canvas.measure(&text[..end]).Width;
        unsafe {
            GdipFillRectangle(g, fill.ptr(), x + prefix, y, (end - prefix).max(2.), line_h);
        }
    }
    if !display.is_empty() {
        let (r, gc, b) = (e.color & 255, (e.color >> 8) & 255, (e.color >> 16) & 255);
        let color = (r << 16) | (gc << 8) | b;
        let luminance = (r * 299 + gc * 587 + b * 114) / 1000;
        canvas.text(
            &display,
            x + 1.,
            y + 1.,
            if luminance > 180 {
                0x6400_0000
            } else {
                0x3cff_ffff
            },
        )?;
        canvas.text(&display, x, y, 0xff00_0000 | color)?;
        if !composing.is_empty() {
            let pen = gdi::pen(0xc800_0000 | color, 1.5)?;
            unsafe {
                GdipSetPenDashStyle(pen.ptr(), DashStyleDot);
            }
            let baseline = y + line_h - 1.;
            round_line(
                g,
                pen.ptr(),
                (x + prefix, baseline),
                (x + prefix + canvas.measure(composing).Width, baseline),
            );
        }
    }
    if e.caret {
        let caret = x + canvas.measure(&display[..end + composing.len()]).Width;
        let pen = gdi::pen(0xf518_1c24, 1.6)?;
        round_line(g, pen.ptr(), (caret, y + 1.), (caret, y + line_h - 1.));
    }
    dashed(g, frame_rect, [4., 3.], 0xd23b_82f6)?;
    let RectF {
        X: left,
        Y: top,
        Width: width,
        Height: height,
    } = frame_rect;
    let (right, bottom) = (left + width, top + height);
    if !display.is_empty() {
        dots(
            g,
            &[(left, top), (left, bottom), (right, bottom)],
            scale(4, e.dpi) as f32,
        )?;
    }
    let radius = scale(7, e.dpi) as f32;
    let fill = gdi::solid(0xff16_77ff)?;
    let cross = gdi::pen(0xffff_ffff, 1.5)?;
    unsafe {
        GdipFillEllipse(
            g,
            fill.ptr(),
            right - radius,
            top - radius,
            radius * 2.,
            radius * 2.,
        );
        GdipSetPenStartCap(cross.ptr(), LineCapRound);
        GdipSetPenEndCap(cross.ptr(), LineCapRound);
    }
    let arm = radius * 0.42;
    round_line(
        g,
        cross.ptr(),
        (right - arm, top - arm),
        (right + arm, top + arm),
    );
    round_line(
        g,
        cross.ptr(),
        (right + arm, top - arm),
        (right - arm, top + arm),
    );
    unsafe {
        if let Some(out) = frame.as_mut() {
            *out = device_bounds(frame_rect);
        }
        if let Some(out) = delete.as_mut() {
            *out = RECT {
                left: (right - radius - 3.).floor() as i32,
                top: (top - radius - 3.).floor() as i32,
                right: (right + radius + 3.).ceil() as i32,
                bottom: (top + radius + 3.).ceil() as i32,
            };
        }
    }
    Some(())
}

#[no_mangle]
pub(crate) extern "C" fn qk_draw_mark_text_editor(
    dc: HDC,
    e: &Editor,
    frame: *mut RECT,
    delete: *mut RECT,
) {
    if let Some(canvas) = TextCanvas::new(dc, e.px, true) {
        draw_editor(&canvas, e, frame, delete);
    }
}

#[no_mangle]
pub(crate) extern "C" fn qk_draw_text_hover(dc: HDC, r: RECT, dpi: u32) {
    if r.left >= r.right || r.top >= r.bottom {
        return;
    }
    if let Some(canvas) = gdi::canvas(dc) {
        let (x, y) = (scale(5, dpi), scale(3, dpi));
        unsafe {
            GdipSetSmoothingMode(canvas.ptr(), SmoothingModeNone);
        }
        dashed(
            canvas.ptr(),
            gdi::rect(
                (r.left - x) as f32,
                (r.top - y) as f32,
                (r.right - r.left + 2 * x) as f32,
                (r.bottom - r.top + 2 * y) as f32,
            ),
            [3., 3.],
            0xaf3b_82f6,
        );
    }
}

#[no_mangle]
pub(crate) unsafe extern "C" fn qk_mark_text_cursor(
    dc: HDC,
    text: Wide,
    pos: POINT,
    px: f32,
    click: POINT,
) -> i32 {
    let text = text.read();
    let x = (click.x - pos.x) as f32;
    if x <= 0. || text.is_empty() {
        return 0;
    }
    let Some(canvas) = TextCanvas::new(dc, px, true) else {
        return 0;
    };
    let mut previous = 0.;
    for i in 1..=text.len() {
        let width = canvas.measure(&text[..i]).Width;
        if x < (previous + width) * 0.5 {
            return i as i32 - 1;
        }
        previous = width;
    }
    text.len() as i32
}

#[no_mangle]
pub(crate) extern "C" fn qk_text_corner(r: RECT, pt: POINT, radius: i32) -> i32 {
    if r.left >= r.right || r.top >= r.bottom {
        return -1;
    }
    for (i, x, y) in [
        (0, r.left, r.top),
        (2, r.right, r.bottom),
        (3, r.left, r.bottom),
    ] {
        let (dx, dy) = (
            i64::from(pt.x) - i64::from(x),
            i64::from(pt.y) - i64::from(y),
        );
        if dx * dx + dy * dy <= i64::from(radius).pow(2) {
            return i;
        }
    }
    -1
}

#[no_mangle]
pub(crate) unsafe extern "C" fn qk_draw_mark_handles(
    dc: HDC,
    points: *const POINT,
    count: usize,
    guide: *const RECT,
    dpi: u32,
) {
    if count == 0 {
        return;
    }
    let Some(canvas) = gdi::canvas(dc) else {
        return;
    };
    let g = canvas.ptr();
    GdipSetSmoothingMode(g, SmoothingModeAntiAlias);
    GdipSetPixelOffsetMode(g, PixelOffsetModeHighQuality);
    if let Some(r) = guide.as_ref() {
        dashed(
            g,
            gdi::rect(
                r.left as f32,
                r.top as f32,
                (r.right - r.left) as f32,
                (r.bottom - r.top) as f32,
            ),
            [4., 3.],
            0xc83b_82f6,
        );
    }
    let pts: Vec<_> = slice::from_raw_parts(points, count)
        .iter()
        .map(|p| (p.x as f32, p.y as f32))
        .collect();
    dots(g, &pts, scale(4, dpi) as f32);
}

#[no_mangle]
pub(crate) unsafe extern "C" fn qk_draw_tooltip(
    dc: HDC,
    anchor: RECT,
    bounds: RECT,
    text: Wide,
    dpi: u32,
) {
    let text = text.read();
    if text.is_empty() {
        return;
    }
    let draw = || -> Option<()> {
        let px = |v| scale(v, dpi) as f32;
        let canvas = TextCanvas::new(dc, px(12), false)?;
        let g = canvas.g();
        GdipSetSmoothingMode(g, SmoothingModeAntiAlias);
        GdipSetTextRenderingHint(g, TextRenderingHintClearTypeGridFit);
        let measure = canvas.measure(text);
        let (width, height) = (measure.Width + 2. * px(8), measure.Height + 2. * px(4));
        let min = (bounds.left + 4) as f32;
        let x = ((anchor.left + anchor.right) as f32 * 0.5 - width * 0.5)
            .clamp(min, (bounds.right as f32 - width - 4.).max(min));
        let above = anchor.top as f32 - height - px(6);
        let y = if above < (bounds.top + 4) as f32 {
            anchor.bottom as f32 + px(6)
        } else {
            above
        };
        let path = gdi::rounded(gdi::rect(x, y, width, height), px(5))?;
        let fill = gdi::solid(0xfaff_ffff)?;
        let edge = gdi::pen(0xebd8_dee6, 1.)?;
        GdipFillPath(g, fill.ptr(), path.ptr());
        GdipDrawPath(g, edge.ptr(), path.ptr());
        canvas.text(text, x + px(8), y + px(4), 0xff2a_3038)
    };
    draw();
}
