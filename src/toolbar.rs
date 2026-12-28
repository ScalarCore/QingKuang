use crate::annotations::COVER;
use crate::{
    gdi::{self, Owned},
    scroll_window::scale,
};
use std::slice;
use windows_sys::Win32::{
    Foundation::{POINT, RECT},
    Graphics::{Gdi::HDC, GdiPlus::*},
};

use crate::theme::{self, opaque};
const HOVER: u32 = opaque(theme::SURFACE);
pub(crate) const RECORD_AUDIO_CELL_WIDTH: i32 = 34;
pub(crate) const COVER_PATTERN: i32 = 17;
const ACTIVE: u32 = opaque(theme::ACCENT);
const PALETTE: [u32; 6] = [
    0xfff5_3f3f,
    0xffff_aa00,
    0xff00_b42a,
    0xff16_77ff,
    0xffff_ffff,
    0xff1d_2129,
];

type Pair = (f32, f32);

struct Glyph {
    graphics: *mut GpGraphics,
    pen: Owned<GpPen>,
    paint: u32,
    tint: u32,
    x: f32,
    y: f32,
    scale: f32,
}

fn path() -> Option<Owned<GpPath>> {
    Owned::make(GdipDeletePath, |out| unsafe {
        GdipCreatePath(FillModeAlternate, out)
    })
}

