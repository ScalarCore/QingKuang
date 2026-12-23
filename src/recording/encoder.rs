//! Windows N editions may omit Media Foundation. Resolve its entry points
//! only on the recording thread so that screenshots still work without it.
use super::FPS;
use std::{ffi::c_void, os::windows::ffi::OsStrExt, path::Path, ptr};
use windows::{
    core::{Interface, Result, GUID, HRESULT},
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
type CreateWriter = unsafe extern "system" fn(*const u16, Raw, Raw, *mut Raw) -> HRESULT;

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
    sample: Factory,
    buffer: unsafe extern "system" fn(u32, *mut Raw) -> HRESULT,
    writer: CreateWriter,
    shutdown: unsafe extern "system" fn() -> HRESULT,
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
    unsafe fn new() -> Result<Self> {
        HRESULT(CoInitializeEx(ptr::null(), COINIT_MULTITHREADED as u32)).ok()?;
        let com = Apartment;
        let load = |name| {
            let h = LoadLibraryExW(name, ptr::null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32);
            if h.is_null() {
                Err(windows::core::Error::from_win32())
            } else {
                Ok(Library(h))
            }
        };
        let plat = load(w!("mfplat.dll"))?;
        let rw = load(w!("mfreadwrite.dll"))?;
        // Signatures are those of the Windows SDK MF functions named below.
        macro_rules! proc {
            ($lib:expr,$name:literal,$ty:ty) => {{
                let f = GetProcAddress($lib.0, concat!($name, "\0").as_ptr())
                    .ok_or_else(windows::core::Error::from_win32)?;
                std::mem::transmute::<unsafe extern "system" fn() -> isize, $ty>(f)
            }};
        }
        let start = proc!(
            plat,
            "MFStartup",
            unsafe extern "system" fn(u32, u32) -> HRESULT
        );
        let media_type = proc!(plat, "MFCreateMediaType", Factory);
        let sample = proc!(plat, "MFCreateSample", Factory);
        let buffer = proc!(
            plat,
            "MFCreateMemoryBuffer",
            unsafe extern "system" fn(u32, *mut Raw) -> HRESULT
        );
        let writer = proc!(rw, "MFCreateSinkWriterFromURL", CreateWriter);
        let shutdown = proc!(plat, "MFShutdown", unsafe extern "system" fn() -> HRESULT);
        start(MF_VERSION, MFSTARTUP_FULL).ok()?;
        Ok(Self {
            media_type,
            sample,
            buffer,
            writer,
            shutdown,
            _libraries: [rw, plat],
            _com: com,
        })
    }
    unsafe fn format(&self, w: u32, h: u32, sub: &GUID) -> Result<IMFMediaType> {
        let mut p = ptr::null_mut();
        (self.media_type)(&mut p).ok()?;
        let t = IMFMediaType::from_raw(p);
        t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        t.SetGUID(&MF_MT_SUBTYPE, sub)?;
        t.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
        t.SetUINT64(&MF_MT_FRAME_SIZE, (u64::from(w) << 32) | u64::from(h))?;
        t.SetUINT64(&MF_MT_FRAME_RATE, (u64::from(FPS) << 32) | 1)?;
        t.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, (1 << 32) | 1)?;
        Ok(t)
    }
}
pub(super) struct Encoder {
    writer: IMFSinkWriter,
    stream: u32,
    audio: Option<u32>,
    w: usize,
    h: usize,
    // Outlives the sink and all COM objects.
    rt: Runtime,
}
impl Encoder {
    pub(super) fn open(path: &Path, w: u32, h: u32, mic: bool) -> Result<Self> {
        unsafe {
            let rt = Runtime::new()?;
            let mut p = ptr::null_mut();
            let name: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
            (rt.writer)(name.as_ptr(), ptr::null_mut(), ptr::null_mut(), &mut p).ok()?;
            let writer = IMFSinkWriter::from_raw(p);
            let output = rt.format(w, h, &MFVideoFormat_H264)?;
            output.SetUINT32(&MF_MT_AVG_BITRATE, (w * h * 4).clamp(800_000, 8_000_000))?;
            let stream = writer.AddStream(&output)?;
            let input = rt.format(w, h, &MFVideoFormat_RGB32)?;
            writer.SetInputMediaType(stream, &input, None)?;
            let audio = if mic {
                let format = |sub: &GUID, bytes: u32| -> Result<IMFMediaType> {
                    let mut raw = ptr::null_mut();
                    (rt.media_type)(&mut raw).ok()?;
                    let t = IMFMediaType::from_raw(raw);
                    t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
                    t.SetGUID(&MF_MT_SUBTYPE, sub)?;
                    t.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 1)?;
                    t.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, 48000)?;
                    t.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
                    t.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, bytes)?;
                    Ok(t)
                };
                let aac = format(&MFAudioFormat_AAC, 12000)?;
                let id = writer.AddStream(&aac)?;
                let pcm = format(&MFAudioFormat_PCM, 96000)?;
                pcm.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, 2)?;
                writer.SetInputMediaType(id, &pcm, None)?;
                Some(id)
            } else {
                None
            };
            writer.BeginWriting()?;
            Ok(Self {
                writer,
                stream,
                audio,
                w: w as usize,
                h: h as usize,
                rt,
            })
        }
    }
    pub(super) fn frame(&self, pixels: &[u32], time: i64, duration: i64) -> Result<()> {
        assert_eq!(pixels.len(), self.w * self.h);
        unsafe {
            let mut p = ptr::null_mut();
            let bytes = std::mem::size_of_val(pixels) as u32;
            (self.rt.buffer)(bytes, &mut p).ok()?;
            let buf = IMFMediaBuffer::from_raw(p);
            let mut dest = ptr::null_mut();
            buf.Lock(&mut dest, None, None)?;
            // DIB section is top-down; MF RGB32 defaults to bottom-up.
            for (i, row) in pixels.rchunks_exact(self.w).enumerate() {
                ptr::copy_nonoverlapping(
                    row.as_ptr().cast::<u8>(),
                    dest.add(i * self.w * 4),
                    self.w * 4,
                );
            }
            buf.Unlock()?;
            buf.SetCurrentLength(bytes)?;
            (self.rt.sample)(&mut p).ok()?;
            let sample = IMFSample::from_raw(p);
            sample.AddBuffer(&buf)?;
            sample.SetSampleTime(time)?;
            sample.SetSampleDuration(duration)?;
            self.writer.WriteSample(self.stream, &sample)
        }
    }
    pub(super) fn sound(&self, data: &[u8], offset: u64) -> Result<()> {
        let Some(id) = self.audio else { return Ok(()) };
        let clock = |bytes: u64| (bytes * 10_000_000 / 96_000) as i64;
        unsafe {
            let mut p = ptr::null_mut();
            (self.rt.buffer)(data.len() as u32, &mut p).ok()?;
            let buf = IMFMediaBuffer::from_raw(p);
            let mut dest = ptr::null_mut();
            buf.Lock(&mut dest, None, None)?;
            ptr::copy_nonoverlapping(data.as_ptr(), dest, data.len());
            buf.Unlock()?;
            buf.SetCurrentLength(data.len() as u32)?;
            (self.rt.sample)(&mut p).ok()?;
            let sample = IMFSample::from_raw(p);
            sample.AddBuffer(&buf)?;
            sample.SetSampleTime(clock(offset))?;
            sample.SetSampleDuration(clock(offset + data.len() as u64) - clock(offset))?;
            self.writer.WriteSample(id, &sample)
        }
    }
    pub(super) fn finish(self) -> Result<()> {
        unsafe { self.writer.Finalize() }
    }
}

