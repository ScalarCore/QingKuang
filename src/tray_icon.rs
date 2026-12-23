use crate::{gdi, scroll_window::Bitmap};
use std::ptr;
use windows_sys::Win32::{
    Graphics::{Gdi::*, GdiPlus::*},
    UI::WindowsAndMessaging::*,
};

/// The application logo: a rounded frame with a tail, reading as "Q" for Qing.
/// assets/qingkuang.ico uses the same proportions.
fn glyph(bitmap: &Bitmap) -> Option<()> {
    let canvas = gdi::canvas(bitmap.dc)?;
    let g = canvas.ptr();
    let s = bitmap.w as f32;
    let tile = gdi::rounded(gdi::rect(s * 0.03, s * 0.03, s * 0.94, s * 0.94), s * 0.23)?;
    let gradient = gdi::Owned::make(GdipDeleteBrush, |out| unsafe {
        GdipCreateLineBrush(
            &PointF { X: 0., Y: 0. },
            &PointF { X: s, Y: s },
            0xff4f_8dff,
            0xff11_52d6,
            WrapModeTile,
            out.cast(),
        )
    })?;
    let width = (s * 0.105).max(1.8);
    let frame = gdi::rounded(gdi::rect(s * 0.23, s * 0.23, s * 0.48, s * 0.48), s * 0.16)?;
    let white = gdi::pen(0xffff_ffff, width)?;
    // A blue gap keeps the tail apart from the frame.
    let gap = gdi::pen(0xff1f_62e2, width * 2.1)?;
    let tail = gdi::pen(0xffff_c53d, width)?;
    unsafe {
        GdipSetSmoothingMode(g, SmoothingModeAntiAlias);
        GdipSetPixelOffsetMode(g, PixelOffsetModeHighQuality);
        GdipFillPath(g, gradient.ptr(), tile.ptr());
        GdipSetPenLineJoin(white.ptr(), LineJoinRound);
        GdipDrawPath(g, white.ptr(), frame.ptr());
        for pen in [&gap, &tail] {
            GdipSetPenStartCap(pen.ptr(), LineCapRound);
            GdipSetPenEndCap(pen.ptr(), LineCapRound);
            GdipDrawLine(g, pen.ptr(), s * 0.59, s * 0.59, s * 0.78, s * 0.78);
        }
        GdiFlush();
    }
    Some(())
}
#[no_mangle]
pub(crate) unsafe extern "C" fn qk_tray_icon(size: i32) -> HICON {
    let fallback = || LoadIconW(ptr::null_mut(), IDI_APPLICATION);
    let mut bitmap = Bitmap::default();
    if !bitmap.make(size, size) {
        return fallback();
    }
    bitmap.pixels_mut().fill(0);
    if glyph(&bitmap).is_none() {
        return fallback();
    }
    let mask = CreateBitmap(size, size, 1, 1, ptr::null());
    let icon = CreateIconIndirect(&ICONINFO {
        fIcon: 1,
        xHotspot: 0,
        yHotspot: 0,
        hbmMask: mask,
        hbmColor: bitmap.handle(),
    });
    if !mask.is_null() {
        DeleteObject(mask);
    }
    if icon.is_null() {
        fallback()
    } else {
        icon
    }
}
