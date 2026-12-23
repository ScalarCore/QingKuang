//! Re-encode a finalized MP4 as a silent, looping GIF using the system video decoder.
use std::{
    ffi::c_void,
    io::{self, Write},
    os::windows::ffi::OsStrExt,
    path::Path,
    ptr,
};
use windows::{
    core::{Interface, HRESULT},
    Win32::Media::MediaFoundation::*,
};
use windows_sys::{
    core::w,
    Win32::{
        Foundation::{FreeLibrary, HMODULE},
        System::{Com::*, LibraryLoader::*},
    },
};

type Raw = *mut c_void;
type Factory = unsafe extern "system" fn(*mut Raw) -> HRESULT;
type CreateAttributes = unsafe extern "system" fn(*mut Raw, u32) -> HRESULT;
type CreateReader = unsafe extern "system" fn(*const u16, Raw, *mut Raw) -> HRESULT;
type Shutdown = unsafe extern "system" fn() -> HRESULT;
type Stride = unsafe extern "system" fn(u32, u32, *mut i32) -> HRESULT;

struct Library(HMODULE);
impl Drop for Library {
    fn drop(&mut self) {
        unsafe {
            FreeLibrary(self.0);
        }
    }
}
struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe {
            CoUninitialize();
        }
    }
}
struct Runtime {
    media_type: Factory,
    attributes: CreateAttributes,
    reader: CreateReader,
    stride: Stride,
    shutdown: Shutdown,
    _libraries: [Library; 2],
    _com: Apartment,
}
impl Drop for Runtime {
    fn drop(&mut self) {
        unsafe {
            let _ = (self.shutdown)();
        }
    }
}
impl Runtime {
    unsafe fn new() -> windows::core::Result<Self> {
        HRESULT(CoInitializeEx(ptr::null(), COINIT_MULTITHREADED as u32)).ok()?;
        let com = Apartment;
        let load = |name| {
            let handle = LoadLibraryExW(name, ptr::null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32);
            if handle.is_null() {
                Err(windows::core::Error::from_win32())
            } else {
                Ok(Library(handle))
            }
        };
        let plat = load(w!("mfplat.dll"))?;
        let rw = load(w!("mfreadwrite.dll"))?;
        macro_rules! proc {
            ($lib:expr, $name:literal, $ty:ty) => {{
                let p = GetProcAddress($lib.0, concat!($name, "\0").as_ptr())
                    .ok_or_else(windows::core::Error::from_win32)?;
                std::mem::transmute::<unsafe extern "system" fn() -> isize, $ty>(p)
            }};
        }
        let mf_start = proc!(
            plat,
            "MFStartup",
            unsafe extern "system" fn(u32, u32) -> HRESULT
        );
        let rt = Self {
            media_type: proc!(plat, "MFCreateMediaType", Factory),
            attributes: proc!(plat, "MFCreateAttributes", CreateAttributes),
            reader: proc!(rw, "MFCreateSourceReaderFromURL", CreateReader),
            stride: proc!(plat, "MFGetStrideForBitmapInfoHeader", Stride),
            shutdown: proc!(plat, "MFShutdown", Shutdown),
            _libraries: [rw, plat],
            _com: com,
        };
        // If startup fails, retain RAII for the libraries/apartment without
        // issuing an unmatched MFShutdown.
        let mut rt = rt;
        let status = mf_start(MF_VERSION, MFSTARTUP_FULL);
        if status.is_err() {
            unsafe extern "system" fn no_shutdown() -> HRESULT {
                HRESULT(0)
            }
            rt.shutdown = no_shutdown;
        }
        status.ok()?;
        Ok(rt)
    }
}

const CS: i64 = 100_000;
const STEP: i64 = CS * 8; // 12.5 frames/s, exact GIF centisecond granularity.
const MAX_EDGE: usize = 720;
const VIDEO: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;

fn invalid(what: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what)
}

struct Layout {
    width: usize,
    height: usize,
    pitch: i32,
    coded_h: usize,
    out_w: usize,
    out_h: usize,
}
impl Layout {
    unsafe fn read(rt: &Runtime, reader: &IMFSourceReader) -> io::Result<Self> {
        let mt = reader
            .GetCurrentMediaType(VIDEO)
            .map_err(io::Error::other)?;
        if mt.GetGUID(&MF_MT_SUBTYPE).map_err(io::Error::other)? != MFVideoFormat_RGB32 {
            return Err(invalid("unexpected GIF source pixel format"));
        }
        let size = mt.GetUINT64(&MF_MT_FRAME_SIZE).map_err(io::Error::other)?;
        let width = (size >> 32) as usize;
        let height = (size & 0xffff_ffff) as usize;
        if width == 0 || height == 0 || width > 8192 || height > 8192 {
            return Err(invalid("invalid GIF source dimensions"));
        }
        let mut pitch = 0;
        if let Ok(value) = mt.GetUINT32(&MF_MT_DEFAULT_STRIDE) {
            pitch = value as i32;
        } else {
            (rt.stride)(MFVideoFormat_RGB32.data1, width as u32, &mut pitch)
                .ok()
                .map_err(io::Error::other)?;
        }
        let scale = width.max(height).max(MAX_EDGE);
        Ok(Self {
            width,
            height,
            pitch,
            coded_h: height,
            out_w: (width * MAX_EDGE / scale).max(1),
            out_h: (height * MAX_EDGE / scale).max(1),
        })
    }