impl Glyph {
    fn point(&self, (x, y): Pair) -> PointF {
        PointF {
            X: self.x + x * self.scale,
            Y: self.y + y * self.scale,
        }
    }
    fn line(&self, a: Pair, b: Pair) {
        let (a, b) = (self.point(a), self.point(b));
        unsafe {
            GdipDrawLine(self.graphics, self.pen.ptr(), a.X, a.Y, b.X, b.Y);
        }
    }
    fn path_line(&self, path: *mut GpPath, a: Pair, b: Pair) {
        let (a, b) = (self.point(a), self.point(b));
        unsafe {
            GdipAddPathLine(path, a.X, a.Y, b.X, b.Y);
        }
    }
    fn bezier(&self, path: *mut GpPath, a: Pair, b: Pair, c: Pair, d: Pair) {
        let [a, b, c, d] = [a, b, c, d].map(|p| self.point(p));
        unsafe {
            GdipAddPathBezier(path, a.X, a.Y, b.X, b.Y, c.X, c.Y, d.X, d.Y);
        }
    }
    fn arc(&self, path: *mut GpPath, pos: Pair, size: f32, start: f32, sweep: f32) {
        let pt = self.point(pos);
        let d = size * self.scale;
        unsafe {
            GdipAddPathArc(path, pt.X, pt.Y, d, d, start, sweep);
        }
    }
    fn outline(&self, points: &[Pair], radius: f32, closed: bool) -> Option<Owned<GpPath>> {
        let path = path()?;
        let n = points.len();
        let toward = |(x, y): Pair, (xx, yy): Pair| {
            let length = (xx - x).hypot(yy - y);
            let t = if length > 0. {
                (radius / length).min(0.5)
            } else {
                0.
            };
            (x + (xx - x) * t, y + (yy - y) * t)
        };
        let mut current = if closed {
            toward(points[0], points[1])
        } else {
            points[0]
        };
        for i in 1..=if closed { n } else { n - 1 } {
            let corner = points[i % n];
            if !closed && i == n - 1 {
                self.path_line(path.ptr(), current, corner);
                break;
            }
            let a = toward(corner, current);
            let b = toward(corner, points[(i + 1) % n]);
            self.path_line(path.ptr(), current, a);
            self.bezier(path.ptr(), a, corner, corner, b);
            current = b;
        }
        if closed {
            unsafe {
                GdipClosePathFigure(path.ptr());
            }
        }
        Some(path)
    }
    /// Fills the figure with the soft tint, then strokes its outline.
    fn finish(&self, path: *mut GpPath, fill: u32) -> Option<()> {
        unsafe {
            if fill != 0 {
                let brush = gdi::solid(fill)?;
                GdipFillPath(self.graphics, brush.ptr(), path);
            }
            GdipDrawPath(self.graphics, self.pen.ptr(), path);
        }
        Some(())
    }
    fn shape(&self, points: &[Pair], radius: f32, fill: u32) -> Option<()> {
        let path = self.outline(points, radius, true)?;
        self.finish(path.ptr(), fill)
    }
    fn rounded(&self, points: &[Pair], radius: f32) -> Option<()> {
        let path = self.outline(points, radius, false)?;
        self.finish(path.ptr(), 0)
    }
    fn card(&self, x: f32, y: f32, w: f32, h: f32, radius: f32, fill: u32) -> Option<()> {
        let origin = self.point((x, y));
        let path = gdi::rounded(
            gdi::rect(origin.X, origin.Y, w * self.scale, h * self.scale),
            radius * self.scale,
        )?;
        self.finish(path.ptr(), fill)
    }
    fn oval(&self, x: f32, y: f32, w: f32, h: f32, fill: u32) -> Option<()> {
        let pos = self.point((x, y));
        let path = path()?;
        unsafe {
            GdipAddPathEllipse(path.ptr(), pos.X, pos.Y, w * self.scale, h * self.scale);
        }
        self.finish(path.ptr(), fill)
    }
    fn draw(&self, action: u32) -> Option<()> {
        let tint = self.tint;
        let solid = self.paint;
        match action {
            1 => self.card(3.5, 5., 17., 14., 3.5, tint)?,
            2 => self.oval(3., 4.5, 18., 15., tint)?,
            3 => {
                self.line((5., 19.), (15., 9.));
                self.shape(&[(19.5, 4.5), (17.5, 13.), (11., 6.5)], 1., solid)?;
            }
            4 => {
                self.shape(
                    &[
                        (3.5, 20.5),
                        (4.8, 15.2),
                        (15.8, 4.2),
                        (19.8, 8.2),
                        (8.8, 19.2),
                    ],
                    1.2,
                    tint,
                )?;
                self.line((13.6, 6.4), (17.6, 10.4));
            }
            6 => {
                self.rounded(&[(4.5, 8.), (4.5, 4.5), (19.5, 4.5), (19.5, 8.)], 1.5)?;
                self.line((12., 4.5), (12., 19.5));
                self.line((8.5, 19.5), (15.5, 19.5));
            }
            7 => {
                self.rounded(&[(8.5, 4.5), (4., 9.), (8.5, 13.5)], 1.)?;
                let path = path()?;
                self.path_line(path.ptr(), (4., 9.), (14., 9.));
                self.arc(path.ptr(), (8.5, 9.), 11., -90., 180.);
                self.path_line(path.ptr(), (14., 20.), (10., 20.));
                self.finish(path.ptr(), 0)?;
            }
            8 => {
                self.shape(
                    &[
                        (3.5, 14.5),
                        (8., 14.5),
                        (9.5, 17.),
                        (14.5, 17.),
                        (16., 14.5),
                        (20.5, 14.5),
                        (20.5, 20.5),
                        (3.5, 20.5),
                    ],
                    2.,
                    tint,
                )?;
                self.line((12., 3.5), (12., 12.5));
                self.rounded(&[(7.5, 8.), (12., 12.5), (16.5, 8.)], 1.)?;
            }
            9 => {
                self.shape(
                    &[
                        (14.2, 3.2),
                        (20.8, 9.8),
                        (19., 11.6),
                        (17.8, 11.2),
                        (14.4, 14.6),
                        (14.2, 18.4),
                        (12.4, 20.2),
                        (3.8, 11.6),
                        (5.6, 9.8),
                        (9.4, 9.6),
                        (12.8, 6.2),
                        (12.4, 5.),
                    ],
                    1.,
                    tint,
                )?;
                self.line((8.1, 15.9), (3.5, 20.5));
            }
            10 => {
                self.line((6.5, 6.5), (17.5, 17.5));
                self.line((17.5, 6.5), (6.5, 17.5));
            }
            11 | 16 => {
                // The confirm button is the one filled chip on the bar.
                self.card(2., 2., 20., 20., 6., solid)?;
                let pen = gdi::pen(0xffff_ffff, (2.3 * self.scale).max(1.5))?;
                unsafe {
                    GdipSetPenLineJoin(pen.ptr(), LineJoinRound);
                    GdipSetPenStartCap(pen.ptr(), LineCapRound);
                    GdipSetPenEndCap(pen.ptr(), LineCapRound);
                    let p = [(7., 12.3), (10.4, 15.7), (17., 9.)].map(|p| self.point(p));
                    GdipDrawLines(self.graphics, pen.ptr(), p.as_ptr(), 3);
                }
            }
            12 => {
                self.rounded(
                    &[(5.5, 16.), (3.5, 16.), (3.5, 3.5), (16., 3.5), (16., 5.5)],
                    3.,
                )?;
                self.card(8.5, 8.5, 12., 12., 3., tint)?;
            }
            13 => {
                self.card(5., 2.5, 14., 19., 3.5, tint)?;
                self.rounded(&[(8.5, 7.5), (12., 11.), (15.5, 7.5)], 0.8)?;
                self.rounded(&[(8.5, 13.), (12., 16.5), (15.5, 13.)], 0.8)?;
            }
            14 => {
                for corner in [
                    [(3., 7.5), (3., 3.), (7.5, 3.)],
                    [(16.5, 3.), (21., 3.), (21., 7.5)],
                    [(21., 16.5), (21., 21.), (16.5, 21.)],
                    [(7.5, 21.), (3., 21.), (3., 16.5)],
                ] {
                    self.rounded(&corner, 3.)?;
                }
                self.rounded(&[(7.5, 9.5), (7.5, 8.), (16.5, 8.), (16.5, 9.5)], 0.5)?;
                self.line((12., 8.), (12., 16.5));
            }
            15 => {
                self.shape(
                    &[(17., 3.), (21., 7.), (8.5, 19.5), (3., 21.), (4.5, 15.5)],
                    1.5,
                    tint,
                )?;
                self.line((14., 6.), (18., 10.));
            }
            17 => {
                self.card(10.5, 10.5, 12., 12., 3.5, tint)?;
                self.line((6.5, 2.), (6.5, 4.));
                self.line((2., 4.5), (11.5, 4.5));
                let path = path()?;
                self.bezier(path.ptr(), (9.5, 4.5), (8.8, 8.8), (6., 11.8), (2.5, 13.));
                self.finish(path.ptr(), 0)?;
                self.line((4.5, 7.5), (8.5, 11.8));
                self.rounded(&[(13.3, 19.8), (16.5, 13.2), (19.7, 19.8)], 0.5)?;
                self.line((14.6, 17.6), (18.4, 17.6));
            }
            18 => {
                self.card(2.5, 6., 13., 12., 3.5, tint)?;
                self.shape(
                    &[(15.5, 10.5), (21.5, 7.), (21.5, 17.), (15.5, 13.5)],
                    1.,
                    tint,
                )?;
            }
            19 => self.card(5., 5., 14., 14., 4., solid)?,
            _ => {}
        }
        Some(())
    }
}

