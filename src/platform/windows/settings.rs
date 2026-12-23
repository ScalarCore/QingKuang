use crate::{ffi::Wide, settings_ui::Language};
use std::{
    env, fs, io,
    io::{Read, Write},
    os::windows::ffi::OsStrExt,
    path::{Path, PathBuf},
    ptr, slice,
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Mutex,
    },
};
use windows_sys::{
    core::w,
    Win32::{System::Registry::*, UI::Input::KeyboardAndMouse::*},
};

const MAX_CONFIG: u64 = 65536;

static ENGLISH: AtomicBool = AtomicBool::new(false);

/// Optional features with their toolbar command and settings key.
pub(crate) const FEATURES: [(u32, &str); 3] = [
    (14, "feature_ocr"),
    (17, "feature_translate"),
    (18, "feature_record"),
];
static HIDDEN: AtomicUsize = AtomicUsize::new(0);

/// Which features the configuration turns off; everything is on by default.
pub(crate) fn hidden_features(config: &str) -> [bool; 3] {
    FEATURES.map(|(_, key)| lookup(config, key) == "0")
}

pub(crate) fn set_hidden_features(hidden: [bool; 3]) {
    let mask = (0..3)
        .filter(|&i| hidden[i])
        .fold(0, |mask, i| mask | 1 << i);
    HIDDEN.store(mask, Ordering::Relaxed);
}

pub(crate) fn command_enabled(command: u32) -> bool {
    let hidden = HIDDEN.load(Ordering::Relaxed);
    FEATURES
        .iter()
        .enumerate()
        .all(|(i, feature)| feature.0 != command || hidden & (1 << i) == 0)
}

pub(crate) fn set_language(language: Language) {
    ENGLISH.store(language == Language::En, Ordering::Relaxed);
}

pub(crate) fn tr<'a>(zh: &'a str, en: &'a str) -> &'a str {
    if ENGLISH.load(Ordering::Relaxed) {
        en
    } else {
        zh
    }
}

pub(crate) fn english() -> bool {
    ENGLISH.load(Ordering::Relaxed)
}

const DEFAULT_COMMENT: &str = "; 轻框截图设置，可在托盘图标右键「设置」里修改";
const RUN_KEY: *const u16 = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const RUN_VALUE: *const u16 = w!("QingKuangScreenshot");

#[cfg(test)]
thread_local! {
    pub(super) static TEST_PATH: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) };
}

pub(crate) fn settings_path() -> PathBuf {
    #[cfg(test)]
    if let Some(path) = TEST_PATH.with(|p| p.borrow().clone()) {
        return path;
    }
    env::current_exe()
        .map(|exe| exe.with_file_name("QingKuang.ini"))
        .unwrap_or_default()
}

pub(crate) fn read() -> String {
    let mut bytes = Vec::new();
    if fs::File::open(settings_path())
        .and_then(|file| file.take(MAX_CONFIG).read_to_end(&mut bytes))
        .is_err()
        || bytes.len() as u64 == MAX_CONFIG
    {
        return String::new();
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

fn trim(text: &str) -> &str {
    text.trim_matches([' ', '\t', '\r', '\n', '\u{feff}'])
}

fn entry(line: &str) -> Option<(&str, &str)> {
    let line = trim(line);
    if line.starts_with([';', '#']) {
        return None;
    }
    let (name, value) = line.split_once('=')?;
    Some((trim(name), trim(value)))
}

pub(crate) fn lookup<'a>(text: &'a str, name: &str) -> &'a str {
    text.lines()
        .filter_map(entry)
        .find_map(|(key, value)| key.eq_ignore_ascii_case(name).then_some(value))
        .unwrap_or_default()
}

fn update(text: &str, values: &[(String, String)]) -> String {
    let mut lines: Vec<_> = text
        .split_terminator('\n')
        .map(|line| line.strip_suffix('\r').unwrap_or(line).to_owned())
        .collect();
    if lines.is_empty() {
        lines.push(DEFAULT_COMMENT.to_owned());
    }
    for (name, value) in values {
        let replacement = format!("{name}={value}");
        let mut found = false;
        for line in &mut lines {
            if entry(line).is_some_and(|(key, _)| key.eq_ignore_ascii_case(name)) {
                line.clone_from(&replacement);
                found = true;
            }
        }
        if !found {
            lines.push(replacement);
        }
    }
    lines.join("\r\n") + "\r\n"
}

