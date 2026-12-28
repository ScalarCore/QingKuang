//! Modeless settings form. Windows handles text, IME, keyboard navigation and DPI.
use super::{settings_window::WindowsSettings, shortcuts};
use crate::{
    provider::Provider,
    settings::{hotkey_label, Hotkey},
    settings_ui::{Language, OcrStatus, Outcome, SettingsUi},
    translation::{self, Status},
    updates::{browse, HOME_URL},
};
use std::{
    cell::{Cell, RefCell},
    mem::{size_of, zeroed},
    ptr::{null, null_mut},
};
use windows_sys::{
    core::w,
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        UI::{Controls::*, HiDpi::*, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
};

const CLASS: *const u16 = w!("QingKuang.Settings.Native");
const STYLE: u32 = WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_CLIPCHILDREN;
const WIDTH: i32 = 520;
const HEIGHT: i32 = 598;
const OK: i32 = 1;
const CANCEL: i32 = 2;
const LANG: i32 = 10;
const CAPTURE: i32 = 11;
const PIN: i32 = 12;
const RESET: i32 = 15;
const START: i32 = 16;
const DOWNLOAD: i32 = 17;
const PROVIDER: i32 = 18;
const URL: i32 = 19;
const KEY: i32 = 20;
const MODEL: i32 = 21;
const STATUS: i32 = 22;
const ERROR: i32 = 23;
const SHOW: i32 = 24;
const TEST: i32 = 25;
const TEST_RESULT: i32 = 26;
const UNINSTALL: i32 = 27;
const HOME: i32 = 28;
const FEEDBACK: i32 = 29;
const UPDATE: i32 = 66;
const WEBSITE: i32 = 67;
const TOOLS: i32 = 68;
const QINGPING: i32 = 69;
const QINGCHA: i32 = 73;
const PING_NAME: i32 = 74;
const PING_INFO: i32 = 75;
const CHA_NAME: i32 = 76;
const CHA_INFO: i32 = 77;
const PRODUCT_SITE: i32 = 78;
const TABS: i32 = 60;
/// Checked while text recognition, translation and recording are shown.
const FEATURE: i32 = 70;
/// One key button per entry of `shortcuts::BINDINGS`, in the same order.
const BIND: i32 = 100;
const BIND_LABEL: i32 = 200;

const TESTED: u32 = WM_APP + 1;
const EDIT_SETPASSWORDCHAR: u32 = 0x00cc;
const EDIT_GETPASSWORDCHAR: u32 = 0x00d2;
const DOT: usize = 0x25cf;

/// Controls shown on every tab.
const ALL: u8 = 255;
const GENERAL: u8 = 0;
const KEYS: u8 = 1;
const OCR: u8 = 2;
const ABOUT: u8 = 3;
const TAB_COUNT: i32 = 4;

use crate::theme::{self, rgb};
const WHITE: u32 = rgb(0xffffff);
const INK: u32 = rgb(theme::INK);
const HINT: u32 = rgb(theme::MUTED);
const ACCENT: u32 = rgb(theme::ACCENT);
const GOOD: u32 = ACCENT;
const BAD: u32 = rgb(0xdc2626);
const EDGE: u32 = rgb(theme::LINE);
const RULE: u32 = rgb(0xe7ecf4);
const CHIP: u32 = rgb(theme::SURFACE);
const PRESSED: u32 = rgb(theme::SELECTED);

/// Binding id, column and top of each row on the shortcut tab.
const ROWS: [(&str, i32, i32); 22] = [
    ("key_confirm", 0, 72),
    ("key_cancel", 0, 98),
    ("key_save", 0, 124),
    ("key_pin", 0, 150),
    ("key_scroll", 0, 176),
    ("key_ocr", 0, 202),
    ("key_translate", 0, 228),
    ("key_record", 0, 254),
    ("key_stop_record", 0, 280),
    ("key_color", 0, 334),
    ("key_cycle", 0, 360),
    ("key_rect", 1, 72),
    ("key_ellipse", 1, 98),
    ("key_arrow", 1, 124),
    ("key_pen", 1, 150),
    ("key_mosaic", 1, 176),
    ("key_text", 1, 202),
    ("key_undo", 1, 228),
    ("key_copy", 1, 254),
    ("key_erase", 1, 280),
    ("key_back", 1, 306),
    ("key_annotate", 1, 360),
];
/// The last two pin shortcuts sit below the table above.
const EXTRA_ROWS: [(&str, i32, i32); 2] = [("key_toggle", 1, 386), ("key_copy_text", 1, 412)];
const COLUMN_X: [i32; 2] = [24, 276];

fn row(id: &str) -> Option<(i32, i32)> {
    ROWS.iter()
        .chain(&EXTRA_ROWS)
        .find(|row| row.0 == id)
        .map(|row| (COLUMN_X[row.1 as usize], row.2))
}

/// Section titles replace the longer names that had to stand alone.
fn row_name(binding: usize, language: Language) -> &'static str {
    let b = &shortcuts::BINDINGS[binding];
    let (zh, en) = match b.id {
        "key_color" => ("复制色值", "Copy color"),
        "key_stop_record" => ("停止录制", "Stop recording"),
        "key_back" => ("删除（备用）", "Delete (alt)"),
        "key_toggle" => ("原文 / 译文", "Original / translation"),
        _ => (b.zh, b.en),
    };
    language.text(zh, en)
}

thread_local! {
 static ACTIVE:Cell<HWND>=const{Cell::new(null_mut())};
 static LOOK:Cell<Look>=const{Cell::new(Look{tab:0,recording:None,bold:null_mut(),dpi:96,status:INK,result:HINT})};
 static FORM:RefCell<Option<Form>>=const{RefCell::new(None)};
}

/// What painting needs. Controls repaint synchronously, often while the form is
/// already borrowed by the command that changed them.
#[derive(Clone, Copy)]
struct Look {
    tab: u8,
    recording: Option<usize>,
    bold: HFONT,
    dpi: i32,
    /// Text colours of the two status lines.
    status: u32,
    result: u32,
}

