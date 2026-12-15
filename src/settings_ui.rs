use crate::platform::windows::shortcuts;
use crate::provider::{valid_base_url, Provider};
use std::time::Duration;

pub const DEFAULT_MODEL: &str = "deepseek-chat";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Language {
    #[default]
    Zh,
    En,
}

impl Language {
    pub fn from_code(value: &str) -> Self {
        match value.split(['-', '_']).next() {
            Some(code) if code.eq_ignore_ascii_case("en") => Self::En,
            _ => Self::Zh,
        }
    }

    pub fn code(self) -> &'static str {
        self.text("zh-CN", "en")
    }

    pub fn text<'a>(self, zh: &'a str, en: &'a str) -> &'a str {
        match self {
            Self::Zh => zh,
            Self::En => en,
        }
    }
}

#[derive(Clone, Default, PartialEq, Eq)]
pub struct Preferences {
    pub language: Language,
    pub provider: Provider,
    pub custom_base_url: String,
    pub shortcuts: [String; 2],
    pub local_keys: Vec<String>,
    pub autostart: bool,
    pub api_key: String,
    pub model: String,
}

#[derive(Clone, PartialEq, Eq)]
pub enum OcrStatus {
    Missing { fallback: &'static str },
    Downloading(u16),
    Installed,
    Failed(String),
}

// Each desktop host owns global shortcut registration, persistence, autostart,
// and the OCR installer. The view exchanges labels and values, not OS handles.
pub trait SettingsBackend {
    fn load(&self) -> Preferences;
    fn save(&self, preferences: &Preferences) -> Result<(), String>;
    fn credentials(&self, provider: Provider) -> (String, String) {
        (String::new(), provider.model().to_owned())
    }
    fn ocr_status(&self) -> OcrStatus;
    fn start_ocr_download(&self);
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Open,
    Close,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Action {
    None,
    Save,
    Cancel,
    Download,
}

pub struct SettingsUi {
    pub draft: Preferences,
    accounts: Vec<(Provider, String, String)>,
    recording: Option<usize>,
    error: Option<String>,
    ocr: OcrStatus,
    #[cfg(all(test, windows))]
    pub(crate) key_field_rect: Option<egui::Rect>,
    #[cfg(test)]
    pub(crate) shortcut_rects: [Option<egui::Rect>; 2],
}

impl SettingsUi {
    pub fn new(backend: &impl SettingsBackend) -> Self {
        let mut draft = backend.load();
        if draft.local_keys.len() != shortcuts::BINDINGS.len() {
            draft.local_keys = shortcuts::defaults();
        }
        if draft.model.is_empty() {
            draft.model = draft.provider.model().into();
        }
        let accounts = Provider::ALL
            .into_iter()
            .filter(|p| *p != draft.provider)
            .map(|p| {
                let (key, model) = backend.credentials(p);
                (p, key, model)
            })
            .collect();
        Self {
            accounts,
            draft,
            recording: None,
            error: None,
            ocr: backend.ocr_status(),
            #[cfg(all(test, windows))]
            key_field_rect: None,
            #[cfg(test)]
            shortcut_rects: [None; 2],
        }
    }

    pub(crate) fn switch_provider(&mut self, next: Provider) {
        if let Some((provider, key, model)) = self.accounts.iter_mut().find(|entry| entry.0 == next)
        {
            std::mem::swap(provider, &mut self.draft.provider);
            std::mem::swap(key, &mut self.draft.api_key);
            std::mem::swap(model, &mut self.draft.model);
            if self.draft.model.is_empty() {
                self.draft.model = next.model().to_owned();
            }
            self.error = None;
        }
    }

    pub fn recording(&self) -> bool {
        self.recording.is_some()
    }

    pub fn record_shortcut(&mut self, shortcut: Option<String>) {
        if let Some(index) = self.recording.take() {
            if let Some(shortcut) = shortcut {
                self.error = None;
                if index < 2 {
                    self.draft.shortcuts[index] = shortcut;
                } else {
                    self.draft.local_keys[index - 2] = shortcut;
                }
            }
        }
    }

    pub fn refresh_ocr(&mut self, backend: &impl SettingsBackend) {
        if matches!(self.ocr, OcrStatus::Downloading(_)) {
            self.ocr = backend.ocr_status();
        }
    }

    pub fn download(&mut self, backend: &impl SettingsBackend) {
        backend.start_ocr_download();
        self.ocr = backend.ocr_status();
    }

