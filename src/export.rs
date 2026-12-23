use crate::ffi::Wide;
use std::{
    cell::RefCell,
    ffi::c_void,
    mem::{size_of, zeroed},
    ptr, slice, thread,
    time::Duration,
};
use windows_sys::{
    core::{w, GUID},
    Win32::{
        Foundation::{GlobalFree, HGLOBAL, HWND, MAX_PATH, SYSTEMTIME},
        Graphics::{Gdi::*, GdiPlus::*},
        System::{
            DataExchange::*,
            Memory::*,
            Ole::{CF_BITMAP, CF_DIB, CF_UNICODETEXT},
            SystemInformation::GetLocalTime,
        },
        UI::Controls::Dialogs::*,
    },
};

struct Clipboard;
impl Clipboard {
    fn open(owner: HWND, attempts: usize) -> Option<Self> {
        for attempt in 0..attempts {
            if attempt != 0 {
                thread::sleep(Duration::from_millis(5));
            }
            if unsafe { OpenClipboard(owner) } != 0 {
                return Some(Self);
            }
        }
        None
    }

    fn publish(&self, format: u16, mut data: Allocation) -> bool {
        unsafe {
            if EmptyClipboard() == 0 || SetClipboardData(u32::from(format), data.0.cast()).is_null()
            {
                return false;
            }
        }
        // Ownership transfers to Windows after SetClipboardData succeeds.
        data.0 = ptr::null_mut();
        true
    }
}
impl Drop for Clipboard {
    fn drop(&mut self) {
        unsafe {
            CloseClipboard();
        }
    }
}

struct Allocation(HGLOBAL);
impl Allocation {
    fn new(bytes: usize) -> Option<Self> {
        let handle = unsafe { GlobalAlloc(GMEM_MOVEABLE, bytes) };
        (!handle.is_null()).then_some(Self(handle))
    }

    fn fill(&mut self, fill: impl FnOnce(*mut u8)) -> bool {
        unsafe {
            let data = GlobalLock(self.0);
            if data.is_null() {
                return false;
            }
            fill(data.cast());
            GlobalUnlock(self.0);
        }
        true
    }
}
impl Drop for Allocation {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                GlobalFree(self.0);
            }
        }
    }
}

fn dimensions(w: i32, h: i32) -> Option<(usize, usize)> {
    if w <= 0 || h <= 0 {
        return None;
    }
    let count = (w as usize).checked_mul(h as usize)?;
    let bytes = count.checked_mul(size_of::<u32>())?;
    (bytes <= isize::MAX as usize).then_some((count, bytes))
}

pub(crate) fn write_dib(pixels: &[u32], w: i32, h: i32, destination: &mut [u8]) {
    let mut header: BITMAPINFOHEADER = unsafe { zeroed() };
    header.biSize = size_of::<BITMAPINFOHEADER>() as u32;
    header.biWidth = w;
    header.biHeight = h;
    header.biPlanes = 1;
    header.biBitCount = 32;
    header.biCompression = BI_RGB;
    // Header and every pixel are fully initialized. CF_DIB is bottom-up.
    unsafe {
        ptr::write_unaligned(destination.as_mut_ptr().cast(), header);
    }
    let output = &mut destination[size_of::<BITMAPINFOHEADER>()..];
    for (row, source) in pixels.chunks_exact(w as usize).rev().enumerate() {
        for (dst, pixel) in output[row * w as usize * 4..]
            .chunks_exact_mut(4)
            .zip(source)
        {
            dst.copy_from_slice(&(pixel | 0xff000000).to_le_bytes());
        }
    }
}

#[no_mangle]
pub(crate) unsafe extern "C" fn qk_copy_bitmap(
    owner: HWND,
    pixels: *const u32,
    w: i32,
    h: i32,
) -> bool {
    let Some((count, bytes)) = dimensions(w, h).filter(|_| !pixels.is_null()) else {
        return false;
    };
    let Some(bytes) = bytes.checked_add(size_of::<BITMAPINFOHEADER>()) else {
        return false;
    };
    let Some(mut data) = Allocation::new(bytes) else {
        return false;
    };
    unsafe {
        GdiFlush();
    }
    if !data.fill(|dst| unsafe {
        write_dib(
            slice::from_raw_parts(pixels, count),
            w,
            h,
            slice::from_raw_parts_mut(dst, bytes),
        );
    }) {
        return false;
    }
    Clipboard::open(owner, 6).is_some_and(|clipboard| clipboard.publish(CF_DIB, data))
}

#[no_mangle]
unsafe extern "C" fn qk_copy_text(owner: HWND, text: Wide) -> bool {
    copy_text(owner, unsafe { text.read() })
}

#[no_mangle]
unsafe extern "C" fn qk_copy_export_text(owner: HWND, text: crate::ffi::Wide) -> bool {
    copy_text(owner, text.read())
}

