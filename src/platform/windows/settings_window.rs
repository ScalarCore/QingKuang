use super::shortcuts;
use crate::{
    ffi::Wide,
    ocr_models,
    provider::Provider,
    secret,
    settings::{self, Hotkey},
    settings_ui::{Language, OcrStatus, Preferences, SettingsBackend},
};
use std::cell::Cell;
use windows_sys::Win32::{
    Foundation::{HINSTANCE, HWND},
    UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};

const HOTKEY_IDS: [i32; 2] = [1, 2];
const SETTINGS_CHANGED: u32 = WM_APP + 5;

thread_local! {
    static HOTKEYS: Cell<[Hotkey; 2]> = const { Cell::new([Hotkey { mods: 0, vk: 0 }; 2]) };
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Ocr {
    installed: extern "C" fn() -> bool,
    start: extern "C" fn() -> bool,
    state: extern "C" fn() -> i32,
    progress: extern "C" fn() -> i32,
    error: Option<extern "C" fn() -> Wide>,
}

fn register(controller: HWND, id: i32, key: Hotkey) -> bool {
    key.vk == 0 || unsafe { RegisterHotKey(controller, id, key.mods | MOD_NOREPEAT, key.vk) != 0 }
}

#[no_mangle]
pub(crate) extern "C" fn qk_register_hotkeys(controller: HWND) {
    let cfg = settings::read();
    shortcuts::initialize(&cfg);
    settings::set_hidden_features(settings::hidden_features(&cfg));
    settings::set_language(Language::from_code(settings::lookup(&cfg, "language")));
    let capture = settings::lookup(&cfg, "capture_hotkey");
    let pin = settings::lookup(&cfg, "pin_hotkey");
    let defaults = ["Ctrl+Shift+A", "F1", "Ctrl+Alt+A"];
    let candidates = if capture.is_empty() {
        defaults.as_slice()
    } else {
        std::slice::from_ref(&capture)
    };
    let capture = candidates
        .iter()
        .filter_map(|text| settings::hotkey(text))
        .find(|&key| register(controller, HOTKEY_IDS[0], key))
        .unwrap_or_default();
    let pin = settings::hotkey(if pin.is_empty() { "F3" } else { pin })
        .filter(|&key| register(controller, HOTKEY_IDS[1], key))
        .unwrap_or_default();
    HOTKEYS.set([capture, pin]);
}

#[no_mangle]
pub(crate) extern "C" fn qk_unregister_hotkeys(controller: HWND) {
    for id in HOTKEY_IDS {
        unsafe {
            UnregisterHotKey(controller, id);
        }
    }
    HOTKEYS.set([Hotkey::default(); 2]);
}

#[no_mangle]
extern "C" fn qk_active_hotkey_label(pin: bool) -> Wide {
    Wide::owned(active_label(pin).encode_utf16())
}

pub(crate) fn active_label(pin: bool) -> String {
    let key = HOTKEYS.get()[usize::from(pin)];
    if key.vk == 0 {
        String::new()
    } else {
        settings::hotkey_label(key)
    }
}

fn swap_hotkeys(controller: HWND, proposed: [Hotkey; 2]) -> Result<(), Hotkey> {
    let old = HOTKEYS.get();
    qk_unregister_hotkeys(controller);
    let active = HOTKEY_IDS.map(|id| {
        let key = proposed[(id - HOTKEY_IDS[0]) as usize];
        register(controller, id, key)
    });
    if let Some(failed) = active.iter().position(|&ok| !ok) {
        qk_unregister_hotkeys(controller);
        let [capture, pin] = old;
        let restored = [
            if register(controller, HOTKEY_IDS[0], capture) {
                capture
            } else {
                Hotkey::default()
            },
            if register(controller, HOTKEY_IDS[1], pin) {
                pin
            } else {
                Hotkey::default()
            },
        ];
        HOTKEYS.set(restored);
        return Err(proposed[failed]);
    }
    HOTKEYS.set(proposed);
    Ok(())
}

pub(super) struct WindowsSettings {
    pub(super) controller: HWND,
    ocr: Ocr,
}

impl SettingsBackend for WindowsSettings {
    fn load(&self) -> Preferences {
        let cfg = settings::read();
        let provider = Provider::from_code(settings::lookup(&cfg, "provider"));
        Preferences {
            provider,
            custom_base_url: settings::lookup(&cfg, "custom_base_url").into(),
            language: Language::from_code(settings::lookup(&cfg, "language")),
            local_keys: shortcuts::load(&cfg),
            shortcuts: HOTKEYS.get().map(settings::hotkey_label),
            autostart: settings::qk_autostart(),
            hidden: settings::hidden_features(&cfg),
            api_key: secret::reveal(settings::lookup(&cfg, provider.key_field())),
            model: settings::lookup(&cfg, provider.model_field()).into(),
        }
    }

    fn credentials(&self, provider: Provider) -> (String, String) {
        let cfg = settings::read();
        (
            secret::reveal(settings::lookup(&cfg, provider.key_field())),
            settings::lookup(&cfg, provider.model_field()).into(),
        )
    }

    fn save(&self, prefs: &Preferences) -> Result<(), String> {
        let [capture, pin] = prefs
            .shortcuts
            .each_ref()
            .map(|value| settings::hotkey(value).unwrap_or_default());
        if capture.vk != 0 && capture == pin {
            return Err(prefs
                .language
                .text(
                    "截图和贴图剪贴板不能用同一个快捷键。",
                    "Choose different shortcuts for capture and pin.",
                )
                .into());
        }
        let keys = shortcuts::validate(&prefs.local_keys, [capture, pin], prefs.language)?;
        let old = HOTKEYS.get();
        swap_hotkeys(self.controller, [capture, pin]).map_err(|key| {
            let label = settings::hotkey_label(key);
            if prefs.language == Language::En {
                format!("{label} is in use. Choose another shortcut.")
            } else {
                format!("快捷键 {label} 已被其他程序占用，请换一个。")
            }
        })?;
        let Some(key) = secret::protect(&prefs.api_key) else {
            let _ = swap_hotkeys(self.controller, old);
            return Err(prefs
                .language
                .text(
                    "无法加密 API Key，设置未保存。",
                    "Could not encrypt the API key.",
                )
                .into());
        };
        let mut entries = vec![
            ("provider".into(), prefs.provider.code().into()),
            ("language".into(), prefs.language.code().into()),
            ("capture_hotkey".into(), settings::hotkey_label(capture)),
            ("pin_hotkey".into(), settings::hotkey_label(pin)),
            (prefs.provider.key_field().into(), key),
            (prefs.provider.model_field().into(), prefs.model.clone()),
        ];
        if prefs.provider == Provider::Custom {
            entries.push(("custom_base_url".into(), prefs.custom_base_url.clone()));
        }
        entries.extend(
            shortcuts::BINDINGS
                .iter()
                .zip(&prefs.local_keys)
                .map(|(b, k)| (b.id.into(), k.clone())),
        );
        entries.extend(
            settings::FEATURES
                .iter()
                .zip(prefs.hidden)
                .map(|(f, hidden)| (f.1.into(), if hidden { "0" } else { "1" }.into())),
        );
        if !settings::save(&entries) {
            let _ = swap_hotkeys(self.controller, old);
            return Err(format!(
                "{}: \n{}",
                prefs
                    .language
                    .text("无法保存设置文件", "Could not save settings"),
                settings::settings_path().display()
            ));
        }
        shortcuts::install(keys);
        settings::set_hidden_features(prefs.hidden);
        settings::set_language(prefs.language);
        if prefs.autostart != settings::qk_autostart() {
            settings::qk_set_autostart(prefs.autostart);
        }
        unsafe {
            PostMessageW(self.controller, SETTINGS_CHANGED, 0, 0);
        }
        Ok(())
    }

    fn ocr_status(&self) -> OcrStatus {
        match (self.ocr.state)() {
            1 => OcrStatus::Downloading((self.ocr.progress)().clamp(0, 1000) as u16),
            3 => OcrStatus::Failed(
                self.ocr
                    .error
                    .map_or_else(ocr_models::error, |callback| unsafe {
                        String::from_utf16_lossy(callback().read())
                    }),
            ),
            _ if (self.ocr.installed)() => OcrStatus::Installed,
            _ => OcrStatus::Missing {
                fallback: "当前使用 Windows 识别。安装 PP-OCRv5 后可用截图翻译。",
            },
        }
    }

    fn start_ocr_download(&self) {
        (self.ocr.start)();
    }

    fn uninstall_ocr(&self) -> Result<(), String> {
        crate::ppocr::release();
        ocr_models::uninstall()
    }
}

#[no_mangle]
pub(crate) extern "C" fn qk_open_settings(instance: HINSTANCE, controller: HWND) {
    qk_open_settings_with(
        instance,
        controller,
        Ocr {
            installed: ocr_models::installed,
            start: ocr_models::start,
            state: ocr_models::state,
            progress: ocr_models::progress,
            error: None,
        },
    );
}

#[no_mangle]
extern "C" fn qk_open_settings_with(instance: HINSTANCE, controller: HWND, ocr: Ocr) {
    super::settings_host::open(instance, WindowsSettings { controller, ocr });
}

/// Used when translation is requested before a key has been entered.
pub(crate) fn open_translation_settings(instance: HINSTANCE, controller: HWND) {
    qk_open_settings(instance, controller);
    super::settings_host::show_translation();
}

pub(crate) fn open_tools(instance: HINSTANCE, controller: HWND) {
    qk_open_settings(instance, controller);
    super::settings_host::show_tools();
}

#[no_mangle]
pub(crate) extern "C" fn qk_close_settings() {
    super::settings_host::close();
}

pub(crate) fn record_global_shortcut(pin: bool) -> bool {
    super::settings_host::record_global_shortcut(active_label(pin))
}

pub(crate) fn handle_message(msg: &MSG) -> bool {
    super::settings_host::handle_message(msg)
}