    unsafe fn indices(&self, sample: &IMFSample, out: &mut Vec<u8>) -> io::Result<()> {
        let buffer = sample
            .ConvertToContiguousBuffer()
            .map_err(io::Error::other)?;
        let mut data = ptr::null_mut();
        let mut len = 0;
        buffer
            .Lock(&mut data, None, Some(&mut len))
            .map_err(io::Error::other)?;
        struct Unlock<'a>(&'a IMFMediaBuffer);
        impl Drop for Unlock<'_> {
            fn drop(&mut self) {
                unsafe {
                    let _ = self.0.Unlock();
                }
            }
        }
        let _unlock = Unlock(&buffer);
        let row = self.width * 4;
        let pitch = self.pitch.unsigned_abs() as usize;
        let rows = if self.pitch < 0 {
            self.coded_h
        } else {
            self.height
        };
        let need = pitch.checked_mul(rows - 1).and_then(|n| n.checked_add(row));
        if data.is_null() || pitch < row || need.is_none_or(|n| n > len as usize) {
            return Err(invalid("truncated GIF source frame"));
        }
        let bytes = std::slice::from_raw_parts(data, len as usize);
        out.clear();
        for y in 0..self.out_h {
            let y = y * self.height / self.out_h;
            let y = if self.pitch < 0 {
                self.coded_h - 1 - y
            } else {
                y
            };
            let scan = &bytes[y * pitch..y * pitch + row];
            for x in 0..self.out_w {
                let i = (x * self.width / self.out_w) * 4;
                out.push(index(scan[i + 2], scan[i + 1], scan[i]));
            }
        }
        Ok(())
    }
}

pub(super) fn encode(path: &Path, out: &mut impl Write) -> io::Result<()> {
    unsafe {
        let rt = Runtime::new().map_err(io::Error::other)?;
        let mut p = ptr::null_mut();
        (rt.attributes)(&mut p, 1).ok().map_err(io::Error::other)?;
        let attrs = IMFAttributes::from_raw(p);
        attrs
            .SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1)
            .map_err(io::Error::other)?;
        let name: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
        (rt.reader)(name.as_ptr(), attrs.as_raw(), &mut p)
            .ok()
            .map_err(io::Error::other)?;
        let reader = IMFSourceReader::from_raw(p);
        reader
            .SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)
            .map_err(io::Error::other)?;
        reader
            .SetStreamSelection(VIDEO, true)
            .map_err(io::Error::other)?;
        (rt.media_type)(&mut p).ok().map_err(io::Error::other)?;
        let mt = IMFMediaType::from_raw(p);
        mt.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)
            .map_err(io::Error::other)?;
        mt.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)
            .map_err(io::Error::other)?;
        reader
            .SetCurrentMediaType(VIDEO, None, &mt)
            .map_err(io::Error::other)?;
        let mut layout = Layout::read(&rt, &reader)?;
        let mut writer = Gif::new(out, layout.out_w as u16, layout.out_h as u16)?;
        let mut pixels = Vec::with_capacity(layout.out_w * layout.out_h);
        let mut first: Option<i64> = None;
        let mut shown = 0;
        let mut end = 0;
        let mut skips = 0;
        loop {
            let (mut flags, mut sample, mut time) = (0, None, 0);
            reader
                .ReadSample(
                    VIDEO,
                    0,
                    None,
                    Some(&mut flags),
                    Some(&mut time),
                    Some(&mut sample),
                )
                .map_err(io::Error::other)?;
            if flags & MF_SOURCE_READERF_ERROR.0 as u32 != 0 {
                return Err(invalid("video decoder failed during GIF export"));
            }
            if flags & MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED.0 as u32 != 0 {
                let changed = Layout::read(&rt, &reader)?;
                // The software H.264 decoder can expose full macroblock
                // dimensions (for example, 240 decoded rows for 230 visible).
                // Update allocation stride, but keep the predecode visible area.
                if changed.width < layout.width || changed.height < layout.height {
                    return Err(invalid("GIF source dimensions shrank"));
                }
                layout.pitch = changed.pitch;
                layout.coded_h = changed.height;
            }
            if let Some(sample) = sample {
                skips = 0;
                let duration = sample.GetSampleDuration().unwrap_or(CS * 3).max(1);
                if first.is_none() {
                    layout.indices(&sample, &mut pixels)?;
                    first = Some(time);
                    shown = time;
                } else if time.saturating_sub(shown) >= STEP {
                    let start = first.unwrap_or_default();
                    let elapsed = ((time.saturating_sub(start) + CS / 2) / CS)
                        .saturating_sub((shown.saturating_sub(start) + CS / 2) / CS);
                    // For the first frame the timeline starts at its timestamp.
                    writer.frame(&pixels, elapsed.max(1) as u64)?;
                    layout.indices(&sample, &mut pixels)?;
                    shown = time;
                }
                end = end.max(time.saturating_add(duration));
            } else {
                skips += 1;
                if skips > 120 {
                    return Err(invalid("video decoder did not produce frames"));
                }
            }
            if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                break;
            }
        }
        let start = first.ok_or_else(|| invalid("recording has no video frames"))?;
        let elapsed = ((end.saturating_sub(start) + CS / 2) / CS)
            .saturating_sub((shown.saturating_sub(start) + CS / 2) / CS);
        writer.frame(&pixels, elapsed.max(1) as u64)?;
        writer.finish()
    }
}