pub(crate) fn copy_text(owner: HWND, text: &[u16]) -> bool {
    let Some(size) = text.len().checked_add(1).and_then(|n| n.checked_mul(2)) else {
        return false;
    };
    let Some(mut data) = Allocation::new(size) else {
        return false;
    };
    if !data.fill(|dst| unsafe {
        ptr::copy_nonoverlapping(text.as_ptr(), dst.cast(), text.len());
        dst.cast::<u16>().add(text.len()).write(0);
    }) {
        return false;
    }
    Clipboard::open(owner, 1).is_some_and(|clipboard| clipboard.publish(CF_UNICODETEXT, data))
}

#[repr(C)]
pub(crate) struct Destination {
    pub(crate) dc: HDC,
    pub(crate) pixels: *mut u32,
}
type AllocateBitmap = extern "C" fn(*mut c_void, i32, i32) -> Destination;

#[no_mangle]
pub(crate) extern "C" fn qk_load_bitmap(
    owner: HWND,
    context: *mut c_void,
    allocate: AllocateBitmap,
) -> bool {
    let Some(_clipboard) = Clipboard::open(owner, 1) else {
        return false;
    };
    unsafe {
        let bitmap = GetClipboardData(u32::from(CF_BITMAP));
        if bitmap.is_null() {
            return false;
        }
        let mut info: BITMAP = zeroed();
        if GetObjectW(
            bitmap,
            size_of::<BITMAP>() as i32,
            (&mut info as *mut BITMAP).cast(),
        ) == 0
        {
            return false;
        }
        let Some((count, _)) = dimensions(info.bmWidth, info.bmHeight) else {
            return false;
        };
        let target = allocate(context, info.bmWidth, info.bmHeight);
        if target.dc.is_null() || target.pixels.is_null() {
            return false;
        }
        let dc = CreateCompatibleDC(ptr::null_mut());
        if dc.is_null() {
            return false;
        }
        let prior = SelectObject(dc, bitmap);
        let selected = !prior.is_null() && prior as isize != -1;
        let ok = selected
            && BitBlt(
                target.dc,
                0,
                0,
                info.bmWidth,
                info.bmHeight,
                dc,
                0,
                0,
                SRCCOPY,
            ) != 0;
        if selected {
            SelectObject(dc, prior);
        }
        DeleteDC(dc);
        if ok {
            GdiFlush();
            for pixel in slice::from_raw_parts_mut(target.pixels, count) {
                *pixel |= 0xff000000;
            }
        }
        ok
    }
}

thread_local! {
    static LAST_SAVE: RefCell<Vec<u16>> = const { RefCell::new(Vec::new()) };
}

fn jpeg_extension(path: &[u16], default: bool) -> bool {
    let tail = path.get(path.len().saturating_sub(4)..).unwrap_or_default();
    let ascii: Vec<_> = tail
        .iter()
        .map(|&unit| u8::try_from(unit).unwrap_or(0).to_ascii_lowercase())
        .collect();
    match ascii.as_slice() {
        b".jpg" | b"jpeg" => true,
        b".png" => false,
        _ => default,
    }
}

fn encoder(jpeg: bool) -> Option<GUID> {
    let expected: &[u16] = if jpeg {
        &[105, 109, 97, 103, 101, 47, 106, 112, 101, 103, 0]
    } else {
        &[105, 109, 97, 103, 101, 47, 112, 110, 103, 0]
    };
    unsafe {
        let (mut count, mut bytes) = (0, 0);
        if GdipGetImageEncodersSize(&mut count, &mut bytes) != Ok
            || bytes == 0
            || count as usize * size_of::<ImageCodecInfo>() > bytes as usize
        {
            return None;
        }
        let mut buffer = vec![0usize; (bytes as usize).div_ceil(size_of::<usize>())];
        let codecs = buffer.as_mut_ptr().cast::<ImageCodecInfo>();
        if GdipGetImageEncoders(count, bytes, codecs) != Ok {
            return None;
        }
        slice::from_raw_parts(codecs, count as usize)
            .iter()
            .find_map(|codec| {
                let mime = codec.MimeType;
                if mime.is_null() {
                    return None;
                }
                // Read through the first terminator. The codec supplies a live UTF-16 string.
                let same = expected
                    .iter()
                    .enumerate()
                    .all(|(i, &unit)| *mime.add(i) == unit);
                same.then_some(codec.Clsid)
            })
    }
}

pub(crate) fn encode(path: &[u16], pixels: *const u32, w: i32, h: i32, jpeg: bool) -> bool {
    let Some(stride) = w.checked_mul(4) else {
        return false;
    };
    let Some(clsid) = encoder(jpeg) else {
        return false;
    };
    unsafe {
        GdiFlush();
        let mut image = ptr::null_mut();
        const RGB32: i32 = 0x00022009;
        if GdipCreateBitmapFromScan0(w, h, stride, RGB32, pixels.cast(), &mut image) != Ok {
            return false;
        }
        let mut quality = 95u32;
        let params = EncoderParameters {
            Count: 1,
            Parameter: [EncoderParameter {
                Guid: EncoderQuality,
                NumberOfValues: 1,
                Type: EncoderParameterValueTypeLong as u32,
                Value: (&mut quality as *mut u32).cast(),
            }],
        };
        let saved = GdipSaveImageToFile(
            image.cast(),
            path.as_ptr(),
            &clsid,
            if jpeg { &params } else { ptr::null() },
        ) == Ok;
        GdipDisposeImage(image.cast());
        saved
    }
}

