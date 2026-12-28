//! Hollow, click-through recording frame. The normal frame is completely
//! outside the capture. At a display edge inset only with capture exclusion.
use crate::scroll_window::scale;
use std::{
    mem::{size_of, zeroed},
    ptr,
};
use windows_sys::{
    core::w,
    Win32::{
        Foundation::{
            GetLastError, ERROR_CLASS_ALREADY_EXISTS, HINSTANCE, HWND, LPARAM, RECT, WPARAM,
        },
        Graphics::Gdi::*,
        UI::{HiDpi::GetDpiForWindow, WindowsAndMessaging::*},
    },
};

const CLASS: *const u16 = w!("QingKuang.RecordingOutline");

const BLUE: u32 = crate::theme::rgb(crate::theme::ACCENT);
fn stroke(dpi: u32) -> i32 {
    scale(3, dpi).max(2)
}

// Short solid corners, with a symmetric run of hairline dashes on each edge.
// The gaps are outside the window region, so there is no opaque backing.
unsafe fn brackets(w: i32, h: i32, dpi: u32) -> HRGN {
    let b = stroke(dpi);
    let arm = scale(22, dpi).min(w.min(h) / 4).max(b);
    let dash = scale(4, dpi).max(2);
    let pitch = scale(11, dpi).max(dash + 2);
    let region = CreateRectRgn(0, 0, 0, 0);
    let piece = CreateRectRgn(0, 0, 0, 0);
    let mut ok = !region.is_null() && !piece.is_null();
    for vertical in [false, true] {
        let (length, across) = if vertical { (h, w) } else { (w, h) };
        let mut pair = |start: i32, end: i32, thickness: i32| {
            let inset = b - thickness;
            for edge in [inset, across - b] {
                let (x, y, r, t) = if vertical {
                    (edge, start, edge + thickness, end)
                } else {
                    (start, edge, end, edge + thickness)
                };
                ok = ok
                    && SetRectRgn(piece, x, y, r, t) != 0
                    && CombineRgn(region, region, piece, RGN_OR) != 0;
            }
        };
        pair(0, arm, b);
        pair(length - arm, length, b);
        let free = length - 2 * arm;
        let count = (free / pitch).max(0);
        let first = (length - (count - 1) * pitch - dash) / 2;
        for i in 0..count {
            let pos = first + i * pitch;
            pair(pos, pos + dash, 1);
        }
    }
    DeleteObject(piece);
    if !ok {
        DeleteObject(region);
        return ptr::null_mut();
    }
    region
}

