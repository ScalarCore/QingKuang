use crate::{gdi, scroll_window::Bitmap};
use std::ptr;
use windows_sys::Win32::{
    Graphics::{Gdi::*, GdiPlus::*},
    UI::WindowsAndMessaging::*,
};

fn glyph(bitmap: &Bitmap) -> Option<()> {
    let canvas = gdi::canvas(bitmap.dc)?;
    let g = canvas.ptr();
    let s = bitmap.w as f32;
    let shape = gdi::rounded(gdi::rect(1., 1., s - 2., s - 2.), s * 0.24)?;
    let gradient = gdi::Owned::make(GdipDeleteBrush, |out| unsafe {
        GdipCreateLineBrush(
            &PointF { X: 0., Y: 0. },
            &PointF { X: s, Y: s },
            0xff16_77ff,
            0xff0e_a5e9,
            WrapModeTile,
            out.cast(),
        )
    })?;
    let pen = gdi::pen(0xffff_ffff, (s * 0.085).max(1.8))?;
    unsafe {
        GdipSetSmoothingMode(g, SmoothingModeAntiAlias);
        GdipSetPixelOffsetMode(g, PixelOffsetModeHighQuality);
        GdipFillPath(g, gradient.ptr(), shape.ptr());
        GdipSetPenStartCap(pen.ptr(), LineCapRound);
        GdipSetPenEndCap(pen.ptr(), LineCapRound);
        let m = s * 0.24;
        let k = s * 0.20;
        for ((x1, y1), (x2, y2)) in [
            ((m, m + k), (m, m)),
            ((m, m), (m + k, m)),
            ((s - m - k, m), (s - m, m)),
            ((s - m, m), (s - m, m + k)),
            ((m, s - m - k), (m, s - m)),
            ((m, s - m), (m + k, s - m)),
            ((s - m - k, s - m), (s - m, s - m)),
            ((s - m, s - m - k), (s - m, s - m)),
        ] {
            GdipDrawLine(g, pen.ptr(), x1, y1, x2, y2);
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
