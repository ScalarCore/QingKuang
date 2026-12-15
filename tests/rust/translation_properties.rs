use super::*;

#[test]
fn requests_round_trip_ocr_text() {
    let glyphs = [
        'A', '汉', '🧪', '"', '\\', '\t', '\r', '\n', '\0', '\x08', '\x0c',
    ];
    for shift in 0..glyphs.len() {
        for length in 0..=glyphs.len() * 3 {
            let text: String = (0..length)
                .map(|i| glyphs[(shift + i) % glyphs.len()])
                .collect();
            let input = request("test-model", "system", &text);
            let value: Value = serde_json::from_slice(&input).unwrap();
            assert_eq!(value["model"], "test-model");
            assert_eq!(value["stream"], false);
            assert_eq!(value["temperature"], 1.3);
            assert_eq!(
                value["messages"][0],
                json!({"role": "system", "content": "system"})
            );
            assert_eq!(
                value["messages"][1],
                json!({"role": "user", "content": text.replace('\r', "")})
            );
        }
    }
}

#[test]
fn only_the_documented_fields_supply_translation_and_cache_count() {
    for (i, text) in ["", "译文", "a\tline\r\n\u{8}", "🧪 \"message\""]
        .into_iter()
        .enumerate()
    {
        let body = format!(
            r#"{{"metadata":{{"message":{{"content":"decoy"}},"prompt_cache_hit_tokens":900}},"choices":[{{"message":{{"content":{}}}}},{{"message":{{"content":"second choice"}}}}],"usage":{{"prompt_cache_hit_tokens":{}}}}}"#,
            json!(text),
            i
        );
        assert_eq!(
            response(body.as_bytes(), true),
            Some((text.to_owned(), i as i32))
        );
    }
    for invalid_counter in [
        json!(null),
        json!(-1),
        json!(2.5),
        json!("10"),
        json!(2147483648u64),
    ] {
        let body = json!({"choices":[{"message":{"content":"ok"}}], "usage":{"prompt_cache_hit_tokens":invalid_counter}});
        assert_eq!(
            response(body.to_string().as_bytes(), true),
            Some(("ok".to_owned(), -1))
        );
    }
}

#[test]
fn malformed_and_missing_translations_are_rejected() {
    for value in [
        json!(null),
        json!("text"),
        json!(0),
        json!([]),
        json!({"content":"decoy"}),
    ] {
        let body = json!({"choices": value, "message":{"content":"decoy"}});
        assert_eq!(response(body.to_string().as_bytes(), true), None);
    }
    for body in [
        br#"{"choices":[{"message":{"content":null}}]}"#.as_slice(),
        br#"{"choices":[{"message":{"content":"\q"}}]}"#,
        br#"{"choices":[{"message":{"content":"\uD800"}}]}"#,
        br#"{"choices":[{"message":{"content":"ok"}}]}trailing"#,
        b"\xff",
    ] {
        assert_eq!(response(body, true), None);
    }
    let escaped = br#"{"choices":[{"message":{"content":"\uD83E\uDDEA"}}]}"#;
    assert_eq!(response(escaped, true), Some(("🧪".to_owned(), -1)));
}

#[test]
fn http_errors_keep_their_own_message() {
    for text in ["unauthorized", "余额不足", "service unavailable\nretry"] {
        let nested = json!({"message":"decoy","error":{"message":text}});
        let direct = json!({"message":text});
        for body in [nested, direct] {
            let body = body.to_string();
            assert_eq!(
                response(body.as_bytes(), false),
                Some((text.to_owned(), -1))
            );
            assert_eq!(response(body.as_bytes(), true), None);
        }
    }
}
