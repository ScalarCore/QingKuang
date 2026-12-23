//! QingKuang by ScalarCore. Only stop recording registers during a session.
//! Native text editors and dialogs keep their own keys. Arrow/Shift+arrow
//! are reserved for nudging; mouse actions do not depend on this map.
use super::{
    settings::{hotkey, hotkey_label, lookup, Hotkey},
    window::down,
};
use crate::settings_ui::Language;
use std::sync::{LazyLock, RwLock};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;

pub(crate) const HOVER: u8 = 1;
pub(crate) const SELECTED: u8 = 2;
pub(crate) const PIN: u8 = 4;
const CAPTURE: u8 = HOVER | SELECTED;
const EDIT: u8 = SELECTED | PIN;
const ANY: u8 = CAPTURE | PIN;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Action {
    Command(u32),
    Color,
    Cycle,
    Confirm,
    Erase,
    Backspace,
    Annotate,
    Toggle,
    CopyText,
}
use Action::*;

pub(crate) struct Binding {
    pub id: &'static str,
    pub default: &'static str,
    pub zh: &'static str,
    pub en: &'static str,
    context: u8,
    action: Action,
}
const fn bind(
    id: &'static str,
    default: &'static str,
    zh: &'static str,
    en: &'static str,
    context: u8,
    action: Action,
) -> Binding {
    Binding {
        id,
        default,
        zh,
        en,
        context,
        action,
    }
}

pub(crate) const BINDINGS: &[Binding] = &[
    bind(
        "key_color",
        "Ctrl+C",
        "复制色值（框选前）",
        "Copy color before selection",
        HOVER,
        Color,
    ),
    bind(
        "key_cycle",
        "Tab",
        "切换识别区域",
        "Cycle detected areas",
        HOVER,
        Cycle,
    ),
    bind(
        "key_confirm",
        "Enter",
        "确认截图",
        "Confirm capture",
        CAPTURE,
        Confirm,
    ),
    bind(
        "key_copy",
        "Ctrl+C",
        "复制图片",
        "Copy image",
        EDIT,
        Command(11),
    ),
    bind(
        "key_save",
        "Ctrl+S",
        "保存图片",
        "Save image",
        ANY,
        Command(8),
    ),
    bind("key_pin", "T", "贴图", "Pin image", CAPTURE, Command(9)),
    bind(
        "key_scroll",
        "L",
        "长截图",
        "Scrolling capture",
        CAPTURE,
        Command(13),
    ),
    bind(
        "key_ocr",
        "O",
        "提取文字",
        "Extract text",
        CAPTURE,
        Command(14),
    ),
    bind(
        "key_translate",
        "F",
        "翻译",
        "Translate",
        CAPTURE,
        Command(17),
    ),
    bind(
        "key_cancel",
        "Esc",
        "取消 / 关闭",
        "Cancel / close",
        ANY,
        Command(10),
    ),
    bind("key_rect", "1", "矩形", "Rectangle", EDIT, Command(1)),
    bind("key_ellipse", "2", "椭圆", "Ellipse", EDIT, Command(2)),
    bind("key_arrow", "3", "箭头", "Arrow", EDIT, Command(3)),
    bind("key_pen", "4", "画笔", "Brush", EDIT, Command(4)),
    // Keep the previous settings key so customised shortcuts still work.
    bind(
        "key_mosaic",
        "5",
        "色块遮盖",
        "Solid cover",
        EDIT,
        Command(5),
    ),
    bind("key_text", "6", "文字", "Text", EDIT, Command(6)),
    bind("key_undo", "Ctrl+Z", "撤销", "Undo", EDIT, Command(7)),
    bind(
        "key_erase",
        "Delete",
        "删除标注",
        "Delete annotation",
        EDIT,
        Erase,
    ),
    bind(
        "key_back",
        "Backspace",
        "删除标注（备用）",
        "Delete (alternate)",
        EDIT,
        Backspace,
    ),
    bind(
        "key_annotate",
        "Space",
        "贴图标注",
        "Annotate pin",
        PIN,
        Annotate,
    ),
    bind(
        "key_toggle",
        "Tab",
        "切换原文 / 译文",
        "Switch original / translation",
        PIN,
        Toggle,
    ),
    bind(
        "key_copy_text",
        "Ctrl+Shift+C",
        "复制译文",
        "Copy translation",
        PIN,
        CopyText,
    ),
    bind(
        "key_record",
        "V",
        "录制选区",
        "Record region",
        SELECTED,
        Command(18),
    ),
    bind(
        "key_stop_record",
        "Ctrl+Shift+F9",
        "停止录制（录制时全局）",
        "Stop recording (global while recording)",
        ANY,
        Command(19),
    ),
];

