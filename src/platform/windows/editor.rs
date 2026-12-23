use super::window::*;
use crate::{
    annotations::*,
    ffi::Wide,
    scroll_window::{scale, Bitmap},
    text_paint::{self, Editor as PaintEditor},
    text_proxy,
    toolbar::*,
};
use std::{cell::Cell, ffi::c_void, ptr, slice};
use windows_sys::{
    core::PCWSTR,
    Win32::{
        Foundation::{HINSTANCE, HWND, POINT, RECT},
        Graphics::Gdi::{HDC, HRGN},
        UI::{Controls::EM_SETSEL, Input::KeyboardAndMouse::SetFocus, WindowsAndMessaging::*},
    },
};

pub(super) const TEXT: i32 = 6;
const PALETTE: [u32; 6] = [
    0x003f_3ff5,
    0x0000_aaff,
    0x002a_b400,
    0x00ff_7716,
    0x00ff_ffff,
    0x0029_211d,
];
pub(super) const TEXT_SYNC: u32 = WM_APP + 20;
pub(super) const TEXT_COMMIT: u32 = WM_APP + 21;
pub(super) const TEXT_IME: u32 = WM_APP + 22;

thread_local! {static SIZES: Cell<[i32;7]>=const {Cell::new([1;7])};}
fn tool_size(tool: i32) -> i32 {
    SIZES.get().get(tool as usize).copied().unwrap_or(1)
}
fn set_size(tool: i32, size: i32) {
    let mut v = SIZES.get();
    if let Some(slot) = v.get_mut(tool as usize) {
        *slot = size.clamp(0, 2);
        SIZES.set(v);
    }
}
pub(super) fn font_size() -> i32 {
    [36, 54, 78][tool_size(TEXT) as usize]
}

enum Gesture {
    None,
    Move {
        start: POINT,
        origin: POINT,
        moved: bool,
    },
    Scale {
        corner: i32,
        frame: RECT,
        px: f32,
    },
}
pub(super) struct Text {
    pub hwnd: HWND,
    pub pos: POINT,
    pub frame: RECT,
    pub delete: RECT,
    pub timer: usize,
    value: Vec<u16>,
    composing: Vec<u16>,
    selection: (i32, i32),
    pub custom: f32,
    pub caret: bool,
    gesture: Gesture,
}
impl Default for Text {
    fn default() -> Self {
        Self {
            hwnd: ptr::null_mut(),
            pos: ZERO,
            frame: EMPTY,
            delete: EMPTY,
            timer: 0,
            value: Vec::new(),
            composing: Vec::new(),
            selection: (0, 0),
            custom: 0.,
            caret: true,
            gesture: Gesture::None,
        }
    }
}

extern "C" fn sync(raw: *mut c_void) {
    unsafe {
        SendMessageW(raw.cast(), TEXT_SYNC, 0, 0);
    }
}
extern "C" fn commit(raw: *mut c_void, save: bool) {
    unsafe {
        SendMessageW(raw.cast(), TEXT_COMMIT, usize::from(save), 0);
    }
}
#[repr(C)]
pub(super) struct Composition {
    pub value: *const u16,
    pub len: usize,
    pub repaint: bool,
}
extern "C" fn composing(raw: *mut c_void, value: *const u16, len: usize, repaint: bool) {
    let update = Composition {
        value,
        len,
        repaint,
    };
    unsafe {
        SendMessageW(raw.cast(), TEXT_IME, 0, &update as *const _ as isize);
    }
}

