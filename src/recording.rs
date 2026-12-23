//! Recorder owns no editor objects. Only a physical rectangle crosses threads.
mod controls;
mod encoder;
#[cfg(not(test))]
mod mic;
mod outline;
mod playback;
mod save;
use crate::{scroll_window::Bitmap, settings::tr};
pub(crate) use controls::*;
use std::{
    path::PathBuf,
    ptr,
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc::{Receiver, RecvTimeoutError},
    },
    time::{Duration, Instant},
};
use windows_sys::Win32::{Foundation::RECT, Graphics::Gdi::*};

#[cfg(not(test))]
use std::mem::zeroed;
const FPS: u32 = 30;
type Outcome = Result<PathBuf, String>;
fn dimensions(r: RECT) -> Option<(i32, i32)> {
    let w = r.right.checked_sub(r.left)?;
    let h = r.bottom.checked_sub(r.top)?;
    if w < 64 || h < 64 {
        return None;
    }
    let scale = (1920. / w.max(h) as f64)
        .min(1080. / w.min(h) as f64)
        .min(1.);
    let even = |n: i32| ((n as f64 * scale).round() as i32) & !1;
    let (w, h) = (even(w), even(h));
    (w >= 64 && h >= 64).then_some((w, h))
}
#[cfg(not(test))]
fn grab(image: &mut Bitmap, crop: &mut Bitmap, r: RECT) -> bool {
    unsafe {
        let screen = GetDC(ptr::null_mut());
        if screen.is_null() {
            return false;
        }
        let ok = copy_region(image, crop, r, screen);
        ReleaseDC(ptr::null_mut(), screen);
        draw_pointer(image, r);
        GdiFlush();
        ok
    }
}
// Do not let the scaling filter sample the desktop. For odd sizes and
// downsampling, first make a reusable DIB with *only* the selected pixels.
unsafe fn copy_region(image: &mut Bitmap, crop: &mut Bitmap, r: RECT, screen: HDC) -> bool {
    let (w, h) = (r.right - r.left, r.bottom - r.top);
    let scaled = (w, h) != (image.w, image.h);
    let dst = if scaled {
        if !crop.make(w, h) {
            return false;
        }
        crop.dc
    } else {
        image.dc
    };
    if BitBlt(dst, 0, 0, w, h, screen, r.left, r.top, SRCCOPY | CAPTUREBLT) == 0 {
        return false;
    }
    if !scaled {
        return true;
    }
    SetStretchBltMode(image.dc, HALFTONE);
    SetBrushOrgEx(image.dc, 0, 0, ptr::null_mut());
    StretchBlt(
        image.dc, 0, 0, image.w, image.h, crop.dc, 0, 0, w, h, SRCCOPY,
    ) != 0
}
#[cfg(not(test))]
unsafe fn draw_pointer(image: &mut Bitmap, r: RECT) {
    use std::mem::size_of;
    use windows_sys::Win32::UI::WindowsAndMessaging::*;
    let (w, h) = (r.right - r.left, r.bottom - r.top);
    let mut c: CURSORINFO = zeroed();
    c.cbSize = size_of::<CURSORINFO>() as u32;
    if GetCursorInfo(&mut c) != 0 && c.flags == CURSOR_SHOWING && PtInRect(&r, c.ptScreenPos) != 0 {
        let mut icon: ICONINFO = zeroed();
        if GetIconInfo(c.hCursor, &mut icon) != 0 {
            let mut bm: BITMAP = zeroed();
            let mono = icon.hbmColor.is_null();
            let bitmap = if mono { icon.hbmMask } else { icon.hbmColor };
            if GetObjectW(
                bitmap,
                size_of::<BITMAP>() as i32,
                (&mut bm as *mut BITMAP).cast(),
            ) != 0
            {
                DrawIconEx(
                    image.dc,
                    (c.ptScreenPos.x - r.left - icon.xHotspot as i32) * image.w / w,
                    (c.ptScreenPos.y - r.top - icon.yHotspot as i32) * image.h / h,
                    c.hCursor,
                    (bm.bmWidth * image.w / w).max(1),
                    (bm.bmHeight * image.h / h / if mono { 2 } else { 1 }).max(1),
                    0,
                    ptr::null_mut(),
                    DI_NORMAL,
                );
            }
            DeleteObject(icon.hbmMask);
            if !mono {
                DeleteObject(icon.hbmColor);
            }
        }
    }
}
// A test binary must never capture the real desktop.
#[cfg(test)]
fn grab(image: &mut Bitmap, crop: &mut Bitmap, r: RECT) -> bool {
    // Fixed physical desktop, independent of the coordinates passed by the
    // recorder. Only (100,80)..(421,311) is colored; outside it is white.
    let mut source = Bitmap::default();
    assert!(source.make(640, 480));
    source.pixels_mut().fill(0xffffffff);
    thread_local! { static LIGHT:std::cell::Cell<bool>=const{std::cell::Cell::new(false)}; }
    let light = LIGHT.with(|v| v.replace(!v.get()));
    for (y, row) in source
        .pixels_mut()
        .chunks_exact_mut(640)
        .enumerate()
        .take(311)
        .skip(80)
    {
        row[100..421].fill(if y >= 195 {
            0xff0000ff
        } else if light {
            0xff00ff00
        } else {
            0xffff0000
        });
    }
    unsafe {
        let ok = copy_region(image, crop, r, source.dc);
        GdiFlush();
        ok
    }
}

