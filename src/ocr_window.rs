use crate::{export, ffi::Wide, gdi, scroll_window::Bitmap};
use std::{
    cell::{Cell, RefCell},
    ffi::c_void,
    mem::{size_of, zeroed},
    ptr,
    rc::Rc,
    slice,
};
use windows_sys::{
    core::w,
    Win32::{
        Foundation::{HINSTANCE, HWND, LPARAM, POINT, RECT, SIZE, WPARAM},
        Graphics::{Gdi::*, GdiPlus::*},
        UI::{
            Controls::*,
            HiDpi::{AdjustWindowRectExForDpi, GetDpiForWindow},
            Input::KeyboardAndMouse::*,
            WindowsAndMessaging::*,
        },
    },
};

const COPY: i32 = 100;
const EDIT: i32 = 101;
const STATUS: i32 = 102;
const KEEP: i32 = 103;
const RESULT_TIMER: usize = 1;
const SYNC_TIMER: usize = 2;
const USER: i32 = (2 * size_of::<isize>()) as i32;
const NO_SELECTION: usize = u32::MAX as usize;

thread_local! {
    static WINDOW: Cell<HWND> = const { Cell::new(ptr::null_mut()) };
    static KEEP_BREAKS: Cell<bool> = const { Cell::new(false) };
}

#[derive(Clone, Copy)]
#[repr(C)]
pub(crate) struct Word {
    pub box_: RECT,
    pub line: i32,
    pub start: [i32; 2],
    pub end: [i32; 2],
}
#[derive(Clone, Copy)]
#[repr(C)]
pub(crate) struct Line {
    pub first: i32,
    pub end: i32,
    pub box_: RECT,
}
#[repr(C)]
pub(crate) struct Payload {
    pub state: i32,
    pub model: bool,
    pub words: *const Word,
    pub word_count: usize,
    pub lines: *const Line,
    pub line_count: usize,
    pub text: [Wide; 2],
    pub summary: Wide,
}
pub(crate) type Receive = extern "C" fn(*mut c_void, *const Payload);

#[derive(Clone, Copy)]
#[repr(C)]
pub(crate) struct Hooks {
    pub poll: extern "C" fn(*mut c_void, *mut c_void, Receive) -> bool,
    pub cancel: extern "C" fn(*mut c_void),
}

struct Job {
    handle: *mut c_void,
    hooks: Hooks,
}
impl Drop for Job {
    fn drop(&mut self) {
        (self.hooks.cancel)(self.handle);
    }
}

struct ResultText {
    state: i32,
    model: bool,
    words: Vec<Word>,
    original_words: Vec<Word>,
    lines: Vec<Line>,
    original: [Vec<u16>; 2],
    summary: String,
}
extern "C" fn receive(ctx: *mut c_void, payload: *const Payload) {
    unsafe {
        let Some(data) = payload.as_ref() else { return };
        let copy = if data.word_count == 0 {
            Vec::new()
        } else {
            slice::from_raw_parts(data.words, data.word_count).to_vec()
        };
        let lines = if data.line_count == 0 {
            Vec::new()
        } else {
            slice::from_raw_parts(data.lines, data.line_count).to_vec()
        };
        *(ctx as *mut Option<ResultText>) = Some(ResultText {
            state: data.state,
            model: data.model,
            original_words: copy.clone(),
            words: copy,
            lines,
            original: std::array::from_fn(|i| data.text[i].read().to_vec()),
            summary: String::from_utf16_lossy(data.summary.read()),
        });
    }
}

struct View {
    pane: RECT,
    scale: f64,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    scroll: i32,
    limit: i32,
}
impl Default for View {
    fn default() -> Self {
        Self {
            pane: unsafe { zeroed() },
            scale: 1.0,
            x: 0,
            y: 0,
            width: 0,
            height: 0,
            scroll: 0,
            limit: 0,
        }
    }
}
impl View {
    fn update(&mut self, w: i32, h: i32, dpi: u32) {
        let margin = scale(16, dpi);
        let (pw, ph) = (width(self.pane), height(self.pane));
        let (aw, ah) = ((pw - margin * 2).max(1), (ph - margin * 2).max(1));
        let mut ratio = (f64::from(aw) / f64::from(w.max(1))).min(1.0);
        if f64::from(h) * ratio > f64::from(ah) {
            let fit = f64::from(ah) / f64::from(h.max(1));
            if fit >= ratio * 0.6 {
                ratio = fit;
            }
        }
        self.scale = ratio;
        self.width = (f64::from(w) * ratio).round().max(1.0) as i32;
        self.height = (f64::from(h) * ratio).round().max(1.0) as i32;
        self.x = self.pane.left + (pw - self.width) / 2;
        if self.height <= ah {
            self.y = self.pane.top + (ph - self.height) / 2;
            self.limit = 0;
        } else {
            self.y = self.pane.top + margin;
            self.limit = self.height - ah;
        }
        self.scroll = self.scroll.clamp(0, self.limit);
    }

    fn client(&self, r: RECT) -> RECT {
        let x = |v| self.x + (f64::from(v) * self.scale).round() as i32;
        let y = |v| self.y - self.scroll + (f64::from(v) * self.scale).round() as i32;
        rect(x(r.left), y(r.top), x(r.right), y(r.bottom))
    }

    fn image(&self, pt: POINT) -> POINT {
        POINT {
            x: (f64::from(pt.x - self.x) / self.scale).round() as i32,
            y: (f64::from(pt.y - self.y + self.scroll) / self.scale).round() as i32,
        }
    }
}