fn ink(id: i32) -> Ink {
    match id {
        54 => Ink::Title,
        30 | 33 | 38 | 39 | 48 | 58 | 64 | PING_NAME | CHA_NAME => Ink::Heading,
        50..=53 | 57 => Ink::Group,
        36 | 37 | 44 | 49 | 55 | PING_INFO | CHA_INFO => Ink::Hint,
        _ => Ink::Normal,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Ink {
    Normal,
    /// The name of the app on the last tab.
    Title,
    Heading,
    Group,
    Hint,
}

struct Form {
    backend: WindowsSettings,
    ui: SettingsUi,
    h: HWND,
    /// Normal, bold, small and large.
    fonts: [HFONT; 4],
    dpi: i32,
    tab: u8,
    controls: Vec<(i32, u8)>,
    /// Numbers connection tests so that a late answer is not shown.
    test: usize,
    tested: Option<Status>,
}

struct Spec {
    id: i32,
    class: *const u16,
    style: u32,
    page: u8,
    rect: [i32; 4],
}

fn layout() -> Vec<Spec> {
    let button = w!("BUTTON");
    let label = w!("STATIC");
    let combo = w!("COMBOBOX");
    let edit = w!("EDIT");
    let push = BS_OWNERDRAW as u32 | WS_TABSTOP;
    let drop = CBS_DROPDOWNLIST as u32 | WS_VSCROLL | WS_TABSTOP;
    let input = ES_AUTOHSCROLL as u32 | WS_TABSTOP;
    let check = BS_AUTOCHECKBOX as u32 | WS_TABSTOP;
    let spec = |id, class, style, page, rect| Spec {
        id,
        class,
        style,
        page,
        rect,
    };
    let mut all = vec![
        spec(TABS, button, push, ALL, [16, 1, 60, 39]),
        spec(TABS + 1, button, push, ALL, [88, 1, 72, 39]),
        spec(TABS + 2, button, push, ALL, [180, 1, 112, 39]),
        spec(TABS + 3, button, push, ALL, [312, 1, 48, 39]),
        spec(30, label, 0, GENERAL, [24, 56, 472, 22]),
        spec(31, label, 0, GENERAL, [24, 93, 140, 22]),
        spec(START, button, check, GENERAL, [168, 92, 24, 24]),
        spec(32, label, 0, GENERAL, [24, 132, 140, 22]),
        spec(LANG, combo, drop, GENERAL, [168, 127, 200, 200]),
        spec(33, label, 0, GENERAL, [24, 180, 472, 22]),
        spec(34, label, 0, GENERAL, [24, 218, 140, 22]),
        spec(CAPTURE, button, push, GENERAL, [168, 214, 200, 30]),
        spec(35, label, 0, GENERAL, [24, 256, 140, 22]),
        spec(PIN, button, push, GENERAL, [168, 252, 200, 30]),
        spec(36, label, 0, GENERAL, [24, 294, 472, 20]),
        spec(48, label, 0, GENERAL, [24, 330, 472, 22]),
        spec(45, label, 0, GENERAL, [24, 367, 140, 22]),
        spec(FEATURE, button, check, GENERAL, [168, 366, 24, 24]),
        spec(46, label, 0, GENERAL, [24, 399, 140, 22]),
        spec(FEATURE + 1, button, check, GENERAL, [168, 398, 24, 24]),
        spec(47, label, 0, GENERAL, [24, 431, 140, 22]),
        spec(FEATURE + 2, button, check, GENERAL, [168, 430, 24, 24]),
        spec(49, label, 0, GENERAL, [24, 466, 472, 20]),
        spec(50, label, 0, KEYS, [24, 50, 220, 20]),
        spec(51, label, 0, KEYS, [24, 312, 220, 20]),
        spec(52, label, 0, KEYS, [276, 50, 220, 20]),
        spec(53, label, 0, KEYS, [276, 338, 220, 20]),
    ];
    for (i, b) in shortcuts::BINDINGS.iter().enumerate() {
        if let Some((x, y)) = row(b.id) {
            let i = i as i32;
            all.push(spec(BIND_LABEL + i, label, 0, KEYS, [x, y + 3, 112, 20]));
            all.push(spec(
                BIND + i,
                button,
                push,
                KEYS,
                [x + 114, y + 1, 106, 23],
            ));
        }
    }
    all.extend([
        spec(37, label, 0, KEYS, [24, 454, 472, 20]),
        spec(RESET, button, push, KEYS, [356, 494, 140, 30]),
        spec(38, label, 0, OCR, [24, 56, 472, 22]),
        spec(STATUS, label, SS_NOPREFIX, OCR, [24, 90, 356, 42]),
        spec(DOWNLOAD, button, push, OCR, [392, 90, 104, 30]),
        spec(UNINSTALL, button, push, OCR, [392, 90, 104, 30]),
        spec(39, label, 0, OCR, [24, 144, 472, 22]),
        spec(40, label, 0, OCR, [24, 184, 138, 22]),
        spec(PROVIDER, combo, drop, OCR, [168, 180, 328, 200]),
        spec(41, label, 0, OCR, [24, 222, 138, 22]),
        spec(URL, edit, input, OCR, [168, 218, 328, 27]),
        spec(42, label, 0, OCR, [24, 260, 138, 22]),
        spec(
            KEY,
            edit,
            input | ES_PASSWORD as u32,
            OCR,
            [168, 256, 264, 27],
        ),
        spec(SHOW, button, push, OCR, [440, 255, 56, 29]),
        spec(43, label, 0, OCR, [24, 298, 138, 22]),
        spec(MODEL, edit, input, OCR, [168, 294, 328, 27]),
        spec(TEST, button, push, OCR, [168, 334, 104, 30]),
        spec(TEST_RESULT, label, SS_NOPREFIX, OCR, [284, 340, 212, 20]),
        spec(44, label, 0, OCR, [24, 382, 472, 40]),
        spec(54, label, 0, ABOUT, [94, 60, 204, 28]),
        spec(55, label, 0, ABOUT, [94, 92, 204, 20]),
        spec(WEBSITE, button, push, ABOUT, [306, 69, 190, 34]),
        spec(56, label, 0, ABOUT, [24, 126, 472, 22]),
        spec(PRODUCT_SITE, button, push, ABOUT, [24, 159, 118, 30]),
        spec(HOME, button, push, ABOUT, [150, 159, 104, 30]),
        spec(FEEDBACK, button, push, ABOUT, [262, 159, 112, 30]),
        spec(UPDATE, button, push, ABOUT, [382, 159, 114, 30]),
        spec(57, label, 0, ABOUT, [24, 213, 272, 22]),
        spec(TOOLS, button, push, ABOUT, [374, 208, 122, 28]),
        spec(PING_NAME, label, 0, ABOUT, [74, 248, 286, 20]),
        spec(PING_INFO, label, 0, ABOUT, [74, 270, 298, 20]),
        spec(QINGPING, button, push, ABOUT, [374, 254, 122, 30]),
        spec(CHA_NAME, label, 0, ABOUT, [74, 306, 286, 20]),
        spec(CHA_INFO, label, 0, ABOUT, [74, 328, 298, 20]),
        spec(QINGCHA, button, push, ABOUT, [374, 312, 122, 30]),
        spec(58, label, 0, ABOUT, [24, 365, 472, 22]),
        spec(59, label, 0, ABOUT, [24, 393, 472, 44]),
        spec(64, label, 0, ABOUT, [24, 451, 472, 22]),
        spec(65, label, 0, ABOUT, [24, 479, 472, 48]),
        spec(ERROR, label, SS_NOPREFIX, ALL, [24, 548, 268, 44]),
        spec(CANCEL, button, push, ALL, [304, 554, 92, 30]),
        spec(OK, button, push, ALL, [404, 554, 92, 30]),
    ]);
    all
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}
unsafe fn text(h: HWND, s: &str) {
    SetWindowTextW(h, wide(s).as_ptr());
}
unsafe fn read(h: HWND) -> String {
    let mut buf = vec![0; GetWindowTextLengthW(h) as usize + 1];
    let n = GetWindowTextW(h, buf.as_mut_ptr(), buf.len() as i32);
    String::from_utf16_lossy(&buf[..n as usize])
}
unsafe fn fill(dc: HDC, rect: RECT, color: u32) {
    SetDCBrushColor(dc, color);
    FillRect(dc, &rect, GetStockObject(DC_BRUSH));
}

impl Form {
    unsafe fn item(&self, id: i32) -> HWND {
        GetDlgItem(self.h, id)
    }
    unsafe fn set(&self, id: i32, s: &str) {
        text(self.item(id), s)
    }
    unsafe fn selected(&self, id: i32) -> usize {
        SendMessageW(self.item(id), CB_GETCURSEL, 0, 0).max(0) as usize
    }
    unsafe fn combo(&self, id: i32, values: impl Iterator<Item = &'static str>, index: usize) {
        let h = self.item(id);
        SendMessageW(h, CB_RESETCONTENT, 0, 0);
        for s in values {
            SendMessageW(h, CB_ADDSTRING, 0, wide(s).as_ptr() as isize);
        }
        SendMessageW(h, CB_SETCURSEL, index, 0);
    }
    fn scale(&self, x: i32) -> i32 {
        (x * self.dpi + 48) / 96
    }
    unsafe fn build(&mut self, instance: HINSTANCE, dpi: i32) -> bool {
        self.dpi = dpi;
        let font = |height: i32, weight: i32| {
            CreateFontW(
                -((height * dpi + 48) / 96),
                0,
                0,
                0,
                weight,
                0,
                0,
                0,
                DEFAULT_CHARSET as u32,
                0,
                0,
                CLEARTYPE_QUALITY as u32,
                0,
                w!("Microsoft YaHei UI"),
            )
        };
        let old = std::mem::replace(
            &mut self.fonts,
            [font(14, 400), font(14, 700), font(12, 400), font(20, 700)],
        );
        self.controls.clear();
        let mut complete = true;
        for spec in layout() {
            let mut h = self.item(spec.id);
            if h.is_null() {
                let field = matches!(spec.id, URL | KEY | MODEL);
                h = CreateWindowExW(
                    if field { WS_EX_CLIENTEDGE } else { 0 },
                    spec.class,
                    w!(""),
                    WS_CHILD | spec.style,
                    0,
                    0,
                    0,
                    0,
                    self.h,
                    spec.id as _,
                    instance,
                    null(),
                );
            }
            complete &= !h.is_null();
            let face = match ink(spec.id) {
                Ink::Heading | Ink::Group => self.fonts[1],
                Ink::Hint => self.fonts[2],
                Ink::Title => self.fonts[3],
                Ink::Normal if (BIND..BIND_LABEL).contains(&spec.id) => self.fonts[2],
                Ink::Normal => self.fonts[0],
            };
            SendMessageW(h, WM_SETFONT, face as usize, 1);
            let [x, y, width, height] = spec.rect.map(|v| self.scale(v));
            MoveWindow(h, x, y, width, height, 1);
            self.controls.push((spec.id, spec.page));
        }
        for font in old {
            if !font.is_null() {
                DeleteObject(font);
            }
        }
        self.show_page();
        complete
    }
    fn publish(&self) {
        LOOK.set(Look {
            tab: self.tab,
            recording: self.ui.recording,
            bold: self.fonts[1],
            dpi: self.dpi,
            status: match self.ui.ocr {
                OcrStatus::Installed => GOOD,
                OcrStatus::Failed(_) => BAD,
                _ => INK,
            },
            result: match self.tested {
                Some(Status::Ok) => GOOD,
                Some(_) => BAD,
                None => HINT,
            },
        });
    }
    unsafe fn show_page(&self) {
        self.publish();
        for &(id, page) in &self.controls {
            let installed = self.ui.ocr == OcrStatus::Installed;
            let wanted = match id {
                DOWNLOAD => matches!(
                    self.ui.ocr,
                    OcrStatus::Missing { .. } | OcrStatus::Failed(_)
                ),
                UNINSTALL => installed,
                _ => true,
            };
            let visible = wanted && (page == ALL || page == self.tab);
            ShowWindow(self.item(id), if visible { SW_SHOWNA } else { SW_HIDE });
        }
        InvalidateRect(self.h, null(), 1);
        // The parent clips its children, so the old tab has to be told to repaint.
        for tab in 0..TAB_COUNT {
            InvalidateRect(self.item(TABS + tab), null(), 1);
        }
    }
    unsafe fn labels(&self) {
        let lang = self.ui.draft.language;
        text(self.h, lang.text("轻框截图 · 设置", "QingKuang · Settings"));
        for (id, zh, en) in [
            (TABS, "通用", "General"),
            (TABS + 1, "快捷键", "Shortcuts"),
            (TABS + 2, "识别与翻译", "OCR & translate"),
            (TABS + 3, "关于", "About"),
            (54, "轻框截图", "QingKuang"),
            (
                55,
                concat!("v", env!("CARGO_PKG_VERSION"), "   ·   免费开源   ·   MIT"),
                concat!("NerionX   ·   v", env!("CARGO_PKG_VERSION"), "   ·   MIT"),
            ),
            (
                56,
                "默认快捷键为 Enter 复制、T 贴图、V 录制选区。",
                "Default keys after selection: Enter to copy, T to pin, V to record.",
            ),
            (WEBSITE, HOME_URL, HOME_URL),
            (PRODUCT_SITE, "轻框官网 ↗", "QingKuang ↗"),
            (HOME, "开源项目", "Source code"),
            (FEEDBACK, "反馈问题", "Feedback"),
            (UPDATE, "检查更新", "Updates"),
            (57, "更多工具", "More tools"),
            (TOOLS, "全部工具 ↗", "All tools ↗"),
            (PING_NAME, "轻屏护眼", "QingPing"),
            (PING_INFO, "跟随日出日落，自动调节屏幕色温与亮度。", "Adjust warmth and brightness with daylight."),
            (QINGPING, "产品官网 ↗", "Website ↗"),
            (CHA_NAME, "轻察任务管理器", "QingCha Task Manager"),
            (CHA_INFO, "查看进程和资源占用，管理开机启动项。", "Check resource use and manage startup apps."),
            (QINGCHA, "功能介绍", "Learn more"),
            (58, "隐私", "Privacy"),
            (
                59,
                "截图和文字识别都在本机处理。使用翻译时，识别出的文字会发送给你选择的翻译服务。",
                "Screenshots and text recognition stay on this PC. Translation sends the recognized text to the service you choose.",
            ),
            (64, "第三方组件", "Third-party components"),
            (
                65,
                "可在「识别与翻译」中按需下载 PP-OCRv5 模型和 ONNX Runtime，用于增强文字识别。",
                "Enhanced OCR uses PP-OCRv5 and ONNX Runtime. Download them on demand in the OCR tab.",
            ),
            (30, "启动与语言", "Startup and language"),
            (31, "开机自动启动", "Launch at sign-in"),
            (32, "界面语言", "Language"),
            (33, "全局快捷键", "Global shortcuts"),
            (34, "截图", "Capture screen"),
            (35, "贴出剪贴板图片", "Pin clipboard"),
            (
                36,
                "点右侧按键即可修改；退格键清除，Esc 取消录入。",
                "Click a key to edit. Backspace clears it. Esc cancels.",
            ),
            (48, "功能", "Features"),
            (45, "文字识别", "Text recognition"),
            (46, "截图翻译", "Translation"),
            (47, "屏幕录制", "Screen recording"),
            (
                49,
                "取消勾选后，工具栏按钮和对应快捷键一起隐藏。",
                "Unchecked features lose their toolbar button and shortcut.",
            ),
            (50, "截图时", "While capturing"),
            (51, "框选前", "Before selecting"),
            (52, "标注", "Annotating"),
            (53, "贴图窗口", "Pinned image"),
            (
                37,
                "点某个按键即可改键；退格键清除，Esc 取消录入。",
                "Click a key to edit. Backspace clears it. Esc cancels.",
            ),
            (RESET, "恢复默认快捷键", "Restore defaults"),
            (38, "本地文字识别", "Local text recognition"),
            (UNINSTALL, "卸载模型", "Uninstall"),
            (39, "截图翻译", "Translation"),
            (40, "翻译服务", "Provider"),
            (41, "接口地址", "Base URL"),
            (42, "API Key", "API Key"),
            (43, "模型", "Model"),
            (TEST, "测试连接", "Test"),
            (OK, "保存", "Save"),
            (CANCEL, "取消", "Cancel"),
        ] {
            self.set(id, lang.text(zh, en));
        }
        for i in 0..shortcuts::BINDINGS.len() {
            self.set(BIND_LABEL + i as i32, row_name(i, lang));
        }
        self.reveal_label();
        self.services();
        self.keys();
        self.ocr();
        self.result();
        InvalidateRect(self.h, null(), 1);
    }
    /// The service list and the note below it follow the language and the choice.
    unsafe fn services(&self) {
        let d = &self.ui.draft;
        let lang = d.language;
        self.combo(
            PROVIDER,
            Provider::ALL.into_iter().map(|p| match p {
                Provider::Google => lang.text("谷歌翻译（免费）", p.name()),
                Provider::Microsoft => lang.text("微软翻译（免费）", p.name()),
                _ => p.name(),
            }),
            Provider::ALL
                .iter()
                .position(|v| v == &d.provider)
                .unwrap_or(0),
        );
        self.set(
            44,
            if d.provider.free() {
                lang.text(
                    "非官方网页接口，可能限流或失效。截图文字会发给该服务。",
                    "Unofficial web endpoint, may stop working. Text is sent to it.",
                )
            } else {
                lang.text(
                    "翻译只发送文字，不上传截图。密钥经 Windows 加密后保存在本机。",
                    "Only text is sent. Keys are encrypted by Windows and stored locally.",
                )
            },
        );
    }
    unsafe fn reveal_label(&self) {
        let hidden = SendMessageW(self.item(KEY), EDIT_GETPASSWORDCHAR, 0, 0) != 0;
        let lang = self.ui.draft.language;
        self.set(
            SHOW,
            if hidden {
                lang.text("显示", "Show")
            } else {
                lang.text("隐藏", "Hide")
            },
        );
    }
    unsafe fn keys(&self) {
        self.publish();
        let d = &self.ui.draft;
        let bindings = (0..d.local_keys.len()).map(|i| (BIND + i as i32, i + 2, &d.local_keys[i]));
        for (id, index, label) in [(CAPTURE, 0, &d.shortcuts[0]), (PIN, 1, &d.shortcuts[1])]
            .into_iter()
            .chain(bindings)
        {
            self.set(
                id,
                if self.ui.recording == Some(index) {
                    d.language.text("请按组合键…", "Press keys…")
                } else if label == "none" {
                    d.language.text("未设置", "Unassigned")
                } else {
                    label
                },
            );
            InvalidateRect(self.item(id), null(), 1);
        }
    }
    unsafe fn ocr(&self) {
        let lang = self.ui.draft.language;
        let status = match &self.ui.ocr {
            OcrStatus::Missing { fallback } => lang
                .text(
                    fallback,
                    "Windows OCR active. Install PP-OCRv5 for translation.",
                )
                .to_owned(),
            OcrStatus::Installed => lang
                .text(
                    "● PP-OCRv5 已安装，识别全程在本机完成",
                    "● PP-OCRv5 installed, runs on this PC",
                )
                .into(),
            OcrStatus::Downloading(n) => {
                format!("{} {}%", lang.text("正在下载", "Downloading"), n / 10)
            }
            OcrStatus::Failed(e) => e.clone(),
        };
        self.publish();
        self.set(STATUS, &status);
        self.set(
            DOWNLOAD,
            if matches!(self.ui.ocr, OcrStatus::Failed(_)) {
                lang.text("重试", "Retry")
            } else {
                lang.text("下载模型", "Install")
            },
        );
        self.show_page();
    }
    unsafe fn result(&self) {
        let lang = self.ui.draft.language;
        let message = match self.tested {
            None if self.test % 2 == 1 => lang.text("正在连接…", "Connecting…"),
            None => "",
            Some(Status::Ok) => lang.text("✓ 连接正常", "✓ Connected"),
            Some(Status::NoKey) => lang.text("请先填写 API Key", "Enter an API key first"),
            Some(Status::Network) => lang.text("✗ 网络或地址有误", "✗ Cannot reach server"),
            Some(Status::Auth) => lang.text("✗ Key 无效或无权限", "✗ Key rejected"),
            Some(Status::Balance) => lang.text("✗ 账户余额不足", "✗ Insufficient balance"),
            Some(Status::Server) => lang.text("✗ 服务返回错误", "✗ Server error"),
        };
        self.publish();
        self.set(TEST_RESULT, message);
        InvalidateRect(self.item(TEST_RESULT), null(), 1);
    }
    /// An odd counter means a test is running for the values on screen.
    unsafe fn forget_test(&mut self) {
        self.test = (self.test | 1) + 1;
        self.tested = None;
        self.result();
    }
    unsafe fn start_test(&mut self) {
        self.sync();
        self.forget_test();
        self.test += 1;
        self.result();
        let (number, window) = (self.test, self.h as usize);
        let d = &self.ui.draft;
        let (provider, key, model) = (d.provider, d.api_key.clone(), d.model.clone());
        let url = d.custom_base_url.clone();
        let started = std::thread::Builder::new()
            .name("API test".into())
            .spawn(move || {
                let status = translation::test_connection(provider, &key, &model, &url);
                PostMessageW(window as HWND, TESTED, number, status as isize);
            });
        if started.is_err() {
            self.finish_test(number, Status::Network);
        }
    }
    unsafe fn finish_test(&mut self, number: usize, status: Status) {
        if number == self.test {
            self.tested = Some(status);
            self.result();
        }
    }
    unsafe fn account(&mut self) {
        let d = &self.ui.draft;
        let custom = d.provider == Provider::Custom;
        EnableWindow(self.item(URL), custom as i32);
        self.set(
            URL,
            if custom {
                &d.custom_base_url
            } else {
                d.provider.base_url()
            },
        );
        self.set(KEY, &d.api_key);
        self.set(MODEL, &d.model);
        for id in [KEY, SHOW, MODEL] {
            EnableWindow(self.item(id), i32::from(!d.provider.free()));
        }
        self.services();
        self.forget_test();
    }
    unsafe fn sync(&mut self) {
        self.ui.draft.api_key = read(self.item(KEY));
        self.ui.draft.model = read(self.item(MODEL));
        if self.ui.draft.provider == Provider::Custom {
            self.ui.draft.custom_base_url = read(self.item(URL));
        }
        self.ui.draft.autostart = SendMessageW(self.item(START), BM_GETCHECK, 0, 0) != 0;
        for i in 0..3 {
            let shown = SendMessageW(self.item(FEATURE + i), BM_GETCHECK, 0, 0) != 0;
            self.ui.draft.hidden[i as usize] = !shown;
        }
    }
    unsafe fn command(&mut self, id: i32, notice: u32) -> bool {
        if matches!(id, URL | KEY | MODEL) {
            if notice == EN_CHANGE {
                if id == URL && self.ui.draft.provider == Provider::Custom {
                    // Never reuse a key after editing the destination, even via Undo.
                    self.set(KEY, "");
                }
                self.forget_test();
            }
            return false;
        }
        if matches!(id, LANG | PROVIDER) {
            if notice != CBN_SELCHANGE {
                return false;
            }
        } else if notice != BN_CLICKED {
            return false;
        }
        self.ui.record_shortcut(None);
        self.set(ERROR, "");
        match id {
            LANG => {
                self.ui.draft.language = if self.selected(LANG) == 1 {
                    Language::En
                } else {
                    Language::Zh
                };
                self.labels();
            }
            CAPTURE | PIN => self.ui.recording = Some((id - CAPTURE) as usize),
            BIND..BIND_LABEL => self.ui.recording = Some(2 + (id - BIND) as usize),
            RESET => self.ui.draft.local_keys = shortcuts::defaults(),
            PROVIDER => {
                self.sync();
                self.ui
                    .switch_provider(Provider::ALL[self.selected(PROVIDER)]);
                self.account();
            }
            SHOW => {
                let key = self.item(KEY);
                let hidden = SendMessageW(key, EDIT_GETPASSWORDCHAR, 0, 0) != 0;
                SendMessageW(key, EDIT_SETPASSWORDCHAR, if hidden { 0 } else { DOT }, 0);
                InvalidateRect(key, null(), 1);
                self.reveal_label();
            }
            TEST => self.start_test(),
            DOWNLOAD => {
                self.ui.download(&self.backend);
                self.ocr();
            }
            TABS..=63 => {
                self.tab = (id - TABS) as u8;
                self.show_page();
            }
            OK => {
                self.sync();
                if self.ui.save(&self.backend) == Outcome::Close {
                    return true;
                }
                self.set(ERROR, self.ui.error.as_deref().unwrap_or_default());
            }
            CANCEL => return true,
            _ => {}
        }
        self.keys();
        false
    }

    unsafe fn uninstall(&mut self) {
        self.ui.uninstall(&self.backend);
        self.set(ERROR, self.ui.error.as_deref().unwrap_or_default());
        self.ocr();
    }
}
const SS_NOPREFIX: u32 = 0x80;
#[cfg(not(test))]
pub(super) fn active_window() -> HWND {
    ACTIVE.get()
}
pub(super) fn show_tools() {
    with_form(|f| {
        unsafe {
            f.command(TABS + ABOUT as i32, BN_CLICKED);
            SetFocus(f.item(TOOLS));
        }
        false
    });
}

// QingCha is distributed separately. Keep the overview local until its site is live.
unsafe fn about_qingcha(h: HWND) {
    let lang = FORM.with(|cell| cell.borrow().as_ref().map(|f| f.ui.draft.language));
    if let Some(lang) = lang {
        let title = wide(lang.text("轻察任务管理器 · NerionX", "QingCha · NerionX"));
        let info = wide(lang.text(
            "轻察任务管理器   ·   Windows x64   ·   免费\n\n电脑变慢时，按 CPU 或内存占用查看进程，找出占用资源的程序。还可以查看网络连接、历史记录和服务，管理开机启动项。\n\n轻察单独提供，未随轻框安装。",
            "QingCha Task Manager   ·   Windows x64   ·   Free\n\nSort processes by CPU or memory use to see what is slowing down your PC. Inspect connections, history and services, or manage startup apps.\n\nQingCha is distributed separately.",
        ));
        MessageBoxW(h, info.as_ptr(), title.as_ptr(), MB_OK | MB_ICONINFORMATION);
    }
}
pub(super) fn show_translation() {
    with_form(|f| {
        f.tab = OCR;
        unsafe {
            f.show_page();
            SetFocus(f.item(KEY));
        }
        false
    });
}
pub(super) fn close() {
    unsafe {
        if !ACTIVE.get().is_null() {
            DestroyWindow(ACTIVE.get());
        }
    }
}
// Native controls issue synchronous notifications during initialization and updates.
fn with_form(f: impl FnOnce(&mut Form) -> bool) -> bool {
    FORM.with(|cell| {
        cell.try_borrow_mut()
            .ok()
            .and_then(|mut state| state.as_mut().map(f))
            .unwrap_or(false)
    })
}
/// Text colour and background for labels, the checkbox and the fields.
unsafe fn color(dc: HDC, control: HWND) -> isize {
    let look = LOOK.get();
    let id = GetDlgCtrlID(control);
    let mut color = match ink(id) {
        Ink::Normal | Ink::Heading | Ink::Title => INK,
        Ink::Group => ACCENT,
        Ink::Hint => HINT,
    };
    let mut back = WHITE;
    match id {
        STATUS => color = look.status,
        TEST_RESULT => color = look.result,
        ERROR => color = BAD,
        URL | KEY | MODEL if IsWindowEnabled(control) == 0 => {
            color = HINT;
            back = CHIP;
        }
        _ => {}
    }
    SetTextColor(dc, color);
    SetBkColor(dc, back);
    SetDCBrushColor(dc, back);
    GetStockObject(DC_BRUSH) as isize
}

unsafe fn draw_button(item: &DRAWITEMSTRUCT) {
    let look = LOOK.get();
    let scale = |x: i32| (x * look.dpi + 48) / 96;
    let (dc, rect, id) = (item.hDC, item.rcItem, item.CtlID as i32);
    let pressed = item.itemState & ODS_SELECTED != 0;
    let focused = item.itemState & ODS_FOCUS != 0 && item.itemState & ODS_NOFOCUSRECT == 0;
    let tab = (TABS..TABS + TAB_COUNT).contains(&id);
    let recording = match look.recording {
        Some(0) => id == CAPTURE,
        Some(1) => id == PIN,
        Some(n) => id == BIND + n as i32 - 2,
        None => false,
    };
    fill(dc, rect, WHITE);
    let current = tab && look.tab == (id - TABS) as u8;
    let mut color = INK;
    if tab {
        color = if current { ACCENT } else { HINT };
        if current || focused {
            let line = RECT {
                top: rect.bottom - scale(2),
                ..rect
            };
            fill(dc, line, if current { ACCENT } else { EDGE });
        }
    } else {
        let primary = id == OK;
        let chip = matches!(id, CAPTURE | PIN) || (BIND..BIND_LABEL).contains(&id);
        let back = if primary {
            if pressed {
                rgb(0x1944bd)
            } else {
                ACCENT
            }
        } else if pressed || recording || id == WEBSITE {
            PRESSED
        } else if chip || matches!(id, CANCEL | RESET) {
            CHIP
        } else {
            WHITE
        };
        let edge = if primary || recording || focused {
            ACCENT
        } else {
            EDGE
        };
        if primary {
            color = WHITE;
        } else if matches!(id, PRODUCT_SITE | WEBSITE | QINGPING | QINGCHA | TOOLS) {
            color = ACCENT;
        }
        let pen = CreatePen(PS_SOLID, 1, edge);
        let old_pen = SelectObject(dc, pen);
        let old_brush = SelectObject(dc, GetStockObject(DC_BRUSH));
        SetDCBrushColor(dc, back);
        let radius = scale(12);
        RoundRect(
            dc,
            rect.left,
            rect.top,
            rect.right,
            rect.bottom,
            radius,
            radius,
        );
        SelectObject(dc, old_brush);
        SelectObject(dc, old_pen);
        DeleteObject(pen);
        if primary && focused {
            let inset = scale(3);
            let mut ring = rect;
            InflateRect(&mut ring, -inset, -inset);
            DrawFocusRect(dc, &ring);
        }
    }
    let font = SendMessageW(item.hwndItem, WM_GETFONT, 0, 0) as HFONT;
    let face = if current { look.bold } else { font };
    let old = SelectObject(dc, face);
    SetBkMode(dc, TRANSPARENT as _);
    SetTextColor(dc, color);
    let label = wide(&read(item.hwndItem));
    let mut area = rect;
    DrawTextW(
        dc,
        label.as_ptr(),
        -1,
        &mut area,
        DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
    );
    SelectObject(dc, old);
}

/// Thin rules under the tabs, the section titles and the key rows.
unsafe fn paint(dc: HDC) {
    let look = LOOK.get();
    let scale = |x: i32| (x * look.dpi + 48) / 96;
    let rule = |x: i32, y: i32, width: i32| {
        let (left, top) = (scale(x), scale(y));
        let area = RECT {
            left,
            top,
            right: scale(x + width),
            bottom: top + 1,
        };
        fill(dc, area, RULE);
    };
    rule(0, 40, WIDTH);
    rule(0, 542, WIDTH);
    match look.tab {
        GENERAL => {
            rule(24, 80, 472);
            rule(24, 204, 472);
            rule(24, 354, 472);
        }
        KEYS => {
            for &(_, column, y) in ROWS.iter().chain(&EXTRA_ROWS) {
                rule(COLUMN_X[column as usize], y + 25, 220);
            }
        }
        ABOUT => {
            rule(24, 201, 472);
            rule(24, 356, 472);
            rule(24, 443, 472);
            for (id, y, side) in [(1, 58, 56), (2, 250, 36), (3, 308, 36)] {
                let size = scale(side);
                let logo = crate::tray_icon::load(id, size);
                if !logo.is_null() {
                    DrawIconEx(
                        dc,
                        scale(24),
                        scale(y),
                        logo,
                        size,
                        size,
                        0,
                        null_mut(),
                        DI_NORMAL,
                    );
                    DestroyIcon(logo);
                }
            }
        }
        _ => {
            rule(24, 80, 472);
            rule(24, 168, 472);
        }
    }
}
pub(super) fn record_global_shortcut(label: String) -> bool {
    unsafe {
        if ACTIVE.get().is_null() || GetForegroundWindow() != ACTIVE.get() {
            return false;
        }
    }
    record(Some(label))
}
fn record(label: Option<String>) -> bool {
    with_form(|f| {
        if !f.ui.recording() {
            return false;
        }
        f.ui.record_shortcut(label);
        unsafe {
            f.keys();
        }
        true
    })
}
unsafe fn key(vk: u16) -> bool {
    if !with_form(|f| f.ui.recording()) {
        return false;
    }
    if matches!(
        vk,
        VK_CONTROL
            | VK_MENU
            | VK_SHIFT
            | VK_LWIN
            | VK_RWIN
            | VK_PROCESSKEY
            | VK_LCONTROL
            | VK_RCONTROL
            | VK_LMENU
            | VK_RMENU
            | VK_LSHIFT
            | VK_RSHIFT
    ) {
        return true;
    }
    let down = |key: u16| GetKeyState(key as i32) < 0;
    let mut mods = 0;
    for (k, flag) in [
        (VK_CONTROL, MOD_CONTROL),
        (VK_MENU, MOD_ALT),
        (VK_SHIFT, MOD_SHIFT),
        (VK_LWIN, MOD_WIN),
        (VK_RWIN, MOD_WIN),
    ] {
        if down(k) {
            mods |= flag;
        }
    }
    match (vk, mods) {
        (VK_ESCAPE, 0) => record(None),
        (VK_BACK, 0) => record(Some("none".into())),
        _ => {
            let label = hotkey_label(Hotkey {
                mods,
                vk: vk.into(),
            });
            label == "none" || record(Some(label))
        }
    }
}
pub(super) fn handle_message(msg: &MSG) -> bool {
    unsafe {
        let h = ACTIVE.get();
        if h.is_null() || (h != msg.hwnd && IsChild(h, msg.hwnd) == 0) {
            return false;
        }
        if matches!(msg.message, WM_LBUTTONDOWN | WM_RBUTTONDOWN) {
            record(None);
        }
        if matches!(msg.message, WM_KEYDOWN | WM_SYSKEYDOWN) && key(msg.wParam as u16) {
            return true;
        }
        if msg.message == WM_KEYDOWN && msg.wParam == VK_RETURN as usize {
            let id = GetDlgCtrlID(msg.hwnd);
            if matches!(id, URL | KEY | MODEL) {
                SendMessageW(h, WM_COMMAND, OK as usize, 0);
                return true;
            }
            // Owner-drawn buttons do not claim Enter themselves.
            let style = GetWindowLongW(msg.hwnd, GWL_STYLE) as u32;
            if style & BS_TYPEMASK as u32 == BS_OWNERDRAW as u32 {
                SendMessageW(msg.hwnd, BM_CLICK, 0, 0);
                return true;
            }
        }
        IsDialogMessageW(h, msg) != 0
    }
}
unsafe extern "system" fn procedure(h: HWND, msg: u32, wp: usize, lp: isize) -> isize {
    match msg {
        WM_COMMAND => {
            let (id, notice) = ((wp & 65535) as i32, (wp >> 16) as u32);
            if id == UNINSTALL && notice == BN_CLICKED {
                confirm_uninstall(h);
            } else if id == QINGCHA && notice == BN_CLICKED {
                about_qingcha(h);
            } else if let (Some(page), BN_CLICKED) = (link(id), notice) {
                browse(h, page);
            } else if id == UPDATE && notice == BN_CLICKED {
                let mut controller = null_mut();
                with_form(|f| {
                    controller = f.backend.controller;
                    false
                });
                crate::updates::start(controller, false);
            } else if with_form(|f| f.command(id, notice)) {
                DestroyWindow(h);
            }
        }
        TESTED => {
            let status = [
                Status::Ok,
                Status::NoKey,
                Status::Network,
                Status::Auth,
                Status::Balance,
                Status::Server,
            ]
            .into_iter()
            .find(|&status| status as isize == lp)
            .unwrap_or(Status::Server);
            with_form(|f| {
                f.finish_test(wp, status);
                false
            });
        }
        WM_DRAWITEM => {
            draw_button(&*(lp as *const DRAWITEMSTRUCT));
            return 1;
        }
        WM_CTLCOLORSTATIC => return color(wp as HDC, lp as HWND),
        WM_PAINT => {
            let mut p: PAINTSTRUCT = zeroed();
            let dc = BeginPaint(h, &mut p);
            paint(dc);
            EndPaint(h, &p);
        }
        WM_TIMER => {
            with_form(|f| {
                if matches!(f.ui.ocr, OcrStatus::Downloading(_)) {
                    f.ui.refresh_ocr(&f.backend);
                    f.ocr();
                }
                false
            });
        }
        WM_ACTIVATE if wp & 65535 == 0 => {
            record(None);
        }
        WM_KEYDOWN | WM_SYSKEYDOWN if key(wp as u16) => {}
        WM_KEYDOWN if wp == VK_ESCAPE as usize => {
            DestroyWindow(h);
        }
        WM_KEYDOWN if wp == VK_RETURN as usize => {
            SendMessageW(h, WM_COMMAND, OK as usize, 0);
        }
        WM_DPICHANGED => {
            let r = &*(lp as *const RECT);
            SetWindowPos(
                h,
                null_mut(),
                r.left,
                r.top,
                r.right - r.left,
                r.bottom - r.top,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
            with_form(|f| {
                f.build(
                    GetWindowLongPtrW(h, GWLP_HINSTANCE) as _,
                    (wp & 65535) as i32,
                )
            });
        }
        WM_NCDESTROY => {
            ACTIVE.set(null_mut());
            if let Some(f) = FORM.take() {
                let _ = f.fonts.map(|font| DeleteObject(font));
            }
            return DefWindowProcW(h, msg, wp, lp);
        }
        _ => return DefWindowProcW(h, msg, wp, lp),
    }
    0
}
fn link(id: i32) -> Option<&'static str> {
    match id {
        WEBSITE => Some(HOME_URL),
        PRODUCT_SITE => Some("https://qingkuang.nerionx.com/"),
        TOOLS => Some("https://nerionx.com/#products"),
        QINGPING => Some("https://qingping.nerionx.com/"),
        HOME => Some("https://github.com/ScalarCore/QingKuang"),
        FEEDBACK => Some("https://github.com/ScalarCore/QingKuang/issues"),
        _ => None,
    }
}

pub(super) fn open(instance: HINSTANCE, backend: WindowsSettings) {
    unsafe {
        if !ACTIVE.get().is_null() {
            ShowWindow(ACTIVE.get(), SW_RESTORE);
            SetForegroundWindow(ACTIVE.get());
            return;
        }
        let mut class: WNDCLASSW = zeroed();
        class.lpfnWndProc = Some(procedure);
        class.hInstance = instance;
        class.lpszClassName = CLASS;
        class.hCursor = LoadCursorW(null_mut(), IDC_ARROW);
        class.hIcon = LoadIconW(instance, 1 as _);
        class.hbrBackground = GetStockObject(WHITE_BRUSH) as _;
        if RegisterClassW(&class) == 0 && GetLastError() != ERROR_CLASS_ALREADY_EXISTS {
            return;
        }
        let mut p = zeroed();
        GetCursorPos(&mut p);
        let mut m: MONITORINFO = zeroed();
        m.cbSize = size_of::<MONITORINFO>() as _;
        if GetMonitorInfoW(MonitorFromPoint(p, MONITOR_DEFAULTTONEAREST), &mut m) == 0 {
            return;
        }
        let r = m.rcWork;
        let h = CreateWindowExW(
            WS_EX_APPWINDOW,
            CLASS,
            w!("QingKuang"),
            STYLE,
            r.left,
            r.top,
            1,
            1,
            null_mut(),
            null_mut(),
            instance,
            null(),
        );
        if h.is_null() {
            return;
        }
        ACTIVE.set(h);
        let dpi = GetDpiForWindow(h);
        // Fit the entire form on small displays with high scaling.
        let mut frame: RECT = zeroed();
        AdjustWindowRectExForDpi(&mut frame, STYLE, 0, WS_EX_APPWINDOW, dpi);
        let scale = (dpi as i32)
            .min((r.bottom - r.top - frame.bottom + frame.top) * 96 / HEIGHT)
            .min((r.right - r.left - frame.right + frame.left) * 96 / WIDTH)
            .max(1);
        let mut rect = RECT {
            left: 0,
            top: 0,
            right: WIDTH * scale / 96,
            bottom: HEIGHT * scale / 96,
        };
        AdjustWindowRectExForDpi(&mut rect, STYLE, 0, WS_EX_APPWINDOW, dpi);
        let width = rect.right - rect.left;
        let height = rect.bottom - rect.top;
        MoveWindow(
            h,
            (r.right + r.left - width) / 2,
            (r.top + r.bottom - height) / 2,
            width,
            height,
            0,
        );
        let mut f = Form {
            ui: SettingsUi::new(&backend),
            backend,
            h,
            fonts: [null_mut(); 4],
            dpi: scale,
            tab: GENERAL,
            controls: Vec::new(),
            test: 0,
            tested: None,
        };
        if !f.build(instance, scale) {
            DestroyWindow(h);
            let _ = f.fonts.map(|font| DeleteObject(font));
            return;
        }
        let d = &f.ui.draft;
        f.combo(
            LANG,
            ["简体中文", "English"].into_iter(),
            usize::from(d.language == Language::En),
        );
        SendMessageW(f.item(KEY), EDIT_SETPASSWORDCHAR, DOT, 0);
        f.combo(
            PROVIDER,
            Provider::ALL.into_iter().map(Provider::name),
            Provider::ALL
                .iter()
                .position(|v| v == &d.provider)
                .unwrap_or(0),
        );
        SendMessageW(f.item(START), BM_SETCHECK, d.autostart as usize, 0);
        for (i, hidden) in d.hidden.into_iter().enumerate() {
            let shown = usize::from(!hidden);
            SendMessageW(f.item(FEATURE + i as i32), BM_SETCHECK, shown, 0);
        }
        f.account();
        f.labels();
        FORM.set(Some(f));
        SetTimer(h, 1, 250, None);
        ShowWindow(h, SW_SHOW);
        SetForegroundWindow(h);
        SetFocus(GetDlgItem(h, CAPTURE));
    }
}
unsafe fn confirm_uninstall(h: HWND) {
    let Some(lang) = FORM.with(|cell| {
        let state = cell.try_borrow().ok()?;
        state.as_ref().map(|f| f.ui.draft.language)
    }) else {
        return;
    };
    let question = wide(lang.text(
        "卸载后文字识别改用 Windows 自带功能，截图翻译暂时不能用。可随时重新下载（约 35 MB）。\n\n确定卸载吗？",
        "Text recognition falls back to Windows OCR and translation stops working. You can download the models again (about 35 MB).\n\nUninstall?",
    ));
    let title = wide(lang.text("卸载识别模型", "Uninstall models"));
    let flags = MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2;
    if MessageBoxW(h, question.as_ptr(), title.as_ptr(), flags) == IDYES {
        with_form(|f| {
            f.uninstall();
            false
        });
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::{settings, settings_ui::Language, settings_window::qk_open_settings};
    use std::ptr;
    use windows_sys::Win32::{
        Foundation::GENERIC_ALL,
        System::{
            LibraryLoader::GetModuleHandleW,
            StationsAndDesktops::{
                CloseDesktop, CreateDesktopW, GetThreadDesktop, SetThreadDesktop,
            },
            Threading::GetCurrentThreadId,
        },
    };

    #[test]
    fn settings_window_switches_languages_and_reloads_on_private_desktop() {
        use crate::platform::windows::shortcuts;
        let _keys = shortcuts::test_lock();
        unsafe {
            let previous = GetThreadDesktop(GetCurrentThreadId());
            let name = format!("QingKuang.SettingsTest.{}", std::process::id());
            let file = std::env::temp_dir().join(format!("{name}.ini"));
            std::fs::File::create_new(&file).unwrap();
            std::fs::write(
                &file,
                "api_key=legacy-test\nmodel=legacy-model\nopenai_api_key=second-test\n",
            )
            .unwrap();
            settings::TEST_PATH.with(|p| *p.borrow_mut() = Some(file.clone()));
            let name: Vec<_> = name.encode_utf16().chain([0]).collect();
            let desktop = CreateDesktopW(
                name.as_ptr(),
                ptr::null(),
                ptr::null(),
                0,
                GENERIC_ALL,
                ptr::null(),
            );
            assert!(!desktop.is_null() && SetThreadDesktop(desktop) != 0);
            let instance = GetModuleHandleW(ptr::null());
            let open_window = || {
                qk_open_settings(instance, ptr::null_mut());
                let hwnd = ACTIVE.with(Cell::get);
                assert!(!hwnd.is_null());
                UpdateWindow(hwnd);
                hwnd
            };
            let hwnd = open_window();

            show_tools();
            assert_eq!(read(GetDlgItem(hwnd, 57)), "更多工具");
            assert_eq!(read(GetDlgItem(hwnd, WEBSITE)), "https://nerionx.com/");
            assert_eq!(link(WEBSITE), Some("https://nerionx.com/"));
            assert_eq!(link(TOOLS), Some("https://nerionx.com/#products"));
            assert_eq!(link(QINGPING), Some("https://qingping.nerionx.com/"));
            assert_eq!(link(QINGCHA), None);
            assert_eq!(link(PRODUCT_SITE), Some("https://qingkuang.nerionx.com/"));
            assert_eq!(read(GetDlgItem(hwnd, PRODUCT_SITE)), "轻框官网 ↗");
            for id in [PRODUCT_SITE, WEBSITE, TOOLS, QINGPING, QINGCHA, FEEDBACK, UPDATE] {
                assert_ne!(IsWindowVisible(GetDlgItem(hwnd, id)), 0);
            }
            SendMessageW(GetDlgItem(hwnd, TABS), BM_CLICK, 0, 0);
            assert_eq!(IsWindowVisible(GetDlgItem(hwnd, QINGCHA)), 0);

            let click = |id| {
                SendMessageW(GetDlgItem(hwnd, id), BM_CLICK, 0, 0);
            };
            let provider = |index| {
                let combo = GetDlgItem(hwnd, PROVIDER);
                SendMessageW(combo, CB_SETCURSEL, index, 0);
                SendMessageW(
                    hwnd,
                    WM_COMMAND,
                    PROVIDER as usize | ((CBN_SELCHANGE as usize) << 16),
                    combo as isize,
                );
            };
            let language = GetDlgItem(hwnd, LANG);
            SendMessageW(language, CB_SETCURSEL, 1, 0);
            SendMessageW(
                hwnd,
                WM_COMMAND,
                LANG as usize | ((CBN_SELCHANGE as usize) << 16),
                language as isize,
            );
            provider(4);
            text(GetDlgItem(hwnd, URL), "https://example.org/v1");
            text(GetDlgItem(hwnd, KEY), "temporary");
            text(GetDlgItem(hwnd, URL), "https://example.net/v1");
            assert_eq!(read(GetDlgItem(hwnd, KEY)), "");
            provider(1);
            assert_eq!(read(GetDlgItem(hwnd, KEY)), "second-test");
            text(GetDlgItem(hwnd, MODEL), "test-model");
            let edit = GetDlgItem(hwnd, KEY);
            text(edit, "");
            SetFocus(edit);
            assert_eq!(GetFocus(), edit);
            SendMessageW(edit, WM_CHAR, 'T' as usize, 0);
            assert_eq!(read(edit), "T");
            let color = shortcuts::BINDINGS
                .iter()
                .position(|b| b.id == "key_color")
                .unwrap() as i32;
            click(BIND + color);
            assert!(key(VK_F8));
            assert_eq!(read(GetDlgItem(hwnd, BIND + color)), "F8");
            click(OK);
            assert_eq!(IsWindow(hwnd), 0);
            let reopened = open_window();
            show_tools();
            assert_eq!(read(GetDlgItem(reopened, 57)), "More tools");
            assert_eq!(read(GetDlgItem(reopened, PRODUCT_SITE)), "QingKuang ↗");
            assert_eq!(read(GetDlgItem(reopened, CHA_NAME)), "QingCha Task Manager");
            assert_eq!(read(GetDlgItem(reopened, OK)), "Save");
            assert_eq!(read(GetDlgItem(reopened, MODEL)), "test-model");
            assert_eq!(read(GetDlgItem(reopened, BIND + color)), "F8");
            assert_eq!(read(GetDlgItem(reopened, KEY)), "T");
            let saved = settings::read();
            assert_eq!(settings::lookup(&saved, "language"), "en");
            assert_eq!(settings::lookup(&saved, "key_color"), "F8");
            assert_eq!(
                shortcuts::resolve(VK_F8 as usize, shortcuts::HOVER),
                Some(shortcuts::Action::Color)
            );
            assert_eq!(
                shortcuts::resolve(VK_F8 as usize, shortcuts::SELECTED),
                None
            );
            shortcuts::initialize("");
            assert_eq!(settings::lookup(&saved, "api_key"), "legacy-test");
            assert_eq!(settings::lookup(&saved, "model"), "legacy-model");
            let stored = settings::lookup(&saved, "openai_api_key");
            assert!(crate::secret::is_protected(stored));
            assert_eq!(crate::secret::reveal(stored), "T");
            close();
            settings::set_language(Language::Zh);
            settings::TEST_PATH.with(|p| *p.borrow_mut() = None);
            std::fs::remove_file(file).unwrap();
            SetThreadDesktop(previous);
            CloseDesktop(desktop);
        }
    }
}
