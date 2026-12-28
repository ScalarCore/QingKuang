use crate::stitch::{Feed, Stitch, MAX_PIXELS};
use crate::{
    export::{qk_copy_bitmap, qk_save_bitmap},
    toolbar::{qk_main_toolbar, Button, Target},
};
use std::{
    cell::RefCell,
    ffi::c_void,
    mem::{size_of, zeroed},
    ptr, slice,
};
use windows_sys::{
    core::w,
    Win32::{
        Foundation::{
            GetLastError, ERROR_CLASS_ALREADY_EXISTS, HINSTANCE, HWND, LPARAM, POINT, RECT, SIZE,
            WPARAM,
        },
        Graphics::Gdi::*,
        System::{
            Diagnostics::Debug::MessageBeep, SystemInformation::GetTickCount64,
            Threading::GetCurrentProcessId,
        },
        UI::{
            Controls::WM_MOUSELEAVE, HiDpi::GetDpiForWindow, Input::KeyboardAndMouse::*,
            WindowsAndMessaging::*,
        },
    },
};

const LABEL: *const u16 = w!("QingKuang.Scroll.V2");
const SAMPLE: usize = 1;
const ESCAPE: i32 = 1;

#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct Hooks {
    pub(crate) bar: Option<extern "C" fn(*mut u32, i32, i32, RECT, i32, u32)>,
    pub(crate) export: Option<extern "C" fn(HWND, i32, *const Stitch, i32, i32, POINT) -> bool>,
    pub(crate) pin: Option<extern "C" fn(*const u32, i32, i32, POINT) -> bool>,
}

#[derive(Default)]
pub(crate) struct Bitmap {
    pub dc: HDC,
    bitmap: HBITMAP,
    selected: HGDIOBJ,
    pub pixels: *mut u32,
    pub w: i32,
    pub h: i32,
}

impl Bitmap {
    pub(crate) fn handle(&self) -> HBITMAP {
        self.bitmap
    }

    pub(crate) fn make(&mut self, w: i32, h: i32) -> bool {
        if w <= 0 || h <= 0 {
            return false;
        }
        if self.w == w && self.h == h {
            return true;
        }
        unsafe {
            let mut next = Self {
                dc: CreateCompatibleDC(ptr::null_mut()),
                ..Self::default()
            };
            if next.dc.is_null() {
                return false;
            }
            let mut info: BITMAPINFO = zeroed();
            info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
            info.bmiHeader.biWidth = w;
            info.bmiHeader.biHeight = -h;
            info.bmiHeader.biPlanes = 1;
            info.bmiHeader.biBitCount = 32;
            let mut address = ptr::null_mut();
            next.bitmap = CreateDIBSection(
                next.dc,
                &info,
                DIB_RGB_COLORS,
                &mut address,
                ptr::null_mut(),
                0,
            );
            if next.bitmap.is_null() || address.is_null() {
                return false;
            }
            let selected = SelectObject(next.dc, next.bitmap);
            if selected.is_null() || selected as isize == -1 {
                return false;
            }
            next.selected = selected;
            next.pixels = address.cast();
            next.w = w;
            next.h = h;
            *self = next;
            true
        }
    }

    pub(crate) fn pixels(&self) -> &[u32] {
        unsafe { slice::from_raw_parts(self.pixels, self.w as usize * self.h as usize) }
    }

    pub(crate) fn pixels_mut(&mut self) -> &mut [u32] {
        unsafe { slice::from_raw_parts_mut(self.pixels, self.w as usize * self.h as usize) }
    }
}

impl Drop for Bitmap {
    fn drop(&mut self) {
        unsafe {
            if !self.selected.is_null() {
                SelectObject(self.dc, self.selected);
            }
            if !self.bitmap.is_null() {
                DeleteObject(self.bitmap);
            }
            if !self.dc.is_null() {
                DeleteDC(self.dc);
            }
        }
    }
}