fn index(r: u8, g: u8, b: u8) -> u8 {
    if r.max(g).max(b) - r.min(g).min(b) <= 10 {
        216 + (((r as u16 + g as u16 + b as u16) * 39 + 382) / 765) as u8
    } else {
        let q = |u: u8| ((u as u16 + 25) / 51) as u8;
        36 * q(r) + 6 * q(g) + q(b)
    }
}

struct Gif<W> {
    out: W,
    w: u16,
    h: u16,
    dict: Vec<(u32, u16)>,
    packed: Vec<u8>,
}

impl<W: Write> Gif<W> {
    fn new(mut out: W, w: u16, h: u16) -> io::Result<Self> {
        out.write_all(b"GIF89a")?;
        out.write_all(&w.to_le_bytes())?;
        out.write_all(&h.to_le_bytes())?;
        out.write_all(&[0xf7, 255, 0])?;
        for r in 0..6 {
            for g in 0..6 {
                for b in 0..6 {
                    out.write_all(&[r * 51, g * 51, b * 51])?;
                }
            }
        }
        for i in 0..40u16 {
            out.write_all(&[((i * 255 + 19) / 39) as u8; 3])?;
        }
        out.write_all(b"\x21\xff\x0bNETSCAPE2.0\x03\x01\x00\x00\x00")?;
        Ok(Self {
            out,
            w,
            h,
            dict: vec![(0, 0); 8192],
            packed: Vec::new(),
        })
    }

    fn frame(&mut self, indices: &[u8], mut delay: u64) -> io::Result<()> {
        if indices.len() != self.w as usize * self.h as usize || delay == 0 {
            return Err(invalid("invalid GIF frame"));
        }
        self.compress(indices);
        while delay != 0 {
            let chunk = delay.min(u16::MAX as u64) as u16;
            delay -= chunk as u64;
            self.out.write_all(b"\x21\xf9\x04\x04")?;
            self.out.write_all(&chunk.to_le_bytes())?;
            self.out.write_all(b"\x00\x00\x2c\x00\x00\x00\x00")?;
            self.out.write_all(&self.w.to_le_bytes())?;
            self.out.write_all(&self.h.to_le_bytes())?;
            self.out.write_all(&[0, 8])?;
            for data in self.packed.chunks(255) {
                self.out.write_all(&[data.len() as u8])?;
                self.out.write_all(data)?;
            }
            self.out.write_all(&[0])?;
        }
        Ok(())
    }

    fn compress(&mut self, indices: &[u8]) {
        self.packed.clear();
        self.dict.fill((0, 0));
        let mut bits = 0u32;
        let mut count = 0;
        let mut emit = |code: u16, width: u32| {
            bits |= (code as u32) << count;
            count += width;
            while count >= 8 {
                self.packed.push(bits as u8);
                bits >>= 8;
                count -= 8;
            }
        };
        let mut width = 9;
        let mut next = 258;
        let mut prefix = indices[0] as u16;
        emit(256, width);
        for &suffix in &indices[1..] {
            let key = (prefix as u32) << 8 | suffix as u32;
            let mut slot = (key.wrapping_mul(0x9e37_79b1) >> 19) as usize;
            while self.dict[slot].1 != 0 && self.dict[slot].0 != key {
                slot = (slot + 1) & 8191;
            }
            if self.dict[slot].1 != 0 {
                prefix = self.dict[slot].1;
                continue;
            }
            emit(prefix, width);
            if next < 4096 {
                if next == 1 << width {
                    width += 1;
                }
                self.dict[slot] = (key, next);
                next += 1;
            } else {
                emit(256, width);
                self.dict.fill((0, 0));
                next = 258;
                width = 9;
            }
            prefix = suffix as u16;
        }
        emit(prefix, width);
        if width < 12 && next == 1 << width {
            width += 1;
        }
        emit(257, width);
        if count != 0 {
            self.packed.push(bits as u8);
        }
    }

    fn finish(mut self) -> io::Result<()> {
        self.out.write_all(&[0x3b])?;
        self.out.flush()
    }
}