    pub fn save(&mut self, backend: &impl SettingsBackend) -> Outcome {
        let mut values = self.draft.clone();
        values.api_key = values.api_key.trim_matches([' ', '\t']).to_owned();
        values.model = values.model.trim_matches([' ', '\t']).to_owned();
        if values.model.is_empty() {
            values.model = values.provider.model().into();
        }
        values.custom_base_url = values.custom_base_url.trim().to_owned();
        if values.provider == Provider::Custom
            && (!valid_base_url(&values.custom_base_url)
                || values.api_key.is_empty()
                || values.model.is_empty())
        {
            self.error = Some(
                values
                    .language
                    .text(
                        "请填写有效的 HTTPS 地址、API Key 和模型名。",
                        "Enter an HTTPS base URL, API key and model.",
                    )
                    .into(),
            );
            return Outcome::Open;
        }
        if [&values.api_key, &values.model, &values.custom_base_url]
            .iter()
            .any(|v| v.contains(['\r', '\n', '\0']))
        {
            self.error = Some(
                values
                    .language
                    .text(
                        "配置不能包含换行或空字符。",
                        "Settings cannot contain line breaks or NUL.",
                    )
                    .into(),
            );
            return Outcome::Open;
        }
        match backend.save(&values) {
            Ok(()) => Outcome::Close,
            Err(error) => {
                self.error = Some(error);
                Outcome::Open
            }
        }
    }

    fn translation_settings(&mut self, ui: &mut egui::Ui) {
        use egui::{ComboBox, Label, Margin, TextEdit};
        let lang = self.draft.language;
        let mut next = self.draft.provider;
        ui.spacing_mut().interact_size.y = 26.;
        let visuals = ui.visuals_mut();
        // Keep the insertion point visible against the light field, even if
        // the user clicks an empty password field after the blink phase ends.
        visuals.text_cursor.blink = false;
        visuals.text_cursor.stroke = egui::Stroke::new(2.0_f32, egui::Color32::from_rgb(0, 98, 77));
        let controls = &mut visuals.widgets;
        controls.inactive.bg_stroke =
            egui::Stroke::new(1_f32, egui::Color32::from_rgb(210, 222, 223));
        controls.inactive.weak_bg_fill = egui::Color32::from_rgb(245, 248, 249);
        controls.inactive.corner_radius = egui::CornerRadius::same(6);
        let name = |p: Provider| {
            if p == Provider::Custom {
                lang.text("自定义", "Custom")
            } else {
                p.name()
            }
        };
        ui.horizontal(|ui| {
            ui.add_sized([72., 26.], Label::new(lang.text("服务商", "Provider")));
            ComboBox::from_id_salt("provider")
                .width(ui.available_width())
                .selected_text(name(next))
                .show_ui(ui, |ui| {
                    for p in Provider::ALL {
                        ui.selectable_value(&mut next, p, name(p));
                    }
                });
        });
        self.switch_provider(next);
        let row = |ui: &mut egui::Ui, label: &str, field: &mut String, hint: &str, secret: bool| {
            ui.horizontal(|ui| {
                let label = ui.add_sized([72., 26.], Label::new(label));
                let input = TextEdit::singleline(field)
                    .background_color(egui::Color32::from_rgb(245, 248, 249))
                    .password(secret)
                    .margin(Margin::symmetric(8, 5))
                    .hint_text(hint);
                ui.add_sized([ui.available_width(), 26.], input)
                    .labelled_by(label.id)
            })
            .inner
        };
        // Separate edit histories prevent undo from restoring another service's key.
        ui.push_id(next.code(), |ui| {
            if next == Provider::Custom
                && row(
                    ui,
                    lang.text("接口地址", "Base URL"),
                    &mut self.draft.custom_base_url,
                    "https://example.com/v1",
                    false,
                )
                .changed()
            {
                self.draft.api_key.clear();
            }
            ui.push_id(&self.draft.custom_base_url, |ui| {
                let _response = row(
                    ui,
                    "API Key",
                    &mut self.draft.api_key,
                    lang.text("输入密钥", "Enter API key"),
                    true,
                );
                #[cfg(all(test, windows))]
                {
                    self.key_field_rect = Some(_response.rect);
                }
            });
            row(
                ui,
                lang.text("模型", "Model"),
                &mut self.draft.model,
                next.model(),
                false,
            );
        });
        ui.weak(lang.text(
            "翻译只发送文字，不上传截图。密钥以明文保存在本机。",
            "Only text is sent. Keys are stored locally in plain text.",
        ));
    }

