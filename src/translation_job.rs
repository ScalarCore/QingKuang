use crate::{
    ffi::Wide,
    ocr_job::{self, Image},
    scroll_window::Bitmap,
    settings::tr,
    translation::{self, Status},
    translation_layout,
};
use std::{
    collections::HashMap,
    ptr,
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Arc, LazyLock, Mutex,
    },
    thread,
};
use windows_sys::Win32::{
    Foundation::HWND,
    Graphics::Gdi::GdiFlush,
    UI::WindowsAndMessaging::{PostMessageW, WM_APP},
};

type Output = extern "C" fn(*mut std::ffi::c_void, *const u32, i32, i32, Wide, Wide);
struct Completed {
    pixels: Vec<u32>,
    w: i32,
    h: i32,
    text: Vec<u16>,
    note: Vec<u16>,
}
struct Slot {
    cancel: Arc<AtomicBool>,
    id: usize,
    completed: Option<Completed>,
}
static NEXT: AtomicUsize = AtomicUsize::new(1);
static PENDING: LazyLock<Mutex<HashMap<usize, Slot>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn translation(image: &Image, cancel: &AtomicBool) -> Result<(Bitmap, Vec<u16>, String), String> {
    let result = ocr_job::model(image, cancel).map_err(|code| {
        if code == 0 {
            tr(
                "未安装文字识别模型：托盘右键「设置」里可下载",
                "Download the OCR model in Settings first",
            )
        } else {
            tr("文字识别失败", "OCR failed")
        }
    })?;
    if result.words.is_empty() {
        return Err(tr("没有识别到文字", "No text detected").into());
    }
    let (text, offsets, rights, breaks) = result.assemble(false);
    let mut paragraphs = Vec::new();
    let heads: Vec<_> = breaks
        .iter()
        .enumerate()
        .filter_map(|(i, &v)| (v != 0).then_some(i))
        .chain([breaks.len()])
        .collect();
    let mut request = String::new();
    for (i, head) in heads.windows(2).enumerate() {
        let (first, end) = (head[0], head[1]);
        let start = offsets[result.lines[first].first as usize].start as usize;
        let finish = offsets[result.lines[end - 1].end as usize - 1].end as usize;
        let original = &text[start..finish];
        if i != 0 {
            request.push('\n');
        }
        request.push_str(&format!(
            "[{}] {}",
            i + 1,
            String::from_utf16_lossy(original)
        ));
        paragraphs.push((first..end, original));
    }
    let (mut chinese, mut latin) = (0, 0);
    for c in request.chars() {
        if ('\u{4e00}'..='\u{9fff}').contains(&c) {
            chinese += 1;
        } else if c.is_ascii_alphabetic() {
            latin += 1;
        }
    }
    let english = chinese > 0 && chinese * 4 >= latin;
    if cancel.load(Ordering::Acquire) {
        return Err(String::new());
    }
    let reply = translation::translate(request, english);
    if cancel.load(Ordering::Acquire) {
        return Err(String::new());
    }
    match reply.status {
        Status::Ok => {}
        Status::NoKey => {
            return Err(tr(
                "请在设置中检查翻译服务、API Key 和模型",
                "Check the provider, API key and model in Settings",
            )
            .into())
        }
        Status::Auth => {
            return Err(tr(
                "请检查 API Key 及模型权限",
                "Check the API key and model access",
            )
            .into())
        }
        Status::Balance => return Err(tr("翻译账户余额不足", "Insufficient API balance").into()),
        Status::Network => {
            return Err(tr(
                "无法连接翻译服务，请检查网络",
                "Cannot connect to the translation service",
            )
            .into())
        }
        Status::Server => {
            return Err(format!(
                "{}{}",
                tr("翻译失败：", "Translation failed: "),
                reply.text
            ))
        }
    }
    let mut bitmap = Bitmap::default();
    if !bitmap.make(image.w, image.h) {
        return Err(tr("内存不足", "Out of memory").into());
    }
    bitmap.pixels_mut().copy_from_slice(&image.pixels);
    let reply_text: Vec<_> = reply.text.encode_utf16().collect();
    let rendered = translation_layout::render_ocr(
        bitmap.dc,
        image,
        english,
        &result,
        &rights,
        &paragraphs,
        &reply_text,
    );
    unsafe {
        GdiFlush();
    }
    for pixel in bitmap.pixels_mut() {
        *pixel |= 0xff00_0000;
    }
    let language = if english {
        tr("译成英文", "English")
    } else {
        tr("译成中文", "Chinese")
    };
    let cache = if reply.local_cache {
        tr("（缓存）", " (cached)")
    } else {
        ""
    };
    Ok((
        bitmap,
        rendered,
        crate::platform::windows::shortcuts::toggle_hint(&format!("{language}{cache}")),
    ))
}