pub(crate) fn defaults() -> Vec<String> {
    BINDINGS.iter().map(|b| b.default.into()).collect()
}
pub(crate) fn load(cfg: &str) -> Vec<String> {
    let mut keys: Vec<String> = BINDINGS
        .iter()
        .map(|b| {
            let label = lookup(cfg, b.id);
            if label.eq_ignore_ascii_case("none") && b.action != Command(10) {
                return "none".into();
            }
            hotkey(label)
                .map(hotkey_label)
                .unwrap_or_else(|| b.default.into())
        })
        .collect();
    // Do not invalidate an older custom key map when introducing new defaults.
    for (i, b) in BINDINGS.iter().enumerate() {
        if matches!(b.action, Command(18 | 19))
            && lookup(cfg, b.id).is_empty()
            && (keys
                .iter()
                .enumerate()
                .any(|(j, k)| i != j && k.eq_ignore_ascii_case(b.default))
                || ["capture_hotkey", "pin_hotkey"]
                    .iter()
                    .any(|id| hotkey(lookup(cfg, id)) == hotkey(b.default)))
        {
            keys[i] = "none".into();
        }
    }
    keys
}
pub(crate) fn validate(
    labels: &[String],
    global: [Hotkey; 2],
    lang: Language,
) -> Result<Vec<Hotkey>, String> {
    let mut result = Vec::new();
    if labels.len() != BINDINGS.len() {
        return Err(lang
            .text("请恢复默认快捷键。", "Reset shortcuts to defaults.")
            .into());
    }
    for (i, (b, label)) in BINDINGS.iter().zip(labels).enumerate() {
        let name = lang.text(b.zh, b.en);
        if label == "none" && b.action != Command(10) {
            result.push(Hotkey::default());
            continue;
        }
        let Some(key) = hotkey(label) else {
            return Err(format!(
                "{name}: {}",
                lang.text("请设置有效快捷键", "Choose a valid shortcut")
            ));
        };
        let vk = key.vk as u16;
        if key.mods & MOD_WIN != 0
            || matches!(vk, VK_SNAPSHOT | VK_F10)
            || (key.mods & MOD_ALT != 0 && matches!(vk, VK_F4 | VK_SPACE | VK_TAB | VK_ESCAPE))
            || (matches!(vk, VK_LEFT | VK_UP | VK_RIGHT | VK_DOWN)
                && (key.mods == 0 || key.mods == MOD_SHIFT))
            || (key.mods & MOD_CONTROL != 0 && vk == VK_ESCAPE)
        {
            return Err(format!(
                "{name}: {label} · {}",
                lang.text("系统或选区保留按键", "Reserved shortcut")
            ));
        }
        if b.action == Command(19)
            && key.mods & (MOD_ALT | MOD_CONTROL) == 0
            && !(VK_F1..=VK_F24).contains(&vk)
        {
            return Err(lang
                .text(
                    "停止录制请使用功能键或带 Ctrl / Alt 的组合键。",
                    "Use a function key or Ctrl / Alt combination to stop recording.",
                )
                .into());
        }
        if global.contains(&key) {
            return Err(format!(
                "{name}: {label} · {}",
                lang.text("与全局快捷键冲突", "Conflicts with a global shortcut")
            ));
        }
        if let Some(j) = (0..i).find(|&j| BINDINGS[j].context & b.context != 0 && result[j] == key)
        {
            let other = &BINDINGS[j];
            return Err(format!(
                "{label}: {name} / {} · {}",
                lang.text(other.zh, other.en),
                lang.text("快捷键重复", "Duplicate shortcut")
            ));
        }
        result.push(key);
    }
    Ok(result)
}

