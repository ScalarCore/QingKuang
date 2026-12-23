use super::shortcuts::{self, Action};
use super::{editor::*, picker::Picker, pin, window::*};
use crate::{
    annotations::{cell_color, qk_selection_edges, MarkPressAction},
    capture_host::*,
    export,
    ffi::Wide,
    hover_selection::*,
    ocr_job::qk_begin_ocr,
    scroll_window::{self, scale, Bitmap},
    selection_paint::*,
    text_paint,
    toolbar::{qk_overlay_bars, qk_toolbar_hit, COVER_PATTERN},
};
use std::{cell::RefCell, ffi::c_void, ptr, rc::Rc, slice};
use windows_sys::{
    core::{w, PCWSTR},
    Win32::{
        Foundation::{HINSTANCE, HWND, LPARAM, POINT, RECT, WPARAM},
        Graphics::{Dwm::DwmFlush, Gdi::*},
        System::LibraryLoader::GetModuleHandleW,
        UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
};

mod live;
pub(crate) use live::paint_live_bar;
const HOVER: i32 = 0;
const DRAGGING: i32 = 1;
const LOCKED: i32 = 2;
const CARET: usize = 10;
const HOVER_TIMER: usize = 11;
const UIA_REPLY: u32 = WM_APP + 2;
const ACTIONS: [u32; 16] = [1, 2, 3, 4, 5, 6, 0, 7, 13, 18, 17, 14, 8, 9, 10, 11];
/// The buttons of the features that are turned on.
fn actions() -> Vec<u32> {
    ACTIONS
        .into_iter()
        .filter(|&action| super::settings::command_enabled(action))
        .collect()
}
struct Overlay {
    instance: HINSTANCE,
    owner: HWND,
    hwnd: HWND,
    virtual_bounds: RECT,
    snapshot: Bitmap,
    dim: Bitmap,
    buffer: Bitmap,
    paint_rgn: HRGN,
    diff: HRGN,
    temp: HRGN,
    badge: HFONT,
    live_bar: HWND,
    live_ui: Option<(i32, i32, i32, u32, usize, i32, bool)>,
    picker: Option<Picker>,
    detector: *mut Hover,
    hover: RECT,
    frame: Selection,
    last_click: PointerClick,
    editor: Editor,
    hover_text: i32,
}
impl Drop for Overlay {
    fn drop(&mut self) {
        unsafe {
            qk_hover_end(self.detector);
            for object in [self.paint_rgn, self.diff, self.temp, self.badge] {
                if !object.is_null() {
                    DeleteObject(object);
                }
            }
        }
    }
}
impl Overlay {
    fn selected(&self) -> RECT {
        self.frame.drag.current
    }
    fn active(&self) -> RECT {
        if self.frame.stage == HOVER {
            self.hover
        } else {
            self.selected()
        }
    }
    fn limits(&self) -> RECT {
        rect(0, 0, self.snapshot.w, self.snapshot.h)
    }
    fn monitor(&self, r: RECT) -> RECT {
        let start = origin(self.virtual_bounds);
        let mid = point((r.left + r.right) / 2, (r.top + r.bottom) / 2);
        monitor(add(start, mid), false)
            .map_or(self.limits(), |r| shift(r, point(-start.x, -start.y)))
    }
    fn layout(&mut self) {
        self.editor.main = EMPTY;
        self.editor.sub = EMPTY;
        if self.frame.stage != LOCKED || empty(self.selected()) {
            return;
        }
        if !self.live_bar.is_null() {
            self.live_layout();
            return;
        }
        let bar = qk_overlay_bars(
            self.selected(),
            self.monitor(self.selected()),
            dpi(self.hwnd),
            actions().len() as i32 - 1,
            1,
            self.editor.tool,
        );
        self.editor.main = bar.main;
        self.editor.sub = bar.sub;
    }
    fn invalidate_selection(&self, before: RECT, after: RECT) {
        unsafe {
            qk_selection_invalidate(
                self.hwnd,
                self.diff,
                self.temp,
                before,
                after,
                self.monitor(before),
                self.monitor(after),
                dpi(self.hwnd),
            );
        }
    }
    fn show_picker(&mut self, pt: POINT) {
        self.clear_picker();
        // The loupe magnifies unflattened source pixels; disable it with any privacy mask.
        if self.editor.marks.has_redaction() {
            return;
        }
        let monitor = intersection(self.monitor(rect(pt.x, pt.y, 1, 1)), self.limits());
        self.picker = Picker::new(&self.snapshot, pt, monitor, dpi(self.hwnd));
        if let Some(picker) = &mut self.picker {
            if self.frame.stage == LOCKED && !empty(intersection(picker.bounds, self.editor.main)) {
                let height = size(picker.bounds).cy;
                let gap = scale(16, dpi(self.hwnd));
                let y = if picker.bounds.top > pt.y {
                    pt.y - gap - height
                } else {
                    pt.y + gap
                };
                if y >= monitor.top && y + height <= monitor.bottom {
                    picker.bounds.top = y;
                    picker.bounds.bottom = y + height;
                }
            }
            dirty(self.hwnd, picker.bounds, 0);
        }
    }
    fn hover(&mut self, pt: POINT, reset: bool) {
        self.show_picker(pt);
        let before = self.hover;
        self.hover = qk_hover_update(
            unsafe { &mut *self.detector },
            self.hwnd,
            pt,
            before,
            dpi(self.hwnd),
            reset,
        );
        self.invalidate_selection(before, self.hover);
    }
    fn clear_picker(&mut self) {
        if let Some(old) = self.picker.take() {
            dirty(self.hwnd, old.bounds, 0);
        }
    }
    fn cycle_hover(&mut self, forward: bool) {
        if self.frame.stage == HOVER
            && qk_hover_cycle(
                unsafe { &mut *self.detector },
                self.hwnd,
                forward,
                &mut self.hover,
            )
        {
            redraw(self.hwnd);
        }
    }
    fn hide_bar(&mut self) {
        let dpi = dpi(self.hwnd);
        dirty(self.hwnd, self.editor.main, scale(72, dpi));
        dirty(self.hwnd, self.editor.sub, scale(16, dpi));
        let r = self.selected();
        let n = scale(10, dpi);
        if !empty(r) {
            for edge in [
                rect(r.left - n, r.top - n, r.right - r.left + 2 * n, 2 * n),
                rect(r.left - n, r.bottom - n, r.right - r.left + 2 * n, 2 * n),
                rect(r.left - n, r.top - n, 2 * n, r.bottom - r.top + 2 * n),
                rect(r.right - n, r.top - n, 2 * n, r.bottom - r.top + 2 * n),
            ] {
                dirty(self.hwnd, edge, 0);
            }
        }
        self.editor.main = EMPTY;
        self.editor.sub = EMPTY;
        self.editor.hover_main = -1;
        self.editor.hover_sub = -1;
    }
    fn paint(&mut self) {
        if !self.live_bar.is_null() {
            self.paint_live();
            return;
        }
        unsafe extern "C" fn decorations(raw: *mut c_void, dc: HDC, paint: RECT, dirty: HRGN) {
            let s = &mut *raw.cast::<Overlay>();
            let r = s.active();
            let hover = s.frame.stage == HOVER;
            let dpi = dpi(s.hwnd);
            let mon = s.monitor(r);
            let bright = intersection(r, paint);
            if !empty(r) {
                if !hover && !empty(bright) {
                    s.editor
                        .paint_marks(dc, &s.snapshot, Some(&bright), dirty, 1.);
                }
                qk_selection_chrome(dc, r, s.frame.stage == LOCKED, hover, dpi);
                qk_selection_badge(dc, r, mon, s.badge, dpi);
                if !hover {
                    if s.editor.text.active() {
                        s.editor.paint_text(dc, 1., dpi);
                    } else {
                        if !s.editor.drawing {
                            s.editor.paint_handles(dc, 1., dpi);
                        }
                        if let Some(mark) = s.editor.mark(s.hover_text) {
                            text_paint::qk_draw_text_hover(dc, mark.bounds, dpi);
                        }
                    }
                }
            }
            if hover || s.frame.stage == LOCKED {
                if let Some(picker) = &s.picker {
                    picker.paint(dc, &s.snapshot, origin(s.virtual_bounds), s.badge, hover);
                }
            }
            if s.frame.stage == LOCKED {
                let main = !empty(intersection(inflate(s.editor.main, 8), paint));
                let sub =
                    !empty(s.editor.sub) && !empty(intersection(inflate(s.editor.sub, 8), paint));
                s.editor.paint_bars(
                    &target(dc),
                    &actions().into_iter().map(button).collect::<Vec<_>>(),
                    dpi,
                    main,
                    sub,
                    true,
                );
                let index = s.editor.hover_main as usize;
                if let Some(hint) = actions().get(index).and_then(|&id| shortcuts::tooltip(id)) {
                    if !empty(intersection(inflate(s.editor.main, scale(64, dpi)), paint)) {
                        let units: Vec<_> = hint.encode_utf16().collect();
                        text_paint::qk_draw_tooltip(
                            dc,
                            bar_cell(s.editor.main, index, actions().len(), dpi),
                            mon,
                            Wide::borrowed(&units),
                            dpi,
                        );
                    }
                }
            }
        }
        unsafe {
            qk_paint_selection(
                self.hwnd,
                self.paint_rgn,
                self.buffer.dc,
                self.snapshot.dc,
                self.dim.dc,
                self.limits(),
                self.active(),
                (self as *mut Self).cast(),
                decorations,
            );
        }
    }
    fn text_sync(&mut self) {
        let text = &mut self.editor.text;
        if !text.active() {
            return;
        }
        text.dirty(self.hwnd);
        text.sync(self.hwnd);
        let bounds = text.bounds(self.buffer.dc);
        let sel = self.frame.drag.current;
        let proxy = bounds.right.clamp(sel.left, (sel.right - 2).max(sel.left));
        let height = if text.custom >= 10. {
            text.custom.ceil() as i32
        } else {
            font_size()
        };
        unsafe {
            SetWindowPos(
                text.hwnd,
                ptr::null_mut(),
                proxy,
                text.pos.y,
                2,
                height + 4,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
        dirty(self.hwnd, bounds, 36);
    }
    fn commit_text(&mut self, save: bool) {
        if self.editor.text.active() {
            self.editor.text.dirty(self.hwnd);
            self.editor.commit_text(self.hwnd, self.snapshot.dc, save);
            dirty(self.hwnd, self.selected(), 0);
            dirty(self.hwnd, self.editor.main, 0);
        }
    }
    fn begin_text(&mut self, p: POINT, value: Vec<u16>, caret: i32, custom: f32) {
        self.commit_text(true);
        self.hover_text = -1;
        self.editor.selected = -1;
        let r = self.selected();
        let px = if custom >= 10. {
            custom.ceil() as i32
        } else {
            font_size()
        };
        let pt = point(
            p.x.clamp(r.left + 6, (r.right - 20).max(r.left + 6)),
            p.y.clamp(r.top + 4, (r.bottom - px - 6).max(r.top + 4)),
        );
        unsafe {
            self.editor.text.begin(
                self.instance,
                self.hwnd,
                pt,
                1.,
                value,
                caret,
                custom,
                CARET,
            );
        }
        self.text_sync();
    }
    fn command(&mut self, action: u32) {
        self.clear_picker();
        if !self.live_bar.is_null() {
            if action == 10 {
                unsafe { self.right_click() };
                return;
            }
            if !matches!(action, 1..=7) {
                return;
            }
        }
        self.commit_text(true);
        match action {
            1..=6 => {
                self.editor.toggle(action as i32);
                self.layout();
                redraw(self.hwnd);
                return;
            }
            7 => {
                self.editor.undo();
                redraw(self.hwnd);
                return;
            }
            10 => {
                unsafe {
                    DestroyWindow(self.hwnd);
                }
                return;
            }
            _ => {}
        }
        let r = self.active();
        if empty(r) || self.frame.stage == DRAGGING {
            return;
        }
        let screen = shift(r, origin(self.virtual_bounds));
        if action == 18 {
            // Never fall back to a hovered window (possibly the whole desktop).
            if self.frame.stage != LOCKED || self.editor.drawing || self.editor.editing() {
                return;
            }
            // Recording captures a new stream: the initial frames cannot inherit a still mask.
            if self.editor.marks.has_redaction() {
                unsafe {
                    MessageBoxW(
                        self.hwnd,
                        if crate::settings::english() {
                            w!("Still-image masks do not protect live recordings. Save the screenshot, or start a new selection to record.")
                        } else {
                            w!("截图遮盖不会保护录屏。请先保存截图；如需录屏，请重新框选。")
                        },
                        w!("QingKuang"),
                        MB_OK,
                    );
                }
                return;
            }
            if crate::recording::active() {
                let msg =
                    crate::settings::tr("已有录制，请先停止。", "A recording is already active.");
                unsafe {
                    MessageBoxW(
                        self.hwnd,
                        msg.encode_utf16().chain([0]).collect::<Vec<_>>().as_ptr(),
                        w!("QingKuang"),
                        MB_OK,
                    );
                }
                return;
            }
            unsafe {
                ShowWindow(self.hwnd, SW_HIDE);
                DwmFlush();
                if let Some(bar) =
                    crate::recording::start(self.instance, self.owner, screen, self.hwnd)
                {
                    self.enter_live(bar);
                } else {
                    ShowWindow(self.hwnd, SW_SHOW);
                    SetForegroundWindow(self.hwnd);
                }
            }
            return;
        }
        if action == 13 {
            if !self.editor.marks.0.is_empty() || self.editor.marks.has_redaction() {
                unsafe {
                    MessageBoxW(
                        self.hwnd,
                        if crate::settings::english() {
                            w!("Undo annotations or select a new area before scrolling.")
                        } else {
                            w!("请先撤销已有标注，或重新框选后开始长截图。")
                        },
                        if crate::settings::english() {
                            w!("QingKuang")
                        } else {
                            w!("轻框截图")
                        },
                        MB_OK,
                    );
                }
                return;
            }
            unsafe {
                ShowWindow(self.hwnd, SW_HIDE);
                DwmFlush();
            }
            let hooks = scroll_window::Hooks {
                bar: None,
                export: None,
                pin: Some(pin_scroll),
            };
            if scroll_window::qk_start_scroll(
                self.instance,
                self.owner,
                hooks,
                screen,
                self.snapshot.dc,
                r,
            ) {
                unsafe {
                    DestroyWindow(self.hwnd);
                }
            } else {
                unsafe {
                    ShowWindow(self.hwnd, SW_SHOW);
                    SetForegroundWindow(self.hwnd);
                }
                beep();
            }
            return;
        }
        let Some(image) = self.editor.crop(&self.snapshot, r) else {
            beep();
            return;
        };
        unsafe {
            match action {
                8 => {
                    export::qk_overlay_save(self.hwnd, image.pixels, image.w, image.h);
                }
                9 => {
                    DestroyWindow(self.hwnd);
                    pin::create(self.instance, image, origin(screen), false);
                }
                11 => {
                    export::qk_overlay_copy(self.hwnd, image.pixels, image.w, image.h);
                }
                14 => {
                    if qk_begin_ocr(
                        self.instance,
                        self.owner,
                        image.pixels,
                        image.w,
                        image.h,
                        screen,
                    ) {
                        DestroyWindow(self.hwnd);
                    } else {
                        beep();
                    }
                }
                17 => {
                    ShowWindow(self.hwnd, SW_HIDE);
                    if !pin::translate(self.instance, self.owner, image, origin(screen), self.hwnd)
                    {
                        ShowWindow(self.hwnd, SW_SHOW);
                        SetForegroundWindow(self.hwnd);
                        SetFocus(self.hwnd);
                        redraw(self.hwnd);
                    }
                }
                _ => {}
            }
        }
    }
    fn press(&mut self, pt: POINT) {
        self.clear_picker();
        let dpi = dpi(self.hwnd);
        if self.editor.text.active() {
            if inside(self.editor.text.delete, pt) {
                self.commit_text(false);
                return;
            }
            let sub = qk_toolbar_hit(self.editor.sub, pt, self.editor.tool, dpi);
            if sub >= 0 {
                self.editor.sub_change(sub, self.snapshot.dc);
                dirty(self.hwnd, self.editor.sub, 12);
                self.text_sync();
                unsafe {
                    SetFocus(self.editor.text.hwnd);
                }
                return;
            }
            if self.editor.text.start_gesture(pt, dpi) {
                grab(self.hwnd);
                return;
            }
            self.commit_text(true);
            if !inside(self.editor.main, pt)
                && !inside(self.editor.sub, pt)
                && self.editor.find(pt, 7) < 0
            {
                return;
            }
        }
        if self.frame.stage == HOVER {
            self.clear_picker();
            self.hover = qk_hover_click(
                unsafe { &mut *self.detector },
                self.hwnd,
                pt,
                self.hover,
                dpi,
            );
            qk_start_selection(&mut self.frame, pt, 0, false);
            grab(self.hwnd);
            return;
        }
        if self.frame.stage != LOCKED {
            return;
        }
        let r = self.selected();
        let main = bar_hit(self.editor.main, pt, actions().len(), dpi);
        if let Some(&action) = actions().get(main as usize) {
            self.command(action);
            return;
        }
        let sub = qk_toolbar_hit(self.editor.sub, pt, self.editor.tool, dpi);
        if sub >= 0 && (sub != COVER_PATTERN || self.live_bar.is_null()) {
            self.editor.sub_change(sub, self.snapshot.dc);
            dirty(self.hwnd, r, 16);
            dirty(self.hwnd, self.editor.sub, 12);
            return;
        }
        if !self.live_bar.is_null() && (inside(self.editor.main, pt) || inside(self.editor.sub, pt))
        {
            return;
        }
        self.latch_cover_tile(pt);
        let edges = qk_selection_edges(r, pt, scale(7, dpi));
        if self.live_bar.is_null() && edges != 0 {
            self.editor.selected = -1;
            self.hide_bar();
            qk_start_selection(&mut self.frame, pt, edges, false);
            grab(self.hwnd);
            return;
        }
        let is_inside = inside(r, pt);
        let selected = self.editor.selected;
        let action = self.editor.press(pt, pt, is_inside, 1., 7, dpi);
        if selected >= 0 && action.index < 0 {
            dirty(self.hwnd, r, 16);
        }
        match action.action {
            MarkPressAction::MoveHandle => {
                grab(self.hwnd);
            }
            MarkPressAction::EditMark => {
                grab(self.hwnd);
                dirty(self.hwnd, r, 16);
            }
            MarkPressAction::StartText => {
                self.begin_text(point(pt.x, pt.y - font_size() / 2), Vec::new(), -1, 0.)
            }
            MarkPressAction::StartDrawing => {
                grab(self.hwnd);
                dirty(self.hwnd, action.dirty, 0);
            }
            MarkPressAction::None if !self.live_bar.is_null() => {}
            MarkPressAction::None if is_inside => {
                if unsafe { qk_double_click(&mut self.last_click, pt) } {
                    self.command(11);
                } else {
                    self.hide_bar();
                    qk_start_selection(&mut self.frame, pt, 0, true);
                    grab(self.hwnd);
                }
            }
            MarkPressAction::None if self.editor.tool == 0 => {
                self.hide_bar();
                self.editor.clear_marks();
                qk_start_selection(&mut self.frame, pt, 0, false);
                grab(self.hwnd);
                redraw(self.hwnd);
            }
            _ => {}
        }
    }
    fn sample_visible(&self, pt: POINT) -> Option<u32> {
        let r = self.selected();
        if !self.live_bar.is_null()
            || self.frame.stage != LOCKED
            || !inside(r, pt)
            || inside(self.editor.main, pt)
            || inside(self.editor.sub, pt)
        {
            return None;
        }
        // Sample the same flattened bitmap used by Save and OCR, never the
        // raw capture, other applications or the screenshot dim layer.
        let image = self.editor.crop(&self.snapshot, r)?;
        Some(image.pixels()[((pt.y - r.top) * image.w + pt.x - r.left) as usize])
    }
    fn latch_cover_tile(&mut self, pt: POINT) {
        if self.editor.needs_tile_color() {
            let sample = self.sample_block(pt);
            self.editor.sample_tile_color(sample);
        }
    }
    // Same flattened bitmap and guards as `sample_visible`.
    fn sample_block(&self, pt: POINT) -> Option<u32> {
        self.sample_visible(pt)?;
        let r = self.selected();
        let image = self.editor.crop(&self.snapshot, r)?;
        cell_color(
            image.pixels(),
            image.w,
            image.h,
            point(pt.x - r.left, pt.y - r.top),
        )
    }
    fn motion(&mut self, pt: POINT) {
        let r = self.selected();
        if self.editor.text.moving() {
            let limit = RECT {
                left: r.left + 4,
                top: r.top + 4,
                right: r.right - 20,
                bottom: r.bottom - 20,
            };
            self.editor.text.dirty(self.hwnd);
            if self.editor.text.move_gesture(
                pt,
                1.,
                RECT {
                    bottom: r.bottom - font_size() - 6,
                    ..limit
                },
                limit,
            ) {
                self.text_sync();
            }
        } else if self.editor.editing() {
            if self.editor.move_mark(pt, r, 4) {
                dirty(self.hwnd, r, 16);
            }
        } else if self.frame.stage == HOVER {
            self.hover(pt, false);
        } else if self.frame.stage == DRAGGING {
            let limits = self.limits();
            if qk_move_selection(&mut self.frame, pt, limits) && !empty(self.hover) {
                self.invalidate_selection(self.hover, EMPTY);
                self.hover = EMPTY;
            }
            self.invalidate_selection(r, self.selected());
        } else if self.editor.drawing {
            let change = self.editor.drag(pt, Some(&r), down(VK_SHIFT));
            dirty(self.hwnd, change, 0);
        } else if self.frame.stage == LOCKED {
            let dpi = dpi(self.hwnd);
            let main = bar_hit(self.editor.main, pt, actions().len(), dpi);
            let sub = qk_toolbar_hit(self.editor.sub, pt, self.editor.tool, dpi);
            if self.live_bar.is_null()
                && self.editor.tool == 0
                && !self.editor.text.active()
                && inside(r, pt)
                && !inside(self.editor.main, pt)
                && !inside(self.editor.sub, pt)
            {
                self.show_picker(pt);
            } else {
                self.clear_picker();
            }
            if (main, sub) != (self.editor.hover_main, self.editor.hover_sub) {
                self.editor.hover_main = main;
                self.editor.hover_sub = sub;
                dirty(self.hwnd, self.editor.main, scale(64, dpi));
                dirty(self.hwnd, self.editor.sub, 12);
            }
            let text = if !self.editor.text.active()
                && matches!(self.editor.tool, 0 | TEXT)
                && main < 0
                && sub < 0
            {
                self.editor.find_text(pt)
            } else {
                -1
            };
            if text != self.hover_text {
                for i in [self.hover_text, text] {
                    if let Some(mark) = self.editor.mark(i) {
                        dirty(self.hwnd, mark.bounds, 12);
                    }
                }
                self.hover_text = text;
            }
        }
    }
    fn release(&mut self, pt: POINT) {
        if self.editor.text.moving() {
            let click = self.editor.text.end_gesture();
            release(self.hwnd);
            if click {
                self.editor.text.click_caret(self.snapshot.dc, pt);
            }
            self.editor.text.dirty(self.hwnd);
            unsafe {
                SetFocus(self.editor.text.hwnd);
            }
        } else if self.editor.editing() {
            let moved = self.editor.end_mark();
            release(self.hwnd);
            if !moved {
                if let Some((mark, caret)) = self.editor.take_text(self.snapshot.dc, pt) {
                    self.layout();
                    self.begin_text(mark.text_pos, mark.text, caret, mark.font_px);
                    redraw(self.hwnd);
                    return;
                }
            }
            dirty(self.hwnd, self.selected(), 16);
        } else if self.frame.stage == DRAGGING {
            // Windows can coalesce the last WM_MOUSEMOVE. The button-up
            // location, not a stale hover/drag preview, defines the final area.
            let limits = self.limits();
            qk_move_selection(&mut self.frame, pt, limits);
            qk_finish_selection(&mut self.frame, self.hover);
            release(self.hwnd);
            self.layout();
            redraw(self.hwnd);
        } else if self.editor.drawing {
            self.editor.drag(pt, Some(&self.selected()), down(VK_SHIFT));
            self.editor.finish_draw();
            release(self.hwnd);
            redraw(self.hwnd);
        }
    }
    unsafe fn right_click(&mut self) {
        if self.editor.drawing || self.frame.stage == DRAGGING {
            return;
        }
        if self.editor.text.active() {
            self.commit_text(false);
            return;
        }
        if self.frame.stage != LOCKED {
            DestroyWindow(self.hwnd);
            return;
        }
        self.editor.selected = -1;
        if self.editor.tool != 0 {
            self.editor.reset_cover_mode();
            self.editor.tool = 0;
            self.layout();
        } else if self.live_bar.is_null() {
            self.editor.clear_marks();
            qk_cancel_selection(&mut self.frame, true);
            self.editor.hover_main = -1;
            self.editor.hover_sub = -1;
            self.hover(cursor(self.hwnd), true);
        }
        redraw(self.hwnd);
    }
    unsafe fn key(&mut self, w: WPARAM) {
        if self.editor.text.active() {
            if is_key(w, VK_ESCAPE) {
                self.commit_text(false);
            }
            return;
        }
        let context = match self.frame.stage {
            HOVER => shortcuts::HOVER,
            LOCKED => shortcuts::SELECTED,
            _ => 0,
        };
        let action = shortcuts::resolve(
            w,
            if context == 0 {
                shortcuts::HOVER
            } else {
                context
            },
        );
        match action {
            Some(Action::Command(10)) => return self.command(10),
            _ if context == 0 => return,
            Some(Action::Cycle) => return self.cycle_hover(true),
            Some(Action::Color) => {
                if let Some(picker) = &self.picker {
                    if export::copy_text(
                        self.hwnd,
                        &picker.hex().encode_utf16().collect::<Vec<_>>(),
                    ) {
                        DestroyWindow(self.hwnd);
                    }
                }
                return;
            }
            Some(Action::Confirm) => return self.command(11),
            Some(Action::Command(cmd)) => return self.command(cmd),
            Some(Action::Erase | Action::Backspace) => {
                if self.editor.erase() {
                    redraw(self.hwnd);
                }
                return;
            }
            _ => {}
        }
        if self.frame.stage != LOCKED {
            return;
        }
        if !self.live_bar.is_null() {
            return;
        }
        self.clear_picker();
        let (dx, dy) = match w as u16 {
            VK_LEFT => (-1, 0),
            VK_RIGHT => (1, 0),
            VK_UP => (0, -1),
            VK_DOWN => (0, 1),
            _ => return,
        };
        self.frame.drag.current =
            qk_selection_nudge(self.selected(), dx, dy, down(VK_SHIFT), self.limits());
        self.layout();
        redraw(self.hwnd);
    }
    fn cursor(&self, pt: POINT) -> PCWSTR {
        if self.frame.stage != LOCKED {
            return IDC_CROSS;
        }
        let dpi = dpi(self.hwnd);
        let text = &self.editor.text;
        if inside(self.editor.main, pt)
            || inside(self.editor.sub, pt)
            || (text.active() && inside(text.delete, pt))
        {
            return IDC_HAND;
        }
        if text.active() {
            let corner = if text.has_content() {
                text_paint::qk_text_corner(text.frame, pt, scale(8, dpi))
            } else {
                -1
            };
            if corner >= 0 {
                return if corner == 3 {
                    IDC_SIZENESW
                } else {
                    IDC_SIZENWSE
                };
            }
            if inside(text.frame, pt) {
                return IDC_SIZEALL;
            }
        }
        match if self.live_bar.is_null() {
            qk_selection_edges(self.selected(), pt, scale(7, dpi))
        } else {
            0
        } {
            0 => {}
            1 | 2 => return IDC_SIZEWE,
            4 | 8 => return IDC_SIZENS,
            5 | 10 => return IDC_SIZENWSE,
            6 | 9 => return IDC_SIZENESW,
            _ => return IDC_SIZEALL,
        }
        if let Some((tool, h)) = self.editor.handle(pt, 1., scale(9, dpi)) {
            return handle_cursor(tool, h);
        }
        if !inside(self.selected(), pt) {
            IDC_CROSS
        } else if self.editor.find(pt, 7) >= 0 || self.editor.tool == 0 {
            IDC_SIZEALL
        } else if self.editor.tool == TEXT {
            IDC_IBEAM
        } else {
            IDC_CROSS
        }
    }
}

extern "C" fn pin_scroll(pixels: *const u32, w: i32, h: i32, at: POINT) -> bool {
    let mut image = Bitmap::default();
    if pixels.is_null() || !image.make(w, h) {
        beep();
        return false;
    }
    image
        .pixels_mut()
        .copy_from_slice(unsafe { slice::from_raw_parts(pixels, w as usize * h as usize) });
    !pin::create(unsafe { GetModuleHandleW(ptr::null()) }, image, at, true).is_null()
}

unsafe extern "system" fn procedure(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> isize {
    if msg == WM_NCCREATE {
        attach::<Overlay>(hwnd, l);
        return 1;
    }
    if msg == WM_NCDESTROY {
        qk_forget_capture_window(0, hwnd);
        detach::<Overlay>(hwnd);
        return 0;
    }
    if msg == WM_ERASEBKGND {
        return 1;
    }
    let Some(rc) = state::<Overlay>(hwnd) else {
        return DefWindowProcW(hwnd, msg, w, l);
    };
    let Ok(mut s) = rc.try_borrow_mut() else {
        if msg == WM_PAINT {
            validate_paint(hwnd);
            return 0;
        }
        return DefWindowProcW(hwnd, msg, w, l);
    };
    match msg {
        WM_CLOSE if !s.live_bar.is_null() => {
            PostMessageW(s.owner, WM_COMMAND, crate::recording::STOP, 0);
        }
        WM_PAINT => s.paint(),
        WM_TIMER if w == CARET && s.editor.text.active() => {
            s.editor.text.caret = !s.editor.text.caret;
            s.editor.text.dirty(hwnd);
        }
        WM_TIMER if w == HOVER_TIMER => {
            let before = s.hover;
            s.hover = qk_hover_timer(
                &mut *s.detector,
                hwnd,
                before,
                dpi(hwnd),
                s.frame.stage == HOVER,
            );
            s.invalidate_selection(before, s.hover);
        }
        UIA_REPLY if s.frame.stage == HOVER => {
            let before = s.hover;
            let generation = ((l as u32 as u64) << 32) | (w as u32 as u64);
            s.hover = qk_hover_reply(&mut *s.detector, hwnd, before, dpi(hwnd), generation);
            s.invalidate_selection(before, s.hover);
        }
        WM_SETCURSOR if l as u16 == HTCLIENT as u16 => {
            SetCursor(LoadCursorW(ptr::null_mut(), s.cursor(cursor(hwnd))));
            return 1;
        }
        WM_LBUTTONDOWN => s.press(lp_point(l)),
        WM_MOUSEMOVE => s.motion(lp_point(l)),
        WM_LBUTTONUP => s.release(lp_point(l)),
        WM_MBUTTONDOWN => s.command(9),
        WM_MOUSEWHEEL if s.live_bar.is_null() => s.cycle_hover(wheel(w) > 0),
        WM_RBUTTONUP => s.right_click(),
        WM_KEYDOWN => s.key(w),
        WM_SYSKEYDOWN
            if down(VK_MENU) && !matches!(w as u16, VK_F4 | VK_SPACE | VK_TAB | VK_ESCAPE) =>
        {
            s.key(w)
        }
        WM_CAPTURECHANGED => {
            qk_cancel_selection(&mut s.frame, false);
            s.editor.cancel_gestures();
        }
        TEXT_SYNC => s.text_sync(),
        TEXT_COMMIT => s.commit_text(w != 0),
        TEXT_IME => {
            let data = &*(l as *const Composition);
            s.editor.text.composition(data);
            if data.repaint {
                s.editor.text.dirty(hwnd);
            }
        }
        _ => return DefWindowProcW(hwnd, msg, w, l),
    }
    0
}

pub(crate) fn register(instance: HINSTANCE) -> bool {
    unsafe { qk_register_capture_window(instance, 0, Some(procedure)) }
}
pub(crate) fn start(instance: HINSTANCE, owner: HWND) {
    if scroll_window::qk_scroll_review() {
        return;
    }
    unsafe {
        let current = qk_capture_overlay_window();
        if !current.is_null() && IsWindow(current) != 0 {
            if IsWindowVisible(current) != 0 {
                SetForegroundWindow(current);
                return;
            }
            DestroyWindow(current);
        }
        let screen = rect(
            GetSystemMetrics(SM_XVIRTUALSCREEN),
            GetSystemMetrics(SM_YVIRTUALSCREEN),
            GetSystemMetrics(SM_CXVIRTUALSCREEN),
            GetSystemMetrics(SM_CYVIRTUALSCREEN),
        );
        if open(instance, owner, screen, |image, dim| {
            qk_capture_desktop(image.dc, screen, image.pixels, dim.pixels)
        })
        .is_null()
        {
            beep();
        }
    }
}
fn open(
    instance: HINSTANCE,
    owner: HWND,
    screen: RECT,
    capture: impl FnOnce(&mut Bitmap, &mut Bitmap) -> bool,
) -> HWND {
    let dims = size(screen);
    let (mut snapshot, mut dim, mut buffer) =
        (Bitmap::default(), Bitmap::default(), Bitmap::default());
    if !snapshot.make(dims.cx, dims.cy)
        || !dim.make(dims.cx, dims.cy)
        || !buffer.make(dims.cx, dims.cy)
        || !capture(&mut snapshot, &mut dim)
    {
        return ptr::null_mut();
    }
    unsafe {
        let rc = Rc::new(RefCell::new(Overlay {
            instance,
            owner,
            hwnd: ptr::null_mut(),
            virtual_bounds: screen,
            snapshot,
            dim,
            buffer,
            paint_rgn: CreateRectRgn(0, 0, 0, 0),
            diff: CreateRectRgn(0, 0, 0, 0),
            temp: CreateRectRgn(0, 0, 0, 0),
            badge: ptr::null_mut(),
            live_bar: ptr::null_mut(),
            live_ui: None,
            picker: None,
            detector: qk_hover_new(screen),
            hover: EMPTY,
            frame: Selection::default(),
            last_click: PointerClick::default(),
            editor: Editor::default(),
            hover_text: -1,
        }));
        let hwnd = qk_create_capture_window(
            instance,
            0,
            screen,
            ptr::null_mut(),
            Rc::as_ptr(&rc) as *mut c_void,
        );
        if hwnd.is_null() {
            return hwnd;
        }
        {
            let mut view = rc.borrow_mut();
            view.hwnd = hwnd;
            view.badge = CreateFontW(
                -scale(12, dpi(hwnd)),
                0,
                0,
                0,
                FW_SEMIBOLD as i32,
                0,
                0,
                0,
                DEFAULT_CHARSET as u32,
                OUT_DEFAULT_PRECIS as u32,
                CLIP_DEFAULT_PRECIS as u32,
                CLEARTYPE_QUALITY as u32,
                DEFAULT_PITCH as u32,
                w!("Segoe UI"),
            );
            view.hover(cursor(hwnd), true);
        }
        ShowWindow(hwnd, SW_SHOW);
        SetForegroundWindow(hwnd);
        SetFocus(hwnd);
        hwnd
    }
}
pub(crate) fn shutdown() {
    unsafe {
        let hwnd = qk_capture_overlay_window();
        if !hwnd.is_null() {
            DestroyWindow(hwnd);
        }
        qk_hover_shutdown();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::{
        Foundation::GENERIC_ALL,
        Graphics::GdiPlus::{GdiplusShutdown, GdiplusStartup, GdiplusStartupInput, Ok},
        System::StationsAndDesktops::{
            CloseDesktop, CreateDesktopW, GetThreadDesktop, SetThreadDesktop,
        },
        System::Threading::GetCurrentThreadId,
    };

    include!("../../../tests/rust/solid_cover.rs");
    include!("../../../tests/rust/cover_modes.rs");

    unsafe fn pointer(hwnd: HWND, msg: u32, x: i32, y: i32) {
        SendMessageW(
            hwnd,
            msg,
            0,
            (x as u16 as usize | ((y as u16 as usize) << 16)) as isize,
        );
    }

    #[test]
    fn selection_and_pin_message_paths_preserve_editor_and_window_behaviors() {
        let _keys = shortcuts::test_lock();
        let _files = crate::recording::test_files();
        unsafe {
            let previous = GetThreadDesktop(GetCurrentThreadId());
            let name: Vec<_> = format!("QingKuang.CaptureTest.{}", std::process::id())
                .encode_utf16()
                .chain([0])
                .collect();
            let desktop = CreateDesktopW(
                name.as_ptr(),
                ptr::null(),
                ptr::null(),
                0,
                GENERIC_ALL,
                ptr::null(),
            );
            assert!(!desktop.is_null() && SetThreadDesktop(desktop) != 0);
            let mut input: GdiplusStartupInput = std::mem::zeroed();
            input.GdiplusVersion = 1;
            let mut gdi = 0;
            assert_eq!(GdiplusStartup(&mut gdi, &input, ptr::null_mut()), Ok);
            let instance = GetModuleHandleW(ptr::null());
            assert!(register(instance) && pin::register(instance));
            // Start a real encode from the selection toolbar, then exercise the
            // existing annotation and pin paths without stopping that recording.
            let owner = CreateWindowExW(
                0,
                w!("STATIC"),
                w!("Test owner"),
                WS_POPUP,
                0,
                0,
                0,
                0,
                ptr::null_mut(),
                ptr::null_mut(),
                instance,
                ptr::null_mut(),
            );
            assert!(!owner.is_null());
            shortcuts::initialize("key_stop_record=none");
            let behind = CreateWindowExW(
                0,
                w!("BUTTON"),
                w!("Live click target"),
                WS_POPUP | WS_VISIBLE,
                100,
                80,
                321,
                231,
                ptr::null_mut(),
                ptr::null_mut(),
                instance,
                ptr::null_mut(),
            );
            assert!(!behind.is_null());
            let first = open(instance, owner, rect(0, 0, 640, 480), |frame, dim| {
                frame.pixels_mut().fill(0xff343434);
                dim.pixels_mut().fill(0xff121212);
                true
            });
            pointer(first, WM_LBUTTONDOWN, 100, 80);
            // Simulate coalesced motion ending at an odd-sized rectangle.
            pointer(first, WM_MOUSEMOVE, 580, 433);
            pointer(first, WM_LBUTTONUP, 421, 311);
            let main = state::<Overlay>(first).unwrap().borrow().editor.main;
            let idx = ACTIONS.iter().position(|&a| a == 18).unwrap();
            let cell = bar_cell(main, idx, actions().len(), dpi(first));
            pointer(
                first,
                WM_LBUTTONDOWN,
                (cell.left + cell.right) / 2,
                (cell.top + cell.bottom) / 2,
            );
            assert_ne!(IsWindow(first), 0);
            assert!(crate::recording::active());
            assert!(qk_capture_overlay_window().is_null());
            let recorder = FindWindowW(w!("QingKuang.Recording"), ptr::null());
            assert!(!recorder.is_null() && IsWindowVisible(recorder) != 0);
            let passthrough = || GetWindowLongW(first, GWL_EXSTYLE) as u32 & WS_EX_TRANSPARENT != 0;
            assert!(passthrough());
            assert_eq!(WindowFromPoint(point(210, 152)), behind);
            let click_tool = |idx| {
                let cell = bar_cell(
                    crate::recording::tools_rect(dpi(recorder)),
                    idx as usize,
                    9,
                    dpi(recorder),
                );
                let x = (cell.left + cell.right) / 2;
                let mut pos = point(x, 15);
                ClientToScreen(recorder, &mut pos);
                assert_eq!(
                    WindowFromPoint(pos),
                    recorder,
                    "Recording toolbar is obstructed"
                );
                pointer(recorder, WM_LBUTTONDOWN, x, 15);
                pointer(recorder, WM_LBUTTONUP, x, 15);
                UpdateWindow(first);
            };
            click_tool(0);
            crate::recording::check_toolbar(recorder, first);
            assert!(!passthrough());
            assert_eq!(
                WindowFromPoint(point(210, 152)),
                first,
                "Drawing area did not accept clicks"
            );
            assert_ne!(
                WindowFromPoint(point(42, 42)),
                first,
                "Canvas blocked an unrelated click"
            );
            let mut bar_bounds = EMPTY;
            GetWindowRect(recorder, &mut bar_bounds);
            let swatch = point(
                bar_bounds.right - scale(108, dpi(recorder)),
                bar_bounds.bottom - scale(17, dpi(recorder)),
            );
            assert_eq!(WindowFromPoint(swatch), recorder);
            pointer(
                recorder,
                WM_LBUTTONDOWN,
                swatch.x - bar_bounds.left,
                swatch.y - bar_bounds.top,
            );
            assert_eq!(state::<Overlay>(first).unwrap().borrow().editor.color, 1);
            pointer(first, WM_LBUTTONDOWN, 144, 120);
            UpdateWindow(first);
            UpdateWindow(recorder);
            for x in 160..190 {
                pointer(first, WM_MOUSEMOVE, x, 180);
                UpdateWindow(first);
                assert_eq!(
                    GetUpdateRect(recorder, ptr::null_mut(), 0),
                    0,
                    "Stroke repainted toolbar"
                );
            }
            pointer(first, WM_MOUSEMOVE, 300, 200);
            pointer(first, WM_LBUTTONUP, 300, 200);
            UpdateWindow(first);
            {
                let rc = state::<Overlay>(first).unwrap();
                let s = rc.borrow();
                assert_eq!(s.editor.marks.0.len(), 1);
                assert_eq!(s.buffer.pixels()[120 * 640 + 200] >> 24, 255);
                assert_eq!(s.buffer.pixels()[160 * 640 + 200] >> 24, 1);
            }
            click_tool(0);
            assert!(passthrough());
            assert!(IsWindowVisible(first) != 0);
            assert_eq!(
                WindowFromPoint(point(200, 120)),
                behind,
                "Ink intercepted desktop clicks"
            );
            DestroyWindow(behind);
            for i in 1..=5 {
                click_tool(i);
                assert_eq!(state::<Overlay>(first).unwrap().borrow().editor.tool, i + 1);
                if i == 5 {
                    pointer(first, WM_LBUTTONDOWN, 325, 215);
                    pointer(first, WM_LBUTTONUP, 325, 215);
                    let proxy = state::<Overlay>(first).unwrap().borrow().editor.text.hwnd;
                    assert!(!proxy.is_null());
                    SendMessageW(proxy, WM_CHAR, b'X' as usize, 0);
                    SendMessageW(first, TEXT_COMMIT, 1, 0);
                    assert_eq!(
                        state::<Overlay>(first)
                            .unwrap()
                            .borrow()
                            .editor
                            .marks
                            .0
                            .len(),
                        2
                    );
                    click_tool(7);
                }
                pointer(first, WM_RBUTTONUP, 195, 180);
                UpdateWindow(first);
                assert!(passthrough());
            }
            click_tool(7);
            assert!(state::<Overlay>(first)
                .unwrap()
                .borrow()
                .editor
                .marks
                .0
                .is_empty());
            let frame = FindWindowW(w!("QingKuang.RecordingOutline"), ptr::null());
            assert!(!frame.is_null() && IsWindowVisible(frame) != 0);
            let mut affinity = 0;
            GetWindowDisplayAffinity(frame, &mut affinity);
            eprintln!("recording frame affinity: {affinity:#x}");
            let style = GetWindowLongW(frame, GWL_EXSTYLE) as u32;
            let must = WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOPMOST;
            assert_eq!(style & must, must);
            let mut b = EMPTY;
            GetWindowRect(frame, &mut b);
            let region = CreateRectRgn(0, 0, 0, 0);
            assert_ne!(GetWindowRgn(frame, region), 0);
            assert_ne!(PtInRegion(region, 0, 0), 0);
            let inner = rect(100 - b.left, 80 - b.top, 321, 231);
            assert_eq!(RectInRegion(region, &inner), 0);
            assert_eq!((b.right - 421, b.bottom - 311), (100 - b.left, 80 - b.top));
            DeleteObject(region);
            assert_eq!(
                SendMessageW(frame, WM_NCHITTEST, 0, 0),
                HTTRANSPARENT as isize
            );
            let window = open(
                instance,
                ptr::null_mut(),
                rect(0, 0, 640, 480),
                |frame, dim| {
                    frame.pixels_mut().fill(0xffee_eeee);
                    frame.pixels_mut()[90 * 640 + 120] = 0xffb0_749f;
                    dim.pixels_mut().fill(0xff7d_7d7d);
                    true
                },
            );
            assert!(!window.is_null());
            pointer(window, WM_MOUSEMOVE, 120, 90);
            UpdateWindow(window);
            {
                let state = state::<Overlay>(window).unwrap();
                let s = state.borrow();
                let picker = s.picker.as_ref().unwrap();
                assert_eq!(picker.hex(), "#B0749F");
                let b = picker.bounds;
                let row = scale(21, dpi(window));
                let cx = b.left + 1 + (size(b).cx - 2) / 2;
                let cy = b.top + 1 + (size(b).cy - 2 - 2 * row) / 2;
                let swatch_x = b.left + 1 + row / 2;
                let swatch_y = b.bottom - 1 - 2 * row + row / 2;
                assert_eq!(GetPixel(s.buffer.dc, cx, cy), 0x9f74b0);
                assert_eq!(GetPixel(s.buffer.dc, swatch_x, swatch_y), 0x9f74b0);
            }
            pointer(window, WM_LBUTTONDOWN, 120, 90);
            assert!(state::<Overlay>(window).unwrap().borrow().picker.is_none());
            pointer(window, WM_MOUSEMOVE, 440, 320);
            pointer(window, WM_LBUTTONUP, 440, 320);
            {
                let state = state::<Overlay>(window).unwrap();
                let s = state.borrow();
                assert_eq!(s.frame.stage, LOCKED);
                assert_eq!((size(s.selected()).cx, size(s.selected()).cy), (320, 230));
            }
            pointer(window, WM_MOUSEMOVE, 120, 90);
            UpdateWindow(window);
            assert_eq!(
                state::<Overlay>(window)
                    .unwrap()
                    .borrow()
                    .picker
                    .as_ref()
                    .unwrap()
                    .hex(),
                "#B0749F"
            );
            pointer(window, WM_MOUSEMOVE, 220, 150);
            assert_eq!(
                state::<Overlay>(window)
                    .unwrap()
                    .borrow()
                    .picker
                    .as_ref()
                    .unwrap()
                    .hex(),
                "#EEEEEE"
            );
            pointer(window, WM_MOUSEMOVE, 20, 10);
            assert!(state::<Overlay>(window).unwrap().borrow().picker.is_none());
            SendMessageW(window, WM_KEYDOWN, VK_LEFT as usize, 0);
            assert_eq!(
                state::<Overlay>(window).unwrap().borrow().selected().left,
                119
            );
            shortcuts::initialize("key_rect=R\nkey_annotate=A\nkey_erase=E");
            SendMessageW(window, WM_KEYDOWN, b'1' as usize, 0);
            assert_eq!(state::<Overlay>(window).unwrap().borrow().editor.tool, 0);
            SendMessageW(window, WM_KEYDOWN, b'R' as usize, 0);
            assert_eq!(state::<Overlay>(window).unwrap().borrow().editor.tool, 1);
            pointer(window, WM_LBUTTONDOWN, 150, 150);
            pointer(window, WM_MOUSEMOVE, 220, 215);
            pointer(window, WM_LBUTTONUP, 220, 215);
            assert_eq!(
                state::<Overlay>(window)
                    .unwrap()
                    .borrow()
                    .editor
                    .marks
                    .0
                    .len(),
                1
            );
            UpdateWindow(window);
            for completed in [false, true] {
                SendMessageW(window, WM_KEYDOWN, b'F' as usize, 0);
                assert_eq!(IsWindowVisible(window), 0);
                let preview = FindWindowW(w!("QingKuang.Pin.V2"), ptr::null());
                assert!(can_return(preview));
                if completed {
                    let id = crate::translation_job::mock_result(preview, 320, 230);
                    SendMessageW(preview, WM_APP + 4, id, 0);
                    SendMessageW(preview, WM_KEYDOWN, VK_TAB as usize, 0);
                }
                SendMessageW(preview, WM_KEYDOWN, VK_ESCAPE as usize, 0);
                assert_ne!(IsWindowVisible(window), 0);
                assert_eq!(IsWindow(preview), 0);
                let rc = state::<Overlay>(window).unwrap();
                let view = rc.borrow();
                assert_eq!(
                    (
                        view.selected().left,
                        view.editor.tool,
                        view.editor.marks.0.len()
                    ),
                    (119, 1, 1)
                );
            }
            pointer(window, WM_MBUTTONDOWN, 220, 220);
            assert_eq!(IsWindow(window), 0);
            let pin_hwnd = FindWindowW(w!("QingKuang.Pin.V2"), ptr::null());
            assert!(!pin_hwnd.is_null());
            let (base, mark_count, annotating, zoom) = pin::inspect(pin_hwnd);
            assert_eq!(
                (size(base).cx, size(base).cy, mark_count, annotating, zoom),
                (320, 230, 0, false, 1.)
            );
            SendMessageW(pin_hwnd, WM_KEYDOWN, VK_SPACE as usize, 0);
            assert!(!pin::inspect(pin_hwnd).2);
            SendMessageW(pin_hwnd, WM_KEYDOWN, b'A' as usize, 0);
            let bar = pin::test_bar(pin_hwnd);
            assert!(!bar.is_null() && IsWindowVisible(bar) != 0);
            pointer(pin_hwnd, WM_LBUTTONDOWN, 35, 40);
            pointer(pin_hwnd, WM_MOUSEMOVE, 135, 100);
            pointer(pin_hwnd, WM_LBUTTONUP, 135, 100);
            assert_eq!(pin::inspect(pin_hwnd).1, 1);
            SendMessageW(pin_hwnd, WM_KEYDOWN, VK_DELETE as usize, 0);
            assert_eq!(pin::inspect(pin_hwnd).1, 1);
            SendMessageW(pin_hwnd, WM_KEYDOWN, b'E' as usize, 0);
            shortcuts::initialize("");
            assert_eq!(pin::inspect(pin_hwnd).1, 0);
            SendMessageW(pin_hwnd, WM_KEYDOWN, b'6' as usize, 0);
            pointer(pin_hwnd, WM_LBUTTONDOWN, 45, 150);
            let edit = FindWindowExW(pin_hwnd, ptr::null_mut(), w!("EDIT"), ptr::null());
            assert!(!edit.is_null());
            SendMessageW(edit, WM_CHAR, '你' as usize, 0);
            SendMessageW(edit, WM_KEYDOWN, VK_RETURN as usize, 0);
            assert_eq!(IsWindow(edit), 0);
            assert_eq!(pin::inspect(pin_hwnd).1, 1);
            SendMessageW(pin_hwnd, WM_MOUSEWHEEL, 120 << 16, 0);
            assert!(pin::inspect(pin_hwnd).3 > 1.);
            SendMessageW(pin_hwnd, WM_MBUTTONDOWN, 0, 0);
            assert_eq!(pin::inspect(pin_hwnd).3, 1.);
            SendMessageW(pin_hwnd, WM_KEYDOWN, VK_ESCAPE as usize, 0);
            assert!(!pin::inspect(pin_hwnd).2);
            assert_eq!(IsWindowVisible(bar), 0);
            SendMessageW(pin_hwnd, WM_KEYDOWN, VK_ESCAPE as usize, 0);
            assert_eq!(IsWindow(pin_hwnd), 0);
            assert_eq!(IsWindow(bar), 0);
            assert_eq!(qk_pin_window_count(), 0);
            assert!(crate::recording::active());
            assert_ne!(IsWindowVisible(frame), 0);
            std::thread::sleep(std::time::Duration::from_millis(650));
            let stop = bar_cell(
                crate::recording::tools_rect(dpi(recorder)),
                8,
                9,
                dpi(recorder),
            );
            let stop_x = (stop.left + stop.right) / 2;
            pointer(recorder, WM_LBUTTONDOWN, 15, 15);
            pointer(recorder, WM_LBUTTONUP, 15, 15);
            pointer(recorder, WM_LBUTTONUP, stop_x, 15);
            assert_eq!(
                PeekMessageW(
                    &mut std::mem::zeroed(),
                    owner,
                    WM_COMMAND,
                    WM_COMMAND,
                    PM_NOREMOVE
                ),
                0
            );
            pointer(recorder, WM_LBUTTONDOWN, stop_x, 15);
            pointer(recorder, WM_LBUTTONUP, stop_x, 15);
            let mut msg = std::mem::zeroed();
            assert_ne!(
                PeekMessageW(&mut msg, owner, WM_COMMAND, WM_COMMAND, PM_REMOVE),
                0
            );
            assert_eq!(msg.wParam, crate::recording::STOP);
            assert!(crate::recording::handle(owner, msg.message, msg.wParam));
            assert_eq!(IsWindowVisible(frame), 0);
            for _ in 0..100 {
                if !crate::recording::active() {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(30));
                crate::recording::handle(owner, WM_TIMER, crate::recording::TIMER);
            }
            assert_eq!(IsWindow(frame), 0);
            crate::recording::check_saved(false);
            assert!(!crate::recording::active());
            assert_eq!(IsWindow(recorder), 0);
            // Reverse drag, no intervening move. A negative virtual origin
            // must be added once, with no extra logical/physical conversion.
            shortcuts::initialize("key_stop_record=none");
            let second = open(instance, owner, rect(-80, -60, 640, 480), |frame, dim| {
                frame.pixels_mut().fill(0xff343434);
                dim.pixels_mut().fill(0xff121212);
                true
            });
            pointer(second, WM_LBUTTONDOWN, 501, 371);
            pointer(second, WM_LBUTTONUP, 180, 140);
            SendMessageW(second, WM_KEYDOWN, b'V' as usize, 0);
            assert_ne!(IsWindow(second), 0);
            assert!(crate::recording::active());
            std::thread::sleep(std::time::Duration::from_millis(650));
            crate::recording::cancel_next_save();
            assert!(crate::recording::handle(
                owner,
                WM_HOTKEY,
                crate::recording::STOP
            ));
            crate::recording::shutdown(owner);
            crate::recording::check_saved(true);
            shortcuts::initialize("");
            DestroyWindow(owner);
            shutdown();
            GdiplusShutdown(gdi);
            assert_ne!(SetThreadDesktop(previous), 0);
            CloseDesktop(desktop);
        }
    }
}
