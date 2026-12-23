//! Stage the MP4 privately until the user chooses a format and destination.
mod gif;
use super::tr;
use std::{
    ffi::{OsStr, OsString},
    fs, io,
    mem::{size_of, zeroed},
    os::windows::ffi::{OsStrExt, OsStringExt},
    path::{Path, PathBuf},
};
use windows_sys::{
    core::w,
    Win32::{
        Foundation::{ERROR_NOT_SAME_DEVICE, HWND},
        Storage::FileSystem::{MoveFileExW, MOVEFILE_REPLACE_EXISTING},
        System::SystemInformation::GetLocalTime,
        UI::{Controls::Dialogs::*, WindowsAndMessaging::*},
    },
};

fn wide(text: &OsStr) -> Vec<u16> {
    text.encode_wide().chain([0]).collect()
}

#[cfg(not(test))]
fn videos() -> Option<PathBuf> {
    use std::ptr;
    use windows_sys::Win32::UI::Shell::*;
    let mut path = [0u16; 260];
    if unsafe {
        SHGetFolderPathW(
            ptr::null_mut(),
            CSIDL_MYVIDEO as i32 | CSIDL_FLAG_CREATE as i32,
            ptr::null_mut(),
            0,
            path.as_mut_ptr(),
        )
    } < 0
    {
        return None;
    }
    let end = path.iter().position(|&c| c == 0)?;
    Some(PathBuf::from(OsString::from_wide(&path[..end])).join("QingKuang"))
}

#[cfg(test)]
pub(super) fn videos() -> Option<PathBuf> {
    Some(std::env::temp_dir().join(format!("QK-test-{}", std::process::id())))
}

pub(super) fn output() -> Result<PathBuf, String> {
    let mut t = unsafe { zeroed() };
    unsafe {
        GetLocalTime(&mut t);
    }
    let name = format!(
        "QingKuang_{:04}{:02}{:02}_{:02}{:02}{:02}_{:03}.mp4",
        t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond, t.wMilliseconds
    );
    {
        #[cfg(test)]
        let pending = videos().unwrap().join("Pending");
        #[cfg(not(test))]
        let pending = std::env::temp_dir().join("QingKuang").join("Pending");
        let file = pending.join(&name);
        if fs::create_dir_all(pending).is_ok() && fs::File::create_new(&file).is_ok() {
            return Ok(file);
        }
    }
    Err(tr(
        "无法写入录制文件，请检查磁盘空间和文件夹权限。",
        "Cannot create recording. Check disk space and folder permissions.",
    )
    .into())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Format {
    Mp4,
    Gif,
}

impl Format {
    fn extension(self) -> &'static str {
        match self {
            Self::Mp4 => "mp4",
            Self::Gif => "gif",
        }
    }

    fn from_filter(index: u32) -> Self {
        if index == 2 {
            Self::Gif
        } else {
            Self::Mp4
        }
    }

    fn normalize(self, mut path: PathBuf) -> PathBuf {
        let ext = path.extension();
        if ext.is_some_and(|s| s.eq_ignore_ascii_case(self.extension())) {
            return path;
        }
        if ext.is_some_and(|s| s.eq_ignore_ascii_case("mp4") || s.eq_ignore_ascii_case("gif")) {
            path.set_extension(self.extension());
        } else {
            path.as_mut_os_string()
                .push(format!(".{}", self.extension()));
        }
        path
    }
}

