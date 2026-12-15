use std::{
    ffi::c_void,
    slice, thread,
    time::{Duration, Instant},
};
use windows::{
    core::{h, Interface, HSTRING},
    Foundation::AsyncStatus,
    Globalization::Language,
    Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap},
    Media::Ocr::OcrEngine,
    Storage::Streams::Buffer,
    Win32::System::WinRT::{
        IBufferByteAccess, RoInitialize, RoUninitialize, RO_INIT_MULTITHREADED,
    },
};
use windows_sys::Win32::Foundation::RECT;

struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe {
            RoUninitialize();
        }
    }
}

struct Image<'a> {
    pixels: &'a [u32],
    w: usize,
    h: usize,
}

fn gray(pixel: u32) -> u32 {
    let [b, g, r, _] = pixel.to_le_bytes().map(u32::from);
    (77 * r + 150 * g + 29 * b + 128) >> 8
}

fn axis(source: usize, target: usize) -> Vec<(usize, usize, u32)> {
    (0..target)
        .map(|i| {
            let exact = ((i as f64 + 0.5) * source as f64 / target as f64 - 0.5)
                .clamp(0.0, source as f64 - 1.0);
            let low = exact as usize;
            (
                low,
                (low + 1).min(source - 1),
                ((exact - low as f64) * 256.0).round() as u32,
            )
        })
        .collect()
}

const PAD: usize = 16;

impl Image<'_> {
    fn row(&self, y: usize) -> &[u32] {
        &self.pixels[y * self.w..(y + 1) * self.w]
    }

    fn border_gray(&self) -> u8 {
        let horizontal: u64 = self
            .row(0)
            .iter()
            .chain(self.row(self.h - 1))
            .map(|&p| u64::from(gray(p)))
            .sum();
        let vertical: u64 = self
            .pixels
            .chunks_exact(self.w)
            .map(|row| u64::from(gray(row[0]) + gray(row[self.w - 1])))
            .sum();
        ((horizontal + vertical) / (2 * (self.w + self.h)) as u64) as u8
    }

    fn fill(
        &self,
        dest: &mut [u8],
        scaled_w: usize,
        scaled_h: usize,
        canceled: &impl Fn() -> bool,
    ) -> bool {
        dest.fill(self.border_gray());
        let stride = scaled_w + 2 * PAD;
        let xs = axis(self.w, scaled_w);
        for (y, (low, high, wy)) in axis(self.h, scaled_h).into_iter().enumerate() {
            if canceled() {
                return false;
            }
            let (top, bottom) = (self.row(low), self.row(high));
            let out = &mut dest[(y + PAD) * stride + PAD..][..scaled_w];
            for (out, &(x0, x1, wx)) in out.iter_mut().zip(&xs) {
                let a = gray(top[x0]) * (256 - wx) + gray(top[x1]) * wx;
                let b = gray(bottom[x0]) * (256 - wx) + gray(bottom[x1]) * wx;
                *out = ((a * (256 - wy) + b * wy + 32768) >> 16) as u8;
            }
        }
        true
    }
}

struct Word {
    text: HSTRING,
    bounds: RECT,
}

enum Recognition {
    NoLanguage,
    Found(Vec<Vec<Word>>),
}

