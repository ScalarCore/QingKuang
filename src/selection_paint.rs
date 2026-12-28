use std::{ffi::c_void, mem::size_of, ptr, slice};
use windows_sys::Win32::{
    Foundation::{HWND, RECT},
    Graphics::Gdi::*,
};

#[repr(C)]
struct PaintRegion {
    header: RGNDATAHEADER,
    rects: [RECT; 32],
}

fn intersection(a: RECT, b: RECT) -> RECT {
    RECT {
        left: a.left.max(b.left),
        top: a.top.max(b.top),
        right: a.right.min(b.right),
        bottom: a.bottom.min(b.bottom),
    }
}

fn empty(r: RECT) -> bool {
    r.left >= r.right || r.top >= r.bottom
}

fn blit(output: HDC, input: HDC, r: RECT) {
    if !empty(r) {
        unsafe {
            BitBlt(
                output,
                r.left,
                r.top,
                r.right - r.left,
                r.bottom - r.top,
                input,
                r.left,
                r.top,
                SRCCOPY,
            );
        }
    }
}

#[no_mangle]
pub(crate) unsafe extern "C" fn qk_paint_selection(
    window: HWND,
    region: HRGN,
    buffer: HDC,
    snapshot: HDC,
    dimmed: HDC,
    full_bounds: RECT,
    active: RECT,
    context: *mut c_void,
    decorate: unsafe extern "C" fn(*mut c_void, HDC, RECT, HRGN),
) {
    let has_region = !region.is_null() && GetUpdateRgn(window, region, 0) != ERROR;
    let mut update: PaintRegion = std::mem::zeroed();
    let sparse = has_region
        && GetRegionData(
            region,
            size_of::<PaintRegion>() as u32,
            (&mut update as *mut PaintRegion).cast(),
        ) != 0
        && (1..=update.rects.len()).contains(&(update.header.nCount as usize));
    let mut ps: PAINTSTRUCT = std::mem::zeroed();
    let target = BeginPaint(window, &mut ps);
    let paint = intersection(ps.rcPaint, full_bounds);
    if !target.is_null() && !empty(paint) && !buffer.is_null() {
        let dirty = if sparse {
            &update.rects[..update.header.nCount as usize]
        } else {
            slice::from_ref(&paint)
        };
        let saved_dc = SaveDC(buffer);
        if has_region {
            SelectClipRgn(buffer, region);
        }
        IntersectClipRect(buffer, paint.left, paint.top, paint.right, paint.bottom);
        for rect in dirty {
            let rect = intersection(*rect, paint);
            if empty(rect) {
                continue;
            }
            let bright = intersection(active, rect);
            if empty(bright) {
                blit(buffer, dimmed, rect);
                continue;
            }
            for shade in [
                RECT {
                    bottom: bright.top,
                    ..rect
                },
                RECT {
                    top: bright.bottom,
                    ..rect
                },
                RECT {
                    top: bright.top,
                    right: bright.left,
                    bottom: bright.bottom,
                    ..rect
                },
                RECT {
                    left: bright.right,
                    top: bright.top,
                    bottom: bright.bottom,
                    ..rect
                },
            ] {
                blit(buffer, dimmed, shade);
            }
            blit(buffer, snapshot, bright);
        }
        decorate(
            context,
            buffer,
            paint,
            if has_region { region } else { ptr::null_mut() },
        );
        RestoreDC(buffer, saved_dc);
        for rect in dirty {
            blit(target, buffer, intersection(*rect, paint));
        }
    }
    EndPaint(window, &ps);
}

const fn dim(pixel: u32) -> u32 {
    let red_blue = (((pixel & 0x00ff_00ff) * 135) >> 8) & 0x00ff_00ff;
    let green = (((pixel & 0x0000_ff00) * 135) >> 8) & 0x0000_ff00;
    0xff00_0000 | red_blue | green
}

#[no_mangle]
unsafe extern "C" fn qk_prepare_selection_pixels(snapshot: *mut u32, dimmed: *mut u32, len: usize) {
    let snapshot = slice::from_raw_parts_mut(snapshot, len);
    let dimmed = slice::from_raw_parts_mut(dimmed, len);
    for (pixel, dark) in snapshot.iter_mut().zip(dimmed) {
        *dark = dim(*pixel);
        *pixel |= 0xff00_0000;
    }
}