#[repr(C)]
pub(crate) struct Button {
    pub action: u32,
    pub separator: bool,
}

fn fill_round(g: *mut GpGraphics, r: RectF, radius: f32, argb: u32) -> Option<Owned<GpPath>> {
    let path = gdi::rounded(r, radius)?;
    let fill = gdi::solid(argb)?;
    unsafe {
        GdipFillPath(g, fill.ptr(), path.ptr());
    }
    Some(path)
}

fn panel(g: *mut GpGraphics, r: RECT, radius: f32, shadow: u32) -> Option<()> {
    if r.right <= r.left || r.bottom <= r.top {
        return None;
    }
    let rect = gdi::rect(
        r.left as f32,
        r.top as f32,
        (r.right - r.left) as f32,
        (r.bottom - r.top) as f32,
    );
    unsafe {
        GdipSetSmoothingMode(g, SmoothingModeAntiAlias);
        GdipSetPixelOffsetMode(g, PixelOffsetModeHighQuality);
    }
    fill_round(
        g,
        RectF {
            Y: rect.Y + 2.,
            ..rect
        },
        radius,
        shadow,
    )?;
    let path = fill_round(g, rect, radius, 0xffff_ffff)?;
    let border = gdi::pen(opaque(theme::LINE), 1.)?;
    unsafe {
        GdipDrawPath(g, border.ptr(), path.ptr());
    }
    Some(())
}