fn write(path: &Path, text: &str) -> io::Result<()> {
    if text.len() as u64 >= MAX_CONFIG {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "settings exceed read limit",
        ));
    }
    static NEXT_TEMP: AtomicUsize = AtomicUsize::new(0);
    let (temp, mut file) = loop {
        let id = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
        let temp = path.with_extension(format!("ini.{}.{id}.tmp", std::process::id()));
        match fs::File::create_new(&temp) {
            Ok(file) => break (temp, file),
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(err),
        }
    };
    let written = file
        .write_all(text.as_bytes())
        .and_then(|_| file.sync_all());
    drop(file);
    let result = written.and_then(|_| fs::rename(&temp, path));
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

#[repr(C)]
struct SettingPair {
    name: Wide,
    value: Wide,
}

#[no_mangle]
extern "C" fn qk_settings_path() -> Wide {
    Wide::owned(settings_path().as_os_str().encode_wide())
}

#[no_mangle]
unsafe extern "C" fn qk_settings_get(name: Wide) -> Wide {
    let name = String::from_utf16_lossy(unsafe { name.read() });
    Wide::owned(lookup(&read(), &name).encode_utf16())
}

#[no_mangle]
unsafe extern "C" fn qk_settings_set(pairs: *const SettingPair, length: usize) -> bool {
    let pairs = if length == 0 {
        &[]
    } else {
        unsafe { slice::from_raw_parts(pairs, length) }
    };
    let values: Vec<_> = pairs
        .iter()
        .map(|pair| unsafe {
            (
                String::from_utf16_lossy(pair.name.read()),
                String::from_utf16_lossy(pair.value.read()),
            )
        })
        .collect();
    save(&values)
}

pub(crate) fn save(values: &[(String, String)]) -> bool {
    static WRITER: Mutex<()> = Mutex::new(());
    let Ok(_writer) = WRITER.lock() else {
        return false;
    };
    write(&settings_path(), &update(&read(), values)).is_ok()
}