#[cfg(test)]
mod tests {
    use super::dim;

    #[test]
    fn darkening_scales_each_channel_independently() {
        for channel in [0, 8, 16] {
            for value in 0..=255 {
                let input = (value << channel) | 0xaa00_0000;
                assert_eq!(dim(input), 0xff00_0000 | (((value * 135) >> 8) << channel));
            }
        }
        assert_eq!(dim(0x00ff_fffe), 0xff86_8685);
    }
}

fn scale(px: i32, dpi: u32) -> i32 {
    (px * if dpi == 0 { 96 } else { dpi as i32 } + 48) / 96
}

const BLUE: u32 = crate::theme::rgb(crate::theme::ACCENT);

#[no_mangle]
pub(crate) unsafe extern "C" fn qk_selection_chrome(
    dc: HDC,
    selection: RECT,
    handles: bool,
    preview: bool,
    dpi: u32,
) {
    if empty(selection) {
        return;
    }
    let RECT {
        left,
        top,
        right,
        bottom,
    } = selection;
    let stroke = scale(2, dpi).max(2);
    let brush = GetStockObject(DC_BRUSH);
    let color = if preview { 0xf8bd38 } else { BLUE };
    SetDCBrushColor(dc, color);
    for edge in [
        RECT {
            bottom: (top + stroke).min(bottom),
            ..selection
        },
        RECT {
            top: (bottom - stroke).max(top),
            ..selection
        },
        RECT {
            right: (left + stroke).min(right),
            ..selection
        },
        RECT {
            left: (right - stroke).max(left),
            ..selection
        },
    ] {
        FillRect(dc, &edge, brush);
    }
    if handles {
        let radius = scale(4, dpi);
        let (mx, my) = ((left + right) / 2, (top + bottom) / 2);
        let pen = CreatePen(PS_SOLID, scale(1, dpi).max(1), BLUE);
        if pen.is_null() {
            return;
        }
        let old_pen = SelectObject(dc, pen);
        let old_brush = SelectObject(dc, GetStockObject(WHITE_BRUSH));
        for (x, y) in [
            (left, top),
            (mx, top),
            (right, top),
            (right, my),
            (right, bottom),
            (mx, bottom),
            (left, bottom),
            (left, my),
        ] {
            Ellipse(dc, x - radius, y - radius, x + radius + 1, y + radius + 1);
        }
        SelectObject(dc, old_brush);
        SelectObject(dc, old_pen);
        DeleteObject(pen);
    }
}

#[no_mangle]
pub(crate) unsafe extern "C" fn qk_selection_badge(
    dc: HDC,
    selection: RECT,
    bounds: RECT,
    font: HFONT,
    dpi: u32,
) {
    if empty(selection) {
        return;
    }
    let text: Vec<_> = format!(
        "{} × {}",
        selection.right - selection.left,
        selection.bottom - selection.top
    )
    .encode_utf16()
    .collect();
    let old = if font.is_null() {
        ptr::null_mut()
    } else {
        SelectObject(dc, font)
    };
    let mut extent = windows_sys::Win32::Foundation::SIZE { cx: 0, cy: 0 };
    GetTextExtentPoint32W(dc, text.as_ptr(), text.len() as i32, &mut extent);
    let (w, h) = (extent.cx + scale(7, dpi) * 2, extent.cy + scale(3, dpi) * 2);
    let gap = scale(6, dpi);
    let mut badge = badge_bounds(selection, bounds, w, h, gap);
    SetDCBrushColor(dc, 0x1e1a18);
    FillRect(dc, &badge, GetStockObject(DC_BRUSH));
    SetBkMode(dc, TRANSPARENT as i32);
    SetTextColor(dc, 0xfaf6f2);
    DrawTextW(
        dc,
        text.as_ptr(),
        text.len() as i32,
        &mut badge,
        DT_SINGLELINE | DT_CENTER | DT_VCENTER | DT_NOPREFIX,
    );
    if !old.is_null() {
        SelectObject(dc, old);
    }
}