// Each change gets an epoch: even a quick off/on cycle closes the previous
// input and discards pending samples, rather than replaying them later.
pub(super) struct AudioSwitch {
    epoch: AtomicU64,
    failed: AtomicU64,
    microphone: bool,
}
impl AudioSwitch {
    fn new(on: bool, microphone: bool) -> Self {
        Self {
            epoch: AtomicU64::new(u64::from(on)),
            failed: AtomicU64::new(u64::MAX),
            microphone,
        }
    }
    fn toggle(&self) {
        self.epoch.fetch_add(1, Ordering::SeqCst);
    }
    fn state(&self) -> (bool, bool) {
        let epoch = self.epoch.load(Ordering::SeqCst);
        (epoch & 1 != 0, self.failed.load(Ordering::SeqCst) == epoch)
    }
}
#[cfg(not(test))]
enum AudioInput {
    System(playback::Input),
    Microphone(mic::Input),
}
#[cfg(not(test))]
impl AudioInput {
    fn start(microphone: bool) -> Result<Self, ()> {
        if microphone {
            mic::Input::start().map(Self::Microphone).map_err(|_| ())
        } else {
            playback::Input::start().map(Self::System).map_err(|_| ())
        }
    }
    fn read(&mut self, samples: &mut [u8]) -> Result<(), ()> {
        match self {
            Self::System(input) => input.read(samples).map_err(|_| ()),
            Self::Microphone(input) => input.read(samples).map_err(|_| ()),
        }
    }
}
struct AudioTrack<'a> {
    switch: &'a AudioSwitch,
    epoch: u64,
    offset: u64,
    buffer: Vec<u8>,
    #[cfg(not(test))]
    input: Option<AudioInput>,
}
impl<'a> AudioTrack<'a> {
    fn new(switch: &'a AudioSwitch) -> Self {
        let mut track = Self {
            switch,
            epoch: u64::MAX,
            offset: 0,
            buffer: Vec::with_capacity(3840),
            #[cfg(not(test))]
            input: None,
        };
        track.update_device();
        track
    }
    fn update_device(&mut self) -> bool {
        let epoch = self.switch.epoch.load(Ordering::SeqCst);
        if epoch == self.epoch {
            return false;
        }
        self.epoch = epoch;
        #[cfg(not(test))]
        {
            self.input = None;
            if epoch & 1 != 0 {
                match AudioInput::start(self.switch.microphone) {
                    Ok(input) => self.input = Some(input),
                    Err(_) => self.switch.failed.store(epoch, Ordering::SeqCst),
                }
            }
        }
        true
    }
    fn write_until(&mut self, enc: &encoder::Encoder, time: i64) -> windows::core::Result<()> {
        let end = (time.max(0) as u64 * 48000 / 10_000_000) * 2;
        let changed = self.update_device();
        // After a long machine stall, do not spend minutes writing silence.
        // Give the next audio sample its real timeline offset instead.
        if end.saturating_sub(self.offset) > 192000 {
            self.offset = end.saturating_sub(192000);
        }
        while self.offset < end {
            let len = (end - self.offset).min(3840) as usize;
            self.buffer.resize(len, 0);
            self.buffer.fill(0);
            if !changed && self.epoch & 1 != 0 {
                #[cfg(not(test))]
                if let Some(input) = self.input.as_mut() {
                    if input.read(&mut self.buffer).is_err() {
                        self.input = None;
                        self.switch.failed.store(self.epoch, Ordering::SeqCst);
                        self.buffer.fill(0);
                    }
                }
                #[cfg(test)]
                for (i, slot) in self.buffer.chunks_exact_mut(2).enumerate() {
                    let t = self.offset / 2 + i as u64;
                    let value =
                        ((t as f64 * std::f64::consts::TAU * 440. / 48000.).sin() * 8000.) as i16;
                    slot.copy_from_slice(&value.to_le_bytes());
                }
            }
            if self.switch.epoch.load(Ordering::SeqCst) != self.epoch {
                self.buffer.fill(0);
            }
            enc.sound(&self.buffer, self.offset)?;
            self.offset += len as u64;
        }
        Ok(())
    }
}
fn record(file: PathBuf, r: RECT, stop: Receiver<()>, switch: &AudioSwitch) -> Outcome {
    let (w, h) =
        dimensions(r).ok_or_else(|| tr("录制区域过小。", "Region too small.").to_owned())?;
    let mut image = Bitmap::default();
    let mut crop = Bitmap::default();
    if !image.make(w, h) {
        return Err(tr("内存不足。", "Not enough memory.").into());
    }
    let error = |e: windows::core::Error| {
        format!(
            "{} (0x{:08X})\n{}",
            tr(
                "录制失败，请检查 Windows 媒体功能和磁盘空间。",
                "Recording failed. Check Windows Media Features and disk space."
            ),
            e.code().0,
            file.display()
        )
    };
    // Reserve an audio stream up front so it can be enabled mid-recording.
    let enc = encoder::Encoder::open(&file, w as u32, h as u32, true).map_err(&error)?;
    let mut audio = AudioTrack::new(switch);
    let interval = Duration::from_secs_f64(1. / FPS as f64);
    let start = Instant::now();
    let mut time = 0;
    let result = loop {
        // Stop may arrive while WriteSample is busy. Don't capture a later
        // frame after the user stops or the display layout changes.
        if time != 0 && stop.try_recv().is_ok() {
            break Ok(());
        }
        if !grab(&mut image, &mut crop, r) {
            break Err(format!(
                "{}\n{}",
                tr(
                    "无法读取屏幕，录制已停止。",
                    "Screen unavailable; recording stopped."
                ),
                file.display()
            ));
        }
        let done = !matches!(
            stop.recv_timeout(
                (start + time_to_duration(time) + interval)
                    .saturating_duration_since(Instant::now())
            ),
            Err(RecvTimeoutError::Timeout)
        );
        let next = (start.elapsed().as_nanos() / 100) as i64;
        if let Err(e) = enc.frame(image.pixels(), time, (next - time).max(1)) {
            break Err(error(e));
        }
        if let Err(e) = audio.write_until(&enc, next) {
            break Err(error(e));
        }
        if done {
            break Ok(());
        }
        time = next;
    };
    drop(audio);
    enc.finish().map_err(error)?;
    result?;
    Ok(file)
}
fn time_to_duration(t: i64) -> Duration {
    Duration::from_nanos(t as u64 * 100)
}

