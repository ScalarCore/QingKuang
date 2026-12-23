//! API keys are encrypted with DPAPI, so only this Windows account can read them.
use std::{ptr, slice};
use windows_sys::Win32::{
    Foundation::LocalFree,
    Security::Cryptography::{
        CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    },
};

const PREFIX: &str = "dpapi:";

fn crypt(input: &[u8], protect: bool) -> Option<Vec<u8>> {
    let source = CRYPT_INTEGER_BLOB {
        cbData: u32::try_from(input.len()).ok()?,
        pbData: input.as_ptr().cast_mut(),
    };
    let mut output = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: ptr::null_mut(),
    };
    let flags = CRYPTPROTECT_UI_FORBIDDEN;
    unsafe {
        let done = if protect {
            CryptProtectData(
                &source,
                ptr::null(),
                ptr::null(),
                ptr::null(),
                ptr::null(),
                flags,
                &mut output,
            )
        } else {
            CryptUnprotectData(
                &source,
                ptr::null_mut(),
                ptr::null(),
                ptr::null(),
                ptr::null(),
                flags,
                &mut output,
            )
        };
        if done == 0 || output.pbData.is_null() {
            return None;
        }
        let result = slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec();
        LocalFree(output.pbData.cast());
        Some(result)
    }
}

/// The form stored in the settings file. `None` when Windows cannot encrypt.
pub(crate) fn protect(plain: &str) -> Option<String> {
    if plain.is_empty() {
        return Some(String::new());
    }
    let bytes = crypt(plain.as_bytes(), true)?;
    let mut text = String::from(PREFIX);
    for byte in bytes {
        text += &format!("{byte:02x}");
    }
    // Never replace a key with something that cannot be read back.
    (reveal(&text) == plain).then_some(text)
}

pub(crate) fn is_protected(stored: &str) -> bool {
    stored.starts_with(PREFIX)
}

/// Plain text written by an older version or by hand passes through unchanged.
pub(crate) fn reveal(stored: &str) -> String {
    let Some(hex) = stored.strip_prefix(PREFIX) else {
        return stored.to_owned();
    };
    let digit = |b: u8| (b as char).to_digit(16);
    hex.as_bytes()
        .chunks(2)
        .map(|pair| match *pair {
            [a, b] => Some((digit(a)? << 4 | digit(b)?) as u8),
            _ => None,
        })
        .collect::<Option<Vec<u8>>>()
        .and_then(|bytes| crypt(&bytes, false))
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_round_trip_and_legacy_text_still_reads() {
        let stored = protect("sk-test-123").unwrap();
        assert!(is_protected(&stored) && !stored.contains("sk-test"));
        assert_eq!(reveal(&stored), "sk-test-123");
        assert_eq!(reveal("plain-key"), "plain-key");
        assert_eq!(reveal("dpapi:00ff"), "");
        assert_eq!(protect("").unwrap(), "");
    }
}
