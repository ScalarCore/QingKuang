use crate::{detector::*, scroll_window::scale};
use std::{cell::Cell, ffi::c_void, ptr, slice};
use windows_sys::Win32::{
    Foundation::{HWND, POINT, RECT},
    System::SystemInformation::GetTickCount64,
    UI::WindowsAndMessaging::{KillTimer, SetTimer},
};

const TIMER: usize = 11;
const WAIT: u64 = 45;
const EMPTY: RECT = RECT {
    left: 0,
    top: 0,
    right: 0,
    bottom: 0,
};
const ORIGIN: POINT = POINT { x: 0, y: 0 };
thread_local! { static DETECTOR:Cell<*mut Detector>=const{Cell::new(ptr::null_mut())}; }

pub(crate) struct Hover {
    bounds: RECT,
    cursor: POINT,
    anchor: POINT,
    deadline: u64,
    generation: u64,
    manual: bool,
    chain: Vec<RECT>,
    index: usize,
}

fn empty(r: RECT) -> bool {
    r.left >= r.right || r.top >= r.bottom
}
fn contains(r: RECT, p: POINT) -> bool {
    r.left <= p.x && p.x < r.right && r.top <= p.y && p.y < r.bottom
}
fn inside(a: RECT, b: RECT) -> bool {
    a.left >= b.left && a.top >= b.top && a.right <= b.right && a.bottom <= b.bottom
}
fn equal(a: RECT, b: RECT) -> bool {
    inside(a, b) && inside(b, a)
}
fn near(a: POINT, b: POINT, r: i32) -> bool {
    a.x.abs_diff(b.x) <= r as u32 && a.y.abs_diff(b.y) <= r as u32
}
fn inflate(r: RECT, pad: i32) -> RECT {
    RECT {
        left: r.left - pad,
        top: r.top - pad,
        right: r.right + pad,
        bottom: r.bottom + pad,
    }
}

extern "C" fn collect(raw: *mut c_void, rects: *const RECT, n: usize) {
    if n > 0 {
        unsafe {
            (&mut *raw.cast::<Vec<RECT>>()).extend_from_slice(slice::from_raw_parts(rects, n));
        }
    }
}
impl Hover {
    fn screen(&self, point: POINT) -> POINT {
        POINT {
            x: point.x + self.bounds.left,
            y: point.y + self.bounds.top,
        }
    }
    fn client(&self, r: RECT) -> RECT {
        RECT {
            left: r.left - self.bounds.left,
            right: r.right - self.bounds.left,
            top: r.top - self.bounds.top,
            bottom: r.bottom - self.bounds.top,
        }
    }
    fn sync(&self, pt: POINT) -> Vec<RECT> {
        let mut chain: Vec<RECT> = Vec::new();
        DETECTOR.with(|d| unsafe {
            qk_detector_sync(
                &*d.get(),
                self.screen(pt),
                ptr::from_mut(&mut chain).cast(),
                collect,
            );
        });
        chain
    }
    fn apply(&mut self, seq: Vec<RECT>, pt: POINT, old: RECT, keep: bool) -> RECT {
        let mut chain: Vec<_> = seq
            .into_iter()
            .map(|r| self.client(r))
            .filter(|&r| contains(r, pt))
            .collect();
        let Some(&first) = chain.first() else {
            return old;
        };
        if keep && contains(old, pt) && inside(old, first) && !equal(old, first) {
            chain.insert(0, old);
        }
        self.chain = chain;
        self.index = 0;
        self.chain[0]
    }
    fn cancel_timer(&mut self, hwnd: HWND) {
        unsafe {
            KillTimer(hwnd, TIMER);
        }
        self.deadline = 0;
    }
    fn hold(&mut self, hwnd: HWND) {
        self.cancel_timer(hwnd);
        self.generation = 0;
        self.anchor = self.cursor;
        self.manual = true;
    }
}