fn default_keys() -> Vec<Hotkey> {
    BINDINGS
        .iter()
        .map(|b| hotkey(b.default).unwrap_or_default())
        .collect()
}
static ACTIVE: LazyLock<RwLock<Vec<Hotkey>>> = LazyLock::new(|| RwLock::new(default_keys()));
pub(crate) fn install(keys: Vec<Hotkey>) {
    *ACTIVE.write().unwrap_or_else(|e| e.into_inner()) = keys;
}
pub(crate) fn initialize(cfg: &str) {
    install(
        validate(&load(cfg), [Hotkey::default(); 2], Language::Zh)
            .unwrap_or_else(|_| default_keys()),
    );
}

pub(crate) fn resolve(vk: usize, context: u8) -> Option<Action> {
    let mods = [
        (VK_CONTROL, MOD_CONTROL),
        (VK_SHIFT, MOD_SHIFT),
        (VK_MENU, MOD_ALT),
        (VK_LWIN, MOD_WIN),
        (VK_RWIN, MOD_WIN),
    ]
    .into_iter()
    .fold(0, |m, (key, flag)| if down(key) { m | flag } else { m });
    let keys = ACTIVE.read().unwrap_or_else(|e| e.into_inner());
    BINDINGS
        .iter()
        .zip(keys.iter())
        .find(|(b, k)| {
            b.action != Command(19)
                && !matches!(b.action, Command(c) if !super::settings::command_enabled(c))
                && b.context & context != 0
                && k.vk != 0
                && k.vk as usize == vk
                && k.mods == mods
        })
        .map(|(b, _)| b.action)
}
pub(crate) fn label(action: Action) -> String {
    let keys = ACTIVE.read().unwrap_or_else(|e| e.into_inner());
    BINDINGS
        .iter()
        .zip(keys.iter())
        .find(|(b, k)| b.action == action && k.vk != 0)
        .map(|(_, key)| hotkey_label(*key))
        .unwrap_or_default()
}
pub(crate) fn tooltip(cmd: u32) -> Option<String> {
    let b = BINDINGS.iter().find(|b| b.action == Command(cmd))?;
    let name = super::settings::tr(b.zh, b.en);
    // Copy has several triggers; listing them all made the hint too wide.
    if cmd == 11 {
        let name = super::settings::tr("复制", "Copy");
        let key = label(Confirm);
        return Some(if key.is_empty() {
            name.into()
        } else {
            format!("{name} ({key})")
        });
    }
    let mut hints = vec![label(b.action)];
    if cmd == 9 {
        hints.push(super::settings::tr("中键", "Middle click").into());
    }
    hints.retain(|s| !s.is_empty());
    Some(if hints.is_empty() {
        name.into()
    } else {
        format!("{name} ({})", hints.join(" / "))
    })
}

pub(crate) fn toggle_hint(status: &str) -> String {
    let key = label(Toggle);
    if key.is_empty() {
        status.into()
    } else {
        format!(
            "{} · {} {}",
            status,
            key,
            super::settings::tr("切换", "to switch")
        )
    }
}

#[cfg(test)]
static TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
/// Tests that change the shortcuts run one after another. A failed one does not stop the rest.
#[cfg(test)]
pub(crate) fn test_lock() -> std::sync::MutexGuard<'static, ()> {
    TEST_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn contexts_do_not_steal_keys_and_conflicts_are_rejected() {
        let globals = [Hotkey::default(); 2];
        assert!(validate(&defaults(), globals, Language::Zh).is_ok());
        let migrated = load("key_rect=V\npin_hotkey=Ctrl+Shift+F9");
        assert!(validate(&migrated, globals, Language::Zh).is_ok());
        assert!(migrated.ends_with(&["none".into(), "none".into()]));
        let cfg = load("key_ocr=Ctrl+K\nkey_pen=none");
        assert!(validate(&cfg, globals, Language::En).is_ok());
        assert!(validate(&cfg, [hotkey("Ctrl+K").unwrap(), globals[0]], Language::En).is_err());
        for bad in [
            "key_ocr=Ctrl+C",
            "key_pen=2",
            "key_cycle=Left",
            "key_copy_text=Space",
            "key_cancel=Alt+F4",
        ] {
            assert!(
                validate(&load(bad), globals, Language::En).is_err(),
                "{bad}"
            );
        }
    }
}