#[derive(Default)]
struct Popups {
    shade: HWND,
    border: HWND,
    preview: HWND,
    bar: HWND,
}
impl Popups {
    fn handles(&self) -> [HWND; 4] {
        [self.bar, self.preview, self.border, self.shade]
    }
}
impl Drop for Popups {
    fn drop(&mut self) {
        unsafe {
            for hwnd in self.handles() {
                if !hwnd.is_null() {
                    DestroyWindow(hwnd);
                }
            }
        }
    }
}

const SHADE: isize = 1;
const BORDER: isize = 2;
const PREVIEW: isize = 3;
const BAR: isize = 4;

#[derive(Clone, Copy)]
struct Probe {
    point: POINT,
    root: HWND,
}

struct Session {
    target: HWND,
    controller: HWND,
    hooks: Hooks,
    original: RECT,
    region: RECT,
    monitor: RECT,
    probes: [Probe; 9],
    dpi: u32,
    windows: Popups,
    review: bool,
    busy: bool,
    limited: bool,
    lost: bool,
    misses: u8,
    hint_until: u64,
    hover: i32,
    dimensions: Layout,
    frame: Bitmap,
    preview: Bitmap,
    preview_image: Bitmap,
    toolbar: Bitmap,
    image: Stitch,
}

thread_local! {
    static SESSION: RefCell<Option<Session>> = const { RefCell::new(None) };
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
pub(crate) fn scale(px: i32, dpi: u32) -> i32 {
    ((i64::from(px) * i64::from(dpi) + 48) / 96) as i32
}
fn clamp(v: i32, min: i32, max: i32) -> i32 {
    v.clamp(min, max.max(min))
}
fn root(point: POINT) -> HWND {
    unsafe { GetAncestor(WindowFromPoint(point), GA_ROOT) }
}

struct Layout {
    preview: RECT,
    toolbar: RECT,
    toolbar_content: RECT,
    show_preview: bool,
}

impl Default for Layout {
    fn default() -> Self {
        Self {
            preview: rect(0, 0, 0, 0),
            toolbar: rect(0, 0, 0, 0),
            toolbar_content: rect(0, 0, 0, 0),
            show_preview: false,
        }
    }
}
fn layout(region: RECT, screen: RECT, dpi: u32, width_: i32, height_: i32, review: bool) -> Layout {
    let (gap, bar_pad, prev_pad) = (scale(6, dpi), scale(5, dpi), scale(6, dpi));
    let (main_w, main_h) = (scale(10, dpi) + 4 * scale(32, dpi), scale(40, dpi));
    let max_card_h = (height(screen) - main_h - 4 * gap - 2 * prev_pad).max(40);
    let right = screen.right - region.right - 2 * gap - 2 * prev_pad;
    let left = region.left - screen.left - 2 * gap - 2 * prev_pad;
    let min_w = scale(96, dpi);
    let on_right = right >= min_w || (left < min_w && right >= left);
    let space = if on_right { right } else { left };
    let max_w = scale(240, dpi).min(space.max(min_w));
    let factor = 1.0f64
        .min(f64::from(max_w - 4) / f64::from(width_.max(1)))
        .min(f64::from(max_card_h - 4) / f64::from(height_.max(1)));
    let card_w = scale(40, dpi).max((f64::from(width_) * factor).round() as i32 + 4);
    let card_h = scale(40, dpi).max((f64::from(height_) * factor).round() as i32 + 4);
    let side_x = |w| {
        if on_right {
            region.right + gap
        } else {
            region.left - gap - w
        }
    };
    let px = clamp(
        side_x(card_w),
        screen.left + gap,
        screen.right - card_w - gap,
    );
    let py = clamp(
        region.top,
        screen.top + gap,
        screen.bottom - card_h - main_h - 2 * gap,
    );

    let mut bx = clamp(
        region.right - main_w,
        screen.left + gap,
        screen.right - main_w - gap,
    );
    let mut by = region.bottom + gap;
    if by + main_h > screen.bottom - gap {
        by = region.top - gap - main_h;
    }
    if by < screen.top + gap || by + main_h > screen.bottom - gap {
        if space >= main_w {
            bx = side_x(main_w);
            by = (screen.bottom - main_h - gap).min(py + card_h + gap);
        } else {
            bx = clamp(
                region.right - main_w - gap,
                screen.left + gap,
                screen.right - main_w - gap,
            );
            by = clamp(
                region.bottom - main_h - gap,
                screen.top + gap,
                screen.bottom - main_h - gap,
            );
        }
    }

    Layout {
        preview: rect(
            px - prev_pad,
            py - prev_pad,
            px + card_w + prev_pad,
            py + card_h + prev_pad,
        ),
        toolbar: rect(
            bx - bar_pad,
            by - bar_pad,
            bx + main_w + bar_pad,
            by + main_h + bar_pad,
        ),
        toolbar_content: rect(bar_pad, bar_pad, bar_pad + main_w, bar_pad + main_h),
        show_preview: space >= min_w || review,
    }
}

fn layered(hwnd: HWND, bounds: RECT, bitmap: &Bitmap) {
    unsafe {
        GdiFlush();
        let pos = POINT {
            x: bounds.left,
            y: bounds.top,
        };
        let size = SIZE {
            cx: width(bounds),
            cy: height(bounds),
        };
        let origin = POINT { x: 0, y: 0 };
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        UpdateLayeredWindow(
            hwnd,
            ptr::null_mut(),
            &pos,
            &size,
            bitmap.dc,
            &origin,
            0,
            &blend,
            ULW_ALPHA,
        );
    }
}
fn show_on_top(hwnd: HWND) {
    unsafe {
        SetWindowPos(
            hwnd,
            HWND_TOPMOST,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
        );
    }
}

impl Session {
    fn toolbar(&mut self) {
        let bounds = self.dimensions.toolbar;
        if !self.toolbar.make(width(bounds), height(bounds)) {
            return;
        }
        self.toolbar.pixels_mut().fill(0);
        if let Some(bar) = self.hooks.bar {
            bar(
                self.toolbar.pixels,
                self.toolbar.w,
                self.toolbar.h,
                self.dimensions.toolbar_content,
                self.hover,
                self.dpi,
            );
        } else {
            let buttons = [15, 8, 10, 16].map(|action| Button {
                action,
                separator: false,
            });
            let target = Target {
                dc: ptr::null_mut(),
                pixels: self.toolbar.pixels,
                w: self.toolbar.w,
                h: self.toolbar.h,
            };
            unsafe {
                qk_main_toolbar(
                    &target,
                    self.dimensions.toolbar_content,
                    buttons.as_ptr(),
                    buttons.len(),
                    self.hover,
                    0,
                    true,
                    0,
                    self.dpi,
                );
            }
        }
        layered(self.windows.bar, bounds, &self.toolbar);
    }

    fn preview(&mut self, visible: bool) {
        if !visible {
            unsafe {
                ShowWindow(self.windows.preview, SW_HIDE);
            }
            return;
        }
        let bounds = self.dimensions.preview;
        if !self.preview.make(width(bounds), height(bounds)) {
            return;
        }
        let margin = 2 * scale(6, self.dpi) + 4;
        let (w, h) = (
            (width(bounds) - margin).max(1),
            (height(bounds) - margin).max(1),
        );
        let available = self.preview_image.make(w, h);
        if available {
            unsafe {
                SetStretchBltMode(self.preview_image.dc, HALFTONE);
                SetBrushOrgEx(self.preview_image.dc, 0, 0, ptr::null_mut());
                let mut info: BITMAPINFO = zeroed();
                let header = &mut info.bmiHeader;
                header.biSize = size_of::<BITMAPINFOHEADER>() as u32;
                header.biWidth = self.image.width() as i32;
                header.biPlanes = 1;
                header.biBitCount = 32;
                let mut first = 0;
                let full_height = self.image.height() as i64;
                let row = |y: i64| ((y * i64::from(h) + full_height / 2) / full_height) as i32;
                for (pixels, count) in self.image.strips() {
                    let top = row(first);
                    first += count as i64;
                    let bottom = row(first);
                    if bottom <= top {
                        continue;
                    }
                    info.bmiHeader.biHeight = -(count as i32);
                    StretchDIBits(
                        self.preview_image.dc,
                        0,
                        top,
                        w,
                        bottom - top,
                        0,
                        0,
                        self.image.width() as i32,
                        count as i32,
                        pixels.as_ptr().cast(),
                        &info,
                        DIB_RGB_COLORS,
                        SRCCOPY,
                    );
                }
                GdiFlush();
            }
            for pixel in self.preview_image.pixels_mut() {
                *pixel |= 0xff000000;
            }
        }
        self.preview.pixels_mut().fill(0);
        let hint = if self.hint_until <= unsafe { GetTickCount64() } {
            0
        } else if self.limited {
            2
        } else {
            1
        };
        crate::scroll_preview::draw_preview(
            &self.preview,
            available.then_some(&self.preview_image),
            self.dpi,
            hint,
        );
        layered(self.windows.preview, bounds, &self.preview);
        show_on_top(self.windows.preview);
    }

    fn layout(&mut self) {
        self.dimensions = layout(
            self.region,
            self.monitor,
            self.dpi,
            self.image.width() as i32,
            self.image.height() as i32,
            self.review,
        );
        self.preview(self.dimensions.show_preview);
        self.toolbar();
        show_on_top(self.windows.bar);
    }

    fn ready(&self) -> bool {
        unsafe {
            let mut now: RECT = zeroed();
            if IsWindow(self.target) == 0
                || IsIconic(self.target) != 0
                || GetWindowRect(self.target, &mut now) == 0
                || EqualRect(&now, &self.original) == 0
            {
                return false;
            }
            let process = GetCurrentProcessId();
            let mut covered = 0;
            for (i, probe) in self.probes.iter().enumerate() {
                let root = root(probe.point);
                if root == probe.root {
                    continue;
                }
                let mut pid = 0;
                if !root.is_null() {
                    GetWindowThreadProcessId(root, &mut pid);
                }
                if pid == process {
                    continue;
                }
                if i == 4 {
                    return false;
                }
                covered += 1;
            }
            covered < 5
        }
    }

    fn grab(&self) -> bool {
        unsafe {
            let dc = GetDC(ptr::null_mut());
            if dc.is_null() {
                return false;
            }
            let ok = BitBlt(
                self.frame.dc,
                0,
                0,
                self.frame.w,
                self.frame.h,
                dc,
                self.region.left,
                self.region.top,
                SRCCOPY | CAPTUREBLT,
            ) != 0;
            ReleaseDC(ptr::null_mut(), dc);
            GdiFlush();
            ok
        }
    }

    fn refresh_preview(&mut self) {
        self.preview(unsafe { IsWindowVisible(self.windows.preview) != 0 });
    }

    fn sample(&mut self) {
        if self.busy || self.review {
            return;
        }
        let now = unsafe { GetTickCount64() };
        if self.hint_until != 0 && now >= self.hint_until {
            self.hint_until = 0;
            self.refresh_preview();
        }
        if self.limited || !self.ready() || !self.grab() {
            return;
        }
        match self.image.feed(
            self.frame.pixels(),
            self.frame.w as usize,
            self.frame.h as usize,
        ) {
            Feed::Added => {
                self.misses = 0;
                self.lost = false;
                self.hint_until = 0;
                self.layout();
            }
            Feed::Limit => {
                self.misses = 0;
                self.lost = true;
                self.limited = true;
                self.hint_until = now + 2000;
                self.refresh_preview();
            }
            Feed::Unmatched => {
                self.misses = self.misses.saturating_add(1);
                if self.misses >= 5 && !self.lost {
                    self.lost = true;
                    self.hint_until = now + 1800;
                    self.refresh_preview();
                }
            }
            Feed::Unchanged | Feed::Backward => {
                self.misses = 0;
                if self.lost {
                    self.lost = false;
                    self.hint_until = 0;
                    self.refresh_preview();
                }
            }
        }
    }

    fn action(&mut self, action: i32) -> bool {
        if self.busy || !(0..=3).contains(&action) {
            return false;
        }
        if action == 2 {
            return true;
        } // Cancel
        self.sample();
        self.busy = true;
        unsafe {
            if action == 1 {
                UnregisterHotKey(self.windows.bar, ESCAPE);
                for hwnd in self.windows.handles() {
                    ShowWindow(hwnd, SW_HIDE);
                }
            }
            let done = self.export(action);
            if action == 1 && !done {
                RegisterHotKey(self.windows.bar, ESCAPE, MOD_NOREPEAT, VK_ESCAPE as u32);
                ShowWindow(self.windows.shade, SW_SHOWNOACTIVATE);
                ShowWindow(self.windows.border, SW_SHOWNOACTIVATE);
                self.layout();
            }
            self.busy = false;
            done
        }
    }

    fn export(&self, action: i32) -> bool {
        let (w, h) = (self.image.width() as i32, self.image.height() as i32);
        let origin = POINT {
            x: self.region.left,
            y: self.region.top,
        };
        if let Some(output) = self.hooks.export {
            return output(self.controller, action, &self.image, w, h, origin);
        }
        let count = w as usize * h as usize;
        let mut pixels = Vec::new();
        if pixels.try_reserve_exact(count).is_err() {
            unsafe {
                MessageBeep(MB_ICONWARNING);
            }
            return false;
        }
        for y in 0..h as usize {
            let Some(row) = self.image.row(y) else {
                return false;
            };
            pixels.extend(row.iter().map(|pixel| pixel | 0xff00_0000));
        }
        match action {
            0 => self
                .hooks
                .pin
                .is_some_and(|pin| pin(pixels.as_ptr(), w, h, origin)),
            1 => qk_save_bitmap(self.controller, pixels.as_ptr(), w, h),
            _ => unsafe {
                let ok = qk_copy_bitmap(self.controller, pixels.as_ptr(), w, h);
                if !ok {
                    MessageBeep(MB_ICONWARNING);
                }
                ok
            },
        }
    }

    fn hit(&self, point: POINT) -> i32 {
        let bounds = self.dimensions.toolbar_content;
        let size = scale(32, self.dpi);
        let offset = point.x - bounds.left - scale(5, self.dpi);
        if point.y < bounds.top || point.y >= bounds.bottom || offset < 0 || offset >= 4 * size {
            -1
        } else {
            offset / size
        }
    }
}

#[no_mangle]
unsafe extern "C" fn qk_scroll_row(image: &Stitch, y: usize) -> *const u32 {
    image.row(y).map_or(ptr::null(), |row| row.as_ptr())
}

unsafe extern "system" fn procedure(hwnd: HWND, message: u32, wp: WPARAM, lp: LPARAM) -> isize {
    unsafe {
        if message == WM_NCCREATE {
            let data = &*(lp as *const CREATESTRUCTW);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, data.lpCreateParams as isize);
        }
        let kind = GetWindowLongPtrW(hwnd, GWLP_USERDATA);
        match message {
            WM_MOUSEACTIVATE => return MA_NOACTIVATE as isize,
            WM_ERASEBKGND if kind == BAR || kind == PREVIEW => return 1,
            WM_PAINT if matches!(kind, BAR | PREVIEW | BORDER) => {
                let mut paint: PAINTSTRUCT = zeroed();
                let dc = BeginPaint(hwnd, &mut paint);
                if kind == BORDER {
                    let mut rect: RECT = zeroed();
                    GetClientRect(hwnd, &mut rect);
                    SetDCBrushColor(dc, crate::theme::rgb(crate::theme::ACCENT));
                    FillRect(dc, &rect, GetStockObject(DC_BRUSH));
                }
                EndPaint(hwnd, &paint);
                return 0;
            }
            _ => {}
        }
        if kind == BAR {
            let consume = SESSION.with(|slot| {
                let Ok(mut slot) = slot.try_borrow_mut() else {
                    return None;
                };
                let session = slot.as_mut().filter(|s| s.windows.bar == hwnd)?;
                let point = POINT {
                    x: (lp as u16 as i16) as i32,
                    y: ((lp >> 16) as u16 as i16) as i32,
                };
                match message {
                    WM_TIMER if wp == SAMPLE => {
                        session.sample();
                        Some((0, false))
                    }
                    WM_HOTKEY if !session.busy => Some((0, true)),
                    WM_MOUSEMOVE | WM_MOUSELEAVE => {
                        let hover = if message == WM_MOUSEMOVE {
                            session.hit(point)
                        } else {
                            -1
                        };
                        if hover != session.hover {
                            session.hover = hover;
                            session.toolbar();
                        }
                        if message == WM_MOUSEMOVE {
                            let mut event = TRACKMOUSEEVENT {
                                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                                dwFlags: TME_LEAVE,
                                hwndTrack: hwnd,
                                dwHoverTime: 0,
                            };
                            TrackMouseEvent(&mut event);
                        }
                        Some((0, false))
                    }
                    WM_LBUTTONDOWN => Some((0, session.action(session.hit(point)))),
                    WM_SETCURSOR => {
                        SetCursor(LoadCursorW(ptr::null_mut(), IDC_HAND));
                        Some((1, false))
                    }
                    _ => None,
                }
            });
            if let Some((value, close)) = consume {
                if close {
                    qk_close_scroll();
                }
                return value;
            }
        }
        DefWindowProcW(hwnd, message, wp, lp)
    }
}