#[cfg(test)]
pub(super) unsafe fn verify_audio(path: &Path) -> Result<()> {
    let _mf = Runtime::new()?;
    let name: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
    let reader = MFCreateSourceReaderFromURL(windows::core::PCWSTR(name.as_ptr()), None)?;
    let audio = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;
    let mt = MFCreateMediaType()?;
    mt.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
    mt.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_PCM)?;
    reader.SetCurrentMediaType(audio, None, &mt)?;
    let mut loud = 0;
    for _ in 0..90 {
        let (mut sample, mut flags) = (None, 0);
        reader.ReadSample(audio, 0, None, Some(&mut flags), None, Some(&mut sample))?;
        if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
            break;
        }
        if let Some(sample) = sample {
            let buf = sample.ConvertToContiguousBuffer()?;
            let (mut p, mut len) = (ptr::null_mut(), 0);
            buf.Lock(&mut p, None, Some(&mut len))?;
            let bytes = std::slice::from_raw_parts(p, len as usize);
            loud += bytes
                .chunks_exact(2)
                .filter(|b| i16::from_le_bytes([b[0], b[1]]).unsigned_abs() > 1000)
                .count();
            buf.Unlock()?;
        }
    }
    assert!(loud > 12000, "missing or truncated AAC signal: {loud}");
    Ok(())
}

