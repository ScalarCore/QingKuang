use super::window::*;
use crate::scroll_window::{scale, Bitmap};
use windows_sys::Win32::{
    Foundation::{POINT, RECT},
    Graphics::Gdi::*,
};

// Odd pixel counts keep the crosshair on exactly the pixel used by the copy-color shortcut.
const COLS: i32 = 25;
const ROWS: i32 = 9;

pub(super) struct Picker {
    pub bounds: RECT,
    at: POINT,
    rgb: u32,
    cell: i32,
    row: i32,
}

impl Picker {
    pub fn new(image: &Bitmap, at: POINT, monitor: RECT, dpi: u32) -> Option<Self> {
        if !inside(rect(0, 0, image.w, image.h), at) {
            return None;
        }
        let rgb = image.pixels()[at.y as usize * image.w as usize + at.x as usize] & 0xffffff;
        let cell = scale(5, dpi).max(1);
        let row = scale(21, dpi);
        let w = COLS * cell + 2;
        let h = ROWS * cell + 2 * row + 2;
        let gap = scale(16, dpi);
        let axis = |pos: i32, low: i32, high: i32, length: i32| {
            let start = if pos + gap + length <= high {
                pos + gap
            } else {
                pos - gap - length
            };
            start.clamp(low, (high - length).max(low))
        };
        let x = axis(at.x, monitor.left, monitor.right, w);
        let y = axis(at.y, monitor.top, monitor.bottom, h);
        Some(Self {
            bounds: rect(x, y, w, h),
            at,
            rgb,
            cell,
            row,
        })
    }

    pub fn hex(&self) -> String {
        format!("#{:06X}", self.rgb)
    }

    pub unsafe fn paint(&self, dc: HDC, image: &Bitmap, offset: POINT, font: HFONT, hint: bool) {
        let brush = GetStockObject(DC_BRUSH);
        let fill = |r: RECT, color: u32| {
            SetDCBrushColor(dc, color);
            FillRect(dc, &r, brush);
        };
        let b = self.bounds;
        let (x, y, c) = (b.left + 1, b.top + 1, self.cell);
        fill(b, 0x777777);
        fill(inflate(b, -1), 0xffffff);
        // Crop the source and shift its destination at desktop edges; never
        // stretch a truncated neighbourhood to fill the entire preview.
        let src = rect(self.at.x - COLS / 2, self.at.y - ROWS / 2, COLS, ROWS);
        let clip = intersection(src, rect(0, 0, image.w, image.h));
        SetStretchBltMode(dc, COLORONCOLOR);
        StretchBlt(
            dc,
            x + (clip.left - src.left) * c,
            y + (clip.top - src.top) * c,
            size(clip).cx * c,
            size(clip).cy * c,
            image.dc,
            clip.left,
            clip.top,
            size(clip).cx,
            size(clip).cy,
            SRCCOPY,
        );
        let cx = x + COLS / 2 * c;
        let cy = y + ROWS / 2 * c;
        let crosshair = crate::theme::rgb(crate::theme::ACCENT);
        for i in [0, 1] {
            fill(
                rect(x + i * (COLS / 2 + 1) * c, cy + c / 2, COLS / 2 * c, 1),
                crosshair,
            );
            fill(
                rect(cx + c / 2, y + i * (ROWS / 2 + 1) * c, 1, ROWS / 2 * c),
                crosshair,
            );
        }
        SetDCBrushColor(dc, 0x111111);
        FrameRect(dc, &inflate(rect(cx, cy, c, c), 1), brush);
        SetDCBrushColor(dc, 0xffffff);
        FrameRect(dc, &inflate(rect(cx, cy, c, c), 2), brush);
        let top = y + ROWS * c;
        let pad = self.row / 5;
        let swatch = rect(x + pad, top + pad, self.row - 2 * pad, self.row - 2 * pad);
        fill(inflate(swatch, 1), 0xc8c8c8);
        fill(swatch, self.rgb.swap_bytes() >> 8);
        if !font.is_null() {
            SelectObject(dc, font);
        }
        SetBkMode(dc, TRANSPARENT as i32);
        let text = |s: &str, mut r: RECT, align: u32, color: u32| {
            let wide: Vec<_> = s.encode_utf16().collect();
            SetTextColor(dc, color);
            DrawTextW(
                dc,
                wide.as_ptr(),
                wide.len() as i32,
                &mut r,
                DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | align,
            );
        };
        let mut line = rect(x + self.row, top, COLS * c - self.row - pad, self.row);
        text(&self.hex(), line, DT_LEFT, 0x212121);
        let key = super::shortcuts::label(super::shortcuts::Action::Color);
        let mut extent = windows_sys::Win32::Foundation::SIZE { cx: 0, cy: 0 };
        let both: Vec<_> = format!("{}  {key}", self.hex()).encode_utf16().collect();
        GetTextExtentPoint32W(dc, both.as_ptr(), both.len() as i32, &mut extent);
        if hint && extent.cx <= line.right - line.left {
            text(&key, line, DT_RIGHT, 0x676767);
        }
        let pt = add(offset, self.at);
        line.left = x + pad;
        text(
            &format!("X {}    Y {}", pt.x, pt.y),
            shift(line, point(0, self.row)),
            DT_CENTER,
            0x505050,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn original_rgb_and_edge_placement() {
        let mut image = Bitmap::default();
        assert!(image.make(800, 600));
        image.pixels_mut().fill(0xffb0749f);
        let screen = rect(0, 0, 800, 600);
        for dpi in [96, 120, 144, 192, 240] {
            for p in [
                point(0, 0),
                point(799, 599),
                point(0, 599),
                point(799, 0),
                point(400, 300),
            ] {
                let picker = Picker::new(&image, p, screen, dpi).unwrap();
                assert_eq!(picker.hex(), "#B0749F");
                let b = picker.bounds;
                assert!(b.left >= 0 && b.top >= 0 && b.right <= 800 && b.bottom <= 600);
                assert!(!inside(b, p));
            }
        }
        assert!(Picker::new(&image, point(-1, 0), screen, 96).is_none());
        assert!(Picker::new(&image, point(800, 0), screen, 96).is_none());
    }
}
