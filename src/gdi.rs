use std::{ptr, ptr::NonNull};
use windows_sys::{
    core::PCWSTR,
    Win32::Graphics::{Gdi::HDC, GdiPlus::*},
};

pub(crate) struct Owned<T>(NonNull<T>, unsafe extern "system" fn(*mut T) -> Status);

impl<T> Owned<T> {
    pub(crate) fn make(
        release: unsafe extern "system" fn(*mut T) -> Status,
        create: impl FnOnce(*mut *mut T) -> Status,
    ) -> Option<Self> {
        let mut pointer = ptr::null_mut();
        let status = create(&mut pointer);
        let value = NonNull::new(pointer).map(|pointer| Self(pointer, release));
        if status == Ok {
            value
        } else {
            None
        }
    }

    pub(crate) fn ptr(&self) -> *mut T {
        self.0.as_ptr()
    }
}

impl<T> Drop for Owned<T> {
    fn drop(&mut self) {
        unsafe {
            (self.1)(self.ptr());
        }
    }
}

pub(crate) fn solid(argb: u32) -> Option<Owned<GpBrush>> {
    Owned::make(GdipDeleteBrush, |out| unsafe {
        GdipCreateSolidFill(argb, out.cast())
    })
}

pub(crate) fn pen(argb: u32, width: f32) -> Option<Owned<GpPen>> {
    Owned::make(GdipDeletePen, |out| unsafe {
        GdipCreatePen1(argb, width, UnitWorld, out)
    })
}

pub(crate) fn canvas(dc: HDC) -> Option<Owned<GpGraphics>> {
    Owned::make(GdipDeleteGraphics, |out| unsafe {
        GdipCreateFromHDC(dc, out)
    })
}

pub(crate) fn family(name: PCWSTR) -> Option<Owned<GpFontFamily>> {
    Owned::make(GdipDeleteFontFamily, |out| unsafe {
        GdipCreateFontFamilyFromName(name, ptr::null_mut(), out)
    })
}

pub(crate) fn font(family: &Owned<GpFontFamily>, pixels: f32, bold: bool) -> Option<Owned<GpFont>> {
    let weight = if bold {
        FontStyleBold
    } else {
        FontStyleRegular
    };
    Owned::make(GdipDeleteFont, |out| unsafe {
        GdipCreateFont(family.ptr(), pixels, weight, UnitPixel, out)
    })
}

pub(crate) fn typographic(trailing: bool) -> Option<Owned<GpStringFormat>> {
    let format = Owned::make(GdipDeleteStringFormat, |out| unsafe {
        GdipStringFormatGetGenericTypographic(out)
    })?;
    if trailing {
        let mut flags = 0;
        unsafe {
            GdipGetStringFormatFlags(format.ptr(), &mut flags);
            GdipSetStringFormatFlags(format.ptr(), flags | StringFormatFlagsMeasureTrailingSpaces);
        }
    }
    Some(format)
}

pub(crate) fn rect(x: f32, y: f32, width: f32, height: f32) -> RectF {
    RectF {
        X: x,
        Y: y,
        Width: width,
        Height: height,
    }
}

pub(crate) fn rounded(r: RectF, radius: f32) -> Option<Owned<GpPath>> {
    let path = Owned::make(GdipDeletePath, |out| unsafe {
        GdipCreatePath(FillModeAlternate, out)
    })?;
    let d = (radius * 2.0).min(r.Width.min(r.Height));
    unsafe {
        if d <= 0.5 {
            GdipAddPathRectangle(path.ptr(), r.X, r.Y, r.Width, r.Height);
        } else {
            for (x, y, start) in [
                (r.X, r.Y, 180.0),
                (r.X + r.Width - d, r.Y, 270.0),
                (r.X + r.Width - d, r.Y + r.Height - d, 0.0),
                (r.X, r.Y + r.Height - d, 90.0),
            ] {
                GdipAddPathArc(path.ptr(), x, y, d, d, start, 90.0);
            }
            GdipClosePathFigure(path.ptr());
        }
    }
    Some(path)
}

pub(crate) fn pargb(pixels: *mut u32, w: i32, h: i32) -> Option<Owned<GpImage>> {
    const PIXEL_FORMAT_32BPP_PARGB: i32 = 0x000e_200b;
    let stride = w.checked_mul(4)?;
    Owned::make(GdipDisposeImage, |out| unsafe {
        GdipCreateBitmapFromScan0(
            w,
            h,
            stride,
            PIXEL_FORMAT_32BPP_PARGB,
            pixels.cast(),
            out.cast(),
        )
    })
}