#[cfg(test)]
pub(super) unsafe fn verify_muted_sections(path: &Path) -> Result<()> {
    let _mf = Runtime::new()?;
    let name: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
    let reader = MFCreateSourceReaderFromURL(windows::core::PCWSTR(name.as_ptr()), None)?;
    let index = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;
    let mt = MFCreateMediaType()?;
    mt.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
    mt.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_PCM)?;
    reader.SetCurrentMediaType(index, None, &mt)?;
    let mut counts = [0; 3];
    let mut loud = [0; 3];
    for _ in 0..150 {
        let (mut sample, mut flags, mut time) = (None, 0, 0);
        reader.ReadSample(
            index,
            0,
            None,
            Some(&mut flags),
            Some(&mut time),
            Some(&mut sample),
        )?;
        if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
            break;
        }
        let Some(sample) = sample else {
            continue;
        };
        let section = match time / 10_000 {
            100..=320 => 0,
            650..=900 => 1,
            1200..=1450 => 2,
            _ => continue,
        };
        let buf = sample.ConvertToContiguousBuffer()?;
        let (mut p, mut len) = (ptr::null_mut(), 0);
        buf.Lock(&mut p, None, Some(&mut len))?;
        let bytes = std::slice::from_raw_parts(p, len as usize);
        counts[section] += len as usize / 2;
        loud[section] += bytes
            .chunks_exact(2)
            .filter(|b| i16::from_le_bytes([b[0], b[1]]).unsigned_abs() > 1000)
            .count();
        buf.Unlock()?;
    }
    assert!(
        counts.iter().all(|&n| n > 4000),
        "missing audio sections: {counts:?}"
    );
    assert!(loud[0] > 4000 && loud[1] == 0 && loud[2] > 4000, "{loud:?}");
    Ok(())
}

#[cfg(test)]
pub(super) unsafe fn verify(path: &Path) -> Result<()> {
    let _mf = Runtime::new()?;
    let name: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
    let reader = MFCreateSourceReaderFromURL(windows::core::PCWSTR(name.as_ptr()), None)?;
    let index = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
    let mt = MFCreateMediaType()?;
    mt.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
    mt.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12)?;
    reader.SetCurrentMediaType(index, None, &mt)?;
    let size = reader
        .GetCurrentMediaType(index)?
        .GetUINT64(&MF_MT_FRAME_SIZE)?;
    assert_eq!(size, (320u64 << 32) | 230);
    let mut n = 0;
    let mut last = -1;
    let (mut dim, mut bright) = (255, 0);
    for _ in 0..60 {
        let (mut sample, mut flags, mut time) = (None, 0, 0);
        reader.ReadSample(
            index,
            0,
            None,
            Some(&mut flags),
            Some(&mut time),
            Some(&mut sample),
        )?;
        if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
            break;
        }
        if let Some(s) = sample {
            assert!(time > last);
            last = time;
            let buf = s.ConvertToContiguousBuffer()?;
            let (mut data, mut len) = (ptr::null_mut(), 0);
            buf.Lock(&mut data, None, Some(&mut len))?;
            let bytes = std::slice::from_raw_parts(data, len as usize);
            let (top, bottom) = (bytes[320 * 20], bytes[320 * 200]);
            let brightest = *bytes[..320 * 230].iter().max().unwrap();
            buf.Unlock()?;
            assert!(
                brightest < 190,
                "white exterior leaked into decoded frame, Y={brightest}"
            );
            assert!(
                top > bottom + 14,
                "expected red above blue, got Y={top} and {bottom}"
            );
            dim = dim.min(top);
            bright = bright.max(top);
            n += 1;
        }
    }
    eprintln!("decoded {n} frames, last time {last}");
    assert!(n >= 3 && bright - dim > 60);
    Ok(())
}