/// Held by tests that save a recording: they share the folder of unsaved files.
#[cfg(test)]
pub(crate) fn test_files() -> std::sync::MutexGuard<'static, ()> {
    static FILES: std::sync::Mutex<()> = std::sync::Mutex::new(());
    FILES
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[cfg(test)]
pub(crate) fn cancel_next_save() {
    save::CANCEL.set(true);
}

#[cfg(test)]
pub(crate) fn check_saved(cancelled: bool) {
    let root = save::videos().unwrap();
    let chosen = root.join("合成区域.mp4");
    let mut pending = root.join("Pending").read_dir().unwrap();
    if cancelled {
        assert!(!chosen.exists() && !save::CANCEL.get());
        assert!(pending.next().is_none(), "Cancel left a recording behind");
        return;
    }
    let path = chosen;
    assert!(pending.next().is_none());
    assert!(path.metadata().unwrap().len() > 500);
    std::thread::spawn(move || {
        unsafe {
            encoder::verify(&path).unwrap();
        }
        std::fs::remove_file(path).unwrap();
    })
    .join()
    .unwrap();
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn scale_even_and_clip_to_1080() {
        let r = |w, h| RECT {
            left: -3840,
            top: -1080,
            right: -3840 + w,
            bottom: -1080 + h,
        };
        assert_eq!(dimensions(r(3840, 2160)), Some((1920, 1080)));
        assert_eq!(dimensions(r(231, 321)), Some((230, 320)));
        assert_eq!(dimensions(r(63, 100)), None);
    }
    #[test]
    fn scaled_screen_copy_reads_only_selected_rectangle() {
        let mut src = Bitmap::default();
        let mut dst = Bitmap::default();
        assert!(src.make(500, 500) && dst.make(200, 200));
        src.pixels_mut().fill(0xffff0000);
        for line in src.pixels_mut().chunks_exact_mut(500).skip(50).take(400) {
            line[50..450].fill(0xff00ff00)
        }
        unsafe {
            assert!(copy_region(
                &mut dst,
                &mut Bitmap::default(),
                RECT {
                    left: 50,
                    top: 50,
                    right: 450,
                    bottom: 450
                },
                src.dc
            ));
            GdiFlush();
        }
        assert!(dst.pixels().iter().all(|c| c & 0xffffff == 0x00ff00));
    }
    #[test]
    fn synthetic_mp4_mutes_and_resumes_without_leaking_tone() {
        use std::sync::Arc;
        let p = std::env::temp_dir().join(format!("QK-muted-{}.mp4", std::process::id()));
        let _ = std::fs::remove_file(&p);
        std::fs::File::create_new(&p).unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let switch = Arc::new(AudioSwitch::new(true, false));
        let a = switch.clone();
        let t = std::thread::spawn(move || {
            for _ in 0..2 {
                std::thread::sleep(Duration::from_millis(550));
                a.toggle();
            }
            std::thread::sleep(Duration::from_millis(550));
            tx.send(()).ok();
        });
        let result = record(
            p.clone(),
            RECT {
                left: 100,
                top: 80,
                right: 421,
                bottom: 311,
            },
            rx,
            &switch,
        );
        t.join().unwrap();
        assert_eq!(result, Ok(p.clone()));
        let verified = unsafe { encoder::verify_muted_sections(&p) };
        std::fs::remove_file(p).unwrap();
        verified.unwrap();
    }
    #[test]
    fn synthetic_mp4() {
        let p = std::env::temp_dir().join(format!("QK-synthetic-{}.mp4", std::process::id()));
        std::fs::File::create_new(&p).unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let t = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(900));
            tx.send(()).ok();
        });
        let result = record(
            p.clone(),
            RECT {
                left: 100,
                top: 80,
                right: 421,
                bottom: 311,
            },
            rx,
            &AudioSwitch::new(true, false),
        );
        t.join().unwrap();
        assert_eq!(result, Ok(p.clone()));
        let b = std::fs::read(&p).unwrap();
        for atom in [b"ftyp", b"mdat", b"moov", b"avc1", b"mp4a"] {
            assert!(b.windows(4).any(|s| s == atom));
        }
        eprintln!("synthetic MP4 {} bytes: {}", b.len(), p.display());
        unsafe {
            super::encoder::verify(&p).unwrap();
            super::encoder::verify_audio(&p).unwrap();
        }
        std::fs::remove_file(p).unwrap();
    }
}
