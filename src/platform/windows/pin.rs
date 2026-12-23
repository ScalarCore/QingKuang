use super::shortcuts::{self, Action};
use super::{editor::*, window::*};
use crate::{
    annotations::{cell_color, qk_pin_image_point, MarkPressAction},
    capture_host::*,
    export::{self, Destination},
    ffi::Wide,
    pin_paint::*,
    scroll_window::{scale, Bitmap},
    selection_paint::{qk_double_click, PointerClick},
    toolbar::{qk_pin_bars, qk_toolbar_hit},
    translation_job::*,
};
use std::{cell::RefCell, ffi::c_void, ptr, rc::Rc, slice};
use windows_sys::Win32::{
    Foundation::{HINSTANCE, HWND, LPARAM, POINT, RECT, SIZE, WPARAM},
    Graphics::Gdi::*,
    UI::{Controls::WM_MOUSELEAVE, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};

const ZOOM_HIDE: usize = 1;
const CARET: usize = 2;
const ZOOM_QUALITY: usize = 3;
const BADGE_HIDE: usize = 4;
const TRANSLATION: u32 = WM_APP + 4;
const ACTIONS: [u32; 11] = [1, 2, 3, 4, 5, 6, 0, 7, 8, 12, 16];

struct Pin {
    instance: HINSTANCE,
    hwnd: HWND,
    bar: HWND,
    image: Bitmap,
    scaled: Bitmap,
    scaled_hq: bool,
    sealed: Bitmap,
    paint: Bitmap,
    bar_bitmap: Bitmap,
    bar_bounds: RECT,
    editor: Editor,
    bounds: RECT,
    zoom: f64,
    opacity: u8,
    focused: bool,
    zoom_badge: bool,
    annotating: bool,
    edit_to_copy: bool,
    move_offset: Option<POINT>,
    click: PointerClick,
    alternative: Option<Bitmap>,
    original: bool,
    translation: Vec<u16>,
    badge: Vec<u16>,
}
impl Pin {
    fn new(
        instance: HINSTANCE,
        image: Bitmap,
        bounds: RECT,
        zoom: f64,
        edit_to_copy: bool,
    ) -> Self {
        let mut editor = Editor::default();
        if edit_to_copy {
            editor.tool = 1;
        }
        Self {
            instance,
            hwnd: ptr::null_mut(),
            bar: ptr::null_mut(),
            image,
            scaled: Bitmap::default(),
            scaled_hq: false,
            sealed: Bitmap::default(),
            paint: Bitmap::default(),
            bar_bitmap: Bitmap::default(),
            bar_bounds: EMPTY,
            editor,
            bounds,
            zoom,
            opacity: 255,
            focused: true,
            zoom_badge: false,
            annotating: edit_to_copy,
            edit_to_copy,
            move_offset: None,
            click: PointerClick::default(),
            alternative: None,
            original: false,
            translation: Vec::new(),
            badge: Vec::new(),
        }
    }
    fn limits(&self) -> RECT {
        rect(0, 0, self.image.w, self.image.h)
    }
    fn image_point(&self, p: POINT) -> POINT {
        qk_pin_image_point(p, self.zoom, self.image.w, self.image.h)
    }
    fn tolerance(&self) -> i32 {
        (7. / self.zoom.max(0.25)).round().max(5.) as i32
    }
    fn set_badge(&mut self, text: &str, ms: u32) {
        self.badge = text.encode_utf16().collect();
        unsafe {
            KillTimer(self.hwnd, BADGE_HIDE);
            if ms != 0 {
                SetTimer(self.hwnd, BADGE_HIDE, ms, None);
            }
        }
        self.present(true);
    }
    fn clear_scale(&mut self) {
        self.scaled = Bitmap::default();
        self.scaled_hq = false;
    }
    fn present(&mut self, hq: bool) {
        let SIZE { cx: w, cy: h } = size(self.bounds);
        if self.hwnd.is_null() || !self.paint.make(w, h) {
            return;
        }
        unsafe {
            let private = self.editor.marks.has_redaction();
            if private {
                // Bicubic filtering can mix neighbours over a mask edge. Mask at native
                // resolution first, and never consult the unredacted scale cache here.
                let bounds = self.limits();
                let ok = self.editor.crop_into(&self.image, bounds, &mut self.sealed)
                    && if self.zoom == 1. {
                        BitBlt(self.paint.dc, 0, 0, w, h, self.sealed.dc, 0, 0, SRCCOPY) != 0
                    } else {
                        // The resampler can blend boundary pixels with its destination.
                        // It must never blend with a cached, previously unmasked frame.
                        GdiFlush();
                        self.paint.pixels_mut().fill(0xff000000);
                        qk_pin_scale(
                            self.paint.dc,
                            self.sealed.pixels,
                            self.sealed.w,
                            self.sealed.h,
                            w,
                            h,
                            hq,
                        )
                    };
                if !ok {
                    GdiFlush();
                    self.paint.pixels_mut().fill(0xff000000);
                }
            } else {
                let source = if self.zoom == 1. {
                    self.image.dc
                } else {
                    let matches = self.scaled.w == w && self.scaled.h == h;
                    if (!matches || (hq && !self.scaled_hq)) && self.scaled.make(w, h) {
                        self.scaled_hq = qk_pin_scale(
                            self.scaled.dc,
                            self.image.pixels,
                            self.image.w,
                            self.image.h,
                            w,
                            h,
                            hq,
                        ) && hq;
                    }
                    self.scaled.dc
                };
                if source.is_null() || BitBlt(self.paint.dc, 0, 0, w, h, source, 0, 0, SRCCOPY) == 0
                {
                    return;
                }
                self.editor.paint_marks(
                    self.paint.dc,
                    &self.image,
                    None,
                    ptr::null_mut(),
                    self.zoom as f32,
                );
            }
            let dpi = dpi(self.hwnd);
            if self.annotating && !self.editor.text.active() && !self.editor.drawing {
                self.editor.paint_handles(self.paint.dc, self.zoom, dpi);
            }
            if self.editor.text.active() {
                self.editor.paint_text(self.paint.dc, self.zoom, dpi);
            }
            qk_pin_chrome(
                self.paint.dc,
                w,
                h,
                self.focused,
                Wide::borrowed(&self.badge),
                self.zoom,
                self.zoom_badge,
                dpi,
            );
            qk_present_layer(
                self.hwnd,
                self.paint.dc,
                self.paint.pixels,
                size(self.bounds),
                origin(self.bounds),
                if private { 255 } else { self.opacity },
            );
        }
    }
    fn present_bar(&mut self) {
        let s = size(self.bar_bounds);
        if self.bar.is_null() || !self.annotating || !self.bar_bitmap.make(s.cx, s.cy) {
            return;
        }
        self.bar_bitmap.pixels_mut().fill(0);
        let buttons = ACTIONS.map(button);
        self.editor.paint_bars(
            &buffer_target(&self.bar_bitmap),
            &buttons,
            dpi(self.hwnd),
            true,
            true,
            true,
        );
        unsafe {
            qk_present_layer(
                self.bar,
                self.bar_bitmap.dc,
                ptr::null_mut(),
                s,
                origin(self.bar_bounds),
                255,
            );
        }
    }
    fn layout_bar(&mut self) {
        if self.bar.is_null() {
            return;
        }
        if !self.annotating {
            unsafe {
                ShowWindow(self.bar, SW_HIDE);
            }
            return;
        }
        let mid = point(
            (self.bounds.left + self.bounds.right) / 2,
            (self.bounds.top + self.bounds.bottom) / 2,
        );
        let layout = qk_pin_bars(
            self.bounds,
            monitor(mid, true).unwrap_or(EMPTY),
            dpi(self.hwnd),
            10,
            1,
            self.editor.tool,
        );
        self.editor.main = layout.bars.main;
        self.editor.sub = layout.bars.sub;
        self.bar_bounds = layout.window;
        self.present_bar();
        unsafe {
            SetWindowPos(
                self.bar,
                HWND_TOPMOST,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
        }
    }
    fn begin_text(&mut self, pos: POINT, value: Vec<u16>, caret: i32, custom: f32) {
        self.editor.commit_text(self.hwnd, self.image.dc, true);
        self.editor.selected = -1;
        unsafe {
            self.editor.text.begin(
                self.instance,
                self.hwnd,
                pos,
                self.zoom,
                value,
                caret,
                custom,
                CARET,
            );
        }
        self.present(true);
        self.layout_bar();
    }
    fn commit_text(&mut self, save: bool) {
        if self.editor.text.active() {
            self.editor.commit_text(self.hwnd, self.image.dc, save);
            self.present(true);
            self.present_bar();
        }
    }
    fn action(&mut self, action: u32) {
        self.commit_text(true);
        match action {
            1..=6 => self.editor.toggle(action as i32),
            7 => {
                self.editor.undo();
                self.present(true);
            }
            8 => {
                if let Some(image) = self.editor.crop(&self.image, self.limits()) {
                    if !unsafe {
                        export::qk_pin_save(
                            self.hwnd,
                            self.bar,
                            self.annotating,
                            image.pixels,
                            image.w,
                            image.h,
                        )
                    } {
                        return;
                    }
                }
            }
            11 | 12 => {
                self.copy();
            }
            16 if self.edit_to_copy => {
                if self.copy() {
                    unsafe {
                        PostMessageW(self.hwnd, WM_CLOSE, 0, 0);
                    }
                } else {
                    beep();
                }
                return;
            }
            16 => {
                self.annotating = false;
                self.editor.tool = 0;
                self.editor.selected = -1;
                self.present(true);
            }
            _ => {}
        }
        self.layout_bar();
    }
    fn copy(&self) -> bool {
        self.editor
            .crop(&self.image, self.limits())
            .is_some_and(|im| unsafe { export::qk_copy_bitmap(self.hwnd, im.pixels, im.w, im.h) })
    }
    fn toggle(&mut self) {
        self.editor.reset_cover_mode();
        self.annotating = !self.annotating;
        self.editor.tool = i32::from(self.annotating);
        if !self.annotating {
            self.editor.selected = -1;
        }
        self.present(true);
        self.layout_bar();
    }
    fn sample_painted_image(&self, pt: POINT) -> Option<u32> {
        let SIZE { cx: w, cy: h } = size(self.bounds);
        if !inside(rect(0, 0, w, h), pt) {
            return None;
        }
        let flattened = self.editor.crop(&self.image, self.limits())?;
        if w == flattened.w && h == flattened.h {
            return Some(flattened.pixels()[pt.y as usize * w as usize + pt.x as usize]);
        }
        let mut scaled = Bitmap::default();
        if !scaled.make(w, h) {
            return None;
        }
        scaled.pixels_mut().fill(0xff000000);
        unsafe {
            if !qk_pin_scale(
                scaled.dc,
                flattened.pixels,
                flattened.w,
                flattened.h,
                w,
                h,
                true,
            ) {
                return None;
            }
        }
        Some(scaled.pixels()[pt.y as usize * w as usize + pt.x as usize])
    }
    fn latch_cover_tile(&mut self, pt: POINT) {
        if self.editor.needs_tile_color() {
            let sample = self.sample_block(pt);
            self.editor.sample_tile_color(sample);
        }
    }
    // Read the unscaled image so the block matches the mosaic grid at any zoom.
    fn sample_block(&self, pt: POINT) -> Option<u32> {
        self.sample_painted_image(pt)?;
        let image = self.editor.crop(&self.image, self.limits())?;
        cell_color(image.pixels(), image.w, image.h, self.image_point(pt))
    }
    fn press(&mut self, pt: POINT) {
        self.latch_cover_tile(pt);
        let dpi = dpi(self.hwnd);
        if self.editor.text.active() {
            if inside(self.editor.text.delete, pt) {
                self.commit_text(false);
                return;
            }
            if self.editor.text.start_gesture(pt, dpi) {
                grab(self.hwnd);
                return;
            }
            self.commit_text(true);
            if !self.annotating || self.editor.find(self.image_point(pt), self.tolerance()) < 0 {
                return;
            }
        }
        if self.annotating {
            let ip = self.image_point(pt);
            let selected = self.editor.selected;
            let result = self
                .editor
                .press(pt, ip, true, self.zoom, self.tolerance(), dpi);
            match result.action {
                MarkPressAction::MoveHandle => {
                    grab(self.hwnd);
                    return;
                }
                MarkPressAction::EditMark | MarkPressAction::StartDrawing => {
                    grab(self.hwnd);
                    self.present(true);
                    self.present_bar();
                    return;
                }
                MarkPressAction::StartText => {
                    self.begin_text(
                        point(ip.x, (ip.y - font_size() / 2).max(0)),
                        Vec::new(),
                        -1,
                        0.,
                    );
                    return;
                }
                MarkPressAction::None => {
                    if selected >= 0 {
                        self.present(true);
                    }
                }
            }
        }
        let p = cursor(ptr::null_mut());
        if unsafe { qk_double_click(&mut self.click, p) } {
            unsafe {
                DestroyWindow(self.hwnd);
            }
            return;
        }
        let mut r = self.bounds;
        unsafe {
            GetWindowRect(self.hwnd, &mut r);
        }
        self.move_offset = Some(point(p.x - r.left, p.y - r.top));
        grab(self.hwnd);
    }
    fn motion(&mut self, pt: POINT) {
        let ip = self.image_point(pt);
        if self.editor.text.moving() {
            let bounds = rect(0, 0, self.image.w - 16, self.image.h - 16);
            if self.editor.text.move_gesture(pt, self.zoom, bounds, bounds) {
                self.present(true);
            }
        } else if self.editor.editing() {
            if self.editor.move_mark(ip, self.limits(), 3) {
                self.present(true);
            }
        } else if let Some(offset) = self.move_offset {
            let p = cursor(ptr::null_mut());
            let dims = size(self.bounds);
            self.bounds = rect(p.x - offset.x, p.y - offset.y, dims.cx, dims.cy);
            unsafe {
                SetWindowPos(
                    self.hwnd,
                    HWND_TOPMOST,
                    self.bounds.left,
                    self.bounds.top,
                    0,
                    0,
                    SWP_NOSIZE | SWP_NOACTIVATE,
                );
            }
            self.layout_bar();
        } else if self.editor.drawing {
            self.editor.drag(ip, None, false);
            self.present(true);
        }
    }
    fn release(&mut self, pt: POINT) {
        let ip = self.image_point(pt);
        if self.editor.text.moving() {
            let click = self.editor.text.end_gesture();
            release(self.hwnd);
            if click {
                self.editor.text.click_caret(self.image.dc, ip);
            }
            self.present(true);
            unsafe {
                SetFocus(self.editor.text.hwnd);
            }
        } else if self.editor.editing() {
            let moved = self.editor.end_mark();
            release(self.hwnd);
            if !moved {
                if let Some((mark, caret)) = self.editor.take_text(self.image.dc, ip) {
                    self.begin_text(mark.text_pos, mark.text, caret, mark.font_px);
                    return;
                }
            }
            self.present(true);
        } else if self.move_offset.take().is_some() {
            release(self.hwnd);
        } else if self.editor.drawing {
            // WM_MOUSEMOVE may be coalesced; include the actual button-up pixel.
            self.editor.drag(ip, None, false);
            self.editor.finish_draw();
            release(self.hwnd);
            self.present(true);
            self.present_bar();
        }
    }
    fn reset_zoom(&mut self) {
        if self.editor.drawing || self.move_offset.is_some() {
            return;
        }
        self.zoom = 1.;
        self.opacity = 255;
        self.bounds = rect(
            self.bounds.left,
            self.bounds.top,
            self.image.w,
            self.image.h,
        );
        self.clear_scale();
        self.zoom_badge = true;
        unsafe {
            KillTimer(self.hwnd, ZOOM_QUALITY);
            SetTimer(self.hwnd, ZOOM_HIDE, 650, None);
        }
        self.present(true);
        self.layout_bar();
    }
    fn wheel(&mut self, delta: i32, p: POINT) {
        if self.editor.drawing || self.move_offset.is_some() {
            return;
        }
        if down(VK_CONTROL) {
            if self.editor.marks.has_redaction() {
                return;
            }
            self.opacity = unsafe { qk_pin_opacity(self.hwnd, self.opacity, delta) };
            return;
        }
        let zoom = qk_pin_zoom(
            self.zoom,
            self.bounds,
            SIZE {
                cx: self.image.w,
                cy: self.image.h,
            },
            p,
            delta,
        );
        if !zoom.changed {
            return;
        }
        self.zoom = zoom.zoom;
        self.bounds = zoom.rectangle;
        self.zoom_badge = true;
        if self.zoom == 1. {
            self.clear_scale();
        }
        unsafe {
            SetTimer(self.hwnd, ZOOM_HIDE, 650, None);
            if self.zoom == 1. {
                KillTimer(self.hwnd, ZOOM_QUALITY);
            } else {
                SetTimer(self.hwnd, ZOOM_QUALITY, 120, None);
            }
        }
        self.present(self.zoom == 1.);
        self.layout_bar();
    }
    unsafe fn key(&mut self, w: WPARAM) {
        if self.editor.text.active() {
            if is_key(w, VK_ESCAPE) {
                self.commit_text(false);
            }
            return;
        }
        let action = shortcuts::resolve(w, shortcuts::PIN);
        if !self.annotating
            && can_return(self.hwnd)
            && (is_key(w, VK_ESCAPE) || action == Some(Action::Command(10)))
        {
            finish_preview(self.hwnd, true);
            DestroyWindow(self.hwnd);
            return;
        }
        if action == Some(Action::Command(10)) {
            if self.edit_to_copy {
                PostMessageW(self.hwnd, WM_CLOSE, 0, 0);
            } else if self.annotating {
                self.action(16);
            } else {
                DestroyWindow(self.hwnd);
            }
            return;
        }
        if action == Some(Action::Annotate) {
            self.toggle();
            return;
        }
        if action == Some(Action::Toggle) {
            if let Some(alt) = &mut self.alternative {
                std::mem::swap(&mut self.image, alt);
                self.clear_scale();
                self.original = !self.original;
                let description = if self.original {
                    crate::settings::tr("原文", "Original")
                } else {
                    crate::settings::tr("译文", "Translation")
                };
                self.set_badge(&shortcuts::toggle_hint(description), 1500);
                return;
            }
        }
        if action == Some(Action::CopyText) && self.alternative.is_some() {
            if self.editor.marks.has_redaction() {
                self.set_badge(
                    crate::settings::tr(
                        "已遮盖，不复制原译文",
                        "Redacted: translated text not copied",
                    ),
                    1500,
                );
                return;
            }
            let ok = export::copy_text(self.hwnd, &self.translation);
            self.set_badge(
                if ok {
                    crate::settings::tr("已复制译文文字", "Translation copied")
                } else {
                    crate::settings::tr("复制失败", "Copy failed")
                },
                1500,
            );
            return;
        }
        match action {
            Some(Action::Command(11)) => self.action(12),
            Some(Action::Command(1..=6)) if !self.annotating => {}
            Some(Action::Command(cmd)) => self.action(cmd),
            Some(Action::Erase | Action::Backspace) if self.annotating && self.editor.erase() => {
                self.present(true);
                self.present_bar();
            }
            _ => {}
        }
    }
    unsafe fn show_translation(&mut self, id: usize) {
        struct Output {
            bitmap: Option<Bitmap>,
            text: Vec<u16>,
            note: Vec<u16>,
            allocation_failed: bool,
        }
        extern "C" fn receive(
            raw: *mut c_void,
            pixels: *const u32,
            w: i32,
            h: i32,
            text: Wide,
            note: Wide,
        ) {
            unsafe {
                let out = &mut *raw.cast::<Output>();
                out.note = note.read().to_vec();
                out.text = text.read().to_vec();
                if !pixels.is_null() {
                    let mut bitmap = Bitmap::default();
                    if bitmap.make(w, h) {
                        bitmap.pixels_mut().copy_from_slice(slice::from_raw_parts(
                            pixels,
                            w as usize * h as usize,
                        ));
                        out.bitmap = Some(bitmap);
                    } else {
                        out.allocation_failed = true;
                    }
                }
            }
        }
        let mut output = Output {
            bitmap: None,
            text: Vec::new(),
            note: Vec::new(),
            allocation_failed: false,
        };
        if !qk_take_pin_translation(self.hwnd, id, ptr::from_mut(&mut output).cast(), receive) {
            return;
        }
        if let Some(bitmap) = output
            .bitmap
            .filter(|b| b.w == self.image.w && b.h == self.image.h)
        {
            self.alternative = Some(std::mem::replace(&mut self.image, bitmap));
            self.original = false;
            self.clear_scale();
            self.translation = output.text;
            self.set_badge(&String::from_utf16_lossy(&output.note), 1500);
        } else {
            let note = if output.allocation_failed {
                crate::settings::tr("内存不足", "Out of memory").into()
            } else if output.note.is_empty() {
                crate::settings::tr("翻译失败", "Translation failed").into()
            } else {
                String::from_utf16_lossy(&output.note)
            };
            self.set_badge(&note, 8000);
        }
    }
}

unsafe extern "system" fn pin_proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> isize {
    if msg == WM_NCCREATE {
        attach::<Pin>(hwnd, l);
        return 1;
    }
    if msg == WM_NCDESTROY {
        qk_drop_pin_translation(hwnd);
        finish_preview(hwnd, false);
        qk_forget_capture_window(1, hwnd);
        detach::<Pin>(hwnd);
        return 0;
    }
    if msg == WM_PAINT {
        validate_paint(hwnd);
        return 0;
    }
    if msg == WM_ERASEBKGND {
        return 1;
    }
    let Some(rc) = state::<Pin>(hwnd) else {
        return DefWindowProcW(hwnd, msg, w, l);
    };
    let Ok(mut s) = rc.try_borrow_mut() else {
        return DefWindowProcW(hwnd, msg, w, l);
    };
    let pt = lp_point(l);
    match msg {
        WM_ACTIVATE => {
            s.focused = w as u16 != WA_INACTIVE as u16;
            s.present(true);
        }
        TRANSLATION => s.show_translation(w),
        WM_TIMER => match w {
            BADGE_HIDE => s.set_badge("", 0),
            ZOOM_HIDE => {
                KillTimer(hwnd, ZOOM_HIDE);
                s.zoom_badge = false;
                s.present(true);
            }
            ZOOM_QUALITY => {
                KillTimer(hwnd, ZOOM_QUALITY);
                s.present(true);
            }
            CARET if s.editor.text.active() => {
                s.editor.text.caret = !s.editor.text.caret;
                s.present(true);
            }
            _ => {}
        },
        WM_SETCURSOR if l as u16 == HTCLIENT as u16 => {
            let p = cursor(hwnd);
            let dpi = dpi(hwnd);
            let text = &s.editor.text;
            let corner = if text.active() && text.has_content() {
                crate::text_paint::qk_text_corner(text.frame, p, scale(8, dpi))
            } else {
                -1
            };
            let icon = if !s.annotating {
                IDC_SIZEALL
            } else if text.active() && inside(text.delete, p) {
                IDC_HAND
            } else if corner >= 0 {
                if corner == 3 {
                    IDC_SIZENESW
                } else {
                    IDC_SIZENWSE
                }
            } else if text.active() && inside(text.frame, p) {
                IDC_SIZEALL
            } else if let Some((tool, handle)) = s
                .editor
                .handle(p, s.zoom, scale(9, dpi))
                .filter(|_| !text.active())
            {
                handle_cursor(tool, handle)
            } else if !text.active() && s.editor.find(s.image_point(p), s.tolerance()) >= 0 {
                IDC_SIZEALL
            } else if s.editor.tool == TEXT {
                IDC_IBEAM
            } else if s.editor.tool != 0 {
                IDC_CROSS
            } else {
                IDC_SIZEALL
            };
            SetCursor(LoadCursorW(ptr::null_mut(), icon));
            return 1;
        }
        WM_LBUTTONDOWN => s.press(pt),
        WM_MOUSEMOVE => s.motion(pt),
        WM_LBUTTONUP => s.release(pt),
        WM_MBUTTONDOWN => s.reset_zoom(),
        WM_MOUSEWHEEL => s.wheel(wheel(w), pt),
        WM_RBUTTONUP => {
            if !s.editor.drawing {
                s.commit_text(true);
                match qk_pin_menu(hwnd, s.annotating) {
                    106 => {
                        finish_preview(hwnd, true);
                        DestroyWindow(hwnd);
                    }
                    101 => s.toggle(),
                    102 => s.action(12),
                    105 => s.action(8),
                    103 => s.reset_zoom(),
                    104 => {
                        DestroyWindow(hwnd);
                    }
                    _ => {}
                }
            }
        }
        WM_KEYDOWN => s.key(w),
        WM_SYSKEYDOWN
            if down(VK_MENU) && !matches!(w as u16, VK_F4 | VK_SPACE | VK_TAB | VK_ESCAPE) =>
        {
            s.key(w)
        }
        WM_CAPTURECHANGED => {
            s.move_offset = None;
            s.editor.cancel_gestures();
        }
        TEXT_SYNC => {
            s.editor.text.sync(hwnd);
            s.present(true);
        }
        TEXT_COMMIT => s.commit_text(w != 0),
        TEXT_IME => {
            let update = &*(l as *const Composition);
            s.editor.text.composition(update);
            if update.repaint {
                s.present(true);
            }
        }
        _ => return DefWindowProcW(hwnd, msg, w, l),
    }
    0
}

unsafe extern "system" fn bar_proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> isize {
    if msg == WM_NCCREATE {
        attach::<Pin>(hwnd, l);
        return 1;
    }
    if msg == WM_NCDESTROY {
        detach::<Pin>(hwnd);
        return 0;
    }
    if msg == WM_PAINT {
        validate_paint(hwnd);
        return 0;
    }
    if msg == WM_ERASEBKGND {
        return 1;
    }
    let Some(rc) = state::<Pin>(hwnd) else {
        return DefWindowProcW(hwnd, msg, w, l);
    };
    let Ok(mut s) = rc.try_borrow_mut() else {
        return DefWindowProcW(hwnd, msg, w, l);
    };
    let pt = lp_point(l);
    let dpi = dpi(hwnd);
    match msg {
        WM_MOUSEMOVE => {
            let main = bar_hit(s.editor.main, pt, ACTIONS.len(), dpi);
            let sub = qk_toolbar_hit(s.editor.sub, pt, s.editor.tool, dpi);
            if (main, sub) != (s.editor.hover_main, s.editor.hover_sub) {
                s.editor.hover_main = main;
                s.editor.hover_sub = sub;
                s.present_bar();
            }
            let mut event = TRACKMOUSEEVENT {
                cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: hwnd,
                dwHoverTime: 0,
            };
            TrackMouseEvent(&mut event);
        }
        WM_MOUSELEAVE => {
            s.editor.hover_main = -1;
            s.editor.hover_sub = -1;
            s.present_bar();
        }
        WM_LBUTTONDOWN => {
            let main = bar_hit(s.editor.main, pt, ACTIONS.len(), dpi);
            if let Some(&action) = ACTIONS.get(main as usize) {
                s.action(action);
            } else {
                let hit = qk_toolbar_hit(s.editor.sub, pt, s.editor.tool, dpi);
                if hit >= 0 {
                    let dc = s.image.dc;
                    s.editor.sub_change(hit, dc);
                    s.present(true);
                    s.present_bar();
                    if s.editor.text.active() {
                        SetFocus(s.editor.text.hwnd);
                    }
                }
            }
        }
        WM_SETCURSOR => {
            SetCursor(LoadCursorW(ptr::null_mut(), IDC_HAND));
            return 1;
        }
        _ => return DefWindowProcW(hwnd, msg, w, l),
    }
    0
}

pub(crate) fn register(instance: HINSTANCE) -> bool {
    unsafe {
        qk_register_capture_window(instance, 1, Some(pin_proc))
            && qk_register_capture_window(instance, 2, Some(bar_proc))
    }
}

pub(crate) fn create(instance: HINSTANCE, image: Bitmap, at: POINT, edit_to_copy: bool) -> HWND {
    if image.pixels.is_null() {
        return ptr::null_mut();
    }
    let (bounds, zoom) = if edit_to_copy {
        let fit = qk_fit_pin_to_work(
            at,
            SIZE {
                cx: image.w,
                cy: image.h,
            },
        );
        if !fit.ok {
            return ptr::null_mut();
        }
        (fit.bounds, fit.zoom)
    } else {
        (rect(at.x, at.y, image.w, image.h), 1.)
    };
    let rc = Rc::new(RefCell::new(Pin::new(
        instance,
        image,
        bounds,
        zoom,
        edit_to_copy,
    )));
    unsafe {
        let data = Rc::as_ptr(&rc) as *mut c_void;
        let hwnd = qk_create_capture_window(instance, 1, bounds, ptr::null_mut(), data);
        if hwnd.is_null() {
            return hwnd;
        }
        let bar = qk_create_capture_window(instance, 2, rect(0, 0, 10, 10), hwnd, data);
        {
            let mut s = rc.borrow_mut();
            s.hwnd = hwnd;
            s.bar = bar;
            s.present(true);
        }
        ShowWindow(hwnd, SW_SHOW);
        SetForegroundWindow(hwnd);
        if let Ok(mut s) = rc.try_borrow_mut() {
            s.layout_bar();
        }
        hwnd
    }
}

pub(crate) fn from_clipboard(instance: HINSTANCE, owner: HWND) {
    extern "C" fn allocate(raw: *mut c_void, w: i32, h: i32) -> Destination {
        let bitmap = unsafe { &mut *raw.cast::<Bitmap>() };
        if bitmap.make(w, h) {
            Destination {
                dc: bitmap.dc,
                pixels: bitmap.pixels,
            }
        } else {
            Destination {
                dc: ptr::null_mut(),
                pixels: ptr::null_mut(),
            }
        }
    }
    let mut bitmap = Bitmap::default();
    if export::qk_load_bitmap(owner, ptr::from_mut(&mut bitmap).cast(), allocate) {
        let at = unsafe {
            qk_pin_clipboard_origin(SIZE {
                cx: bitmap.w,
                cy: bitmap.h,
            })
        };
        create(instance, bitmap, at, false);
    }
}

pub(crate) fn translate(
    instance: HINSTANCE,
    owner: HWND,
    bitmap: Bitmap,
    at: POINT,
    editor: HWND,
) -> bool {
    #[cfg(test)]
    let _ = owner;
    #[cfg(not(test))]
    if unsafe { qk_translation_needs_key(instance, owner) } {
        let settings = super::settings_host::active_window();
        if settings.is_null() {
            return false;
        }
        unsafe {
            suspend_editor(editor, settings);
        }
        return true;
    }
    let hwnd = create(instance, bitmap, at, false);
    if hwnd.is_null() {
        return false;
    }
    if let Some(rc) = unsafe { state::<Pin>(hwnd) } {
        unsafe {
            suspend_editor(editor, hwnd);
        }
        let mut s = rc.borrow_mut();
        s.set_badge(
            crate::settings::tr("翻译中 · Esc 返回编辑", "Translating · Esc to edit"),
            0,
        );
        #[cfg(not(test))]
        if !unsafe { qk_translate_pin(hwnd, s.image.pixels, s.image.w, s.image.h) } {
            s.set_badge(crate::settings::tr("翻译失败", "Translation failed"), 4000);
        }
        true
    } else {
        false
    }
}

#[cfg(test)]
pub(super) fn inspect(hwnd: HWND) -> (RECT, usize, bool, f64) {
    let pin = unsafe { state::<Pin>(hwnd) }.expect("pin");
    let s = pin.borrow();
    (s.bounds, s.editor.marks.0.len(), s.annotating, s.zoom)
}

#[cfg(test)]
pub(super) fn test_bar(hwnd: HWND) -> HWND {
    unsafe { state::<Pin>(hwnd) }.expect("pin").borrow().bar
}

#[cfg(test)]
pub(super) fn test_base_pixels(hwnd: HWND) -> Vec<u32> {
    let pin = unsafe { state::<Pin>(hwnd) }.unwrap();
    let p = pin.borrow();
    p.image.pixels().to_vec()
}

#[cfg(test)]
pub(super) fn test_redaction_at_zoom(hwnd: HWND) -> Vec<u32> {
    let pin = unsafe { state::<Pin>(hwnd) }.unwrap();
    let mut p = pin.borrow_mut();
    assert!(p.editor.marks.has_redaction());
    assert_eq!(p.editor.swatch(), 3, "pin bottom palette applied");
    p.annotating = false;
    p.focused = false;
    p.zoom_badge = false;
    p.zoom = 0.73;
    p.bounds = rect(
        20,
        20,
        (p.image.w as f64 * p.zoom).round() as i32,
        (p.image.h as f64 * p.zoom).round() as i32,
    );
    p.present(true);
    p.paint.pixels().to_vec()
}

#[cfg(test)]
pub(super) fn test_swatch_bar(hwnd: HWND) -> (HWND, RECT) {
    let pin = unsafe { state::<Pin>(hwnd) }.unwrap();
    let p = pin.borrow();
    (p.bar, p.editor.sub)
}