#[cfg(test)]
pub(crate) fn mock_result(pin: HWND, w: i32, h: i32) -> usize {
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let completed = Completed {
        pixels: vec![0xff123456; (w * h) as usize],
        w,
        h,
        text: vec![65],
        note: vec![65],
    };
    PENDING.lock().unwrap().insert(
        pin as usize,
        Slot {
            id,
            completed: Some(completed),
            cancel: Arc::new(AtomicBool::new(false)),
        },
    );
    id
}

#[no_mangle]
pub(crate) unsafe extern "C" fn qk_translate_pin(
    pin: HWND,
    pixels: *const u32,
    w: i32,
    h: i32,
) -> bool {
    let Some(image) = Image::copy(pixels, w, h) else {
        return false;
    };
    let target = pin as usize;
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let cancel = Arc::new(AtomicBool::new(false));
    PENDING.lock().unwrap().insert(
        target,
        Slot {
            cancel: cancel.clone(),
            id,
            completed: None,
        },
    );
    let started = thread::Builder::new()
        .name("Screenshot translation".into())
        .spawn(move || {
            let result = match translation(&image, &cancel) {
                Ok((mut image, text, note)) => Completed {
                    w: image.w,
                    h: image.h,
                    pixels: image.pixels_mut().to_vec(),
                    text,
                    note: note.encode_utf16().collect(),
                },
                Err(note) => Completed {
                    w: 0,
                    h: 0,
                    pixels: Vec::new(),
                    text: Vec::new(),
                    note: note.encode_utf16().collect(),
                },
            };
            let mut pending = PENDING.lock().unwrap();
            let Some(slot) = pending.get_mut(&target).filter(|slot| slot.id == id) else {
                return;
            };
            slot.completed = Some(result);
            if PostMessageW(target as HWND, WM_APP + 4, id, 0) == 0 {
                pending.remove(&target);
            }
        })
        .is_ok();
    if !started {
        PENDING.lock().unwrap().remove(&target);
    }
    started
}

#[no_mangle]
pub(crate) extern "C" fn qk_drop_pin_translation(pin: HWND) {
    if let Some(slot) = PENDING.lock().unwrap().remove(&(pin as usize)) {
        slot.cancel.store(true, Ordering::Release);
    }
}

#[no_mangle]
pub(crate) extern "C" fn qk_take_pin_translation(
    pin: HWND,
    id: usize,
    context: *mut std::ffi::c_void,
    receive: Output,
) -> bool {
    let result = {
        let mut pending = PENDING.lock().unwrap();
        if !pending
            .get(&(pin as usize))
            .is_some_and(|slot| slot.id == id && slot.completed.is_some())
        {
            return false;
        }
        pending
            .remove(&(pin as usize))
            .and_then(|slot| slot.completed)
    };
    let Some(result) = result else {
        return false;
    };
    let pixels = if result.pixels.is_empty() {
        ptr::null()
    } else {
        result.pixels.as_ptr()
    };
    receive(
        context,
        pixels,
        result.w,
        result.h,
        Wide::borrowed(&result.text),
        Wide::borrowed(&result.note),
    );
    true
}

#[no_mangle]
pub(crate) unsafe extern "C" fn qk_translation_needs_key(
    instance: windows_sys::Win32::Foundation::HINSTANCE,
    controller: HWND,
) -> bool {
    use windows_sys::{core::w, Win32::UI::WindowsAndMessaging::*};
    if translation::qk_translation_has_key() {
        return false;
    }
    if MessageBoxW(
        ptr::null_mut(),
        if crate::settings::english() {
            w!("Configure the translation service in Settings now?")
        } else {
            w!("截图翻译需要配置服务和 API Key，要现在打开设置吗？")
        },
        if crate::settings::english() {
            w!("QingKuang · Translation")
        } else {
            w!("轻框 · 翻译")
        },
        MB_YESNO | MB_ICONINFORMATION | MB_TOPMOST,
    ) == IDYES
    {
        crate::settings_window::qk_open_settings(instance, controller);
    }
    true
}