#[repr(C)]
pub(crate) struct Drag {
    pub(crate) current: RECT,
    pub(crate) original: RECT,
    pub(crate) anchor: windows_sys::Win32::Foundation::POINT,
    pub(crate) edges: i32,
    pub(crate) moving: bool,
    pub(crate) moved: bool,
}
fn moved(r: RECT, dx: i32, dy: i32, limits: RECT) -> RECT {
    let dx = dx.clamp(
        limits.left - r.left,
        (limits.right - r.right).max(limits.left - r.left),
    );
    let dy = dy.clamp(
        limits.top - r.top,
        (limits.bottom - r.bottom).max(limits.top - r.top),
    );
    RECT {
        left: r.left + dx,
        right: r.right + dx,
        top: r.top + dy,
        bottom: r.bottom + dy,
    }
}

#[no_mangle]
extern "C" fn qk_selection_drag(
    state: &mut Drag,
    mut p: windows_sys::Win32::Foundation::POINT,
    limits: RECT,
) {
    if !empty(limits) {
        p.x = p.x.clamp(limits.left, limits.right - 1);
        p.y = p.y.clamp(limits.top, limits.bottom - 1);
    }
    let (dx, dy) = (p.x - state.anchor.x, p.y - state.anchor.y);
    let mut origin = state.original;
    if state.edges != 0 {
        if state.edges & 1 != 0 {
            origin.left = (origin.left + dx).min(origin.right - 4);
        }
        if state.edges & 2 != 0 {
            origin.right = (origin.right + dx).max(origin.left + 4);
        }
        if state.edges & 4 != 0 {
            origin.top = (origin.top + dy).min(origin.bottom - 4);
        }
        if state.edges & 8 != 0 {
            origin.bottom = (origin.bottom + dy).max(origin.top + 4);
        }
        let selected = intersection(origin, limits);
        state.current = if empty(selected) { EMPTY } else { selected };
    } else if state.moving {
        state.current = moved(origin, dx, dy, limits);
    } else {
        state.moved |= dx.abs() >= 4 || dy.abs() >= 4;
        if state.moved {
            state.current = RECT {
                left: p.x.min(state.anchor.x),
                top: p.y.min(state.anchor.y),
                right: p.x.max(state.anchor.x),
                bottom: p.y.max(state.anchor.y),
            };
        }
    }
}

const EMPTY: RECT = RECT {
    left: 0,
    top: 0,
    right: 0,
    bottom: 0,
};

#[no_mangle]
extern "C" fn qk_selection_finish(state: &mut Drag, hover: RECT) -> bool {
    let locked = if !state.moved && state.edges == 0 && !state.moving {
        if empty(hover) {
            false
        } else {
            state.current = hover;
            true
        }
    } else if state.current.right - state.current.left >= 4
        && state.current.bottom - state.current.top >= 4
    {
        true
    } else {
        state.current = EMPTY;
        false
    };
    state.edges = 0;
    state.moving = false;
    locked
}

#[no_mangle]
pub(crate) extern "C" fn qk_selection_nudge(
    mut rect: RECT,
    dx: i32,
    dy: i32,
    resize: bool,
    limits: RECT,
) -> RECT {
    if resize {
        rect.right = (rect.right + dx).max(rect.left + 4).min(limits.right);
        rect.bottom = (rect.bottom + dy).max(rect.top + 4).min(limits.bottom);
        rect
    } else {
        moved(rect, dx, dy, limits)
    }
}

#[no_mangle]
pub(crate) unsafe extern "C" fn qk_capture_desktop(
    dc: HDC,
    bounds: RECT,
    snapshot: *mut u32,
    dimmed: *mut u32,
) -> bool {
    let screen = GetDC(ptr::null_mut());
    if screen.is_null() {
        return false;
    }
    let (w, h) = (bounds.right - bounds.left, bounds.bottom - bounds.top);
    let ok = BitBlt(
        dc,
        0,
        0,
        w,
        h,
        screen,
        bounds.left,
        bounds.top,
        SRCCOPY | CAPTUREBLT,
    ) != 0
        || BitBlt(dc, 0, 0, w, h, screen, bounds.left, bounds.top, SRCCOPY) != 0;
    ReleaseDC(ptr::null_mut(), screen);
    if ok {
        GdiFlush();
        qk_prepare_selection_pixels(snapshot, dimmed, w as usize * h as usize);
    }
    ok
}