fn separator(g: *mut GpGraphics, x: i32, start: i32, end: i32) -> Option<()> {
    let pen = gdi::pen(opaque(theme::LINE), 1.)?;
    unsafe {
        GdipDrawLine(g, pen.ptr(), x as f32, start as f32, x as f32, end as f32);
    }
    Some(())
}

fn main_bar(
    g: *mut GpGraphics,
    r: RECT,
    buttons: &[Button],
    hover: i32,
    tool: i32,
    undo: bool,
    cover: u32,
    dpi: u32,
) -> Option<()> {
    let px = |n| scale(n, dpi);
    // The elapsed time and buttons share one continuous recording panel.
    let recording = buttons.last().is_some_and(|b| b.action == 19);
    let panel_rect = if recording {
        RECT {
            left: 0,
            right: r.right + px(RECORD_AUDIO_CELL_WIDTH),
            ..r
        }
    } else {
        r
    };
    panel(g, panel_rect, px(8) as f32, 0x2a0f_172a)?;
    if recording {
        separator(g, r.left, r.top + px(11), r.bottom - px(11))?;
    }
    let (btn, gap) = (px(32), px(9));
    let mut x = r.left + px(5);
    let y = r.top + (r.bottom - r.top - btn) / 2;
    for (i, button) in buttons.iter().enumerate() {
        if button.separator {
            separator(g, x + gap / 2, y + px(7), y + btn - px(7))?;
            x += gap;
            continue;
        }
        let action = button.action;
        let active = (1..=6).contains(&tool) && action == tool as u32;
        let hovered = i as i32 == hover;
        let disabled = action == 7 && !undo;
        if active || (hovered && !disabled) {
            let color = if active {
                opaque(theme::SELECTED)
            } else if matches!(action, 10 | 19) {
                0xfffe_e6e6
            } else {
                HOVER
            };
            fill_round(
                g,
                gdi::rect(
                    (x + 2) as f32,
                    (y + 2) as f32,
                    (btn - 4) as f32,
                    (btn - 4) as f32,
                ),
                px(6) as f32,
                color,
            )?;
        }
        let color = match action {
            _ if disabled => 0xffc6_ccd6,
            _ if active => ACTIVE,
            11 | 16 => ACTIVE,
            10 | 19 => 0xffdc_2626,
            9 if hovered => ACTIVE,
            _ => opaque(theme::INK),
        };
        let tint = match action {
            _ if disabled => 0,
            _ if active => 0xffb4_cfff,
            _ => 0xffdc_e8ff,
        };
        let inset = px(6);
        let zoom = (btn - 2 * inset) as f32 / 24.;
        let pen = gdi::pen(color, (1.8 * zoom).max(1.5))?;
        unsafe {
            GdipSetPenLineJoin(pen.ptr(), LineJoinRound);
            GdipSetPenStartCap(pen.ptr(), LineCapRound);
            GdipSetPenEndCap(pen.ptr(), LineCapRound);
        }
        let glyph = Glyph {
            graphics: g,
            pen,
            paint: color,
            tint,
            x: (x + inset) as f32,
            y: (y + inset) as f32,
            scale: zoom,
        };
        if action == COVER as u32 {
            cover_icon(&glyph, cover)?;
        } else {
            glyph.draw(action)?;
        }
        x += btn;
    }
    Some(())
}

