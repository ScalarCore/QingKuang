use crate::{
    ffi::Wide, free_translate, http::Request, provider::Provider, settings, translate_json,
};
use std::{collections::VecDeque, env, io::Read, sync::Mutex};

type CacheKey = (String, bool, String);
type Cache = VecDeque<(CacheKey, String)>;
static CACHE: Mutex<Cache> = Mutex::new(VecDeque::new());

#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Status {
    Ok,
    NoKey,
    Network,
    Auth,
    Balance,
    Server,
}

pub(crate) struct Result {
    pub status: Status,
    pub text: String,
    pub local_cache: bool,
    tokens: i32,
}

impl Result {
    fn new(status: Status, text: impl Into<String>) -> Self {
        Self {
            status,
            text: text.into(),
            local_cache: false,
            tokens: -1,
        }
    }
}

struct Service<'a> {
    provider: Provider,
    key: String,
    endpoint: String,
    model: &'a str,
}

impl<'a> Service<'a> {
    fn load(config: &'a str, environment: impl FnOnce(&str) -> Option<String>) -> Option<Self> {
        let provider = Provider::parse(settings::lookup(config, "provider"))?;
        let endpoint = provider.endpoint(settings::lookup(config, "custom_base_url"))?;
        if provider.free() {
            return Some(Self {
                provider,
                key: String::new(),
                endpoint,
                model: "",
            });
        }
        let model = match settings::lookup(config, provider.model_field()) {
            "" => provider.model(),
            value => value,
        };
        let key = match settings::lookup(config, provider.key_field()) {
            "" => environment(provider.env_key()).unwrap_or_default(),
            value => crate::secret::reveal(value),
        };
        if model.is_empty()
            || model.contains(['\r', '\n', '\0'])
            || key.is_empty()
            || !key.bytes().all(|b| b.is_ascii_graphic())
        {
            return None;
        }
        Some(Self {
            provider,
            key,
            endpoint,
            model,
        })
    }
}

fn prompt(to_english: bool) -> String {
    let target = if to_english {
        "English"
    } else {
        "Simplified Chinese (简体中文)"
    };
    format!(
        concat!(
            "You are a professional translator for text extracted from screenshots by OCR. ",
            "Translate the user's message into {}. ",
            "Rules: 1) Translate line by line: output exactly one line for every input line, in the same order, ",
            "never merging, splitting, adding or dropping lines, so the output has the same number of lines as ",
            "the input. 2) Keep tab characters as column separators between cells. 3) Keep numbers, prices, dates, ",
            "codes, URLs, file paths, keyboard shortcuts and product or brand names unchanged. 4) If a line is ",
            "already in the target language, output it unchanged. 5) Silently fix obvious OCR mistakes. ",
            "6) Output only the translation, with no notes, explanations, quotes or code fences."
        ),
        target
    )
}

fn cache_get(cache: &Mutex<Cache>, key: &CacheKey) -> Option<String> {
    let mut cache = cache.lock().ok()?;
    let index = cache.iter().position(|(stored, _)| stored == key)?;
    let entry = cache.remove(index)?;
    let text = entry.1.clone();
    cache.push_front(entry);
    Some(text)
}

fn cache_put(cache: &Mutex<Cache>, key: CacheKey, text: String) {
    if let Ok(mut cache) = cache.lock() {
        if let Some(index) = cache.iter().position(|(stored, _)| stored == &key) {
            cache.remove(index);
        }
        cache.push_front((key, text));
        cache.truncate(200);
    }
}

fn run(
    service: Option<Service<'_>>,
    text: String,
    to_english: bool,
    cache: &Mutex<Cache>,
    fetch: impl FnOnce(&str, &str, &[u8]) -> Option<(u32, Vec<u8>)>,
) -> Result {
    let Some(Service {
        provider,
        key,
        model,
        endpoint,
    }) = service
    else {
        return Result::new(Status::NoKey, "");
    };
    let cache_key = (
        format!("{} {endpoint} {model}", provider.code()),
        to_english,
        text,
    );
    if let Some(text) = cache_get(cache, &cache_key) {
        return Result {
            local_cache: true,
            ..Result::new(Status::Ok, text)
        };
    }
    let (url, request) = if provider.free() {
        free_translate::request(provider, &endpoint, to_english, &cache_key.2)
    } else {
        let prompt = prompt(to_english);
        let body = translate_json::request_for(provider, model, &prompt, &cache_key.2);
        (endpoint, body)
    };
    let Some((code, body)) = fetch(&url, &key, &request) else {
        return Result::new(Status::Network, "");
    };

    if code == 200 {
        let parsed = if provider.free() {
            free_translate::response(provider, &body, &cache_key.2).map(|text| (text, -1))
        } else {
            translate_json::response(&body, true)
        };
        let Some((text, tokens)) = parsed else {
            return Result::new(
                Status::Server,
                settings::tr("返回内容无法解析", "Invalid response"),
            );
        };
        let text = text.trim_matches([' ', '\t', '\r', '\n']).to_owned();
        cache_put(cache, cache_key, text.clone());
        return Result {
            tokens,
            ..Result::new(Status::Ok, text)
        };
    }
    let status = match code {
        401 | 403 => Status::Auth,
        402 => Status::Balance,
        _ => Status::Server,
    };
    // Error bodies can reflect credentials or the OCR text.
    Result::new(status, format!("HTTP {code}"))
}