impl Text {
    pub fn active(&self) -> bool {
        !self.hwnd.is_null()
    }
    fn pixels(&self) -> f32 {
        if self.custom >= 10. {
            self.custom
        } else {
            font_size() as f32
        }
    }
    pub fn has_content(&self) -> bool {
        !self.value.is_empty()
    }
    pub fn bounds(&self, dc: HDC) -> RECT {
        unsafe {
            text_paint::qk_measure_mark_text(
                dc,
                Wide::borrowed(&self.value),
                self.pos,
                self.pixels(),
            )
        }
    }
    pub fn dirty(&self, hwnd: HWND) {
        let area = union(self.frame, self.delete);
        if empty(area) {
            dirty(hwnd, rect(self.pos.x - 16, self.pos.y - 16, 216, 80), 0);
        } else {
            dirty(hwnd, area, 28);
        }
    }
    pub unsafe fn begin(
        &mut self,
        instance: HINSTANCE,
        owner: HWND,
        pos: POINT,
        zoom: f64,
        value: Vec<u16>,
        caret: i32,
        custom: f32,
        timer: usize,
    ) {
        self.pos = pos;
        self.value = value;
        self.custom = custom;
        self.timer = timer;
        let pixels = self.pixels();
        let screen = point(
            (f64::from(pos.x) * zoom).round() as i32,
            (f64::from(pos.y) * zoom).round() as i32,
        );
        let px = if zoom == 1. {
            pixels.ceil() as i32
        } else {
            ((f64::from(pixels) * zoom).round() as i32).max(12)
        };
        let units: Vec<_> = self.value.iter().copied().chain([0]).collect();
        self.hwnd = text_proxy::qk_create_text_proxy(
            instance,
            owner,
            add(screen, point(0, px)),
            units.as_ptr(),
            px,
            text_proxy::Hooks {
                context: owner.cast(),
                sync,
                commit,
                composing,
            },
        );
        if self.active() {
            self.move_caret(if caret >= 0 {
                caret
            } else {
                self.value.len() as i32
            });
            SetFocus(self.hwnd);
            SetTimer(owner, timer, 530, None);
        }
    }
    pub fn move_caret(&mut self, index: i32) {
        self.selection = (index, index);
        self.caret = true;
        if self.active() {
            unsafe {
                SendMessageW(self.hwnd, EM_SETSEL, index as usize, index as isize);
            }
        }
    }
    pub fn click_caret(&mut self, dc: HDC, click: POINT) {
        let index = unsafe {
            text_paint::qk_mark_text_cursor(
                dc,
                Wide::borrowed(&self.value),
                self.pos,
                self.pixels(),
                click,
            )
        };
        self.move_caret(index);
    }
    pub fn sync(&mut self, owner: HWND) {
        if !self.active() {
            return;
        }
        extern "C" fn receive(raw: *mut c_void, text: Wide, a: i32, b: i32) {
            unsafe {
                let out = &mut *raw.cast::<Text>();
                out.value = text.read().to_vec();
                out.selection = (a, b);
                out.caret = true;
            }
        }
        unsafe {
            text_proxy::qk_text_proxy_read(self.hwnd, (self as *mut Self).cast(), receive);
            SetTimer(owner, self.timer, 530, None);
        }
    }
    pub unsafe fn composition(&mut self, message: &Composition) {
        self.composing.clear();
        if message.len > 0 {
            self.composing
                .extend_from_slice(slice::from_raw_parts(message.value, message.len));
        }
        if message.repaint {
            self.caret = true;
        }
    }
    pub fn draw(&mut self, dc: HDC, zoom: f64, argb: u32, dpi: u32) {
        let position = point(
            (f64::from(self.pos.x) * zoom).round() as i32,
            (f64::from(self.pos.y) * zoom).round() as i32,
        );
        let view = PaintEditor {
            text: Wide::borrowed(&self.value),
            composing: Wide::borrowed(&self.composing),
            start: self.selection.0,
            end: self.selection.1,
            pos: position,
            color: argb,
            px: self.pixels() * zoom as f32,
            caret: self.caret,
            dpi,
        };
        text_paint::qk_draw_mark_text_editor(dc, &view, &mut self.frame, &mut self.delete);
    }
    pub fn start_gesture(&mut self, pt: POINT, dpi: u32) -> bool {
        let corner = if self.has_content() {
            text_paint::qk_text_corner(self.frame, pt, scale(9, dpi))
        } else {
            -1
        };
        self.gesture = if corner >= 0 {
            Gesture::Scale {
                corner,
                frame: self.frame,
                px: self.pixels(),
            }
        } else if inside(self.frame, pt) {
            Gesture::Move {
                start: pt,
                origin: self.pos,
                moved: false,
            }
        } else {
            return false;
        };
        true
    }
    pub fn moving(&self) -> bool {
        !matches!(self.gesture, Gesture::None)
    }
    pub fn move_gesture(
        &mut self,
        pt: POINT,
        zoom: f64,
        move_bounds: RECT,
        scale_bounds: RECT,
    ) -> bool {
        match &mut self.gesture {
            Gesture::Scale { corner, frame, px } => {
                let next = qk_text_scale(*frame, pt, self.pos, *px, *corner, scale_bounds, zoom);
                self.pos = next.pos;
                self.custom = next.pixels;
                true
            }
            Gesture::Move {
                start,
                origin,
                moved,
            } => {
                *moved |= qk_mark_drag_started(pt, *start, 4);
                if *moved {
                    self.pos = qk_drag_text_point(*origin, *start, pt, zoom, move_bounds);
                }
                *moved
            }
            Gesture::None => false,
        }
    }
    pub fn end_gesture(&mut self) -> bool {
        matches!(
            std::mem::replace(&mut self.gesture, Gesture::None),
            Gesture::Move { moved: false, .. }
        )
    }
}