unsafe extern "system" fn paint(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> isize {
    match msg {
        WM_NCHITTEST => HTTRANSPARENT as isize,
        WM_MOUSEACTIVATE => MA_NOACTIVATE as isize,
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            let mut ps = zeroed();
            let dc = BeginPaint(hwnd, &mut ps);
            let brush = CreateSolidBrush(BLUE);
            FillRect(dc, &ps.rcPaint, brush);
            DeleteObject(brush);
            EndPaint(hwnd, &ps);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

fn outer(r: RECT, display: RECT, stroke: i32, excluded: bool) -> RECT {
    let mut frame = RECT {
        left: r.left - stroke,
        top: r.top - stroke,
        right: r.right + stroke,
        bottom: r.bottom + stroke,
    };
    if excluded {
        frame.left = frame.left.max(display.left);
        frame.top = frame.top.max(display.top);
        frame.right = frame.right.min(display.right);
        frame.bottom = frame.bottom.min(display.bottom);
    }
    frame
}

pub(super) unsafe fn create(instance: HINSTANCE, owner: HWND, r: RECT) -> HWND {
    let mut class: WNDCLASSW = zeroed();
    class.lpfnWndProc = Some(paint);
    class.hInstance = instance;
    class.lpszClassName = CLASS;
    if RegisterClassW(&class) == 0 && GetLastError() != ERROR_CLASS_ALREADY_EXISTS {
        return ptr::null_mut();
    }
    let hwnd = CreateWindowExW(
        WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
        CLASS,
        w!(""),
        WS_POPUP,
        r.left,
        r.top,
        1,
        1,
        owner,
        ptr::null_mut(),
        instance,
        ptr::null_mut(),
    );
    if hwnd.is_null() {
        return hwnd;
    }
    if SetLayeredWindowAttributes(hwnd, 0, 255, LWA_ALPHA) == 0 {
        DestroyWindow(hwnd);
        return ptr::null_mut();
    }
    let mut affinity = 0;
    let excluded = SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE) != 0
        && GetWindowDisplayAffinity(hwnd, &mut affinity) != 0
        && affinity == WDA_EXCLUDEFROMCAPTURE;
    let x = GetSystemMetrics(SM_XVIRTUALSCREEN);
    let y = GetSystemMetrics(SM_YVIRTUALSCREEN);
    let mut bounds = RECT {
        left: x,
        top: y,
        right: x + GetSystemMetrics(SM_CXVIRTUALSCREEN),
        bottom: y + GetSystemMetrics(SM_CYVIRTUALSCREEN),
    };
    let mut info: MONITORINFO = zeroed();
    info.cbSize = size_of::<MONITORINFO>() as u32;
    if GetMonitorInfoW(MonitorFromRect(&r, MONITOR_DEFAULTTONEAREST), &mut info) != 0 {
        let m = info.rcMonitor;
        if r.left >= m.left && r.top >= m.top && r.right <= m.right && r.bottom <= m.bottom {
            bounds = m;
        }
    }
    let dpi = GetDpiForWindow(hwnd);
    let b = stroke(dpi);
    let f = outer(r, bounds, b, excluded);
    let (w, h) = (f.right - f.left, f.bottom - f.top);
    let border = brackets(w, h, dpi);
    if border.is_null() || SetWindowRgn(hwnd, border, 0) == 0 {
        DeleteObject(border);
        DestroyWindow(hwnd);
        return ptr::null_mut();
    }
    // Window owns the region after SetWindowRgn succeeds.
    if SetWindowPos(hwnd, HWND_TOPMOST, f.left, f.top, w, h, SWP_NOACTIVATE) == 0 {
        DestroyWindow(hwnd);
        return ptr::null_mut();
    }
    hwnd
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn corners_dashes_and_clear_center() {
        unsafe {
            for dpi in [96, 120, 144, 192, 240] {
                let b = stroke(dpi);
                for (w, h) in [(64, 64), (641, 359), (810, 610), (3840, 2160)] {
                    let region = brackets(w, h, dpi);
                    assert!(!region.is_null());
                    let inner = RECT {
                        left: b,
                        top: b,
                        right: w - b,
                        bottom: h - b,
                    };
                    assert_eq!(RectInRegion(region, &inner), 0);
                    for x in [0, w - 1] {
                        for y in [0, h - 1] {
                            assert_ne!(PtInRegion(region, x, y), 0);
                        }
                    }
                    let arm = scale(22, dpi).min(w.min(h) / 4);
                    assert_ne!(PtInRegion(region, arm - 1, 0), 0);
                    assert_eq!(PtInRegion(region, arm, 0), 0);
                    let dots = (arm..w - arm)
                        .filter(|&x| PtInRegion(region, x, b - 1) != 0)
                        .count();
                    assert!(dots > 0 && dots < ((w - 2 * arm) as usize) / 2);
                    if (w, h, dpi) == (810, 610, 144) {
                        if let Some(file) = std::env::var_os("QK_FRAME_PREVIEW") {
                            use std::os::windows::ffi::OsStrExt;
                            let mut bmp = crate::scroll_window::Bitmap::default();
                            assert!(bmp.make(w + 48, h + 48));
                            bmp.pixels_mut().fill(0xff101419);
                            OffsetRgn(region, 24, 24);
                            let brush = CreateSolidBrush(BLUE);
                            FillRgn(bmp.dc, region, brush);
                            DeleteObject(brush);
                            let mut token = 0;
                            use windows_sys::Win32::Graphics::GdiPlus::{
                                GdiplusShutdown, GdiplusStartup, GdiplusStartupInput,
                            };
                            let mut input: GdiplusStartupInput = zeroed();
                            input.GdiplusVersion = 1;
                            GdiplusStartup(&mut token, &input, ptr::null_mut());
                            assert!(crate::export::encode(
                                &file.encode_wide().chain([0]).collect::<Vec<_>>(),
                                bmp.pixels,
                                bmp.w,
                                bmp.h,
                                false
                            ));
                            GdiplusShutdown(token);
                        }
                    }
                    DeleteObject(region);
                }
            }
        }
    }
    #[test]
    fn border_stays_outside_selection_unless_excluded_at_display_edge() {
        let display = RECT {
            left: -1920,
            top: 0,
            right: 0,
            bottom: 1080,
        };
        for stroke in 2..=9 {
            for inset in 0..=10 {
                let r = RECT {
                    left: -1920 + inset,
                    top: inset,
                    right: -inset,
                    bottom: 1080 - inset,
                };
                let f = outer(r, display, stroke, false);
                assert_eq!(
                    (
                        f.left + stroke,
                        f.top + stroke,
                        f.right - stroke,
                        f.bottom - stroke
                    ),
                    (r.left, r.top, r.right, r.bottom)
                );
                let f = outer(r, display, stroke, true);
                assert!(
                    f.left >= display.left
                        && f.top >= display.top
                        && f.right <= display.right
                        && f.bottom <= display.bottom
                );
            }
        }
    }
}
