//! The keyless web endpoints of Google and Microsoft Translator. Both are unofficial.
//! They take a list of plain strings, so paragraph numbers and tabs stay on this side.
use crate::provider::Provider;
use serde_json::Value;

/// The text before each piece, and the piece itself.
fn pieces(text: &str) -> Vec<(String, String)> {
    let mut blocks: Vec<(String, String)> = Vec::new();
    let mut number = 1;
    for line in text.split('\n') {
        let marker = format!("[{number}] ");
        if let Some(rest) = line.strip_prefix(&marker) {
            let newline = if blocks.is_empty() { "" } else { "\n" };
            blocks.push((format!("{newline}{marker}"), rest.into()));
            number += 1;
        } else if let Some(block) = blocks.last_mut() {
            block.1.push('\n');
            block.1.push_str(line);
        } else {
            blocks.push((String::new(), line.into()));
        }
    }
    blocks
        .into_iter()
        .flat_map(|(before, body)| {
            let mut before = Some(before);
            body.split('\t')
                .map(|cell| (before.take().unwrap_or_else(|| "\t".into()), cell.into()))
                .collect::<Vec<_>>()
        })
        .collect()
}

fn form_encode(text: &str, output: &mut String) {
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.~".contains(&byte) {
            output.push(byte as char);
        } else {
            output.push_str(&format!("%{byte:02X}"));
        }
    }
}

/// The address and body of one request.
pub(crate) fn request(
    provider: Provider,
    endpoint: &str,
    to_english: bool,
    text: &str,
) -> (String, Vec<u8>) {
    let items = pieces(text)
        .into_iter()
        .map(|piece| piece.1)
        .filter(|item| !item.trim().is_empty());
    if provider == Provider::Google {
        let target = if to_english { "en" } else { "zh-CN" };
        let mut body = String::new();
        for item in items {
            body.push_str(if body.is_empty() { "q=" } else { "&q=" });
            form_encode(&item, &mut body);
        }
        (
            format!("{endpoint}?client=dict-chrome-ex&sl=auto&tl={target}"),
            body.into_bytes(),
        )
    } else {
        let target = if to_english { "en" } else { "zh-Hans" };
        (
            format!("{endpoint}?from=&to={target}&isEnterpriseClient=false"),
            Value::from(items.collect::<Vec<_>>())
                .to_string()
                .into_bytes(),
        )
    }
}

/// Puts the translations back between the numbers and tabs of the source text.
pub(crate) fn response(provider: Provider, body: &[u8], text: &str) -> Option<String> {
    let value: Value = serde_json::from_slice(body).ok()?;
    let mut translations = value.as_array()?.iter().map(|entry| {
        if provider == Provider::Google {
            entry.as_str().or_else(|| entry.get(0)?.as_str())
        } else {
            entry.pointer("/translations/0/text")?.as_str()
        }
    });
    let mut output = String::new();
    for (before, item) in pieces(text) {
        output.push_str(&before);
        if item.trim().is_empty() {
            output.push_str(&item);
        } else {
            output.push_str(translations.next()??);
        }
    }
    // A different count means the pieces no longer line up.
    translations.next().is_none().then_some(output)
}

#[cfg(test)]
#[path = "../tests/rust/free_translate_cases.rs"]
mod tests;