fn popup(instance: HINSTANCE, bounds: RECT, style: u32, label: *const u16, kind: isize) -> HWND {
    unsafe {
        CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | style,
            LABEL,
            label,
            WS_POPUP,
            bounds.left,
            bounds.top,
            width(bounds),
            height(bounds),
            ptr::null_mut(),
            ptr::null_mut(),
            instance,
            kind as *const c_void,
        )
    }
}

fn hollow(hwnd: HWND, w: i32, h: i32, hole: RECT) -> bool {
    unsafe {
        let region = CreateRectRgn(0, 0, w, h);
        let inset = CreateRectRgn(hole.left, hole.top, hole.right, hole.bottom);
        let ok = !region.is_null()
            && !inset.is_null()
            && CombineRgn(region, region, inset, RGN_DIFF) != 0
            && SetWindowRgn(hwnd, region, 0) != 0;
        if !inset.is_null() {
            DeleteObject(inset);
        }
        if !ok && !region.is_null() {
            DeleteObject(region);
        }
        ok
    }
}

#[no_mangle]
pub(crate) extern "C" fn qk_start_scroll(
    instance: HINSTANCE,
    controller: HWND,
    hooks: Hooks,
    region: RECT,
    frame: HDC,
    selection: RECT,
) -> bool {
    let (w, h) = (width(region), height(region));
    if SESSION.with(|s| s.try_borrow().map_or(true, |s| s.is_some()))
        || width(selection) != w
        || height(selection) != h
        || w < 16
        || h < 32
        || i64::from(w) * i64::from(h) > MAX_PIXELS as i64
        || frame.is_null()
    {
        return false;
    }
    unsafe {
        let mut class: WNDCLASSW = zeroed();
        class.lpfnWndProc = Some(procedure);
        class.hInstance = instance;
        class.lpszClassName = LABEL;
        class.hCursor = LoadCursorW(ptr::null_mut(), IDC_ARROW);
        class.hbrBackground = GetStockObject(BLACK_BRUSH);
        if RegisterClassW(&class) == 0 && GetLastError() != ERROR_CLASS_ALREADY_EXISTS {
            return false;
        }
        let (vx, vy) = (
            GetSystemMetrics(SM_XVIRTUALSCREEN),
            GetSystemMetrics(SM_YVIRTUALSCREEN),
        );
        let (vw, vh) = (
            GetSystemMetrics(SM_CXVIRTUALSCREEN),
            GetSystemMetrics(SM_CYVIRTUALSCREEN),
        );
        let desktop = rect(vx, vy, vx + vw, vy + vh);
        let mut monitor: MONITORINFO = zeroed();
        monitor.cbSize = size_of::<MONITORINFO>() as u32;
        if GetMonitorInfoW(
            MonitorFromRect(&region, MONITOR_DEFAULTTONEAREST),
            &mut monitor,
        ) == 0
        {
            return false;
        }
        let probes = std::array::from_fn(|i| {
            let i = i as i32;
            let point = POINT {
                x: region.left + (i % 3 * (w - 2)) / 2 + 1,
                y: region.top + (i / 3 * (h - 2)) / 2 + 1,
            };
            Probe {
                point,
                root: root(point),
            }
        });
        let target = probes[4].root;
        let mut original: RECT = zeroed();
        if target.is_null() || GetWindowRect(target, &mut original) == 0 {
            return false;
        }
        let mut bitmap = Bitmap::default();
        if !bitmap.make(w, h)
            || BitBlt(
                bitmap.dc,
                0,
                0,
                w,
                h,
                frame,
                selection.left,
                selection.top,
                SRCCOPY,
            ) == 0
        {
            return false;
        }
        GdiFlush();
        let mut image = Stitch::default();
        if image.feed(bitmap.pixels(), w as usize, h as usize) != Feed::Added {
            return false;
        }
        let dpi = match GetDpiForWindow(target) {
            0 => 96,
            dpi => dpi,
        };
        let bw = scale(2, dpi).max(2);
        let outline = rect(
            region.left - bw,
            region.top - bw,
            region.right + bw,
            region.bottom + bw,
        );
        let small = rect(0, 0, 10, 10);
        let windows = Popups {
            shade: popup(
                instance,
                desktop,
                WS_EX_LAYERED | WS_EX_TRANSPARENT,
                w!(""),
                SHADE,
            ),
            border: popup(instance, outline, WS_EX_TRANSPARENT, w!(""), BORDER),
            preview: popup(
                instance,
                small,
                WS_EX_LAYERED | WS_EX_TRANSPARENT,
                if crate::settings::english() {
                    w!("Scrolling preview")
                } else {
                    w!("长截图预览")
                },
                PREVIEW,
            ),
            bar: popup(
                instance,
                small,
                WS_EX_LAYERED,
                if crate::settings::english() {
                    w!("Scrolling capture")
                } else {
                    w!("长截图")
                },
                BAR,
            ),
        };
        for hwnd in windows.handles() {
            if hwnd.is_null() {
                return false;
            }
            SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE);
        }
        let hole = rect(
            region.left - vx,
            region.top - vy,
            region.right - vx,
            region.bottom - vy,
        );
        if !hollow(windows.shade, vw, vh, hole)
            || !hollow(
                windows.border,
                width(outline),
                height(outline),
                rect(bw, bw, w + bw, h + bw),
            )
            || SetLayeredWindowAttributes(windows.shade, 0, 112, LWA_ALPHA) == 0
            || SetTimer(windows.bar, SAMPLE, 40, None) == 0
        {
            return false;
        }
        RegisterHotKey(windows.bar, ESCAPE, MOD_NOREPEAT, VK_ESCAPE as u32);
        SESSION.with(|slot| {
            let mut slot = slot.borrow_mut();
            *slot = Some(Session {
                target,
                controller,
                hooks,
                original,
                region,
                monitor: monitor.rcMonitor,
                probes,
                dpi,
                windows,
                review: false,
                busy: false,
                limited: false,
                lost: false,
                misses: 0,
                hint_until: 0,
                hover: -1,
                dimensions: Layout::default(),
                frame: bitmap,
                preview: Bitmap::default(),
                preview_image: Bitmap::default(),
                toolbar: Bitmap::default(),
                image,
            });
            let session = slot.as_mut().unwrap();
            ShowWindow(session.windows.shade, SW_SHOWNOACTIVATE);
            ShowWindow(session.windows.border, SW_SHOWNOACTIVATE);
            session.layout();
        });
        true
    }
}

