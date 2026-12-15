use crate::provider::Provider;
use serde_json::{json, Value};
#[cfg(test)]
pub(crate) fn request(model: &str, system: &str, text: &str) -> Vec<u8> {
    request_for(Provider::DeepSeek, model, system, text)
}
pub(crate) fn request_for(provider: Provider, model: &str, system: &str, text: &str) -> Vec<u8> {
    // Retain the previous newline normalization for OCR text and prompts.
    let mut payload = json!({
        "model": model.replace('\r', ""),
        "stream": false,
        "messages": [
            { "role": "system", "content": system.replace('\r', "") },
            { "role": "user", "content": text.replace('\r', "") }
        ]
    });
    if provider == Provider::DeepSeek {
        payload["temperature"] = json!(1.3);
    }
    payload.to_string().into_bytes()
}

pub(crate) fn response(body: &[u8], success: bool) -> Option<(String, i32)> {
    let value: Value = serde_json::from_slice(body).ok()?;
    if !success {
        let message = value
            .pointer("/error/message")
            .or_else(|| value.get("message"))?
            .as_str()?;
        return Some((message.to_owned(), -1));
    }
    let text = value
        .get("choices")?
        .as_array()?
        .first()?
        .pointer("/message/content")?
        .as_str()?;
    let tokens = value
        .pointer("/usage/prompt_cache_hit_tokens")
        .and_then(Value::as_u64)
        .and_then(|n| i32::try_from(n).ok())
        .unwrap_or(-1);
    Some((text.to_owned(), tokens))
}

#[cfg(test)]
#[path = "../tests/rust/translation_properties.rs"]
mod tests;