/// The cover button is filled with the color picked in the sub toolbar.
fn cover_icon(glyph: &Glyph, colorref: u32) -> Option<()> {
    let [r, g, b, _] = colorref.to_le_bytes();
    glyph.card(3.5, 5., 17., 14., 3.5, u32::from_le_bytes([b, g, r, 255]))?;
    // Diagonal highlights tell it apart from the rectangle tool.
    let pale = u32::from(r) * 3 + u32::from(g) * 6 + u32::from(b) > 1700;
    let shine = gdi::pen(
        if pale { 0xff82_8a96 } else { 0xccff_ffff },
        (1.6 * glyph.scale).max(1.),
    )?;
    for (a, b) in [((7.5, 13.), (11.5, 9.)), ((11., 15.5), (16.5, 10.))] {
        let (a, b) = (glyph.point(a), glyph.point(b));
        unsafe {
            GdipSetPenStartCap(shine.ptr(), LineCapRound);
            GdipSetPenEndCap(shine.ptr(), LineCapRound);
            GdipDrawLine(glyph.graphics, shine.ptr(), a.X, a.Y, b.X, b.Y);
        }
    }
    Some(())
}

fn disk(g: *mut GpGraphics, x: f32, y: f32, r: f32, color: u32) -> Option<()> {
    let brush = gdi::solid(color)?;
    unsafe {
        GdipFillEllipse(g, brush.ptr(), x - r, y - r, r * 2., r * 2.);
    }
    Some(())
}

fn sub_bar(
    g: *mut GpGraphics,
    r: RECT,
    tool: i32,
    size: i32,
    color: i32,
    hover: i32,
    dpi: u32,
) -> Option<()> {
    if tool == 0 {
        return None;
    }
    let px = |n| scale(n, dpi);
    panel(g, r, px(7) as f32, 0x280f_172a)?;
    let step = px(24);
    let mut x = r.left + px(8) + step / 2;
    let y = ((r.top + r.bottom) / 2) as f32;
    if tool != COVER {
        for i in 0..3 {
            if hover == i && size != i {
                disk(g, x as f32, y, px(10) as f32, HOVER)?;
            }
            disk(
                g,
                x as f32,
                y,
                px(2 + 2 * i) as f32 + 0.6,
                if i == size { ACTIVE } else { 0xff82_8a96 },
            )?;
            x += step;
        }
    }
    if tool == COVER && size >= 0 {
        let active = size == 1;
        if active || hover == COVER_PATTERN {
            disk(
                g,
                x as f32,
                y,
                px(10) as f32,
                if active { 0xffd6_deea } else { HOVER },
            )?;
        }
        let c = if active { ACTIVE } else { 0xff12161c };
        let sq = px(4) as f32;
        for row in 0..3 {
            for col in 0..3 {
                if (row + col) % 2 == 0 {
                    fill_round(
                        g,
                        gdi::rect(
                            x as f32 + (col as f32 - 1.5) * (sq + 1.),
                            y + (row as f32 - 1.5) * (sq + 1.),
                            sq,
                            sq,
                        ),
                        0.7,
                        c,
                    )?;
                }
            }
        }
    }
    // Cover has one mode button where the other tools have three sizes.
    x = r.left + swatch_start(dpi, step, tool) + step / 2;
    separator(
        g,
        x - step / 2 - (px(10) - px(10) / 2),
        r.top + px(7),
        r.bottom - px(7),
    )?;
    let sw = px(15) as f32;
    let rad = px(3) as f32;
    for (i, paint) in PALETTE.into_iter().enumerate() {
        let selected = i as i32 == color;
        let (left, top) = (x as f32 - sw / 2., y - sw / 2.);
        if selected || 10 + i as i32 == hover {
            fill_round(
                g,
                gdi::rect(left - 3., top - 3., sw + 6., sw + 6.),
                rad + 1.5,
                if selected { 0xffd6_deea } else { HOVER },
            )?;
        }
        let path = fill_round(g, gdi::rect(left, top, sw, sw), rad, paint)?;
        if i == 4 {
            let outline = gdi::pen(0xffb4_becc, 1.)?;
            unsafe {
                GdipDrawPath(g, outline.ptr(), path.ptr());
            }
        }
        x += step;
    }
    Some(())
}