fn recognize(image: Image<'_>, canceled: impl Fn() -> bool) -> Option<Recognition> {
    unsafe {
        RoInitialize(RO_INIT_MULTITHREADED).ok()?;
    }
    let _apartment = Apartment;
    let engine = Language::CreateLanguage(h!("zh-Hans-CN"))
        .and_then(|language| OcrEngine::TryCreateFromLanguage(&language))
        .or_else(|_| OcrEngine::TryCreateFromUserProfileLanguages());
    let Ok(engine) = engine else {
        return Some(Recognition::NoLanguage);
    };
    let limit = OcrEngine::MaxImageDimension()
        .ok()?
        .checked_sub((2 * PAD) as u32)?;
    if limit == 0 {
        return None;
    }
    let scale = (f64::from(limit) / image.w.max(image.h) as f64).min(2.0);
    let dims = |source: usize| (source as f64 * scale).round().max(1.0) as usize;
    let (w, h) = (dims(image.w), dims(image.h));
    let (full_w, full_h) = (w + PAD * 2, h + PAD * 2);
    let len = u32::try_from(full_w.checked_mul(full_h)?).ok()?;
    let buffer = Buffer::Create(len).ok()?;
    let raw = unsafe { buffer.cast::<IBufferByteAccess>().ok()?.Buffer().ok()? };
    if raw.is_null() {
        return None;
    }
    // The WinRT buffer allocated len bytes and stays alive through the copy.
    let pixels = unsafe { slice::from_raw_parts_mut(raw, len as usize) };
    if !image.fill(pixels, w, h, &canceled) {
        return None;
    }
    buffer.SetLength(len).ok()?;
    let bitmap = SoftwareBitmap::CreateCopyFromBuffer(
        &buffer,
        BitmapPixelFormat::Gray8,
        full_w as i32,
        full_h as i32,
    )
    .ok()?;
    let pending = engine.RecognizeAsync(&bitmap).ok()?;
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        match pending.Status().ok()? {
            AsyncStatus::Completed => break,
            AsyncStatus::Started => {
                if canceled() || Instant::now() >= deadline {
                    let _ = pending.Cancel();
                    return None;
                }
                thread::sleep(Duration::from_millis(5));
            }
            _ => return None,
        }
    }
    let lines = pending.GetResults().ok()?.Lines().ok()?;
    let mut output = Vec::new();
    let unscale = |value: f32, max: usize| {
        ((f64::from(value - PAD as f32) / scale).round() as i32).clamp(0, max as i32)
    };
    for i in 0..lines.Size().ok()? {
        let words = lines.GetAt(i).ok()?.Words().ok()?;
        let mut output_line = Vec::new();
        for k in 0..words.Size().ok()? {
            let word = words.GetAt(k).ok()?;
            let text = word.Text().ok()?;
            let box_ = word.BoundingRect().ok()?;
            if text.is_empty() {
                continue;
            }
            let left = unscale(box_.X, image.w);
            let top = unscale(box_.Y, image.h);
            let right = unscale(box_.X + box_.Width, image.w).max(left + 1);
            let bottom = unscale(box_.Y + box_.Height, image.h).max(top + 1);
            output_line.push(Word {
                text,
                bounds: RECT {
                    left,
                    top,
                    right,
                    bottom,
                },
            });
        }
        if !output_line.is_empty() {
            output.push(output_line);
        }
    }
    Some(Recognition::Found(output))
}

type Cancel = extern "C" fn(*const c_void) -> bool;
type WordOutput = extern "C" fn(*mut c_void, bool, RECT, *const u16, usize) -> bool;

#[no_mangle]
pub(crate) unsafe extern "C" fn qk_windows_ocr(
    pixels: *const u32,
    w: i32,
    h: i32,
    canceled: Cancel,
    flag: *const c_void,
    output: WordOutput,
    context: *mut c_void,
) -> i32 {
    if pixels.is_null() || w <= 0 || h <= 0 {
        return 0;
    }
    let (w, h) = (w as usize, h as usize);
    let Some(count) = w
        .checked_mul(h)
        .filter(|&n| n <= isize::MAX as usize / size_of::<u32>())
    else {
        return 0;
    };
    let image = Image {
        pixels: unsafe { slice::from_raw_parts(pixels, count) },
        w,
        h,
    };
    match recognize(image, || canceled(flag)) {
        None => 0, // Failed
        Some(Recognition::NoLanguage) => 1,
        Some(Recognition::Found(lines)) if lines.is_empty() => 2, // NoText
        Some(Recognition::Found(lines)) => {
            for line in lines {
                for (i, word) in line.iter().enumerate() {
                    let text = word.text.as_wide();
                    if !output(context, i == 0, word.bounds, text.as_ptr(), text.len()) {
                        return 0;
                    }
                }
            }
            3 // Found
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grayscale_preserves_original_bgra_intensity_and_padding() {
        let image = Image {
            pixels: &[0x000000ff, 0x00ff0000, 0x0000ff00, 0x00ffffff],
            w: 2,
            h: 2,
        };
        let mut buffer = vec![0; 34 * 34];
        assert!(image.fill(&mut buffer, 2, 2, &|| false));
        assert_eq!(buffer[0], 127);
        assert_eq!(&buffer[16 * 34 + 16..][..2], [29, 77]);
        assert_eq!(&buffer[17 * 34 + 16..][..2], [149, 255]);
        assert!(!image.fill(&mut buffer, 2, 2, &|| true));
    }
}