pub(super) fn source(image: &Bitmap) -> Source {
    Source {
        pixels: image.pixels,
        w: image.w,
        h: image.h,
    }
}
pub(super) fn target(dc: HDC) -> Target {
    Target {
        dc,
        pixels: ptr::null_mut(),
        w: 0,
        h: 0,
    }
}
pub(super) fn buffer_target(image: &Bitmap) -> Target {
    Target {
        dc: image.dc,
        pixels: image.pixels,
        w: image.w,
        h: image.h,
    }
}

struct CoverColorUndo {
    depth: usize,
    index: usize,
    before: u32,
    previous_default: u32,
    previous_choice: Option<u32>,
}

pub(super) struct Editor {
    pub tool: i32,
    pub color: usize,
    cover_color: u32,
    cover_tiled: bool,
    tile_base: Option<u32>,
    tile_sample: Option<u32>,
    cover_undo: Vec<CoverColorUndo>,
    pub selected: i32,
    pub marks: MarkStore,
    pub drawing: bool,
    pub text: Text,
    pub main: RECT,
    pub sub: RECT,
    pub hover_main: i32,
    pub hover_sub: i32,
}
impl Default for Editor {
    fn default() -> Self {
        Self {
            tool: 0,
            color: 0,
            cover_color: PALETTE[PALETTE.len() - 1],
            cover_tiled: false,
            tile_base: None,
            tile_sample: None,
            cover_undo: Vec::new(),
            selected: -1,
            marks: MarkStore::default(),
            drawing: false,
            text: Text::default(),
            main: EMPTY,
            sub: EMPTY,
            hover_main: -1,
            hover_sub: -1,
        }
    }
}
impl Editor {
    pub fn current_size(&self) -> i32 {
        tool_size(self.tool)
    }
    pub fn color(&self) -> u32 {
        PALETTE[self.color]
    }
    pub fn cover_paint(&self) -> u32 {
        self.mark(self.selected)
            .filter(|m| m.tool == COVER)
            .map(|m| m.color)
            .or(self.tile_base)
            .unwrap_or(self.cover_color)
    }
    pub fn swatch(&self) -> usize {
        if self.tool != COVER {
            return self.color;
        }
        self.mark(self.selected)
            .filter(|m| m.tool == COVER)
            .map(|m| m.color)
            .or(self.tile_base)
            .and_then(|color| PALETTE.iter().position(|&c| c == color))
            .unwrap_or(PALETTE.len())
    }
    /// A palette color stays until it is clicked again or the tool is left.
    fn choose_cover_color(&mut self, color: u32) {
        let selected = self.mark(self.selected).is_some_and(|m| m.tool == COVER);
        if !selected && self.tile_base == Some(color) {
            self.tile_base = None;
            return;
        }
        self.change_cover_color(color);
        self.tile_base = Some(color);
    }
    fn colorref(pixel: u32) -> u32 {
        let [b, g, r, _] = pixel.to_le_bytes();
        u32::from_le_bytes([r, g, b, 0])
    }
    pub fn needs_tile_color(&self) -> bool {
        self.tool == COVER && self.tile_base.is_none() && !self.drawing && !self.editing()
    }
    /// Color of the block under the press that starts a cover or mosaic. A
    /// palette choice (`tile_base`) wins over it.
    pub fn sample_tile_color(&mut self, pixel: Option<u32>) {
        self.tile_sample = pixel.map(Self::colorref);
    }
    pub fn reset_cover_mode(&mut self) {
        self.cover_tiled = false;
        self.tile_base = None;
    }
    fn change_cover_color(&mut self, paint: u32) {
        let index = self.selected as usize;
        let depth = self.marks.0.len();
        if let Some(mark) = self.marks.0.get_mut(index).filter(|m| m.tool == COVER) {
            if mark.color != paint {
                self.cover_undo.push(CoverColorUndo {
                    depth,
                    index,
                    before: mark.color,
                    previous_default: self.cover_color,
                    previous_choice: self.tile_base,
                });
                mark.color = paint;
            }
        }
        self.cover_color = paint;
    }
    pub fn mark(&self, index: i32) -> Option<&StoredMark> {
        self.marks.0.get(index as usize)
    }
    pub fn find(&self, p: POINT, tolerance: i32) -> i32 {
        qk_mark_store_find(&self.marks, p, tolerance, false)
    }
    pub fn find_text(&self, p: POINT) -> i32 {
        qk_mark_store_find(&self.marks, p, 6, true)
    }
    pub fn editing(&self) -> bool {
        qk_mark_edit_active(&self.marks)
    }
    pub fn move_mark(&mut self, p: POINT, limits: RECT, tolerance: i32) -> bool {
        qk_mark_edit_move(&mut self.marks, p, limits, tolerance)
    }
    pub fn end_mark(&mut self) -> bool {
        qk_mark_edit_end(&mut self.marks)
    }
    pub fn press(
        &mut self,
        client: POINT,
        p: POINT,
        inside: bool,
        zoom: f64,
        tolerance: i32,
        dpi: u32,
    ) -> MarkPress {
        let handle = self
            .handle(client, zoom, scale(9, dpi))
            .map_or(-1, |(_, h)| h);
        let tiled = self.tool == COVER && self.cover_tiled;
        let color = if self.tool == COVER {
            self.tile_base
                .or(self.tile_sample)
                .unwrap_or(self.cover_color)
        } else {
            self.color()
        };
        let result = qk_mark_store_press(
            &mut self.marks,
            p,
            self.selected,
            handle,
            self.tool,
            color,
            if tiled {
                COVER_TILED
            } else {
                tool_size(self.tool)
            },
            tolerance,
            inside,
        );
        self.selected = result.index;
        self.drawing = result.action == MarkPressAction::StartDrawing;
        if self.drawing && self.tool == COVER {
            // The toolbar icon shows the color in use.
            self.cover_color = color;
        }
        result
    }
    pub fn drag(&mut self, p: POINT, limits: Option<&RECT>, shift: bool) -> RECT {
        unsafe {
            qk_mark_store_step(
                &mut self.marks,
                p,
                limits.map_or(ptr::null(), ptr::from_ref),
                shift,
            )
        }
    }
    pub fn finish_draw(&mut self) {
        self.drawing = false;
        let result = qk_mark_store_commit(&mut self.marks);
        if result > 0 {
            self.selected = if result == 2 {
                self.marks.0.len() as i32 - 1
            } else {
                -1
            };
        }
    }
    pub fn cancel_gestures(&mut self) {
        if self.drawing {
            qk_mark_store_cancel(&mut self.marks);
        }
        self.drawing = false;
        self.end_mark();
        self.text.end_gesture();
    }
    pub fn undo(&mut self) {
        if self
            .cover_undo
            .last()
            .is_some_and(|change| change.depth == self.marks.0.len())
        {
            let change = self.cover_undo.pop().unwrap();
            self.marks.0[change.index].color = change.before;
            self.cover_color = change.previous_default;
            self.tile_base = change.previous_choice;
            return;
        }
        self.marks.0.pop();
        if self.mark(self.selected).is_none() {
            self.selected = -1;
        }
    }
    pub fn erase(&mut self) -> bool {
        if self.mark(self.selected).is_none() {
            return false;
        }
        self.remove_mark(self.selected as usize);
        self.selected = -1;
        true
    }
    fn remove_mark(&mut self, index: usize) -> StoredMark {
        self.cover_undo.retain_mut(|edit| {
            if edit.index == index {
                return false;
            }
            if edit.index > index {
                edit.index -= 1;
            }
            if edit.depth > index {
                edit.depth -= 1;
            }
            true
        });
        self.marks.0.remove(index)
    }
    pub fn clear_marks(&mut self) {
        self.cover_undo.clear();
        self.marks.0.clear();
        self.selected = -1;
    }
    pub fn toggle(&mut self, tool: i32) {
        self.reset_cover_mode();
        self.tool = if self.tool == tool { 0 } else { tool };
    }
    pub fn commit_text(&mut self, hwnd: HWND, dc: HDC, save: bool) {
        if !self.text.active() {
            return;
        }
        self.text.sync(hwnd);
        let text = std::mem::take(&mut self.text);
        unsafe {
            KillTimer(hwnd, text.timer);
        }
        if save && text.has_content() {
            let bounds = text.bounds(dc);
            self.marks.0.push(StoredMark {
                tool: TEXT,
                color: self.color(),
                size: tool_size(TEXT),
                font_px: text.custom,
                points: Vec::new(),
                text: text.value,
                text_pos: text.pos,
                bounds,
            });
        }
        unsafe {
            DestroyWindow(text.hwnd);
            SetFocus(hwnd);
        }
    }
    pub fn take_text(&mut self, dc: HDC, click: POINT) -> Option<(StoredMark, i32)> {
        let index = self.selected as usize;
        let mark = self.marks.0.get(index).filter(|m| m.tool == TEXT)?;
        let px = if mark.font_px >= 10. {
            mark.font_px
        } else {
            [36, 54, 78][mark.size.clamp(0, 2) as usize] as f32
        };
        let caret = unsafe {
            text_paint::qk_mark_text_cursor(
                dc,
                Wide::borrowed(&mark.text),
                mark.text_pos,
                px,
                click,
            )
        };
        let mark = self.remove_mark(index);
        self.color = PALETTE
            .iter()
            .position(|&color| color == mark.color)
            .unwrap_or(0);
        self.tool = TEXT;
        set_size(TEXT, mark.size);
        self.selected = -1;
        Some((mark, caret))
    }
    pub fn sub_change(&mut self, value: i32, dc: HDC) {
        match value {
            0..=2 => {
                set_size(if self.text.active() { TEXT } else { self.tool }, value);
                if self.text.active() {
                    self.text.custom = 0.;
                } else if let Some(mark) = self
                    .marks
                    .0
                    .get_mut(self.selected as usize)
                    .filter(|m| m.tool == self.tool)
                {
                    mark.size = value;
                    if mark.tool == TEXT {
                        mark.font_px = 0.;
                        mark.bounds = unsafe {
                            text_paint::qk_measure_mark_text(
                                dc,
                                Wide::borrowed(&mark.text),
                                mark.text_pos,
                                font_size() as f32,
                            )
                        };
                    }
                }
            }
            COVER_PATTERN if self.tool == COVER && !self.drawing && !self.editing() => {
                let on = !self.cover_tiled;
                self.reset_cover_mode();
                self.cover_tiled = on;
            }
            10..=15 => {
                let slot = (value - 10) as usize;
                if self.tool == COVER {
                    self.choose_cover_color(PALETTE[slot]);
                } else {
                    self.color = slot;
                    if !self.text.active() {
                        if let Some(mark) = self
                            .marks
                            .0
                            .get_mut(self.selected as usize)
                            .filter(|m| m.tool != COVER)
                        {
                            mark.color = PALETTE[slot];
                        }
                    }
                }
            }
            _ => {}
        }
    }
    pub fn paint_marks(
        &self,
        dc: HDC,
        image: &Bitmap,
        clip: Option<&RECT>,
        region: HRGN,
        zoom: f32,
    ) {
        if self.marks.0.is_empty() && !self.drawing {
            return;
        }
        let draw = Draw {
            dc,
            source: source(image),
            origin: ZERO,
            clip: clip.map_or(ptr::null(), ptr::from_ref),
            region,
            zoom,
            preview: true,
        };
        unsafe {
            qk_mark_store_paint(&self.marks, &draw, self.drawing);
        }
    }
    pub fn crop(&self, image: &Bitmap, r: RECT) -> Option<Bitmap> {
        let mut out = Bitmap::default();
        self.crop_into(image, r, &mut out).then_some(out)
    }
    pub fn crop_into(&self, image: &Bitmap, r: RECT, out: &mut Bitmap) -> bool {
        let dims = size(r);
        out.make(dims.cx, dims.cy)
            && unsafe {
                qk_mark_store_crop(&self.marks, image.dc, source(image), out.dc, out.pixels, r)
            }
    }
    fn handles(&self, zoom: f64) -> Option<(i32, [POINT; 8], usize, RECT)> {
        let mark = self.mark(self.selected)?;
        if mark.points.len() < 2 {
            return None;
        }
        let adjust = |v: POINT| {
            point(
                (f64::from(v.x) * zoom).round() as i32,
                (f64::from(v.y) * zoom).round() as i32,
            )
        };
        let points = [adjust(mark.points[0]), adjust(*mark.points.last()?)];
        let mut view = mark.view();
        view.points = points.as_ptr();
        view.count = 2;
        let mut handles = [ZERO; 8];
        let count = unsafe { qk_mark_handles(&view, handles.as_mut_ptr()) };
        let a = points[0];
        let b = points[1];
        Some((
            mark.tool,
            handles,
            count,
            rect(
                a.x.min(b.x),
                a.y.min(b.y),
                a.x.abs_diff(b.x) as i32,
                a.y.abs_diff(b.y) as i32,
            ),
        ))
    }
    pub fn handle(&self, p: POINT, zoom: f64, radius: i32) -> Option<(i32, i32)> {
        let (tool, points, count, _) = self.handles(zoom)?;
        points[..count]
            .iter()
            .position(|h| {
                let dx = i64::from(p.x) - i64::from(h.x);
                let dy = i64::from(p.y) - i64::from(h.y);
                dx * dx + dy * dy <= i64::from(radius).pow(2)
            })
            .map(|i| (tool, i as i32))
    }
    pub fn paint_handles(&self, dc: HDC, zoom: f64, dpi: u32) {
        if let Some((tool, points, n, guide)) = self.handles(zoom) {
            let guide = if matches!(tool, 2 | COVER) {
                &guide as *const RECT
            } else {
                ptr::null()
            };
            unsafe {
                text_paint::qk_draw_mark_handles(dc, points.as_ptr(), n, guide, dpi);
            }
        }
    }
    pub fn paint_text(&mut self, dc: HDC, zoom: f64, dpi: u32) {
        self.text.draw(dc, zoom, self.color(), dpi);
    }
    pub fn paint_bars(
        &self,
        target: &Target,
        buttons: &[Button],
        dpi: u32,
        main: bool,
        sub: bool,
        can_pick: bool,
    ) {
        if main && !empty(self.main) {
            unsafe {
                qk_main_toolbar(
                    target,
                    self.main,
                    buttons.as_ptr(),
                    buttons.len(),
                    self.hover_main,
                    self.tool,
                    !self.marks.0.is_empty(),
                    self.cover_paint(),
                    dpi,
                );
            }
        }
        if sub && !empty(self.sub) {
            qk_sub_toolbar(
                target,
                self.sub,
                self.tool,
                if self.tool == COVER {
                    if !can_pick {
                        -1
                    } else {
                        i32::from(self.cover_tiled)
                    }
                } else {
                    tool_size(self.tool)
                },
                self.swatch() as i32,
                self.hover_sub,
                dpi,
            );
        }
    }
}
pub(super) fn button(action: u32) -> Button {
    Button {
        action,
        separator: action == 0,
    }
}
pub(super) fn bar_hit(r: RECT, pt: POINT, count: usize, dpi: u32) -> i32 {
    unsafe { qk_main_hit(r, dpi, count, 1 << 6, pt, ptr::null_mut()) }
}
pub(super) fn bar_cell(r: RECT, index: usize, count: usize, dpi: u32) -> RECT {
    qk_main_cell(r, dpi, count, 1 << 6, index)
}
pub(super) fn handle_cursor(tool: i32, h: i32) -> PCWSTR {
    if tool == 3 {
        return IDC_SIZEALL;
    }
    match h {
        0 | 4 => IDC_SIZENWSE,
        2 | 6 => IDC_SIZENESW,
        1 | 5 => IDC_SIZENS,
        3 | 7 => IDC_SIZEWE,
        _ => IDC_SIZEALL,
    }
}