#[repr(C)]
pub(crate) struct Target {
    pub dc: HDC,
    pub pixels: *mut u32,
    pub w: i32,
    pub h: i32,
}

impl Target {
    fn draw(&self, paint: impl FnOnce(*mut GpGraphics) -> Option<()>) -> Option<()> {
        if self.pixels.is_null() {
            paint(gdi::canvas(self.dc)?.ptr())
        } else {
            let image = gdi::pargb(self.pixels, self.w, self.h)?;
            let canvas = Owned::make(GdipDeleteGraphics, |out| unsafe {
                GdipGetImageGraphicsContext(image.ptr(), out)
            })?;
            paint(canvas.ptr())
        }
    }
}

#[no_mangle]
pub(crate) unsafe extern "C" fn qk_main_toolbar(
    target: &Target,
    rect: RECT,
    buttons: *const Button,
    count: usize,
    hover: i32,
    tool: i32,
    undo: bool,
    cover: u32,
    dpi: u32,
) {
    let buttons = if count == 0 {
        &[]
    } else {
        slice::from_raw_parts(buttons, count)
    };
    target.draw(|g| main_bar(g, rect, buttons, hover, tool, undo, cover, dpi));
}

#[no_mangle]
pub(crate) extern "C" fn qk_sub_toolbar(
    target: &Target,
    rect: RECT,
    tool: i32,
    size: i32,
    color: i32,
    hover: i32,
    dpi: u32,
) {
    target.draw(|g| sub_bar(g, rect, tool, size, color, hover, dpi));
}

fn swatch_start(dpi: u32, cell: i32, tool: i32) -> i32 {
    let controls = if tool == COVER { 1 } else { 3 };
    scale(8, dpi) + controls * cell + scale(10, dpi)
}

#[no_mangle]
pub(crate) extern "C" fn qk_toolbar_hit(r: RECT, pt: POINT, tool: i32, dpi: u32) -> i32 {
    if tool == 0 || pt.x < r.left || pt.x >= r.right || pt.y < r.top || pt.y >= r.bottom {
        return -1;
    }
    let cell = scale(24, dpi).max(1);
    let x = pt.x - r.left;
    let size_hit = x - scale(8, dpi);
    if tool != COVER && (0..3 * cell).contains(&size_hit) {
        return size_hit / cell;
    }
    if tool == COVER && (0..cell).contains(&size_hit) {
        return COVER_PATTERN;
    }
    let offset = x - swatch_start(dpi, cell, tool);
    if (0..6 * cell).contains(&offset) {
        return 10 + offset / cell;
    }
    -1
}

#[repr(C)]
pub(crate) struct Bars {
    pub(crate) main: RECT,
    pub(crate) sub: RECT,
}

fn bounds(x: i32, y: i32, w: i32, h: i32) -> RECT {
    RECT {
        left: x,
        top: y,
        right: x + w,
        bottom: y + h,
    }
}
const EMPTY_RECT: RECT = RECT {
    left: 0,
    top: 0,
    right: 0,
    bottom: 0,
};

pub(crate) fn sub_toolbar_width(tool: i32, dpi: u32) -> i32 {
    let px = |n| scale(n, dpi);
    if tool == 0 {
        0
    } else {
        let cells = if tool == COVER { 7 } else { 9 };
        px(16) + cells * px(24) + px(10)
    }
}

fn bar_widths(dpi: u32, buttons: i32, separators: i32, tool: i32) -> (i32, i32) {
    let px = |n| scale(n, dpi);
    let main = px(10) + buttons * px(32) + separators * px(9);
    (main, sub_toolbar_width(tool, dpi))
}