/// Sends a tiny request with the values typed in the settings window.
pub(crate) fn test_connection(
    provider: Provider,
    key: &str,
    model: &str,
    custom_base_url: &str,
) -> Status {
    if provider.free() {
        let service = Service {
            provider,
            key: String::new(),
            endpoint: provider.base_url().into(),
            model: "",
        };
        let cache = Mutex::new(VecDeque::new());
        return run(Some(service), "hello".into(), false, &cache, request).status;
    }
    let key = match key.trim() {
        "" => env::var(provider.env_key()).unwrap_or_default(),
        value => value.to_owned(),
    };
    let model = match model.trim() {
        "" => provider.model(),
        value => value,
    };
    let Some(endpoint) = provider.endpoint(custom_base_url.trim()) else {
        return Status::Network;
    };
    if key.is_empty() || !key.bytes().all(|b| b.is_ascii_graphic()) || model.is_empty() {
        return Status::NoKey;
    }
    let body = translate_json::request_for(provider, model, "Reply with OK.", "hi");
    match request(&endpoint, &key, &body) {
        None => Status::Network,
        Some((200, _)) => Status::Ok,
        Some((401 | 403, _)) => Status::Auth,
        Some((402, _)) => Status::Balance,
        Some(_) => Status::Server,
    }
}

fn request(endpoint: &str, key: &str, body: &[u8]) -> Option<(u32, Vec<u8>)> {
    let root = endpoint.strip_prefix("https://")?;
    let (authority, _) = root.split_once('/')?;
    let (host, port) = match authority.split_once(':') {
        Some((host, port)) => (host, port.parse().ok()?),
        None => (authority, 443),
    };
    // Only the free services come without a key; Google takes a form.
    let headers = if !key.is_empty() {
        format!("Content-Type: application/json\r\nAuthorization: Bearer {key}\r\n")
    } else if body.starts_with(b"q=") {
        "Content-Type: application/x-www-form-urlencoded\r\n".into()
    } else {
        "Content-Type: application/json\r\n".into()
    };
    let response = Request {
        agent: "QingKuang/1.0",
        method: "POST",
        host,
        path: &root[authority.len()..],
        header: &headers,
        body,
        timeouts_ms: [10000, 10000, 15000, 90000],
    }
    .send_https(port, false)
    .ok()?;
    let code = response.status;
    const MAX_BODY: u64 = 8 << 20;
    let mut body = Vec::new();
    response.take(MAX_BODY + 1).read_to_end(&mut body).ok()?;
    (body.len() as u64 <= MAX_BODY).then_some((code, body))
}

#[repr(C)]
struct ForeignResult {
    text: Wide,
    status: Status,
    tokens: i32,
    local_cache: bool,
}

#[no_mangle]
pub(crate) extern "C" fn qk_translation_has_key() -> bool {
    Service::load(&settings::read(), |name| env::var(name).ok()).is_some()
}

pub(crate) fn translate(text: String, to_english: bool) -> Result {
    let config = settings::read();
    run(
        Service::load(&config, |name| env::var(name).ok()),
        text,
        to_english,
        &CACHE,
        request,
    )
}

#[no_mangle]
unsafe extern "C" fn qk_translate(text: Wide, to_english: bool) -> ForeignResult {
    let result = translate(String::from_utf16_lossy(text.read()), to_english);
    ForeignResult {
        text: Wide::owned(result.text.encode_utf16()),
        status: result.status,
        tokens: result.tokens,
        local_cache: result.local_cache,
    }
}

#[cfg(test)]
#[path = "../tests/rust/translation_service.rs"]
mod tests;