struct Dialog {
    job: Job,
    image: Bitmap,
    scaled: Bitmap,
    scaled_valid: bool,
    result: Option<ResultText>,
    view: View,
    font: HFONT,
    text_font: HFONT,
    white: HBRUSH,
    text: Vec<u16>,
    mode: usize,
    edited: bool,
    selection: (usize, usize),
    hover: Option<usize>,
    tracking: bool,
    dragging: bool,
    anchor: Option<usize>,
    down: POINT,
    down_time: u32,
    down_line: Option<usize>,
    /// Width of the recognized table in the text box, zero without one.
    table: i32,
}
impl Drop for Dialog {
    fn drop(&mut self) {
        unsafe {
            for h in [self.font, self.text_font, self.white] {
                if !h.is_null() {
                    DeleteObject(h);
                }
            }
        }
    }
}

fn rect(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
    RECT {
        left,
        top,
        right,
        bottom,
    }
}
fn width(r: RECT) -> i32 {
    r.right - r.left
}
fn height(r: RECT) -> i32 {
    r.bottom - r.top
}
fn union(a: RECT, b: RECT) -> RECT {
    rect(
        a.left.min(b.left),
        a.top.min(b.top),
        a.right.max(b.right),
        a.bottom.max(b.bottom),
    )
}
fn inside(r: RECT, p: POINT) -> bool {
    r.left <= p.x && p.x < r.right && r.top <= p.y && p.y < r.bottom
}
fn scale(px: i32, dpi: u32) -> i32 {
    ((i64::from(px) * i64::from(if dpi == 0 { 96 } else { dpi }) + 48) / 96) as i32
}
fn coords(lp: isize) -> POINT {
    POINT {
        x: (lp as u16 as i16) as i32,
        y: ((lp >> 16) as u16 as i16) as i32,
    }
}
fn ready(d: &Dialog) -> bool {
    d.result.as_ref().is_some_and(|r| r.state == 3)
}
fn edit(hwnd: HWND) -> HWND {
    unsafe { GetDlgItem(hwnd, EDIT) }
}
fn invalidate(hwnd: HWND, d: &Dialog) {
    unsafe {
        InvalidateRect(hwnd, &d.view.pane, 0);
    }
}
fn status(hwnd: HWND, text: &str) {
    let units: Vec<_> = text.encode_utf16().chain([0]).collect();
    unsafe {
        SetDlgItemTextW(hwnd, STATUS, units.as_ptr());
    }
}

fn layout(hwnd: HWND, d: &mut Dialog) {
    unsafe {
        let mut r: RECT = zeroed();
        GetClientRect(hwnd, &mut r);
        let dpi = GetDpiForWindow(hwnd);
        let sc = |n| scale(n, dpi);
        let (w, h) = (width(r), height(r));
        let margin = sc(14);
        let mut right = (w * 38 / 100).clamp(sc(300), sc(480));
        if d.table != 0 {
            right = right.max(text_side(d.table, dpi).min(w * 65 / 100));
        }
        d.view.pane = rect(0, 0, (w - right).max(1), h);
        let x = d.view.pane.right + margin;
        let rw = (right - margin * 2).max(1);
        let (keep, copy, bar, header) = (sc(104), sc(84), sc(30), sc(22));
        let by = h - margin - bar;
        let top = margin + header + sc(6);
        for (id, x, y, w, h) in [
            (STATUS, x, margin, (rw - keep - sc(8)).max(1), header),
            (KEEP, x + rw - keep, margin - sc(3), keep, header + sc(4)),
            (COPY, x + rw - copy, by, copy, bar),
            (EDIT, x, top, rw, (by - margin - top).max(1)),
        ] {
            MoveWindow(GetDlgItem(hwnd, id), x, y, w, h, 1);
        }
        d.view.update(d.image.w, d.image.h, dpi);
        InvalidateRect(hwnd, ptr::null(), 0);
    }
}

fn hit_line(d: &Dialog, p: POINT, nearest: bool) -> Option<usize> {
    let p = d.view.image(p);
    d.result
        .as_ref()?
        .lines
        .iter()
        .enumerate()
        .filter_map(|(i, line)| {
            let b = line.box_;
            let pad = (height(b) / 4).max(2);
            let dx = (b.left - pad - p.x).max(p.x - b.right - pad).max(0);
            let dy = (b.top - pad - p.y).max(p.y - b.bottom - pad).max(0);
            (nearest || (dx == 0 && dy == 0)).then_some((i, i64::from(dy) * 100000 + i64::from(dx)))
        })
        .min_by_key(|&(_, score)| score)
        .map(|(i, _)| i)
}

fn hit_word(d: &Dialog, line: Option<usize>, p: POINT) -> Option<usize> {
    let line = d.result.as_ref()?.lines[line?];
    let p = d.view.image(p);
    (line.first as usize..line.end as usize).min_by_key(|&i| {
        let b = d.result.as_ref().unwrap().words[i].box_;
        (b.left - p.x).max(p.x - b.right).max(0)
    })
}

fn selected(word: &Word, mode: usize, selection: (usize, usize)) -> bool {
    let (a, b) = selection;
    let (start, end) = (word.start[mode] as usize, word.end[mode] as usize);
    if a == b {
        start <= a && a <= end
    } else {
        start < b && end > a
    }
}

fn edit_selection(hwnd: HWND) -> (usize, usize) {
    let (mut a, mut b) = (0u32, 0u32);
    unsafe {
        SendMessageW(
            edit(hwnd),
            EM_GETSEL,
            (&mut a as *mut u32) as usize,
            (&mut b as *mut u32) as isize,
        );
    }
    (a as usize, b as usize)
}

fn sync(hwnd: HWND, d: &mut Dialog, reveal: bool) {
    if !ready(d) {
        return;
    }
    let selection = edit_selection(hwnd);
    if selection == d.selection {
        return;
    }
    d.selection = selection;
    if reveal && d.view.limit > 0 {
        let highlight = d
            .result
            .as_ref()
            .unwrap()
            .words
            .iter()
            .filter(|word| selected(word, d.mode, selection))
            .map(|word| word.box_)
            .reduce(union);
        if let Some(r) = highlight {
            let r = d.view.client(r);
            let m = scale(16, unsafe { GetDpiForWindow(hwnd) });
            let (top, bottom) = (d.view.pane.top + m, d.view.pane.bottom - m);
            if r.top < top {
                d.view.scroll -= top - r.top + m;
            } else if r.bottom > bottom {
                d.view.scroll += r.bottom - bottom + m;
            }
            d.view.scroll = d.view.scroll.clamp(0, d.view.limit);
        }
    }
    invalidate(hwnd, d);
}