#[no_mangle]
pub(crate) extern "C" fn qk_overlay_bars(
    selection: RECT,
    monitor: RECT,
    dpi: u32,
    buttons: i32,
    separators: i32,
    tool: i32,
) -> Bars {
    let px = |n| scale(n, dpi);
    let (main, sub) = bar_widths(dpi, buttons, separators, tool);
    let (mh, sh) = (px(40), if sub == 0 { 0 } else { px(34) });
    let gap = px(6);
    let total = mh + if sh == 0 { 0 } else { gap + sh };
    let clamp_x = |x: i32, w: i32| {
        let left = monitor.left + 6;
        x.max(left).min((monitor.right - w - 6).max(left))
    };
    let x = clamp_x(selection.right - main, main);
    let below = selection.bottom + gap;
    let above = selection.top - gap - mh;
    let (y, sub_below) = if below + total <= monitor.bottom - 6 {
        (below, true)
    } else if above - (total - mh) >= monitor.top + 6 {
        (above, false)
    } else {
        (selection.bottom - total - px(10), true)
    };
    let sy = if sub_below {
        y + mh + gap
    } else {
        y - gap - sh
    };
    Bars {
        main: bounds(x, y, main, mh),
        sub: if sub == 0 {
            EMPTY_RECT
        } else {
            bounds(clamp_x(x, sub), sy, sub, sh)
        },
    }
}

#[repr(C)]
pub(crate) struct PinBars {
    pub(crate) bars: Bars,
    pub(crate) window: RECT,
}

#[no_mangle]
pub(crate) extern "C" fn qk_pin_bars(
    pin: RECT,
    work: RECT,
    dpi: u32,
    buttons: i32,
    separators: i32,
    tool: i32,
) -> PinBars {
    let px = |n| scale(n, dpi);
    let (main, sub) = bar_widths(dpi, buttons, separators, tool);
    let (mh, sh) = (px(40), if sub == 0 { 0 } else { px(34) });
    let pad = px(5);
    let (w, h) = (main.max(sub), mh + if sh == 0 { 0 } else { pad + sh });
    let x = (pin.right - w).clamp(work.left + 4, (work.right - w - 4).max(work.left + 4));
    let below = pin.bottom + px(6);
    let y = if below + h > work.bottom - 4 {
        pin.top - h - px(6)
    } else {
        below
    };
    let y = y.clamp(work.top + 4, (work.bottom - h - 4).max(work.top + 4));
    let bars = Bars {
        main: bounds(pad, pad, main, mh),
        sub: if sh == 0 {
            EMPTY_RECT
        } else {
            bounds(pad, 2 * pad + mh, sub, sh)
        },
    };
    PinBars {
        bars,
        window: bounds(x - pad, y - pad, w + 2 * pad, h + 2 * pad),
    }
}

fn main_cells(
    rect: RECT,
    dpi: u32,
    count: usize,
    mask: u64,
) -> impl Iterator<Item = (usize, RECT, bool)> {
    let mut x = rect.left + scale(5, dpi);
    (0..count.min(64)).map(move |i| {
        let separator = mask & (1 << i) != 0;
        let w = scale(if separator { 9 } else { 32 }, dpi);
        let cell = RECT {
            left: x,
            right: x + w,
            ..rect
        };
        x += w;
        (i, cell, separator)
    })
}

#[no_mangle]
pub(crate) extern "C" fn qk_main_cell(
    rect: RECT,
    dpi: u32,
    count: usize,
    mask: u64,
    index: usize,
) -> RECT {
    main_cells(rect, dpi, count, mask)
        .nth(index)
        .map_or(EMPTY_RECT, |(_, cell, _)| cell)
}
#[no_mangle]
pub(crate) unsafe extern "C" fn qk_main_hit(
    rect: RECT,
    dpi: u32,
    count: usize,
    mask: u64,
    pt: POINT,
    output: *mut RECT,
) -> i32 {
    if pt.x < rect.left || pt.x >= rect.right || pt.y < rect.top || pt.y >= rect.bottom {
        return -1;
    }
    for (i, cell, separator) in main_cells(rect, dpi, count, mask) {
        if !separator && cell.left <= pt.x && pt.x < cell.right {
            if let Some(result) = output.as_mut() {
                *result = cell;
            }
            return i as i32;
        }
    }
    -1
}