fn choose(owner: HWND, source: &Path) -> Result<Option<(PathBuf, Format)>, u32> {
    let mut path = vec![0u16; 32768];
    let name = wide(source.file_stem().unwrap_or_default());
    path[..name.len()].copy_from_slice(&name);
    let root = videos()
        .filter(|p| fs::create_dir_all(p).is_ok())
        .unwrap_or_default();
    let folder = wide(root.as_os_str());
    let title = wide(OsStr::new(tr("录屏另存为", "Save recording as")));
    let format;
    unsafe {
        let mut dialog: OPENFILENAMEW = zeroed();
        dialog.lStructSize = size_of::<OPENFILENAMEW>() as u32;
        dialog.hwndOwner = owner;
        dialog.lpstrTitle = title.as_ptr();
        dialog.lpstrInitialDir = folder.as_ptr();
        dialog.lpstrFilter = if tr("zh", "en") == "zh" {
            w!("MP4 视频 (*.mp4)\0*.mp4\0GIF 动图（无声） (*.gif)\0*.gif\0")
        } else {
            w!("MP4 video (*.mp4)\0*.mp4\0GIF animation (silent) (*.gif)\0*.gif\0")
        };
        dialog.nFilterIndex = 1;
        dialog.lpstrFile = path.as_mut_ptr();
        dialog.nMaxFile = path.len() as u32;
        // Confirm conflicts only after normalizing the extension.
        dialog.Flags = OFN_PATHMUSTEXIST
            | OFN_NOCHANGEDIR
            | OFN_HIDEREADONLY
            | OFN_DONTADDTORECENT
            | OFN_EXPLORER
            | OFN_ENABLESIZING;
        #[cfg(test)]
        let timer = SetTimer(owner, 377, 150, Some(tests::drive));
        let result = GetSaveFileNameW(&mut dialog);
        let err = CommDlgExtendedError();
        #[cfg(test)]
        KillTimer(owner, timer);
        if result == 0 {
            return match err {
                0 => Ok(None),
                e => Err(e),
            };
        }
        format = Format::from_filter(dialog.nFilterIndex);
    }
    let end = path.iter().position(|&c| c == 0).unwrap_or(path.len());
    Ok(Some((
        format.normalize(PathBuf::from(OsString::from_wide(&path[..end]))),
        format,
    )))
}

