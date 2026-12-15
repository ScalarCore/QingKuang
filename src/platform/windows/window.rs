use std::{
    cell::RefCell,
    mem::{size_of, zeroed},
    ptr,
    rc::Rc,
};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, POINT, RECT, SIZE, WPARAM},
    Graphics::Gdi::*,
    System::Diagnostics::Debug::MessageBeep,
    UI::{HiDpi::GetDpiForWindow, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};

pub(super) const EMPTY: RECT = RECT {
    left: 0,
    top: 0,
    right: 0,
    bottom: 0,
};
pub(super) const ZERO: POINT = POINT { x: 0, y: 0 };
pub(super) fn point(x: i32, y: i32) -> POINT {
    POINT { x, y }
}
pub(super) fn rect(x: i32, y: i32, w: i32, h: i32) -> RECT {
    RECT {
        left: x,
        top: y,
        right: x + w,
        bottom: y + h,
    }
}
pub(super) fn size(r: RECT) -> SIZE {
    SIZE {
        cx: r.right - r.left,
        cy: r.bottom - r.top,
    }
}
pub(super) fn origin(r: RECT) -> POINT {
    point(r.left, r.top)
}
pub(super) fn empty(r: RECT) -> bool {
    r.left >= r.right || r.top >= r.bottom
}
pub(super) fn inside(r: RECT, p: POINT) -> bool {
    r.left <= p.x && p.x < r.right && r.top <= p.y && p.y < r.bottom
}
pub(super) fn add(a: POINT, b: POINT) -> POINT {
    point(a.x + b.x, a.y + b.y)
}
pub(super) fn shift(r: RECT, by: POINT) -> RECT {
    RECT {
        left: r.left + by.x,
        right: r.right + by.x,
        top: r.top + by.y,
        bottom: r.bottom + by.y,
    }
}
pub(super) fn inflate(r: RECT, n: i32) -> RECT {
    RECT {
        left: r.left - n,
        top: r.top - n,
        right: r.right + n,
        bottom: r.bottom + n,
    }
}
pub(super) fn intersection(a: RECT, b: RECT) -> RECT {
    RECT {
        left: a.left.max(b.left),
        top: a.top.max(b.top),
        right: a.right.min(b.right),
        bottom: a.bottom.min(b.bottom),
    }
}
pub(super) fn union(a: RECT, b: RECT) -> RECT {
    let mut out = EMPTY;
    unsafe {
        UnionRect(&mut out, &a, &b);
    }
    out
}
pub(crate) fn lp_point(l: LPARAM) -> POINT {
    point(l as i16 as i32, (l >> 16) as i16 as i32)
}
pub(super) fn wheel(w: WPARAM) -> i32 {
    (w >> 16) as i16 as i32
}
pub(super) fn down(key: u16) -> bool {
    unsafe { GetKeyState(i32::from(key)) < 0 }
}
pub(super) fn is_key(w: WPARAM, key: u16) -> bool {
    w == usize::from(key)
}
pub(super) fn dpi(hwnd: HWND) -> u32 {
    match unsafe { GetDpiForWindow(hwnd) } {
        0 => 96,
        dpi => dpi,
    }
}
pub(super) fn cursor(hwnd: HWND) -> POINT {
    let mut p = ZERO;
    unsafe {
        GetCursorPos(&mut p);
        if !hwnd.is_null() {
            ScreenToClient(hwnd, &mut p);
        }
    }
    p
}
pub(super) fn monitor(p: POINT, work: bool) -> Option<RECT> {
    unsafe {
        let mut info: MONITORINFO = zeroed();
        info.cbSize = size_of::<MONITORINFO>() as u32;
        (GetMonitorInfoW(MonitorFromPoint(p, MONITOR_DEFAULTTONEAREST), &mut info) != 0)
            .then_some(if work { info.rcWork } else { info.rcMonitor })
    }
}
pub(super) fn dirty(hwnd: HWND, r: RECT, pad: i32) {
    if !empty(r) {
        let r = inflate(r, pad);
        unsafe {
            InvalidateRect(hwnd, &r, 0);
        }
    }
}
pub(super) fn redraw(hwnd: HWND) {
    unsafe {
        InvalidateRect(hwnd, ptr::null(), 0);
    }
}
pub(super) fn beep() {
    unsafe {
        MessageBeep(MB_ICONWARNING);
    }
}
pub(super) fn grab(hwnd: HWND) {
    unsafe {
        SetCapture(hwnd);
    }
}
pub(super) fn release(hwnd: HWND) {
    unsafe {
        if GetCapture() == hwnd {
            ReleaseCapture();
        }
    }
}
pub(super) fn validate_paint(hwnd: HWND) {
    unsafe {
        let mut ps = zeroed();
        BeginPaint(hwnd, &mut ps);
        EndPaint(hwnd, &ps);
    }
}

pub(super) unsafe fn attach<T>(hwnd: HWND, l: LPARAM) {
    let raw = (*(l as *const CREATESTRUCTW))
        .lpCreateParams
        .cast::<RefCell<T>>();
    Rc::increment_strong_count(raw);
    SetWindowLongPtrW(hwnd, GWLP_USERDATA, raw as isize);
}
pub(super) unsafe fn state<T>(hwnd: HWND) -> Option<Rc<RefCell<T>>> {
    let raw = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const RefCell<T>;
    if raw.is_null() {
        return None;
    }
    Rc::increment_strong_count(raw);
    Some(Rc::from_raw(raw))
}
pub(super) unsafe fn detach<T>(hwnd: HWND) {
    let raw = SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0) as *const RefCell<T>;
    if !raw.is_null() {
        drop(Rc::from_raw(raw));
    }
}