#[no_mangle]
pub(crate) extern "C" fn qk_save_bitmap(owner: HWND, pixels: *const u32, w: i32, h: i32) -> bool {
    if pixels.is_null() || dimensions(w, h).is_none() {
        return false;
    }
    unsafe {
        let mut now: SYSTEMTIME = zeroed();
        GetLocalTime(&mut now);
        let name = format!(
            "QingKuang_{:04}{:02}{:02}_{:02}{:02}{:02}.png",
            now.wYear, now.wMonth, now.wDay, now.wHour, now.wMinute, now.wSecond
        );
        let mut path = [0u16; MAX_PATH as usize];
        for (dst, value) in path.iter_mut().zip(name.encode_utf16()) {
            *dst = value;
        }
        let filter: Vec<_> = "PNG 图片 (*.png)\0*.png\0JPEG 图片 (*.jpg)\0*.jpg;*.jpeg\0\0"
            .encode_utf16()
            .collect();
        let last = LAST_SAVE.with(|slot| slot.borrow().clone());
        let mut dialog: OPENFILENAMEW = zeroed();
        dialog.lStructSize = size_of::<OPENFILENAMEW>() as u32;
        dialog.hwndOwner = owner;
        dialog.lpstrFilter = filter.as_ptr();
        dialog.nFilterIndex = 1;
        dialog.lpstrFile = path.as_mut_ptr();
        dialog.nMaxFile = MAX_PATH;
        dialog.lpstrDefExt = w!("png");
        dialog.Flags = OFN_OVERWRITEPROMPT | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR;
        if !last.is_empty() {
            dialog.lpstrInitialDir = last.as_ptr();
        }
        if GetSaveFileNameW(&mut dialog) == 0 {
            return false;
        }
        let len = path.iter().position(|&c| c == 0).unwrap_or(path.len());
        if let Some(slash) = path[..len]
            .iter()
            .rposition(|&c| c == b'\\' as u16 || c == b'/' as u16)
        {
            LAST_SAVE.with(|slot| {
                *slot.borrow_mut() = path[..slash].iter().copied().chain([0]).collect()
            });
        }
        encode(
            &path,
            pixels,
            w,
            h,
            jpeg_extension(&path[..len], dialog.nFilterIndex == 2),
        )
    }
}

#[cfg(test)]
#[path = "../tests/rust/export_cases.rs"]
mod tests;

#[no_mangle]
pub(crate) unsafe extern "C" fn qk_overlay_save(
    owner: HWND,
    pixels: *const u32,
    w: i32,
    h: i32,
) -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::*;
    if pixels.is_null() {
        return false;
    }
    SetWindowPos(
        owner,
        HWND_NOTOPMOST,
        0,
        0,
        0,
        0,
        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
    );
    let saved = qk_save_bitmap(owner, pixels, w, h);
    if IsWindow(owner) != 0 {
        if saved {
            DestroyWindow(owner);
        } else {
            SetWindowPos(owner, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE);
            SetForegroundWindow(owner);
            InvalidateRect(owner, ptr::null(), 0);
        }
    }
    saved
}

#[no_mangle]
pub(crate) unsafe extern "C" fn qk_overlay_copy(
    owner: HWND,
    pixels: *const u32,
    w: i32,
    h: i32,
) -> bool {
    use windows_sys::Win32::{
        System::Diagnostics::Debug::MessageBeep,
        UI::WindowsAndMessaging::{DestroyWindow, MB_ICONWARNING},
    };
    let copied = qk_copy_bitmap(owner, pixels, w, h);
    if copied {
        DestroyWindow(owner);
    } else {
        MessageBeep(MB_ICONWARNING);
    }
    copied
}

#[no_mangle]
pub(crate) unsafe extern "C" fn qk_pin_save(
    window: HWND,
    bar: HWND,
    annotating: bool,
    pixels: *const u32,
    w: i32,
    h: i32,
) -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::*;
    if pixels.is_null() {
        return false;
    }
    let placement = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
    SetWindowPos(window, HWND_NOTOPMOST, 0, 0, 0, 0, placement);
    if annotating && !bar.is_null() {
        ShowWindow(bar, SW_HIDE);
    }
    qk_save_bitmap(window, pixels, w, h);
    if IsWindow(window) == 0 {
        return false;
    }
    SetWindowPos(window, HWND_TOPMOST, 0, 0, 0, 0, placement);
    true
}