fn add_rect(region: HRGN, temp: HRGN, rect: RECT) {
    if !empty(rect) {
        unsafe {
            SetRectRgn(temp, rect.left, rect.top, rect.right, rect.bottom);
            CombineRgn(region, region, temp, RGN_OR);
        }
    }
}

fn badge_bounds(selection: RECT, bounds: RECT, w: i32, h: i32, gap: i32) -> RECT {
    let (mut x, mut y) = (selection.left, selection.top - h - gap);
    if y < bounds.top + 4 {
        x += gap;
        y = selection.top + gap;
    }
    x = x.clamp(bounds.left + 4, (bounds.right - w - 4).max(bounds.left + 4));
    RECT {
        left: x,
        top: y,
        right: x + w,
        bottom: y + h,
    }
}

#[no_mangle]
extern "C" fn qk_badge_bounds(selection: RECT, screen: RECT, dpi: u32) -> RECT {
    if empty(selection) {
        return EMPTY;
    }
    badge_bounds(
        selection,
        screen,
        scale(96, dpi),
        scale(24, dpi),
        scale(6, dpi),
    )
}

#[no_mangle]
pub(crate) unsafe extern "C" fn qk_selection_invalidate(
    hwnd: HWND,
    region: HRGN,
    temp: HRGN,
    before: RECT,
    after: RECT,
    before_screen: RECT,
    after_screen: RECT,
    dpi: u32,
) {
    if (before.left, before.top, before.right, before.bottom)
        == (after.left, after.top, after.right, after.bottom)
    {
        return;
    }
    if region.is_null() || temp.is_null() {
        InvalidateRect(hwnd, ptr::null(), 0);
        return;
    }
    SetRectRgn(region, before.left, before.top, before.right, before.bottom);
    SetRectRgn(temp, after.left, after.top, after.right, after.bottom);
    CombineRgn(region, region, temp, RGN_XOR);
    let edge = scale(5, dpi).max(4);
    for r in [before, after] {
        if empty(r) {
            continue;
        }
        let (left, top, right, bottom) = (r.left - 1, r.top - 1, r.right + 1, r.bottom + 1);
        for area in [
            RECT {
                left,
                top,
                right,
                bottom: bottom.min(r.top + edge),
            },
            RECT {
                left,
                top: top.max(r.bottom - edge),
                right,
                bottom,
            },
            RECT {
                left,
                top,
                right: right.min(r.left + edge),
                bottom,
            },
            RECT {
                left: left.max(r.right - edge),
                top,
                right,
                bottom,
            },
        ] {
            add_rect(region, temp, area);
        }
    }
    for (selection, screen) in [(before, before_screen), (after, after_screen)] {
        if !empty(selection) {
            let b = qk_badge_bounds(selection, screen, dpi);
            let pad = scale(12, dpi);
            add_rect(
                region,
                temp,
                RECT {
                    left: b.left - pad,
                    top: b.top - pad,
                    right: b.right + pad,
                    bottom: b.bottom + pad,
                },
            );
        }
    }
    InvalidateRgn(hwnd, region, 0);
}

#[cfg(test)]
mod drag_tests {
    use super::*;
    use windows_sys::Win32::Foundation::POINT;

    fn dimensions(r: RECT) -> (i32, i32, i32, i32) {
        (r.left, r.top, r.right, r.bottom)
    }

    #[test]
    fn moving_keeps_selection_dimensions_at_desktop_edges() {
        let limits = RECT {
            left: 0,
            top: 0,
            right: 800,
            bottom: 600,
        };
        let before = RECT {
            left: 40,
            top: 70,
            right: 340,
            bottom: 270,
        };
        for dx in [-1000, -100, -1, 0, 1, 100, 1000] {
            for dy in [-1000, -100, 0, 100, 1000] {
                let after = qk_selection_nudge(before, dx, dy, false, limits);
                assert_eq!(after.right - after.left, 300);
                assert_eq!(after.bottom - after.top, 200);
                assert_eq!(after.left, (40 + dx).clamp(0, 500));
                assert_eq!(after.top, (70 + dy).clamp(0, 400));
            }
        }
    }