#[no_mangle]
pub(crate) extern "C" fn qk_hover_new(bounds: RECT) -> *mut Hover {
    DETECTOR.with(|slot| {
        if slot.get().is_null() {
            slot.set(qk_detector_create());
        }
        unsafe {
            qk_detector_snapshot(&mut *slot.get(), bounds);
        }
    });
    Box::into_raw(Box::new(Hover {
        bounds,
        cursor: ORIGIN,
        anchor: ORIGIN,
        deadline: 0,
        generation: 0,
        manual: false,
        chain: Vec::new(),
        index: 0,
    }))
}
#[no_mangle]
pub(crate) unsafe extern "C" fn qk_hover_end(hover: *mut Hover) {
    if !hover.is_null() {
        DETECTOR.with(|d| {
            if let Some(detector) = d.get().as_ref() {
                qk_detector_stop(detector);
            }
        });
        drop(Box::from_raw(hover));
    }
}
#[no_mangle]
pub(crate) unsafe extern "C" fn qk_hover_shutdown() {
    DETECTOR.with(|d| {
        let det = d.replace(ptr::null_mut());
        if !det.is_null() {
            qk_detector_destroy(det);
        }
    });
}
#[no_mangle]
pub(crate) extern "C" fn qk_hover_update(
    h: &mut Hover,
    hwnd: HWND,
    pt: POINT,
    mut before: RECT,
    dpi: u32,
    reset: bool,
) -> RECT {
    let previous = h.cursor;
    h.cursor = pt;
    let guard = inflate(before, scale(5, dpi));
    let outside = empty(before) || !contains(guard, pt);
    let crossed = outside && contains(guard, previous) && !h.manual;
    if !reset && !crossed && near(pt, h.anchor, scale(if h.manual { 12 } else { 5 }, dpi)) {
        return before;
    }
    let deadline = h.deadline;
    h.cancel_timer(hwnd);
    if reset {
        h.chain.clear();
        before = EMPTY;
    }
    h.manual = false;
    h.anchor = pt;
    h.generation = DETECTOR.with(|d| unsafe { qk_detector_request(&*d.get(), h.screen(pt), hwnd) });
    if !reset && !outside && !contains(before, pt) {
        return before;
    }
    let chain = h.sync(pt);
    if !reset
        && outside
        && !empty(before)
        && h.generation != 0
        && chain.first().is_some_and(|&r| inside(before, h.client(r)))
    {
        let now = unsafe { GetTickCount64() };
        let until = if deadline == 0 { now + WAIT } else { deadline };
        if until > now && unsafe { SetTimer(hwnd, TIMER, (until - now) as u32, None) } != 0 {
            h.deadline = until;
            return before;
        }
    }
    h.apply(chain, pt, before, true)
}
#[no_mangle]
pub(crate) extern "C" fn qk_hover_timer(
    h: &mut Hover,
    hwnd: HWND,
    old: RECT,
    dpi: u32,
    active: bool,
) -> RECT {
    if h.deadline == 0 || unsafe { GetTickCount64() } < h.deadline {
        return old;
    }
    h.cancel_timer(hwnd);
    let pt = h.cursor;
    if active && (empty(old) || !contains(inflate(old, scale(5, dpi)), pt)) {
        h.apply(h.sync(pt), pt, old, false)
    } else {
        old
    }
}
#[no_mangle]
pub(crate) extern "C" fn qk_hover_reply(
    h: &mut Hover,
    hwnd: HWND,
    old: RECT,
    dpi: u32,
    generation: u64,
) -> RECT {
    if h.generation == 0 || generation != h.generation {
        return old;
    }
    let mut point = ORIGIN;
    let mut chain: Vec<RECT> = Vec::new();
    let accepted = DETECTOR.with(|d| unsafe {
        qk_detector_consume(
            &*d.get(),
            generation,
            &mut point,
            ptr::from_mut(&mut chain).cast(),
            collect,
        )
    });
    let pt = h.cursor;
    let radius = scale(5, dpi);
    if !accepted
        || chain.is_empty()
        || !near(point, h.screen(pt), radius)
        || (!empty(old) && !contains(old, pt) && contains(inflate(old, radius), pt))
    {
        return old;
    }
    h.cancel_timer(hwnd);
    h.apply(chain, pt, old, true)
}
#[no_mangle]
pub(crate) extern "C" fn qk_hover_click(
    h: &mut Hover,
    hwnd: HWND,
    pt: POINT,
    old: RECT,
    dpi: u32,
) -> RECT {
    let hover = if empty(old) || !contains(inflate(old, scale(5, dpi)), pt) {
        h.apply(h.sync(pt), pt, old, false)
    } else {
        old
    };
    h.cursor = pt;
    h.hold(hwnd);
    hover
}
#[no_mangle]
pub(crate) extern "C" fn qk_hover_cycle(
    h: &mut Hover,
    hwnd: HWND,
    forward: bool,
    output: &mut RECT,
) -> bool {
    let n = h.chain.len();
    if n <= 1 {
        return false;
    }
    h.index = (h.index + if forward { 1 } else { n - 1 }) % n;
    *output = h.chain[h.index];
    h.hold(hwnd);
    true
}
#[no_mangle]
pub(crate) extern "C" fn qk_hover_cursor(h: &Hover) -> POINT {
    h.cursor
}
