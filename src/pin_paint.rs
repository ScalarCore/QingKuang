use crate::{ffi::Wide, gdi, scroll_window::scale};
use std::{ptr, slice};
use windows_sys::{
    core::w,
    Win32::{
        Foundation::{HWND, POINT, SIZE},
        Graphics::{Gdi::*, GdiPlus::*},
        UI::WindowsAndMessaging::{UpdateLayeredWindow, ULW_ALPHA},
    },
};

#[no_mangle]
pub(crate) unsafe extern "C" fn qk_pin_scale(
    dc: HDC,
    source: *mut u32,
    w: i32,
    h: i32,
    dst_w: i32,
    dst_h: i32,
    hq: bool,
) -> bool {
    const RGB32: i32 = 0x0002_2009;
    let Some(stride) = w.checked_mul(4) else {
        return false;
    };
    let Some(image) = gdi::Owned::<GpImage>::make(GdipDisposeImage, |out| {
        GdipCreateBitmapFromScan0(w, h, stride, RGB32, source.cast(), out.cast())
    }) else {
        return false;
    };
    let Some(canvas) = gdi::canvas(dc) else {
        return false;
    };
    let g = canvas.ptr();
    let (mode, offset) = if hq {
        (
            InterpolationModeHighQualityBicubic,
            PixelOffsetModeHighQuality,
        )
    } else {
        (InterpolationModeLowQuality, PixelOffsetModeHalf)
    };
    GdipSetInterpolationMode(g, mode);
    GdipSetPixelOffsetMode(g, offset);
    let ok = GdipDrawImageRectI(g, image.ptr(), 0, 0, dst_w, dst_h) == Ok;
    GdiFlush();
    ok
}

fn status_badge(g: *mut GpGraphics, text: &[u16], h: i32, dpi: u32) -> Option<()> {
    let family = gdi::family(w!("Microsoft YaHei UI"))?;
    let px = scale(11, dpi) as f32;
    let font = gdi::font(&family, px, false)?;
    let bg = gdi::solid(0xd714_161a)?;
    let fg = gdi::solid(0xfaf5_f8fa)?;
    let mut bounds = gdi::rect(0., 0., 0., 0.);
    unsafe {
        GdipMeasureString(
            g,
            text.as_ptr(),
            text.len() as i32,
            font.ptr(),
            &gdi::rect(0., 0., 0., 0.),
            ptr::null_mut(),
            &mut bounds,
            ptr::null_mut(),
            ptr::null_mut(),
        );
        let pad = px * 0.5;
        let y = (h as f32 - bounds.Height - pad * 0.8 - 6.).max(6.);
        GdipSetSmoothingMode(g, SmoothingModeAntiAlias);
        GdipSetTextRenderingHint(g, TextRenderingHintAntiAliasGridFit);
        GdipFillRectangle(
            g,
            bg.ptr(),
            6.,
            y,
            bounds.Width + pad * 2.,
            bounds.Height + pad * 0.8,
        );
        GdipDrawString(
            g,
            text.as_ptr(),
            text.len() as i32,
            font.ptr(),
            &gdi::rect(6. + pad, y + pad * 0.4, 0., 0.),
            ptr::null_mut(),
            fg.ptr(),
        );
        GdipSetSmoothingMode(g, SmoothingModeNone);
    }
    Some(())
}

fn zoom_badge(g: *mut GpGraphics, zoom: f64) -> Option<()> {
    let family = gdi::family(w!("Segoe UI"))?;
    let font = gdi::font(&family, 12., true)?;
    let bg = gdi::solid(0xcd14_161a)?;
    let fg = gdi::solid(0xf5f5_f8fa)?;
    let units: Vec<_> = format!("{}%", (zoom * 100.).round() as i32)
        .encode_utf16()
        .collect();
    unsafe {
        GdipSetSmoothingMode(g, SmoothingModeAntiAlias);
        GdipFillRectangle(g, bg.ptr(), 6., 6., 46., 22.);
        GdipDrawString(
            g,
            units.as_ptr(),
            units.len() as i32,
            font.ptr(),
            &gdi::rect(11., 9., 0., 0.),
            ptr::null_mut(),
            fg.ptr(),
        );
    }
    Some(())
}

#[no_mangle]
pub(crate) unsafe extern "C" fn qk_pin_chrome(
    dc: HDC,
    w: i32,
    h: i32,
    focused: bool,
    badge: Wide,
    zoom: f64,
    show_zoom: bool,
    dpi: u32,
) {
    let Some(canvas) = gdi::canvas(dc) else {
        return;
    };
    let g = canvas.ptr();
    let border = if focused {
        0xe600_0000 | crate::theme::ACCENT
    } else {
        0xb494_a3b8
    };
    if let Some(pen) = gdi::pen(border, 1.) {
        GdipSetSmoothingMode(g, SmoothingModeNone);
        GdipDrawRectangle(g, pen.ptr(), 0., 0., (w - 1) as f32, (h - 1) as f32);
    }
    let text = badge.read();
    if !text.is_empty() {
        status_badge(g, text, h, dpi);
    }
    if show_zoom {
        zoom_badge(g, zoom);
    }
}

