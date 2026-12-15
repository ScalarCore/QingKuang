//! Stage the MP4 privately until the user chooses a destination.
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

fn mp4(mut path: PathBuf) -> PathBuf {
    if !path
        .extension()
        .is_some_and(|s| s.eq_ignore_ascii_case("mp4"))
    {
        path.as_mut_os_string().push(".mp4");
    }
    path
}

fn choose(owner: HWND, source: &Path) -> Result<Option<PathBuf>, u32> {
    let mut path = vec![0u16; 32768];
    let name = wide(source.file_name().unwrap_or_default());
    path[..name.len()].copy_from_slice(&name);
    let root = videos()
        .filter(|p| fs::create_dir_all(p).is_ok())
        .unwrap_or_default();
    let folder = wide(root.as_os_str());
    let title = wide(OsStr::new(tr("录屏另存为", "Save recording as")));
    unsafe {
        let mut dialog: OPENFILENAMEW = zeroed();
        dialog.lStructSize = size_of::<OPENFILENAMEW>() as u32;
        dialog.hwndOwner = owner;
        dialog.lpstrTitle = title.as_ptr();
        dialog.lpstrInitialDir = folder.as_ptr();
        dialog.lpstrFilter = w!("MP4 (*.mp4)\0*.mp4\0");
        dialog.nFilterIndex = 1;
        dialog.lpstrFile = path.as_mut_ptr();
        dialog.nMaxFile = path.len() as u32;
        dialog.lpstrDefExt = w!("mp4");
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
    }
    let end = path.iter().position(|&c| c == 0).unwrap_or(path.len());
    Ok(Some(mp4(PathBuf::from(OsString::from_wide(&path[..end])))))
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
    loop {
        let issue = match choose(owner, source) {
            Ok(None) => {
                discard(owner, source);
                break;
            }
            Ok(Some(dst)) => {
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
                match publish(source, &dst, replace) {
                    Ok(()) => break,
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
        if message(
            owner,
            &format!(
                "{issue}\n\n{}\n{}",
                tr(
                    "取消将删除临时录屏文件：",
                    "Cancel to discard the temporary recording:"
                ),
                source.display()
            ),
            MB_RETRYCANCEL | MB_ICONERROR,
        ) != IDRETRY
        {
            discard(owner, source);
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
        KillTimer(owner, id);
        let command = if CANCEL.replace(false) {
            IDCANCEL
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
    #[test]
    fn extension_conflicts_and_recovery() {
        assert_eq!(mp4("name".into()), Path::new("name.mp4"));
        assert_eq!(mp4("a.b".into()), Path::new("a.b.mp4"));
        assert_eq!(mp4("a.MP4".into()), Path::new("a.MP4"));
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
