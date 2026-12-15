use crate::{
    gdi,
    scroll_window::{scale, Bitmap},
};
use windows_sys::{core::w, Win32::Graphics::GdiPlus::*};

pub(crate) fn draw_preview(
    target: &Bitmap,
    source: Option<&Bitmap>,
    dpi: u32,
    hint: i32,
) -> Option<()> {
    let image = gdi::pargb(target.pixels, target.w, target.h)?;
    let canvas = gdi::Owned::make(GdipDeleteGraphics, |out| unsafe {
        GdipGetImageGraphicsContext(image.ptr(), out)
    })?;
    let g = canvas.ptr();
    let pad = scale(6, dpi);
    let rad = pad as f32;
    let width = (target.w - pad * 2).max(1) as f32;
    let height = (target.h - pad * 2).max(1) as f32;
    let card = gdi::rounded(gdi::rect(rad, rad, width, height), rad)?;
    let shadow = gdi::rounded(gdi::rect(rad, rad + 2., width, height), rad)?;
    let shadow_color = gdi::solid(0x300f_172a)?;
    let white = gdi::solid(0xffff_ffff)?;
    let border = gdi::pen(0xffc4_cbd6, 1.0)?;
    unsafe {
        GdipSetSmoothingMode(g, SmoothingModeAntiAlias);
        GdipSetPixelOffsetMode(g, PixelOffsetModeHighQuality);
        GdipFillPath(g, shadow_color.ptr(), shadow.ptr());
        GdipFillPath(g, white.ptr(), card.ptr());
        if let Some(source) = source {
            let preview = gdi::pargb(source.pixels, source.w, source.h)?;
            let pos = pad + 2;
            let clip = gdi::rounded(
                gdi::rect(pos as f32, pos as f32, source.w as f32, source.h as f32),
                (rad - 2.).max(2.),
            )?;
            let mut saved = 0;
            if GdipSaveGraphics(g, &mut saved) == Ok {
                GdipSetClipPath(g, clip.ptr(), CombineModeReplace);
                GdipDrawImageRectI(g, preview.ptr(), pos, pos, source.w, source.h);
                GdipRestoreGraphics(g, saved);
            }
        }
        GdipDrawPath(g, border.ptr(), card.ptr());
        if hint != 0 {
            let label = if hint == 2 {
                if crate::settings::english() {
                    w!("Limit reached")
                } else {
                    w!("已达长度上限")
                }
            } else {
                if crate::settings::english() {
                    w!("Scroll back")
                } else {
                    w!("请稍微回滚")
                }
            };
            let pill_h = scale(26, dpi) as f32;
            let pill = gdi::rect(
                2. * rad,
                (2. * rad).max(height - pill_h),
                (width - 2. * rad).max(40.),
                pill_h,
            );
            let path = gdi::rounded(pill, rad)?;
            let background = gdi::solid(0xe118_1c24)?;
            GdipFillPath(g, background.ptr(), path.ptr());
            let family = gdi::family(w!("Microsoft YaHei UI"))?;
            let font = gdi::font(&family, scale(12, dpi) as f32, false)?;
            let format = gdi::Owned::make(GdipDeleteStringFormat, |out| {
                GdipCreateStringFormat(0, 0, out)
            })?;
            GdipSetStringFormatAlign(format.ptr(), StringAlignmentCenter);
            GdipSetStringFormatLineAlign(format.ptr(), StringAlignmentCenter);
            GdipSetTextRenderingHint(g, TextRenderingHintAntiAliasGridFit);
            GdipDrawString(g, label, -1, font.ptr(), &pill, format.ptr(), white.ptr());
        }
    }
    Some(())
}