/// Encrypts keys that an older version, or a hand edit, left in plain text.
pub(crate) fn migrate_secrets() {
    let values: Vec<_> = crate::provider::Provider::ALL
        .into_iter()
        .filter_map(|provider| {
            let text = read();
            let stored = lookup(&text, provider.key_field());
            if stored.is_empty() || crate::secret::is_protected(stored) {
                return None;
            }
            Some((
                provider.key_field().to_owned(),
                crate::secret::protect(stored)?,
            ))
        })
        .collect();
    if !values.is_empty() {
        save(&values);
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
#[repr(C)]
pub(crate) struct Hotkey {
    pub mods: u32,
    pub vk: u32,
}

const MODS: [(&str, u32); 4] = [
    ("Ctrl", MOD_CONTROL),
    ("Shift", MOD_SHIFT),
    ("Alt", MOD_ALT),
    ("Win", MOD_WIN),
];

const NAMED_KEYS: [(&str, u16); 17] = [
    ("Space", VK_SPACE),
    ("PrintScreen", VK_SNAPSHOT),
    ("Pause", VK_PAUSE),
    ("Insert", VK_INSERT),
    ("Delete", VK_DELETE),
    ("Home", VK_HOME),
    ("End", VK_END),
    ("PageUp", VK_PRIOR),
    ("PageDown", VK_NEXT),
    ("Up", VK_UP),
    ("Down", VK_DOWN),
    ("Left", VK_LEFT),
    ("Right", VK_RIGHT),
    ("Tab", VK_TAB),
    ("Esc", VK_ESCAPE),
    ("Backspace", VK_BACK),
    ("Enter", VK_RETURN),
];

pub(crate) fn hotkey(text: &str) -> Option<Hotkey> {
    let mut key = Hotkey::default();
    let mut rest = trim(text);
    while !rest.is_empty() {
        // A leading '+' in the remaining text can itself name a key.
        let separator = rest
            .char_indices()
            .skip(1)
            .find(|&(_, c)| c == '+')
            .map(|(i, _)| i);
        let (part, tail) = separator.map_or((rest, ""), |pos| (&rest[..pos], &rest[pos + 1..]));
        let part = trim(part);
        rest = tail;
        if let Some((_, mask)) = MODS
            .iter()
            .find(|(name, _)| part.eq_ignore_ascii_case(name))
        {
            key.mods |= mask;
        } else if part.eq_ignore_ascii_case("Control") {
            key.mods |= MOD_CONTROL;
        } else if key.vk != 0 || !rest.is_empty() {
            return None;
        } else {
            key.vk = u32::from(virtual_key(part)?);
        }
    }
    (key.vk != 0).then_some(key)
}

fn virtual_key(part: &str) -> Option<u16> {
    if let Some(number) = part
        .strip_prefix(['F', 'f'])
        .filter(|n| (1..=2).contains(&n.encode_utf16().count()))
    {
        let digits = number.trim_end_matches(|c: char| !c.is_ascii_digit());
        let value: u16 = digits.parse().ok()?;
        return (1..=24).contains(&value).then(|| VK_F1 + value - 1);
    }
    let mut units = part.encode_utf16();
    let first = units.next()?;
    if units.next().is_none() {
        let scan = unsafe { VkKeyScanW(first) };
        return (scan != -1).then_some((scan as u16) & 255);
    }
    NAMED_KEYS
        .iter()
        .find_map(|(name, key)| part.eq_ignore_ascii_case(name).then_some(*key))
}

pub(crate) fn hotkey_label(key: Hotkey) -> String {
    if key.vk == 0 {
        return "none".into();
    }
    let mut label = String::new();
    for (name, mask) in MODS {
        if key.mods & mask != 0 {
            label.push_str(name);
            label.push('+');
        }
    }
    if (u32::from(VK_F1)..=u32::from(VK_F24)).contains(&key.vk) {
        return label + &format!("F{}", key.vk - u32::from(VK_F1) + 1);
    }
    if let Some((name, _)) = NAMED_KEYS.iter().find(|(_, vk)| u32::from(*vk) == key.vk) {
        return label + name;
    }
    let code = unsafe { MapVirtualKeyW(key.vk, MAPVK_VK_TO_CHAR) } & 0x7fffffff;
    if let Some(ch) = char::from_u32(code).filter(|&c| c > ' ') {
        label.extend(ch.to_uppercase().take(1));
        label
    } else {
        "none".into()
    }
}

#[no_mangle]
unsafe extern "C" fn qk_parse_hotkey(text: Wide) -> Hotkey {
    hotkey(&String::from_utf16_lossy(unsafe { text.read() })).unwrap_or_default()
}

#[no_mangle]
extern "C" fn qk_hotkey_text(key: Hotkey) -> Wide {
    Wide::owned(hotkey_label(key).encode_utf16())
}

struct RegistryKey(HKEY);
impl RegistryKey {
    fn open(access: REG_SAM_FLAGS) -> Option<Self> {
        let mut key = ptr::null_mut();
        (unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, RUN_KEY, 0, access, &mut key) } == 0)
            .then_some(Self(key))
    }
}
impl Drop for RegistryKey {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                RegCloseKey(self.0);
            }
        }
    }
}

#[no_mangle]
pub(crate) extern "C" fn qk_autostart() -> bool {
    RegistryKey::open(KEY_READ).is_some_and(|key| unsafe {
        RegQueryValueExW(
            key.0,
            RUN_VALUE,
            ptr::null(),
            ptr::null_mut(),
            ptr::null_mut(),
            ptr::null_mut(),
        ) == 0
    })
}

#[no_mangle]
pub(crate) extern "C" fn qk_set_autostart(enable: bool) {
    let Some(key) = RegistryKey::open(KEY_SET_VALUE) else {
        return;
    };
    if !enable {
        unsafe {
            RegDeleteValueW(key.0, RUN_VALUE);
        }
    } else if let Ok(exe) = env::current_exe() {
        let value: Vec<u16> = std::iter::once(b'"' as u16)
            .chain(exe.as_os_str().encode_wide())
            .chain([b'"' as u16, 0])
            .collect();
        unsafe {
            RegSetValueExW(
                key.0,
                RUN_VALUE,
                0,
                REG_SZ,
                value.as_ptr().cast(),
                (value.len() * 2) as u32,
            );
        }
    }
}

#[cfg(test)]
#[path = "../../../tests/rust/settings_properties.rs"]
mod tests;