fn select_text(hwnd: HWND, d: &mut Dialog, first: usize, end: usize) {
    unsafe {
        SendMessageW(edit(hwnd), EM_SETSEL, first, end as isize);
        SendMessageW(edit(hwnd), EM_SCROLLCARET, 0, 0);
    }
    sync(hwnd, d, false);
}

fn select_words(hwnd: HWND, d: &mut Dialog, first: Option<usize>, end: Option<usize>) {
    let (Some(a), Some(b)) = (first, end) else {
        return;
    };
    let words = &d.result.as_ref().unwrap().words;
    let first = words[a.min(b)].start[d.mode] as usize;
    let end = words[a.max(b)].end[d.mode] as usize;
    select_text(hwnd, d, first, end);
}

fn remap(words: &mut [Word], mode: usize, before: &[u16], after: &[u16]) {
    let prefix = before.iter().zip(after).take_while(|(a, b)| a == b).count();
    let suffix = before[prefix..]
        .iter()
        .rev()
        .zip(after[prefix..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let (prefix, old_end, new_end) = (
        prefix as i32,
        (before.len() - suffix) as i32,
        (after.len() - suffix) as i32,
    );
    let map = |i| {
        if i <= prefix {
            i
        } else if i >= old_end {
            i + new_end - old_end
        } else {
            new_end
        }
    };
    for word in words {
        word.start[mode] = map(word.start[mode]);
        word.end[mode] = map(word.end[mode]).max(word.start[mode]);
    }
}

fn prepare_scaled(d: &mut Dialog) {
    let v = &d.view;
    if v.scale >= 0.999 {
        return;
    }
    if (d.scaled.w, d.scaled.h) != (v.width, v.height) {
        d.scaled_valid = false;
    }
    if d.scaled_valid || !d.scaled.make(v.width, v.height) {
        return;
    }
    unsafe {
        let Some(source) = gdi::Owned::make(GdipDisposeImage, |out| {
            GdipCreateBitmapFromScan0(
                d.image.w,
                d.image.h,
                d.image.w * 4,
                0x00022009,
                d.image.pixels.cast(),
                out.cast(),
            )
        }) else {
            return;
        };
        let Some(g) = gdi::canvas(d.scaled.dc) else {
            return;
        };
        GdipSetInterpolationMode(g.ptr(), InterpolationModeHighQualityBicubic);
        GdipSetPixelOffsetMode(g.ptr(), PixelOffsetModeHighQuality);
        let attrs = gdi::Owned::make(GdipDisposeImageAttributes, |out| {
            GdipCreateImageAttributes(out)
        });
        if let Some(attrs) = &attrs {
            GdipSetImageAttributesWrapMode(attrs.ptr(), WrapModeTileFlipXY, 0, 0);
        }
        d.scaled_valid = GdipDrawImageRectRectI(
            g.ptr(),
            source.ptr(),
            0,
            0,
            v.width,
            v.height,
            0,
            0,
            d.image.w,
            d.image.h,
            UnitPixel,
            attrs.as_ref().map_or(ptr::null(), |a| a.ptr()),
            0,
            ptr::null_mut(),
        ) == Ok;
        GdiFlush();
    }
}

fn pane(hwnd: HWND, d: &mut Dialog, target: HDC) {
    let (w, h) = (width(d.view.pane), height(d.view.pane));
    let mut output = Bitmap::default();
    if !output.make(w, h) {
        return;
    }
    let dc = output.dc;
    prepare_scaled(d);
    let v = &d.view;
    unsafe {
        let brush = CreateSolidBrush(crate::theme::rgb(crate::theme::SURFACE));
        FillRect(dc, &rect(0, 0, w, h), brush);
        DeleteObject(brush);
        let source = if v.scale >= 0.999 {
            &d.image
        } else {
            &d.scaled
        };
        let (x, y) = (v.x - v.pane.left, v.y - v.scroll - v.pane.top);
        if !source.dc.is_null() {
            BitBlt(dc, x, y, v.width, v.height, source.dc, 0, 0, SRCCOPY);
        }
        if let Some(g) = gdi::canvas(dc) {
            let native = g.ptr();
            if let Some(pen) = gdi::pen(crate::theme::opaque(crate::theme::LINE), 1.0) {
                GdipDrawRectangle(
                    native,
                    pen.ptr(),
                    x as f32 - 1.0,
                    y as f32 - 1.0,
                    v.width as f32 + 1.0,
                    v.height as f32 + 1.0,
                );
            }
            GdipSetSmoothingMode(native, SmoothingModeAntiAlias);
            let box_at = |r: RECT, pad| {
                let r = v.client(r);
                (
                    r.left as f32 - pad - v.pane.left as f32,
                    r.top as f32 - pad - v.pane.top as f32,
                    width(r) as f32 + pad * 2.0,
                    height(r) as f32 + pad * 2.0,
                )
            };
            let fill = |r: RECT, pad, brush: &gdi::Owned<GpBrush>| {
                let (x, y, w, h) = box_at(r, pad);
                GdipFillRectangle(native, brush.ptr(), x, y, w, h);
            };
            let outline = |r: RECT, pad, color| {
                if let Some(pen) = gdi::pen(color, 1.2) {
                    let (x, y, w, h) = box_at(r, pad);
                    GdipDrawRectangle(native, pen.ptr(), x, y, w, h);
                }
            };
            let dpi = GetDpiForWindow(hwnd);
            let pad = scale(2, dpi).max(1) as f32;
            if let Some(result) = d.result.as_ref().filter(|r| r.state == 3) {
                if let Some(line) = d.hover.and_then(|i| result.lines.get(i)) {
                    outline(line.box_, pad + 1.0, 0x961677ff);
                }
                if d.selection.0 == d.selection.1 {
                    if let Some(word) = result
                        .words
                        .iter()
                        .find(|word| selected(word, d.mode, d.selection))
                    {
                        let r = result.lines[word.line as usize].box_;
                        if let Some(brush) = gdi::solid(0x30ffb800) {
                            fill(r, pad, &brush);
                        }
                        outline(r, pad, 0xd2f59600);
                    }
                } else if let Some(brush) = gdi::solid(0x581677ff) {
                    for line in &result.lines {
                        let band = result.words[line.first as usize..line.end as usize]
                            .iter()
                            .filter(|word| selected(word, d.mode, d.selection))
                            .map(|word| word.box_)
                            .reduce(union);
                        if let Some(r) = band {
                            fill(
                                rect(r.left, line.box_.top, r.right, line.box_.bottom),
                                pad,
                                &brush,
                            );
                        }
                    }
                }
            }
            if v.limit > 0 {
                if let Some(brush) = gdi::solid(0x6e505660) {
                    let track = (h - scale(16, dpi)) as f32;
                    let thumb = (scale(30, dpi) as f32)
                        .max(track * (v.height - v.limit) as f32 / v.height as f32);
                    let top =
                        scale(8, dpi) as f32 + (track - thumb) * v.scroll as f32 / v.limit as f32;
                    let bar = scale(4, dpi) as f32;
                    GdipFillRectangle(native, brush.ptr(), w as f32 - bar * 2.5, top, bar, thumb);
                }
            }
        }
        let pen = CreatePen(PS_SOLID, 1, 0xe4e0de);
        if !pen.is_null() {
            let prior = SelectObject(dc, pen);
            MoveToEx(dc, w - 1, 0, ptr::null_mut());
            LineTo(dc, w - 1, h);
            SelectObject(dc, prior);
            DeleteObject(pen);
        }
        BitBlt(target, v.pane.left, v.pane.top, w, h, dc, 0, 0, SRCCOPY);
    }
}

/// Gives every table column the width of its longest cell. Returns the width of the table.
unsafe fn align_tabs(edit: HWND, text: &[u16]) -> i32 {
    let cells = |line: &[u16]| line.iter().filter(|&&c| c == 9).count();
    let lines: Vec<_> = text
        .split(|&c| c == 10)
        .map(|line| line.strip_suffix(&[13]).unwrap_or(line))
        .collect();
    // Two rows with as many tabs as their neighbour are a table; other lines may be wider.
    let rows: Vec<_> = lines
        .iter()
        .enumerate()
        .filter(|&(i, line)| {
            let own = cells(line);
            let same = |i: Option<usize>| {
                i.and_then(|i| lines.get(i))
                    .is_some_and(|other| cells(other).abs_diff(own) <= 1 && cells(other) != 0)
            };
            own != 0 && (same(i.checked_sub(1)) || same(Some(i + 1)))
        })
        .map(|(_, line)| *line)
        .collect();
    if rows.is_empty() {
        return 0;
    }
    let dc = GetDC(edit);
    let font = SelectObject(dc, SendMessageW(edit, WM_GETFONT, 0, 0) as _);
    let measure = |text: &[u16]| {
        let mut size: SIZE = zeroed();
        GetTextExtentPoint32W(dc, text.as_ptr(), text.len() as i32, &mut size);
        size.cx
    };
    // Tab stops count quarters of the average letter width.
    let alphabet: Vec<_> = (65..91).chain(97..123).collect();
    let unit = (f64::from(measure(&alphabet)) / 52.0 / 4.0).max(0.1);
    let mut widths: Vec<i32> = Vec::new();
    for line in rows {
        for (i, cell) in line.split(|&c| c == 9).enumerate() {
            if widths.len() <= i {
                widths.push(0);
            }
            widths[i] = widths[i].max(measure(cell));
        }
    }
    SelectObject(dc, font);
    ReleaseDC(edit, dc);
    let mut position = 0.0;
    let stops: Vec<u32> = widths
        .iter()
        .map(|&width| {
            position += f64::from(width) / unit + 8.0;
            position as u32
        })
        .collect();
    SendMessageW(edit, EM_SETTABSTOPS, stops.len(), stops.as_ptr() as isize);
    (position * unit) as i32
}

/// Makes room for a table next to the picture, first in the window and then on the screen.
unsafe fn make_room(hwnd: HWND, d: &mut Dialog) {
    if d.table == 0 || IsZoomed(hwnd) != 0 {
        return;
    }
    let mut client: RECT = zeroed();
    GetClientRect(hwnd, &mut client);
    let missing = text_side(d.table, GetDpiForWindow(hwnd)) - width(client) * 65 / 100;
    let mut monitor: MONITORINFO = zeroed();
    monitor.cbSize = size_of::<MONITORINFO>() as u32;
    let screen = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
    if missing > 0 && GetMonitorInfoW(screen, &mut monitor) != 0 {
        let mut r: RECT = zeroed();
        GetWindowRect(hwnd, &mut r);
        let work = monitor.rcWork;
        let w = (width(r) + missing * 100 / 65)
            .min(width(work) * 9 / 10)
            .max(width(r));
        let x = (r.left - (w - width(r)) / 2)
            .min(work.right - w)
            .max(work.left);
        SetWindowPos(
            hwnd,
            ptr::null_mut(),
            x,
            r.top,
            w,
            height(r),
            SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
    layout(hwnd, d);
}

/// Width of the text half that shows a table without wrapping its rows.
fn text_side(table: i32, dpi: u32) -> i32 {
    // Margins of the window and of the text box, and the scroll bar.
    table + scale(28 + 16 + 20, dpi)
}

fn set_text(hwnd: HWND, d: &mut Dialog) {
    let Some(result) = d.result.as_mut() else {
        return;
    };
    d.mode = usize::from(KEEP_BREAKS.get());
    result.words.clone_from(&result.original_words);
    d.text.clone_from(&result.original[d.mode]);
    let units: Vec<_> = d.text.iter().copied().chain([0]).collect();
    unsafe {
        d.table = align_tabs(edit(hwnd), &d.text);
        SetWindowTextW(edit(hwnd), units.as_ptr());
    }
    d.edited = false;
    d.selection = (NO_SELECTION, NO_SELECTION);
    select_text(hwnd, d, 0, 0);
}

fn read_edit(hwnd: HWND) -> Vec<u16> {
    unsafe {
        let control = edit(hwnd);
        let length = GetWindowTextLengthW(control);
        let mut text = vec![0u16; length as usize + 1];
        let copied = GetWindowTextW(control, text.as_mut_ptr(), length + 1);
        text.truncate(copied as usize);
        text
    }
}

// Both the editor's selection offsets and CF_UNICODETEXT use UTF-16 units.
// Read the live control: the preview highlight is refreshed on a timer.
fn copy_shortcut(hwnd: HWND, publish: fn(HWND, &[u16]) -> bool) {
    let text = read_edit(hwnd);
    let (a, b) = edit_selection(hwnd);
    let content = if a == b {
        Some(text.as_slice())
    } else {
        text.get(a..b)
    };
    match content {
        Some([]) => status(
            hwnd,
            crate::settings::tr("没有可复制的文字", "No text to copy"),
        ),
        Some(s) if publish(hwnd, s) => unsafe {
            DestroyWindow(hwnd);
        },
        _ => status(
            hwnd,
            crate::settings::tr("复制失败，请重试。", "Copy failed. Try again."),
        ),
    }
}

fn poll(hwnd: HWND, d: &mut Dialog) -> bool {
    let mut result: Option<ResultText> = None;
    if !(d.job.hooks.poll)(
        d.job.handle,
        (&mut result as *mut Option<ResultText>).cast(),
        receive,
    ) {
        return false;
    }
    let Some(result) = result else {
        status(
            hwnd,
            crate::settings::tr(
                "识别失败，请重新框选后再试。",
                "Recognition failed. Try selecting the area again.",
            ),
        );
        return true;
    };
    let (state, model) = (result.state, result.model);
    let summary = result.summary.clone();
    d.result = Some(result);
    match state {
        1 => status(
            hwnd,
            crate::settings::tr(
                "Windows 缺少中文 OCR 语言组件",
                "Chinese OCR is not installed in Windows.",
            ),
        ),
        2 => status(hwnd, crate::settings::tr("没有识别到文字", "No text found")),
        3 => unsafe {
            SendMessageW(edit(hwnd), EM_SETREADONLY, 0, 0);
            set_text(hwnd, d);
            make_room(hwnd, d);
            EnableWindow(GetDlgItem(hwnd, COPY), 1);
            EnableWindow(GetDlgItem(hwnd, KEEP), 1);
            status(
                hwnd,
                &format!(
                    "{summary}{}",
                    if model {
                        ""
                    } else {
                        crate::settings::tr("（系统 OCR）", " (Windows OCR)")
                    }
                ),
            );
            SetTimer(hwnd, SYNC_TIMER, 50, None);
            if GetForegroundWindow() == hwnd {
                SetFocus(edit(hwnd));
            }
            invalidate(hwnd, d);
        },
        _ => status(
            hwnd,
            crate::settings::tr(
                "识别失败，请重新框选后再试。",
                "Recognition failed. Try selecting the area again.",
            ),
        ),
    }
    true
}

fn mouse_down(hwnd: HWND, d: &mut Dialog, p: POINT) {
    unsafe {
        SetFocus(edit(hwnd));
    }
    let line = hit_line(d, p, false);
    let now = unsafe { GetMessageTime() as u32 };
    let double = line.is_some()
        && line == d.down_line
        && unsafe {
            now.wrapping_sub(d.down_time) <= GetDoubleClickTime()
                && (p.x - d.down.x).abs() <= GetSystemMetrics(SM_CXDOUBLECLK)
                && (p.y - d.down.y).abs() <= GetSystemMetrics(SM_CYDOUBLECLK)
        };
    d.down = p;
    d.down_time = now;
    d.down_line = line;
    if double {
        let row = d.result.as_ref().unwrap().lines[line.unwrap()];
        select_words(
            hwnd,
            d,
            Some(row.first as usize),
            Some((row.end - 1) as usize),
        );
        d.down_line = None;
        return;
    }
    d.anchor = hit_word(d, line.or_else(|| hit_line(d, p, true)), p);
    d.dragging = true;
    unsafe {
        SetCapture(hwnd);
    }
    if line.is_some() {
        select_words(hwnd, d, d.anchor, d.anchor);
    } else {
        let caret = if d.selection.1 == NO_SELECTION {
            0
        } else {
            d.selection.1
        };
        select_text(hwnd, d, caret, caret);
    }
}

fn mouse_move(hwnd: HWND, d: &mut Dialog, p: POINT) {
    unsafe {
        if !d.tracking {
            let mut event = TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: hwnd,
                dwHoverTime: 0,
            };
            d.tracking = TrackMouseEvent(&mut event) != 0;
        }
        if d.dragging {
            let dpi = GetDpiForWindow(hwnd);
            if (p.x - d.down.x).abs() + (p.y - d.down.y).abs() < scale(4, dpi) {
                return;
            }
            let edge = scale(24, dpi);
            let delta = if p.y < d.view.pane.top + edge {
                -scale(18, dpi)
            } else if p.y > d.view.pane.bottom - edge {
                scale(18, dpi)
            } else {
                0
            };
            d.view.scroll = (d.view.scroll + delta).clamp(0, d.view.limit);
            let end = hit_word(d, hit_line(d, p, true), p);
            select_words(hwnd, d, d.anchor, end);
            invalidate(hwnd, d);
        } else {
            let hover = inside(d.view.pane, p)
                .then(|| hit_line(d, p, false))
                .flatten();
            if d.hover != hover {
                d.hover = hover;
                invalidate(hwnd, d);
            }
        }
    }
}

unsafe extern "system" fn procedure(hwnd: HWND, message: u32, wp: WPARAM, lp: LPARAM) -> isize {
    unsafe {
        if message == WM_INITDIALOG {
            Rc::increment_strong_count(lp as *const RefCell<Dialog>);
            SetWindowLongPtrW(hwnd, USER, lp);
            return 0;
        }
        let state = GetWindowLongPtrW(hwnd, USER) as *const RefCell<Dialog>;
        if state.is_null() {
            return 0;
        }
        if message == WM_NCDESTROY {
            SetWindowLongPtrW(hwnd, USER, 0);
            if WINDOW.get() == hwnd {
                WINDOW.set(ptr::null_mut());
            }
            drop(Rc::from_raw(state));
            return 0;
        }
        Rc::increment_strong_count(state);
        let instance = Rc::from_raw(state);
        let std::result::Result::Ok(mut d) = instance.try_borrow_mut() else {
            return 0;
        };
        match message {
            WM_SIZE => layout(hwnd, &mut d),
            WM_GETMINMAXINFO => {
                let min = &mut *(lp as *mut MINMAXINFO);
                let dpi = GetDpiForWindow(hwnd);
                min.ptMinTrackSize = POINT {
                    x: scale(640, dpi),
                    y: scale(360, dpi),
                };
            }
            WM_DPICHANGED => {
                let r = *(lp as *const RECT);
                SetWindowPos(
                    hwnd,
                    ptr::null_mut(),
                    r.left,
                    r.top,
                    width(r),
                    height(r),
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
                layout(hwnd, &mut d);
            }
            WM_ERASEBKGND => {}
            WM_PAINT => {
                let mut paint: PAINTSTRUCT = zeroed();
                let dc = BeginPaint(hwnd, &mut paint);
                let mut client: RECT = zeroed();
                GetClientRect(hwnd, &mut client);
                FillRect(
                    dc,
                    &rect(d.view.pane.right, 0, client.right, client.bottom),
                    d.white,
                );
                let mut dirty: RECT = zeroed();
                if IntersectRect(&mut dirty, &paint.rcPaint, &d.view.pane) != 0 {
                    pane(hwnd, &mut d, dc);
                }
                EndPaint(hwnd, &paint);
            }
            WM_CTLCOLORDLG => return d.white as isize,
            WM_CTLCOLORSTATIC => {
                SetBkColor(wp as HDC, 0xffffff);
                SetTextColor(
                    wp as HDC,
                    if lp as HWND == GetDlgItem(hwnd, STATUS) {
                        crate::theme::rgb(crate::theme::MUTED)
                    } else {
                        crate::theme::rgb(crate::theme::INK)
                    },
                );
                return d.white as isize;
            }
            WM_TIMER if wp == RESULT_TIMER => {
                if poll(hwnd, &mut d) {
                    KillTimer(hwnd, RESULT_TIMER);
                }
            }
            WM_TIMER if wp == SYNC_TIMER => sync(hwnd, &mut d, true),
            WM_SETCURSOR if ready(&d) && wp as HWND == hwnd && (lp & 0xffff) as u32 == HTCLIENT => {
                let mut p: POINT = zeroed();
                GetCursorPos(&mut p);
                ScreenToClient(hwnd, &mut p);
                if !inside(d.view.pane, p) {
                    return 0;
                }
                let cursor = if d.dragging || hit_line(&d, p, false).is_some() {
                    IDC_IBEAM
                } else {
                    IDC_ARROW
                };
                SetCursor(LoadCursorW(ptr::null_mut(), cursor));
                SetWindowLongPtrW(hwnd, 0, 1);
            }
            WM_LBUTTONDOWN => {
                let p = coords(lp);
                if ready(&d) && inside(d.view.pane, p) {
                    mouse_down(hwnd, &mut d, p);
                }
            }
            WM_MOUSEMOVE => {
                if ready(&d) {
                    mouse_move(hwnd, &mut d, coords(lp));
                }
            }
            WM_MOUSELEAVE => {
                d.tracking = false;
                if d.hover.is_some() && !d.dragging {
                    d.hover = None;
                    invalidate(hwnd, &d);
                }
            }
            WM_LBUTTONUP => {
                if d.dragging {
                    d.dragging = false;
                    ReleaseCapture();
                }
            }
            WM_CAPTURECHANGED => d.dragging = false,
            WM_MOUSEWHEEL => {
                let mut p = coords(lp);
                ScreenToClient(hwnd, &mut p);
                if d.view.limit > 0 && inside(d.view.pane, p) {
                    let delta = ((wp >> 16) as u16 as i16) as i32;
                    d.view.scroll = (d.view.scroll
                        - delta * scale(80, GetDpiForWindow(hwnd)) / WHEEL_DELTA as i32)
                        .clamp(0, d.view.limit);
                    d.hover = hit_line(&d, p, false);
                    invalidate(hwnd, &d);
                }
            }
            WM_COMMAND => match (wp & 0xffff) as i32 {
                EDIT if (wp >> 16) as u32 == EN_CHANGE as u32 && ready(&d) => {
                    let next = read_edit(hwnd);
                    let mode = d.mode;
                    let before = std::mem::take(&mut d.text);
                    remap(&mut d.result.as_mut().unwrap().words, mode, &before, &next);
                    d.text = next;
                    d.edited = true;
                    d.selection = (NO_SELECTION, NO_SELECTION);
                    sync(hwnd, &mut d, false);
                }
                KEEP if (wp >> 16) as u32 == BN_CLICKED as u32 => {
                    let keep = IsDlgButtonChecked(hwnd, KEEP) == BST_CHECKED;
                    if d.edited
                        && MessageBoxW(
                            hwnd,
                            if crate::settings::english() {
                                w!("Reformatting will discard your edits. Continue?")
                            } else {
                                w!("切换后会按识别结果重新排版，手动修改会丢失。继续吗？")
                            },
                            if crate::settings::english() {
                                w!("QingKuang · Extract text")
                            } else {
                                w!("轻框 · 提取文字")
                            },
                            MB_YESNO | MB_ICONQUESTION,
                        ) != IDYES
                    {
                        CheckDlgButton(hwnd, KEEP, if keep { BST_UNCHECKED } else { BST_CHECKED });
                    } else {
                        KEEP_BREAKS.set(keep);
                        set_text(hwnd, &mut d);
                        SetFocus(edit(hwnd));
                    }
                }
                COPY => {
                    status(
                        hwnd,
                        if export::copy_text(hwnd, &read_edit(hwnd)) {
                            crate::settings::tr("已复制全部文字", "All text copied")
                        } else {
                            crate::settings::tr("复制失败，请重试。", "Copy failed. Try again.")
                        },
                    );
                    SetFocus(edit(hwnd));
                }
                IDCANCEL => {
                    DestroyWindow(hwnd);
                }
                _ => return 0,
            },
            WM_CLOSE => {
                DestroyWindow(hwnd);
            }
            _ => return 0,
        }
        1
    }
}

#[repr(C, align(4))]
struct Template {
    dialog: DLGTEMPLATE,
    menu: u16,
    class: u16,
    title: u16,
}
#[repr(C)]
pub(crate) struct Input {
    pub pixels: *const u32,
    pub w: i32,
    pub h: i32,
    pub selection: RECT,
    pub job: *mut c_void,
    pub hooks: Hooks,
}

#[no_mangle]
pub(crate) unsafe extern "C" fn qk_open_ocr_window(
    instance: HINSTANCE,
    owner: HWND,
    input: &Input,
) -> bool {
    let job = Job {
        handle: input.job,
        hooks: input.hooks,
    };
    let (w, h) = (input.w, input.h);
    if w <= 0 || h <= 0 || input.pixels.is_null() {
        return false;
    }
    let mut image = Bitmap::default();
    if !image.make(w, h) {
        return false;
    }
    unsafe {
        GdiFlush();
        image
            .pixels_mut()
            .copy_from_slice(slice::from_raw_parts(input.pixels, w as usize * h as usize));
        let state = Rc::new(RefCell::new(Dialog {
            job,
            image,
            scaled: Bitmap::default(),
            scaled_valid: false,
            result: None,
            view: View::default(),
            font: ptr::null_mut(),
            text_font: ptr::null_mut(),
            white: CreateSolidBrush(0xffffff),
            text: Vec::new(),
            mode: usize::from(KEEP_BREAKS.get()),
            edited: false,
            selection: (NO_SELECTION, NO_SELECTION),
            hover: None,
            tracking: false,
            dragging: false,
            anchor: None,
            down: POINT { x: 0, y: 0 },
            down_time: 0,
            down_line: None,
            table: 0,
        }));
        let template = Template {
            dialog: DLGTEMPLATE {
                style: WS_POPUP
                    | WS_CAPTION
                    | WS_SYSMENU
                    | WS_THICKFRAME
                    | WS_MINIMIZEBOX
                    | WS_MAXIMIZEBOX
                    | WS_CLIPCHILDREN
                    | DS_CENTER as u32,
                dwExtendedStyle: WS_EX_APPWINDOW,
                cdit: 0,
                x: 0,
                y: 0,
                cx: 260,
                cy: 140,
            },
            menu: 0,
            class: 0,
            title: 0,
        };
        let hwnd = CreateDialogIndirectParamW(
            instance,
            &template.dialog,
            owner,
            Some(procedure),
            Rc::as_ptr(&state) as isize,
        );
        if hwnd.is_null() {
            return false;
        }
        // The application icon for the title bar and taskbar (big and small).
        for size in [0, 1] {
            SendMessageW(hwnd, WM_SETICON, size, LoadIconW(instance, 1 as _) as isize);
        }
        SetWindowTextW(
            hwnd,
            if crate::settings::english() {
                w!("QingKuang · Extract text")
            } else {
                w!("轻框 · 提取文字")
            },
        );
        let fields = [
            (
                STATUS,
                w!("STATIC"),
                if crate::settings::english() {
                    w!("Recognizing locally…")
                } else {
                    w!("正在本机识别…")
                },
                0,
                0x4000,
            ),
            (
                EDIT,
                w!("EDIT"),
                w!(""),
                WS_EX_CLIENTEDGE,
                WS_VSCROLL
                    | WS_TABSTOP
                    | (ES_MULTILINE | ES_AUTOVSCROLL | ES_WANTRETURN | ES_READONLY | ES_NOHIDESEL)
                        as u32,
            ),
            (
                KEEP,
                w!("BUTTON"),
                if crate::settings::english() {
                    w!("Keep line breaks")
                } else {
                    w!("保留原换行")
                },
                0,
                BS_AUTOCHECKBOX as u32 | WS_TABSTOP | WS_DISABLED,
            ),
            (
                COPY,
                w!("BUTTON"),
                if crate::settings::english() {
                    w!("Copy all")
                } else {
                    w!("复制全部")
                },
                0,
                WS_TABSTOP | WS_DISABLED,
            ),
        ];
        let dpi = GetDpiForWindow(hwnd);
        let font = |px| {
            CreateFontW(
                -scale(px, dpi),
                0,
                0,
                0,
                FW_NORMAL as i32,
                0,
                0,
                0,
                DEFAULT_CHARSET as u32,
                OUT_DEFAULT_PRECIS as u32,
                CLIP_DEFAULT_PRECIS as u32,
                CLEARTYPE_QUALITY as u32,
                DEFAULT_PITCH as u32,
                w!("Microsoft YaHei UI"),
            )
        };
        let mut d = state.borrow_mut();
        d.font = font(13);
        d.text_font = font(14);
        for (id, class, text, ex, style) in fields {
            let child = CreateWindowExW(
                ex,
                class,
                text,
                style | WS_CHILD | WS_VISIBLE,
                0,
                0,
                1,
                1,
                hwnd,
                id as HMENU,
                instance,
                ptr::null(),
            );
            if child.is_null() {
                drop(d);
                DestroyWindow(hwnd);
                return false;
            }
            let face = if id == EDIT { d.text_font } else { d.font };
            if !face.is_null() {
                SendMessageW(child, WM_SETFONT, face as usize, 0);
            }
        }
        if SetTimer(hwnd, RESULT_TIMER, 30, None) == 0 {
            drop(d);
            DestroyWindow(hwnd);
            return false;
        }
        CheckDlgButton(
            hwnd,
            KEEP,
            if KEEP_BREAKS.get() {
                BST_CHECKED
            } else {
                BST_UNCHECKED
            },
        );
        let edit = edit(hwnd);
        let margin = scale(6, dpi) as u32;
        SendMessageW(
            edit,
            EM_SETMARGINS,
            (EC_LEFTMARGIN | EC_RIGHTMARGIN) as usize,
            (margin | margin << 16) as isize,
        );
        SendMessageW(edit, EM_SETLIMITTEXT, 0x7fff_fffe, 0);
        let tab = 20u32;
        SendMessageW(edit, EM_SETTABSTOPS, 1, (&tab as *const u32) as isize);

        let mut monitor: MONITORINFO = zeroed();
        monitor.cbSize = size_of::<MONITORINFO>() as u32;
        if GetMonitorInfoW(
            MonitorFromRect(&input.selection, MONITOR_DEFAULTTONEAREST),
            &mut monitor,
        ) != 0
        {
            let work = monitor.rcWork;
            let mut frame: RECT = zeroed();
            AdjustWindowRectExForDpi(
                &mut frame,
                GetWindowLongPtrW(hwnd, GWL_STYLE) as u32,
                0,
                GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32,
                dpi,
            );
            let text_w = (w * 38 / 62).clamp(scale(320, dpi), scale(460, dpi));
            let target_w = (w + scale(32, dpi) + text_w + width(frame))
                .max(scale(760, dpi))
                .min(width(work) * 88 / 100);
            let target_h = (h + scale(32, dpi) + height(frame))
                .max(scale(460, dpi))
                .min(height(work) * 88 / 100);
            SetWindowPos(
                hwnd,
                ptr::null_mut(),
                work.left + (width(work) - target_w) / 2,
                work.top + (height(work) - target_h) / 2,
                target_w,
                target_h,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
        layout(hwnd, &mut d);
        drop(d);
        qk_close_ocr_window();
        WINDOW.set(hwnd);
        ShowWindow(hwnd, SW_SHOW);
        SetForegroundWindow(hwnd);
        SetFocus(edit);
    }
    true
}

#[no_mangle]
pub(crate) extern "C" fn qk_close_ocr_window() {
    let hwnd = WINDOW.get();
    if !hwnd.is_null() {
        unsafe {
            DestroyWindow(hwnd);
        }
    }
}

#[no_mangle]
pub(crate) unsafe extern "C" fn qk_handle_ocr_message(msg: &MSG) -> bool {
    handle_ocr_message(msg, export::copy_text)
}

unsafe fn handle_ocr_message(msg: &MSG, publish: fn(HWND, &[u16]) -> bool) -> bool {
    let hwnd = WINDOW.get();
    if hwnd.is_null() {
        return false;
    }
    unsafe {
        if msg.hwnd == hwnd || IsChild(hwnd, msg.hwnd) != 0 {
            if msg.message == WM_MOUSEWHEEL && msg.hwnd != hwnd {
                let state = GetWindowLongPtrW(hwnd, USER) as *const RefCell<Dialog>;
                let mut pt = coords(msg.lParam);
                ScreenToClient(hwnd, &mut pt);
                let inside = state
                    .as_ref()
                    .and_then(|s| s.try_borrow().ok())
                    .is_some_and(|s| inside(s.view.pane, pt));
                if inside {
                    SendMessageW(hwnd, WM_MOUSEWHEEL, msg.wParam, msg.lParam);
                    return true;
                }
            }
            if msg.message == WM_KEYDOWN
                && matches!(msg.wParam, 0x41 | 0x43) // A or C
                && GetKeyState(VK_CONTROL as i32) < 0
                && GetKeyState(VK_SHIFT as i32) >= 0
                && GetKeyState(VK_MENU as i32) >= 0
            {
                // The existing Copy all control is enabled only after OCR succeeds.
                // Consume these keys during recognition; never copy the placeholder.
                if IsWindowEnabled(GetDlgItem(hwnd, COPY)) != 0 {
                    if msg.wParam == b'A' as usize {
                        SetFocus(edit(hwnd));
                        SendMessageW(edit(hwnd), EM_SETSEL, 0, -1);
                    } else {
                        copy_shortcut(hwnd, publish);
                    }
                }
                return true;
            }
        }
        IsDialogMessageW(hwnd, msg) != 0
    }
}

#[cfg(test)]
#[path = "../tests/rust/ocr_shortcut.rs"]
mod shortcut_tests;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn edited_ranges_follow_replacements_without_moving_the_other_format() {
        let mut word = Word {
            box_: rect(0, 0, 20, 10),
            line: 0,
            start: [2, 9],
            end: [6, 13],
        };
        remap(
            slice::from_mut(&mut word),
            0,
            &"a test ok".encode_utf16().collect::<Vec<_>>(),
            &"a longer ok".encode_utf16().collect::<Vec<_>>(),
        );
        assert_eq!(word.start, [2, 9]);
        assert_eq!(word.end, [8, 13]);
    }
}
