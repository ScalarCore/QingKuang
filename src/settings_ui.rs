use crate::platform::windows::shortcuts;
use crate::provider::{valid_base_url, Provider};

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
    /// Text recognition, translation and recording turned off by the user.
    pub hidden: [bool; 3],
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
    fn uninstall_ocr(&self) -> Result<(), String> {
        Err("unsupported".into())
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Open,
    Close,
}

pub struct SettingsUi {
    pub draft: Preferences,
    accounts: Vec<(Provider, String, String)>,
    pub(crate) recording: Option<usize>,
    pub(crate) error: Option<String>,
    pub(crate) ocr: OcrStatus,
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

    pub fn uninstall(&mut self, backend: &impl SettingsBackend) {
        self.error = backend.uninstall_ocr().err();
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