#[no_mangle]
pub(crate) unsafe extern "C" fn qk_present_layer(
    window: HWND,
    dc: HDC,
    pixels: *mut u32,
    size: SIZE,
    origin: POINT,
    opacity: u8,
) {
    GdiFlush();
    if !pixels.is_null() {
        let len = size.cx as usize * size.cy as usize;
        for pixel in slice::from_raw_parts_mut(pixels, len) {
            *pixel |= 0xff00_0000;
        }
    }
    let blend = BLENDFUNCTION {
        BlendOp: AC_SRC_OVER as u8,
        BlendFlags: 0,
        SourceConstantAlpha: opacity,
        AlphaFormat: AC_SRC_ALPHA as u8,
    };
    let input = POINT { x: 0, y: 0 };
    UpdateLayeredWindow(
        window,
        ptr::null_mut(),
        &origin,
        &size,
        dc,
        &input,
        0,
        &blend,
        ULW_ALPHA,
    );
}

#[repr(C)]
pub(crate) struct Zoom {
    pub(crate) zoom: f64,
    pub(crate) rectangle: windows_sys::Win32::Foundation::RECT,
    pub(crate) changed: bool,
}

#[no_mangle]
pub(crate) extern "C" fn qk_pin_zoom(
    zoom: f64,
    r: windows_sys::Win32::Foundation::RECT,
    image: SIZE,
    cursor: POINT,
    delta: i32,
) -> Zoom {
    let next = (zoom * 1.12f64.powf(f64::from(delta) / 120.)).clamp(0.15, 5.);
    if (next - zoom).abs() < 0.001 {
        return Zoom {
            zoom,
            rectangle: r,
            changed: false,
        };
    }
    let ratio = next / zoom;
    let left = cursor.x - (f64::from(cursor.x - r.left) * ratio).round() as i32;
    let top = cursor.y - (f64::from(cursor.y - r.top) * ratio).round() as i32;
    let width = ((f64::from(image.cx) * next).round() as i32).max(24);
    let height = ((f64::from(image.cy) * next).round() as i32).max(24);
    Zoom {
        zoom: if (next - 1.).abs() < 0.01 { 1. } else { next },
        rectangle: windows_sys::Win32::Foundation::RECT {
            left,
            top,
            right: left + width,
            bottom: top + height,
        },
        changed: true,
    }
}

#[no_mangle]
pub(crate) unsafe extern "C" fn qk_pin_opacity(hwnd: HWND, opacity: u8, delta: i32) -> u8 {
    let next = (i32::from(opacity) + if delta > 0 { 18 } else { -18 }).clamp(51, 255) as u8;
    let blend = BLENDFUNCTION {
        BlendOp: AC_SRC_OVER as u8,
        BlendFlags: 0,
        SourceConstantAlpha: next,
        AlphaFormat: AC_SRC_ALPHA as u8,
    };
    UpdateLayeredWindow(
        hwnd,
        ptr::null_mut(),
        ptr::null(),
        ptr::null(),
        ptr::null_mut(),
        ptr::null(),
        0,
        &blend,
        ULW_ALPHA,
    );
    next
}

#[no_mangle]
pub(crate) unsafe extern "C" fn qk_pin_menu(hwnd: HWND, annotating: bool) -> u32 {
    use windows_sys::Win32::UI::WindowsAndMessaging::*;
    let menu = CreatePopupMenu();
    if menu.is_null() {
        return 0;
    }
    let mut loc = POINT { x: 0, y: 0 };
    GetCursorPos(&mut loc);
    let check = if annotating { MF_CHECKED } else { 0 };
    use crate::{
        platform::windows::shortcuts::{label, Action},
        settings::tr,
    };
    let append = |id: usize, flags: u32, name: &str, hint: String| {
        let units: Vec<_> = format!("{name}\t{hint}")
            .encode_utf16()
            .chain([0])
            .collect();
        AppendMenuW(menu, MF_STRING | flags, id, units.as_ptr());
    };
    if crate::capture_host::can_return(hwnd) {
        append(106, 0, tr("返回截图编辑", "Back to editor"), "Esc".into());
    }
    append(101, check, tr("标注", "Annotate"), label(Action::Annotate));
    append(
        102,
        0,
        tr("复制图片", "Copy image"),
        label(Action::Command(11)),
    );
    append(
        105,
        0,
        tr("保存图片…", "Save image…"),
        label(Action::Command(8)),
    );
    append(
        103,
        0,
        tr("原始大小 (100%)", "Original size (100%)"),
        tr("中键", "Middle click").into(),
    );
    AppendMenuW(menu, MF_SEPARATOR, 0, ptr::null());
    append(
        104,
        0,
        tr("关闭贴图", "Close pin"),
        format!(
            "{} / {}",
            tr("双击", "Double click"),
            label(Action::Command(10))
        ),
    );
    SetForegroundWindow(hwnd);
    let result = TrackPopupMenu(
        menu,
        TPM_RETURNCMD | TPM_RIGHTBUTTON,
        loc.x,
        loc.y,
        0,
        hwnd,
        ptr::null(),
    );
    DestroyMenu(menu);
    result as u32
}
