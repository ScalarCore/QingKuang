/// Chat Completions providers. The empty legacy setting always means DeepSeek.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash)]
pub enum Provider {
    #[default]
    DeepSeek,
    OpenAI,
    Qwen,
    SiliconFlow,
    Custom,
    Google,
    Microsoft,
}

impl Provider {
    pub const ALL: [Self; 7] = [
        Self::DeepSeek,
        Self::OpenAI,
        Self::Qwen,
        Self::SiliconFlow,
        Self::Custom,
        Self::Google,
        Self::Microsoft,
    ];

    /// Keyless web translators rather than Chat Completions services.
    pub fn free(self) -> bool {
        matches!(self, Self::Google | Self::Microsoft)
    }

    pub fn from_code(code: &str) -> Self {
        Self::parse(code).unwrap_or_default()
    }

    pub fn parse(code: &str) -> Option<Self> {
        if code.is_empty() {
            return Some(Self::default());
        }
        Self::ALL
            .into_iter()
            .find(|p| p.code().eq_ignore_ascii_case(code))
    }

    // code, display label, service root, default model, key & model settings, environment variable
    fn profile(self) -> [&'static str; 7] {
        match self {
            Self::DeepSeek => [
                "deepseek",
                "DeepSeek",
                "https://api.deepseek.com",
                "deepseek-chat",
                "api_key",
                "model",
                "DEEPSEEK_API_KEY",
            ],
            Self::OpenAI => [
                "openai",
                "OpenAI",
                "https://api.openai.com/v1",
                "gpt-4.1-mini",
                "openai_api_key",
                "openai_model",
                "OPENAI_API_KEY",
            ],
            Self::Qwen => [
                "qwen",
                "Qwen",
                "https://dashscope.aliyuncs.com/compatible-mode/v1",
                "qwen-plus",
                "qwen_api_key",
                "qwen_model",
                "DASHSCOPE_API_KEY",
            ],
            Self::SiliconFlow => [
                "siliconflow",
                "SiliconFlow",
                "https://api.siliconflow.cn/v1",
                "Qwen/Qwen3-8B",
                "siliconflow_api_key",
                "siliconflow_model",
                "SILICONFLOW_API_KEY",
            ],
            Self::Custom => [
                "custom",
                "Custom",
                "",
                "",
                "custom_api_key",
                "custom_model",
                "QINGKUANG_CUSTOM_API_KEY",
            ],
            Self::Google => [
                "google",
                "Google (Free)",
                "https://clients5.google.com/translate_a/t",
                "",
                "google_api_key",
                "google_model",
                "QINGKUANG_GOOGLE_KEY",
            ],
            Self::Microsoft => [
                "microsoft",
                "Microsoft (Free)",
                "https://edge.microsoft.com/translate/translatetext",
                "",
                "microsoft_api_key",
                "microsoft_model",
                "QINGKUANG_MICROSOFT_KEY",
            ],
        }
    }

    pub fn code(self) -> &'static str {
        self.profile()[0]
    }
    pub fn name(self) -> &'static str {
        self.profile()[1]
    }
    pub fn base_url(self) -> &'static str {
        self.profile()[2]
    }
    pub fn model(self) -> &'static str {
        self.profile()[3]
    }
    pub fn key_field(self) -> &'static str {
        self.profile()[4]
    }
    pub fn model_field(self) -> &'static str {
        self.profile()[5]
    }
    pub fn env_key(self) -> &'static str {
        self.profile()[6]
    }

    pub fn endpoint(self, custom_base_url: &str) -> Option<String> {
        let root = if self == Self::Custom {
            custom_base_url
        } else {
            self.base_url()
        };
        if !valid_base_url(root) {
            return None;
        }
        if self.free() {
            return Some(root.into());
        }
        let root = root.trim_end_matches('/');
        Some(if root.ends_with("/chat/completions") {
            root.into()
        } else {
            format!("{root}/chat/completions")
        })
    }
}

/// Limit custom URLs to a single unambiguous HTTPS authority and an optional API prefix.
pub fn valid_base_url(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else {
        return false;
    };
    let (authority, path) = rest.split_once('/').unwrap_or((rest, ""));
    let host = match authority.split_once(':') {
        Some((host, port))
            if port.bytes().all(|b| b.is_ascii_digit())
                && port.parse::<u16>().is_ok_and(|n| n != 0) =>
        {
            host
        }
        Some(_) => return false,
        None => authority,
    };
    host.len() <= 253
        && host.split('.').all(|s| {
            !s.is_empty()
                && s.len() <= 63
                && !s.starts_with('-')
                && !s.ends_with('-')
                && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
        && path
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"/-_.~".contains(&b))
        && !path.split('/').any(|s| matches!(s, "." | ".."))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn routing() {
        assert_eq!(Provider::parse(""), Some(Provider::DeepSeek));
        assert!(Provider::parse("missing").is_none());
        for p in Provider::ALL {
            assert_eq!(Provider::parse(p.code()), Some(p));
            for other in Provider::ALL.into_iter().filter(|q| *q != p) {
                assert_ne!(p.key_field(), other.key_field());
                assert_ne!(p.env_key(), other.env_key());
                assert_ne!(p.model_field(), other.model_field());
            }
            if p.free() {
                assert_eq!(p.endpoint("").unwrap(), p.base_url());
            } else if p != Provider::Custom {
                assert_eq!(
                    p.endpoint("https://unrelated.test").unwrap(),
                    format!("{}/chat/completions", p.base_url())
                );
            }
        }
        for bad in [
            "",
            "http://example.org",
            "https://",
            "https://evil@x",
            "https://x:65536",
            "https://x:0",
            "https://x?key=y",
            "https://x/#x",
            "https://x\\y",
            "https://x/..",
            "https://x/\r\n",
        ] {
            assert!(Provider::Custom.endpoint(bad).is_none());
        }
        for suffix in ["", "/", "/chat/completions/"] {
            assert_eq!(
                Provider::Custom
                    .endpoint(&format!("https://localhost:8443/v1{suffix}"))
                    .unwrap(),
                "https://localhost:8443/v1/chat/completions"
            );
        }
    }
}