    #[test]
    fn three_pixel_motion_is_click_and_four_pixel_motion_begins_drag() {
        let limits = RECT {
            left: 0,
            top: 0,
            right: 800,
            bottom: 600,
        };
        let hover = RECT {
            left: 210,
            top: 110,
            right: 600,
            bottom: 400,
        };
        for dx in -8i32..=8 {
            for dy in -8i32..=8 {
                let anchor = POINT { x: 240, y: 170 };
                let endpoint = POINT {
                    x: anchor.x + dx,
                    y: anchor.y + dy,
                };
                let mut drag = Drag {
                    current: EMPTY,
                    original: EMPTY,
                    anchor,
                    edges: 0,
                    moving: false,
                    moved: false,
                };
                qk_selection_drag(&mut drag, endpoint, limits);
                let moved = dx.abs().max(dy.abs()) >= 4;
                assert_eq!(drag.moved, moved);
                let locked = qk_selection_finish(&mut drag, hover);
                assert_eq!(locked, !moved || (dx.abs() >= 4 && dy.abs() >= 4));
                if !moved {
                    assert_eq!(dimensions(drag.current), dimensions(hover));
                }
            }
        }
    }
}

#[repr(C)]
pub(crate) struct Selection {
    pub(crate) stage: i32,
    pub(crate) drag: Drag,
}
#[no_mangle]
pub(crate) extern "C" fn qk_start_selection(
    state: &mut Selection,
    anchor: windows_sys::Win32::Foundation::POINT,
    edges: i32,
    moving: bool,
) {
    state.stage = 1;
    state.drag = Drag {
        current: if moving || edges != 0 {
            state.drag.current
        } else {
            EMPTY
        },
        original: state.drag.current,
        anchor,
        edges,
        moving,
        moved: moving || edges != 0,
    };
}
#[no_mangle]
pub(crate) extern "C" fn qk_move_selection(
    state: &mut Selection,
    p: windows_sys::Win32::Foundation::POINT,
    limits: RECT,
) -> bool {
    let moved = state.drag.moved;
    qk_selection_drag(&mut state.drag, p, limits);
    !moved && state.drag.moved
}
#[no_mangle]
pub(crate) extern "C" fn qk_finish_selection(state: &mut Selection, hover: RECT) {
    state.stage = if qk_selection_finish(&mut state.drag, hover) {
        2
    } else {
        0
    };
}
#[no_mangle]
pub(crate) extern "C" fn qk_cancel_selection(state: &mut Selection, clear: bool) {
    if clear {
        state.drag.current = EMPTY;
        state.stage = 0;
    } else if state.stage == 1 {
        state.stage = if empty(state.drag.current) { 0 } else { 2 };
    }
}

#[repr(C)]
pub(crate) struct PointerClick {
    pub(crate) time: u64,
    pub(crate) point: windows_sys::Win32::Foundation::POINT,
}
#[no_mangle]
pub(crate) unsafe extern "C" fn qk_double_click(
    previous: &mut PointerClick,
    point: windows_sys::Win32::Foundation::POINT,
) -> bool {
    use windows_sys::Win32::{
        System::SystemInformation::GetTickCount64,
        UI::{
            Input::KeyboardAndMouse::GetDoubleClickTime,
            WindowsAndMessaging::{GetSystemMetrics, SM_CXDOUBLECLK, SM_CYDOUBLECLK},
        },
    };
    let time = GetTickCount64();
    let double = previous.time != 0
        && time.saturating_sub(previous.time) <= u64::from(GetDoubleClickTime())
        && point.x.abs_diff(previous.point.x) <= GetSystemMetrics(SM_CXDOUBLECLK) as u32
        && point.y.abs_diff(previous.point.y) <= GetSystemMetrics(SM_CYDOUBLECLK) as u32;
    *previous = PointerClick { time, point };
    double
}

impl Default for Selection {
    fn default() -> Self {
        unsafe { std::mem::zeroed() }
    }
}

impl Default for Drag {
    fn default() -> Self {
        unsafe { std::mem::zeroed() }
    }
}

impl Default for PointerClick {
    fn default() -> Self {
        unsafe { std::mem::zeroed() }
    }
}