fn rename(src: &Path, dst: &Path, replace: bool) -> io::Result<()> {
    let flags = if replace {
        MOVEFILE_REPLACE_EXISTING
    } else {
        0
    };
    if unsafe {
        MoveFileExW(
            wide(src.as_os_str()).as_ptr(),
            wide(dst.as_os_str()).as_ptr(),
            flags,
        )
    } == 0
    {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

fn publish(src: &Path, dst: &Path, replace: bool) -> io::Result<()> {
    if src == dst {
        return Ok(());
    }
    match rename(src, dst, replace) {
        Err(e) if e.raw_os_error() == Some(ERROR_NOT_SAME_DEVICE as i32) => {}
        other => return other,
    }
    copy_across_volumes(src, dst, replace)
}

fn copy_across_volumes(src: &Path, dst: &Path, replace: bool) -> io::Result<()> {
    // Never truncate the destination or expose a partial MP4 if the copy fails.
    let temp = dst.with_file_name(format!(
        ".qk-{}-{}.part",
        std::process::id(),
        src.file_stem().unwrap_or_default().to_string_lossy()
    ));
    let mut input = fs::File::open(src)?;
    let mut output = fs::File::create_new(&temp)?;
    let result = (|| {
        io::copy(&mut input, &mut output)?;
        output.sync_all()?;
        drop(output);
        rename(&temp, dst, replace)
    })();
    if result.is_err() {
        let _ = fs::remove_file(temp);
    }
    result?;
    drop(input);
    let _ = fs::remove_file(src);
    Ok(())
}

fn publish_gif(owner: HWND, source: &Path, destination: &Path, replace: bool) -> io::Result<()> {
    // Decode on a fresh MTA thread. The original remains intact through a
    // failed decode, write, or publication. No partial file replaces the target.
    let source = source.to_path_buf();
    let destination = destination.to_path_buf();
    let worker = std::thread::Builder::new()
        .name("qingkuang-gif-export".into())
        .spawn(move || {
            let stage = source.with_extension("gif.part");
            let file = fs::File::create_new(&stage)?;
            let result = (|| {
                let mut writer = io::BufWriter::new(file);
                gif::encode(&source, &mut writer)?;
                writer.get_ref().sync_all()?;
                drop(writer);
                publish(&stage, &destination, replace)
            })();
            let _ = fs::remove_file(&stage);
            result
        })?;
    wait_for_gif(owner, &worker);
    worker
        .join()
        .map_err(|_| io::Error::other("GIF export interrupted"))?
}

fn wait_for_gif(owner: HWND, worker: &std::thread::JoinHandle<io::Result<()>>) {
    if worker.is_finished() || (cfg!(test) && owner.is_null()) {
        return;
    }
    use windows_sys::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
    };
    unsafe {
        let mut display: MONITORINFO = zeroed();
        display.cbSize = size_of::<MONITORINFO>() as u32;
        let hmon = MonitorFromWindow(owner, MONITOR_DEFAULTTONEAREST);
        let dpi = windows_sys::Win32::UI::HiDpi::GetDpiForWindow(owner).max(96) as i32;
        let scale = |n: i32| n * dpi / 96;
        let (w, h) = (scale(330), scale(96));
        let (x, y) = if GetMonitorInfoW(hmon, &mut display) != 0 {
            let r = display.rcWork;
            ((r.left + r.right - w) / 2, (r.top + r.bottom - h) / 2)
        } else {
            (20, 20)
        };
        let title = wide(OsStr::new(tr("正在导出 GIF", "Exporting GIF")));
        let description = wide(OsStr::new(tr(
            "正在生成动图，请稍候…",
            "Creating the animation, please wait…",
        )));
        let window = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
            w!("STATIC"),
            title.as_ptr(),
            WS_POPUP | WS_CAPTION | WS_VISIBLE,
            x,
            y,
            w,
            h,
            owner,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null(),
        );
        if !window.is_null() {
            let label = CreateWindowExW(
                0,
                w!("STATIC"),
                description.as_ptr(),
                WS_CHILD | WS_VISIBLE | 1,
                0,
                scale(19),
                w - scale(6),
                scale(29),
                window,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null(),
            );
            if !label.is_null() {
                let font = windows_sys::Win32::Graphics::Gdi::GetStockObject(
                    windows_sys::Win32::Graphics::Gdi::DEFAULT_GUI_FONT,
                );
                SendMessageW(label, WM_SETFONT, font as usize, 1);
            }
        }
        let mut quit = None;
        while !worker.is_finished() {
            let mut msg = zeroed();
            // Bound each pump so a busy queue cannot starve the worker check.
            for _ in 0..32 {
                if PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_REMOVE) == 0 {
                    break;
                }
                if msg.message == WM_QUIT {
                    quit = Some(msg.wParam as i32);
                } else {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
            MsgWaitForMultipleObjectsEx(0, std::ptr::null(), 30, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
        }
        if !window.is_null() {
            DestroyWindow(window);
        }
        if let Some(code) = quit {
            PostQuitMessage(code);
        }
    }
}

#[cfg(test)]
fn message(_: HWND, text: &str, _: u32) -> i32 {
    eprintln!("dialog: {text}");
    IDCANCEL
}

#[cfg(not(test))]
fn message(owner: HWND, text: &str, flags: u32) -> i32 {
    unsafe {
        MessageBoxW(
            owner,
            wide(OsStr::new(text)).as_ptr(),
            w!("QingKuang"),
            flags | MB_TOPMOST,
        )
    }
}

fn discard(owner: HWND, source: &Path) {
    if let Err(e) = fs::remove_file(source) {
        if e.kind() != io::ErrorKind::NotFound {
            message(
                owner,
                &format!(
                    "{}\n{}\n{e}",
                    tr(
                        "无法删除临时录屏文件。",
                        "Cannot remove temporary recording."
                    ),
                    source.display()
                ),
                MB_ICONERROR,
            );
        }
    }
}

pub(super) fn prompt(owner: HWND, source: &Path) {
    let mut failed = false;
    loop {
        let issue = match choose(owner, source) {
            Ok(None) => {
                if !failed {
                    discard(owner, source);
                }
                break;
            }
            Ok(Some((dst, format))) => {
                let replace = dst != source && dst.exists();
                if replace
                    && message(
                        owner,
                        &format!(
                            "{}\n{}",
                            tr("文件已存在，是否替换？", "Replace this existing file?"),
                            dst.display()
                        ),
                        MB_YESNO | MB_DEFBUTTON2 | MB_ICONWARNING,
                    ) != IDYES
                {
                    continue;
                }
                let result = match format {
                    Format::Mp4 => publish(source, &dst, replace),
                    Format::Gif => publish_gif(owner, source, &dst, replace),
                };
                match result {
                    Ok(()) => {
                        if format == Format::Gif {
                            discard(owner, source);
                        }
                        break;
                    }
                    Err(e) => format!(
                        "{}\n{}\n{e}",
                        tr("另存失败。", "Could not save."),
                        dst.display()
                    ),
                }
            }
            Err(e) => format!(
                "{} (0x{e:X})",
                tr("无法打开另存为窗口。", "Cannot open Save As.")
            ),
        };
        failed = true;
        if message(
            owner,
            &format!(
                "{issue}\n\n{}\n{}",
                tr(
                    "重试可另选 MP4 或 GIF；取消会保留原始录屏：",
                    "Retry to save as MP4 or GIF. Cancel keeps the original recording:"
                ),
                source.display()
            ),
            MB_RETRYCANCEL | MB_ICONERROR,
        ) != IDRETRY
        {
            break;
        }
    }
}

#[cfg(test)]
thread_local! { pub(super) static CANCEL: std::cell::Cell<bool> = const { std::cell::Cell::new(false) }; }

#[cfg(test)]
mod tests {
    use super::*;
    // The dialog runs on an isolated desktop. Drive the standard filename
    // control and OK button rather than bypassing GetSaveFileNameW.
    pub(super) unsafe extern "system" fn drive(owner: HWND, _: u32, id: usize, _: u32) {
        let dialog = FindWindowW(w!("#32770"), std::ptr::null());
        if dialog.is_null() || dialog == owner || IsWindowVisible(dialog) == 0 {
            return;
        }
        let phase = GIF.get();
        if phase == 1 {
            unsafe extern "system" fn combo_find(child: HWND, data: isize) -> i32 {
                let mut buf = [0u16; 64];
                let n = GetClassNameW(child, buf.as_mut_ptr(), 64);
                let class = String::from_utf16_lossy(&buf[..n as usize]);
                if class.eq_ignore_ascii_case("ComboBox")
                    && SendMessageW(child, CB_GETCOUNT, 0, 0) == 2
                {
                    *(data as *mut HWND) = child;
                    0
                } else {
                    1
                }
            }
            let mut combo = GetDlgItem(dialog, 0x470);
            if combo.is_null() {
                EnumChildWindows(dialog, Some(combo_find), (&mut combo as *mut HWND) as isize);
            }
            if combo.is_null() {
                GIF.set(0);
                KillTimer(owner, id);
                PostMessageW(dialog, WM_COMMAND, IDCANCEL as usize, 0);
                return;
            }
            windows_sys::Win32::UI::Input::KeyboardAndMouse::SetFocus(combo);
            SendMessageW(combo, WM_KEYDOWN, 0x23, 0); // VK_END chooses GIF.
            SendMessageW(combo, WM_KEYUP, 0x23, 0);
            SendMessageW(combo, CB_SETCURSEL, 1, 0);
            let target = GetParent(combo);
            let control = GetDlgCtrlID(combo) as usize;
            SendMessageW(
                target,
                WM_COMMAND,
                control | ((CBN_SELENDOK as usize) << 16),
                combo as isize,
            );
            SendMessageW(
                target,
                WM_COMMAND,
                control | ((CBN_SELCHANGE as usize) << 16),
                combo as isize,
            );
            GIF.set(2);
            return;
        }
        KillTimer(owner, id);
        GIF.set(0);
        let command = if CANCEL.replace(false) {
            IDCANCEL
        } else if phase == 2 {
            IDOK
        } else {
            unsafe extern "system" fn edit(child: HWND, param: isize) -> i32 {
                let mut buf = [0u16; 256];
                let n = GetClassNameW(child, buf.as_mut_ptr(), 256);
                if !String::from_utf16_lossy(&buf[..n as usize]).eq_ignore_ascii_case("Edit") {
                    return 1;
                }
                let n = GetWindowTextW(child, buf.as_mut_ptr(), 256);
                if !String::from_utf16_lossy(&buf[..n as usize]).starts_with("QingKuang_") {
                    return 1;
                }
                let path = wide(videos().unwrap().join("合成区域.mp4").as_os_str());
                *(param as *mut bool) = SetWindowTextW(child, path.as_ptr()) != 0;
                0
            }
            let mut changed = false;
            EnumChildWindows(dialog, Some(edit), (&mut changed as *mut bool) as isize);
            if changed {
                IDOK
            } else {
                IDCANCEL
            }
        };
        eprintln!("System save dialog on test desktop: {command}");
        PostMessageW(dialog, WM_COMMAND, command as usize, 0);
    }

    thread_local! { static GIF: std::cell::Cell<u8> = const { std::cell::Cell::new(0) }; }

    #[test]
    fn isolated_recording_save_as_gif() {
        use crate::recording::{dimensions, record};
        use windows_sys::Win32::{
            Foundation::RECT,
            System::{StationsAndDesktops::*, Threading::GetCurrentThreadId},
        };
        let r = RECT {
            left: 100,
            top: 80,
            right: 421,
            bottom: 311,
        };
        assert_eq!(dimensions(r), Some((320, 230)));
        let _files = crate::recording::test_files();
        let source = output().unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let producer = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(920));
            tx.send(()).ok();
        });
        let recording = source.clone();
        std::thread::spawn(move || {
            record(
                recording,
                r,
                rx,
                &crate::recording::AudioSwitch::new(true, false),
            )
        })
        .join()
        .unwrap()
        .unwrap();
        producer.join().unwrap();
        let chosen = Format::Gif.normalize(videos().unwrap().join(source.file_stem().unwrap()));
        unsafe {
            let current = GetThreadDesktop(GetCurrentThreadId());
            let name = wide(OsStr::new(&format!("QK.GIF.Test.{}", std::process::id())));
            let sandbox = CreateDesktopW(
                name.as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                0,
                0x01ff,
                std::ptr::null(),
            );
            assert!(!sandbox.is_null(), "cannot create isolated test desktop");
            assert_ne!(
                SetThreadDesktop(sandbox),
                0,
                "cannot use isolated test desktop"
            );
            let owner = CreateWindowExW(
                0,
                w!("STATIC"),
                w!("QK synthetic owner"),
                WS_POPUP,
                0,
                0,
                20,
                20,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null(),
            );
            assert!(!owner.is_null());
            GIF.set(1);
            prompt(owner, &source);
            DestroyWindow(owner);
            assert_ne!(SetThreadDesktop(current), 0);
            CloseDesktop(sandbox);
        }
        let result = fs::read(&chosen).expect("GIF Save As did not publish the chosen GIF");
        assert_eq!(&result[..6], b"GIF89a");
        assert_eq!(result.last().copied(), Some(0x3b));
        assert!(!source.exists());
        assert!(
            result
                .windows(4)
                .filter(|p| *p == b"\x21\xf9\x04\x04")
                .count()
                > 2
        );
        if let Some(fixture) = std::env::var_os("QINGKUANG_TEST_GIF_FIXTURE") {
            fs::copy(&chosen, fixture).unwrap();
        }
        fs::remove_file(chosen).unwrap();
    }

    #[test]
    fn gif_decode_failure_keeps_recording_and_existing_destination() {
        let root = videos().unwrap().join("invalid-gif-input");
        fs::create_dir_all(&root).unwrap();
        let source = root.join("invalid.mp4");
        let dest = root.join("existing.gif");
        fs::write(&source, b"not an MP4").unwrap();
        fs::write(&dest, b"previous GIF").unwrap();
        assert!(publish_gif(std::ptr::null_mut(), &source, &dest, true).is_err());
        assert_eq!(fs::read(&source).unwrap(), b"not an MP4");
        assert_eq!(fs::read(&dest).unwrap(), b"previous GIF");
        assert!(!source.with_extension("gif.part").exists());
        fs::remove_file(source).unwrap();
        fs::remove_file(dest).unwrap();
        fs::remove_dir(root).unwrap();
    }

    #[test]
    #[ignore = "manual 10-second synthetic 1080p GIF timing"]
    fn benchmark_ten_second_1080p_gif() {
        let root = videos().unwrap().join("gif-benchmark");
        fs::create_dir_all(&root).unwrap();
        let source = root.join("test.mp4");
        let dest = root.join("test.gif");
        fs::File::create_new(&source).unwrap();
        let (w, h) = (1920usize, 1080usize);
        let mut pixels = vec![0u32; w * h];
        let encoder =
            crate::recording::encoder::Encoder::open(&source, w as u32, h as u32, false).unwrap();
        for n in 0..300i64 {
            let x = (n as usize * 5) % (w - 300);
            for (y, row) in pixels.chunks_exact_mut(w).enumerate() {
                row.fill(0xff243a50 + ((y as u32 / 24) << 8));
                if (70..900).contains(&y) {
                    row[x..x + 300].fill(if y % 40 < 5 { 0xff101010 } else { 0xffefecec });
                }
            }
            let interval = |i: i64| i * 10_000_000 / 30;
            encoder
                .frame(&pixels, interval(n), interval(n + 1) - interval(n))
                .unwrap();
        }
        encoder.finish().unwrap();
        let start = std::time::Instant::now();
        publish_gif(std::ptr::null_mut(), &source, &dest, false).unwrap();
        eprintln!(
            "10 s 1080p => GIF in {:.3} s, {} bytes",
            start.elapsed().as_secs_f64(),
            dest.metadata().unwrap().len()
        );
        if let Some(fixture) = std::env::var_os("QINGKUANG_TEST_GIF_BENCHMARK_FIXTURE") {
            fs::copy(&dest, fixture).unwrap();
        }
        fs::remove_file(source).unwrap();
        fs::remove_file(dest).unwrap();
        fs::remove_dir(root).unwrap();
    }

    #[test]
    fn extension_conflicts_and_recovery() {
        assert_eq!(Format::Mp4.normalize("name".into()), Path::new("name.mp4"));
        assert_eq!(Format::Mp4.normalize("a.b".into()), Path::new("a.b.mp4"));
        assert_eq!(Format::Mp4.normalize("a.MP4".into()), Path::new("a.MP4"));
        assert_eq!(Format::Gif.normalize("a.MP4".into()), Path::new("a.gif"));
        assert_eq!(Format::Mp4.normalize("a.GIF".into()), Path::new("a.mp4"));
        assert_eq!(Format::Gif.normalize("a.GIF".into()), Path::new("a.GIF"));
        assert_eq!(Format::Gif.normalize("a.b".into()), Path::new("a.b.gif"));
        let dir = videos().unwrap().join("publish");
        fs::create_dir_all(&dir).unwrap();
        let src = dir.join("pending.mp4");
        let dst = dir.join("chosen.mp4");
        fs::write(&src, b"new").unwrap();
        fs::write(&dst, b"old").unwrap();
        assert!(publish(&src, &dst, false).is_err());
        assert!(copy_across_volumes(&src, &dst, false).is_err());
        assert_eq!(fs::read(&src).unwrap(), b"new");
        assert_eq!(fs::read(&dst).unwrap(), b"old");
        copy_across_volumes(&src, &dst, true).unwrap();
        assert_eq!(fs::read(&dst).unwrap(), b"new");
        assert!(!src.exists());
        fs::remove_file(dst).unwrap();
        fs::remove_dir(dir).unwrap();
    }
}