    fn shortcut_row(&mut self, ui: &mut egui::Ui, border: egui::Stroke, index: usize, label: &str) {
        use egui::{Align, Button, Color32, Layout};
        let lang = self.draft.language;
        ui.horizontal(|ui| {
            ui.label(label);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let recording = self.recording == Some(index);
                let value = if index < 2 {
                    &self.draft.shortcuts[index]
                } else {
                    &self.draft.local_keys[index - 2]
                };
                let text = if recording {
                    lang.text("请按快捷键…", "Press keys…")
                } else if value.is_empty() || value == "none" {
                    lang.text("未设置", "Not set")
                } else {
                    value
                };
                let button = ui.add_sized(
                    [ui.available_width().min(155.), 26.],
                    Button::new(text)
                        .corner_radius(6)
                        .stroke(border)
                        .fill(if recording {
                            Color32::from_rgb(222, 245, 238)
                        } else {
                            Color32::from_rgb(246, 248, 249)
                        }),
                );
                #[cfg(test)]
                if index == 2 {
                    self.shortcut_rects[1] = Some(button.rect);
                }
                if button.clicked() {
                    self.recording = Some(index);
                } else if recording && button.clicked_elsewhere() {
                    self.recording = None;
                }
            });
        });
    }

    fn shortcut_controls(&mut self, ui: &mut egui::Ui, border: egui::Stroke) {
        let lang = self.draft.language;
        self.shortcut_row(ui, border, 0, lang.text("截图", "Capture screen"));
        self.shortcut_row(
            ui,
            border,
            1,
            lang.text("贴出剪贴板图片", "Pin clipboard image"),
        );
        ui.weak(lang.text(
            "点击快捷键即可修改，退格键清除，Esc 取消录入。",
            "Click a shortcut to edit. Backspace clears it; Esc cancels.",
        ));
        ui.checkbox(
            &mut self.draft.autostart,
            lang.text("开机自动启动", "Launch at sign-in"),
        );
        let _header = egui::CollapsingHeader::new(lang.text(
            "截图、贴图与录制快捷键",
            "Capture, pin & recording shortcuts",
        ))
        .id_salt("local_shortcuts")
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                if ui
                    .button(lang.text("恢复内置默认键", "Reset local shortcuts"))
                    .clicked()
                {
                    self.draft.local_keys = shortcuts::defaults();
                    self.recording = None;
                    self.error = None;
                }
            });
            ui.weak(lang.text(
                "仅停止录制在录制期间全局生效。方向键用于微调。",
                "Only Stop is global during recording. Arrows nudge selections.",
            ));
            for (i, b) in shortcuts::BINDINGS.iter().enumerate() {
                self.shortcut_row(ui, border, i + 2, lang.text(b.zh, b.en));
            }
        });
        #[cfg(test)]
        {
            self.shortcut_rects[0] = Some(_header.header_response.rect);
        }
    }

    fn ocr_controls(&self, ui: &mut egui::Ui, accent: egui::Color32, action: &mut Action) {
        let lang = self.draft.language;
        match &self.ocr {
            OcrStatus::Missing { fallback } => {
                ui.label(lang.text(
                    fallback,
                    "Install PP-OCRv5 for high-accuracy local OCR and screenshot translation.",
                ));
                if ui
                    .add(
                        egui::Button::new(
                            egui::RichText::new(
                                lang.text("下载模型 · 约 34 MB", "Download model · 34 MB"),
                            )
                            .color(accent),
                        )
                        .fill(egui::Color32::from_rgb(222, 245, 238))
                        .corner_radius(6)
                        .min_size(egui::vec2(0., 26.)),
                    )
                    .clicked()
                {
                    *action = Action::Download;
                }
            }
            OcrStatus::Downloading(value) => {
                ui.add(
                    egui::ProgressBar::new(f32::from(*value) / 1000.).text(format!(
                        "{} {}%",
                        lang.text("下载中", "Downloading"),
                        value / 10
                    )),
                );
                ui.ctx().request_repaint_after(Duration::from_millis(200));
            }
            OcrStatus::Installed => {
                ui.colored_label(
                    accent,
                    lang.text(
                        "PP-OCRv5 已安装 · 在本机识别",
                        "PP-OCRv5 installed · Runs on this device",
                    ),
                );
            }
            OcrStatus::Failed(detail) => {
                ui.label(format!(
                    "{}: {detail}",
                    lang.text("下载失败", "Download failed")
                ));
                if ui.button(lang.text("重试", "Retry")).clicked() {
                    *action = Action::Download;
                }
            }
        }
    }

    pub fn show(&mut self, root: &mut egui::Ui) -> Action {
        use egui::{Align, Button, Color32, Frame, Layout, Margin, RichText, Stroke};
        let lang = self.draft.language;
        let enter = root.input(|input| input.key_pressed(egui::Key::Enter));
        let mut action = Action::None;
        let ink = Color32::from_rgb(30, 43, 50);
        let accent = Color32::from_rgb(0, 111, 90);
        let border = Stroke::new(1_f32, Color32::from_rgb(219, 228, 227));
        let card = Frame::new()
            .fill(Color32::WHITE)
            .stroke(border)
            .corner_radius(10)
            .inner_margin(Margin::symmetric(16, 12));
        let panel = Frame::new()
            .fill(Color32::WHITE)
            .inner_margin(Margin::symmetric(20, 12));

        egui::Panel::bottom("settings_actions")
            .default_size(56.)
            .frame(panel)
            .show_inside(root, |ui| {
                if let Some(error) = &self.error {
                    ui.colored_label(Color32::from_rgb(162, 35, 31), error);
                    ui.add_space(6.);
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui
                        .add_sized(
                            [90., 32.],
                            Button::new(
                                RichText::new(lang.text("保存", "Save")).color(Color32::WHITE),
                            )
                            .fill(accent)
                            .corner_radius(7),
                        )
                        .clicked()
                    {
                        action = Action::Save;
                    }
                    if ui
                        .add_sized(
                            [80., 32.],
                            Button::new(lang.text("取消", "Cancel"))
                                .corner_radius(7)
                                .fill(Color32::WHITE)
                                .stroke(border),
                        )
                        .clicked()
                    {
                        action = Action::Cancel;
                    }
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        let repo = env!("CARGO_PKG_REPOSITORY");
                        if repo.starts_with("https://github.com/ScalarCore/") {
                            ui.hyperlink_to("ScalarCore · GitHub", repo)
                                .on_hover_text(repo);
                        } else {
                            ui.weak("QingKuang · ScalarCore");
                        }
                    });
                });
            });

        egui::Panel::top("settings_language")
            .frame(panel)
            .show_inside(root, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(lang.text("轻框截图", "QingKuang"))
                            .size(20.)
                            .strong()
                            .color(ink),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        for (language, label) in
                            [(Language::En, "English"), (Language::Zh, "简体中文")]
                        {
                            let active = lang == language;
                            if ui
                                .add_sized(
                                    [74., 29.],
                                    Button::new(RichText::new(label).color(if active {
                                        accent
                                    } else {
                                        ink
                                    }))
                                    .corner_radius(7)
                                    .fill(if active {
                                        Color32::from_rgb(222, 245, 238)
                                    } else {
                                        Color32::WHITE
                                    })
                                    .stroke(if active {
                                        Stroke::new(1_f32, accent)
                                    } else {
                                        border
                                    }),
                                )
                                .clicked()
                            {
                                self.draft.language = language;
                                self.error = None;
                                self.recording = None;
                                ui.ctx().request_repaint();
                            }
                        }
                    });
                });
            });

        egui::CentralPanel::default()
            .frame(
                Frame::new()
                    .fill(Color32::from_rgb(244, 247, 248))
                    .inner_margin(Margin::symmetric(16, 12)),
            )
            .show_inside(root, |ui| {
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing = egui::vec2(9., 8.);
                        let title = |ui: &mut egui::Ui, label: &str| {
                            ui.set_width(ui.available_width());
                            ui.label(RichText::new(label).size(16.).strong().color(ink));
                        };
                        card.show(ui, |ui| {
                            title(ui, lang.text("快捷键与启动", "Shortcuts & startup"));
                            self.shortcut_controls(ui, border);
                        });
                        card.show(ui, |ui| {
                            title(ui, lang.text("文字识别", "Text recognition"));
                            self.ocr_controls(ui, accent, &mut action);
                        });
                        card.show(ui, |ui| {
                            title(ui, lang.text("截图翻译", "Screenshot translation"));
                            self.translation_settings(ui);
                        });
                    });
            });
        if !self.recording() && action == Action::None {
            if root.input(|input| input.key_pressed(egui::Key::Escape)) {
                action = Action::Cancel;
            } else if enter {
                action = Action::Save;
            }
        }
        action
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};

    struct Backend {
        applied: RefCell<Vec<Preferences>>,
        ocr: RefCell<OcrStatus>,
        reject: Cell<bool>,
    }
    impl SettingsBackend for Backend {
        fn load(&self) -> Preferences {
            Preferences::default()
        }
        fn save(&self, preferences: &Preferences) -> Result<(), String> {
            if self.reject.get() {
                return Err("快捷键冲突".into());
            }
            self.applied.borrow_mut().push(preferences.clone());
            Ok(())
        }
        fn ocr_status(&self) -> OcrStatus {
            self.ocr.borrow().clone()
        }
        fn start_ocr_download(&self) {
            *self.ocr.borrow_mut() = OcrStatus::Downloading(0);
        }
    }

    #[test]
    fn language_codes_and_provider_keys_stay_independent() {
        assert_eq!(Language::from_code(""), Language::Zh);
        assert_eq!(Language::from_code("en-US"), Language::En);
        for lang in [Language::Zh, Language::En] {
            assert_eq!(Language::from_code(lang.code()), lang);
        }
        let backend = Backend {
            applied: RefCell::default(),
            ocr: RefCell::new(OcrStatus::Installed),
            reject: Cell::new(false),
        };
        let mut ui = SettingsUi::new(&backend);
        ui.draft.api_key = "legacy".into();
        ui.draft.language = Language::En;
        ui.switch_provider(Provider::OpenAI);
        assert!(ui.draft.api_key.is_empty());
        assert_eq!(ui.draft.model, Provider::OpenAI.model());
        ui.draft.api_key = "second".into();
        ui.switch_provider(Provider::DeepSeek);
        assert_eq!(ui.draft.api_key, "legacy");
        ui.switch_provider(Provider::Custom);
        assert!(ui.save(&backend) == Outcome::Open);
        ui.switch_provider(Provider::OpenAI);
        assert_eq!(ui.draft.api_key, "second");
        assert!(ui.save(&backend) == Outcome::Close);
        assert_eq!(backend.applied.borrow()[0].language, Language::En);
    }

    #[test]
    fn edits_stay_in_the_draft_until_the_backend_accepts_them() {
        let backend = Backend {
            applied: RefCell::default(),
            ocr: RefCell::new(OcrStatus::Installed),
            reject: Cell::new(true),
        };
        let mut ui = SettingsUi::new(&backend);
        assert_eq!(ui.draft.model, DEFAULT_MODEL);
        ui.recording = Some(0);
        ui.record_shortcut(Some("Ctrl+Alt+F8".into()));
        ui.recording = Some(0);
        ui.record_shortcut(None);
        ui.draft.api_key = "  sample\t".into();
        ui.draft.model = "  ".into();
        assert!(ui.save(&backend) == Outcome::Open);
        assert!(backend.applied.borrow().is_empty());
        assert_eq!(ui.draft.shortcuts[0], "Ctrl+Alt+F8");
        backend.reject.set(false);
        assert!(ui.save(&backend) == Outcome::Close);
        let applied = backend.applied.borrow();
        assert_eq!(applied[0].api_key, "sample");
        assert_eq!(applied[0].model, DEFAULT_MODEL);
    }

    #[test]
    fn ocr_progress_failure_and_retry_use_the_same_form() {
        let backend = Backend {
            applied: RefCell::default(),
            ocr: RefCell::new(OcrStatus::Missing {
                fallback: "本机识别",
            }),
            reject: Cell::new(false),
        };
        let mut ui = SettingsUi::new(&backend);
        ui.download(&backend);
        for progress in [1, 620, 999] {
            *backend.ocr.borrow_mut() = OcrStatus::Downloading(progress);
            ui.refresh_ocr(&backend);
            assert!(matches!(ui.ocr,OcrStatus::Downloading(value) if value==progress));
        }
        *backend.ocr.borrow_mut() = OcrStatus::Failed("模拟错误".into());
        ui.refresh_ocr(&backend);
        assert!(matches!(ui.ocr, OcrStatus::Failed(_)));
        ui.download(&backend);
        *backend.ocr.borrow_mut() = OcrStatus::Installed;
        ui.refresh_ocr(&backend);
        assert!(matches!(ui.ocr, OcrStatus::Installed));
    }
}