#[no_mangle]
pub(crate) extern "C" fn qk_scroll_review() -> bool {
    SESSION.with(|slot| {
        let Ok(mut slot) = slot.try_borrow_mut() else {
            return true;
        };
        let Some(session) = slot.as_mut() else {
            return false;
        };
        if !session.busy {
            if !session.review {
                session.sample();
            }
            session.review = !session.review;
            session.layout();
        }
        true
    })
}

#[no_mangle]
pub(crate) extern "C" fn qk_close_scroll() {
    let session = SESSION.with(|slot| {
        let Ok(mut slot) = slot.try_borrow_mut() else {
            return None;
        };
        if slot.as_ref().is_some_and(|session| session.busy) {
            return None;
        }
        slot.take()
    });
    if let Some(session) = session {
        unsafe {
            UnregisterHotKey(session.windows.bar, ESCAPE);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_moves_to_available_side_and_fullscreen_uses_review() {
        for dpi in [96, 120, 144, 192] {
            let screen = rect(-1920, -200, 0, 880);
            let left = rect(-1910, -190, -1200, 680);
            let right = rect(-700, -190, -10, 680);
            let a = layout(left, screen, dpi, 710, 2000, false);
            let b = layout(right, screen, dpi, 690, 2100, false);
            assert!(a.show_preview && b.show_preview);
            assert!(a.preview.left >= left.right && b.preview.right <= right.left);
            assert!(a.toolbar.bottom <= screen.bottom && b.toolbar.bottom <= screen.bottom);
            assert!(!layout(screen, screen, dpi, 1920, 1080, false).show_preview);
            assert!(layout(screen, screen, dpi, 1920, 1080, true).show_preview);
        }
    }
}

#[repr(C)]
struct BitmapView {
    owner: *mut Bitmap,
    dc: HDC,
    handle: HBITMAP,
    pixels: *mut u32,
}

#[no_mangle]
extern "C" fn qk_bitmap_create(w: i32, h: i32) -> BitmapView {
    let mut bitmap = Box::new(Bitmap::default());
    if bitmap.make(w, h) {
        BitmapView {
            dc: bitmap.dc,
            handle: bitmap.handle(),
            pixels: bitmap.pixels,
            owner: Box::into_raw(bitmap),
        }
    } else {
        BitmapView {
            dc: ptr::null_mut(),
            handle: ptr::null_mut(),
            pixels: ptr::null_mut(),
            owner: ptr::null_mut(),
        }
    }
}
#[no_mangle]
unsafe extern "C" fn qk_bitmap_destroy(bitmap: *mut Bitmap) {
    if !bitmap.is_null() {
        drop(Box::from_raw(bitmap));
    }
}
#[no_mangle]
unsafe extern "C" fn qk_bitmap_opaque(bitmap: *mut Bitmap) {
    if let Some(bitmap) = bitmap.as_mut() {
        GdiFlush();
        for pixel in bitmap.pixels_mut() {
            *pixel |= 0xff00_0000;
        }
    }
}
#[no_mangle]
unsafe extern "C" fn qk_bitmap_copy(out: *const Bitmap, src: *const Bitmap, region: RECT) -> bool {
    let (Some(out), Some(src)) = (out.as_ref(), src.as_ref()) else {
        return false;
    };
    BitBlt(
        out.dc,
        0,
        0,
        out.w,
        out.h,
        src.dc,
        region.left,
        region.top,
        SRCCOPY,
    ) != 0
}
