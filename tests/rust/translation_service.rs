use super::*;

#[test]
fn translation_converts_responses_and_caches_only_successes_by_model_and_direction() {
    let cache = Mutex::new(VecDeque::new());
    let missing = run(None, "hello".into(), true, &cache, |_, _, _| {
        panic!("must not send")
    });
    assert_eq!(missing.status, Status::NoKey);
    for (code, status) in [
        (401, Status::Auth),
        (402, Status::Balance),
        (503, Status::Server),
    ] {
        let failed = run(
            Service::load("api_key=dummy", |_| None),
            "hello".into(),
            true,
            &cache,
            |_, _, _| Some((code, br#"{"error":{"message":"failed"}}"#.to_vec())),
        );
        assert_eq!(failed.status, status);
        assert_eq!(failed.text, format!("HTTP {code}"));
        assert!(cache.lock().unwrap().is_empty());
    }
    for (model, direction) in [("", true), ("", false), ("other-model", true)] {
        let fetch = |url: &str, key: &str, body: &[u8]| {
            assert_eq!(url, "https://api.deepseek.com/chat/completions");
            assert_eq!(key, "dummy");
            let json: serde_json::Value = serde_json::from_slice(body).unwrap();
            assert_eq!(
                json["model"],
                if model.is_empty() {
                    "deepseek-chat"
                } else {
                    model
                }
            );
            assert_eq!(json["messages"][1]["content"], "hello");
            assert!(json["messages"][0]["content"]
                .as_str()
                .unwrap()
                .contains(if direction {
                    "into English."
                } else {
                    "into Simplified Chinese (简体中文)."
                }));
            Some((200, br#"{"choices":[{"message":{"content":" result\t"}}],"usage":{"prompt_cache_hit_tokens":3}}"#.to_vec()))
        };
        let online = run(
            Service::load(&format!("api_key=dummy\nmodel={model}"), |_| None),
            "hello".into(),
            direction,
            &cache,
            fetch,
        );
        assert_eq!(
            (
                online.status,
                online.text.as_str(),
                online.tokens,
                online.local_cache
            ),
            (Status::Ok, "result", 3, false)
        );
        let hit = run(
            Service::load(&format!("api_key=dummy\nmodel={model}"), |_| None),
            "hello".into(),
            direction,
            &cache,
            |_, _, _| panic!("already cached"),
        );
        assert_eq!(
            (hit.status, hit.text.as_str(), hit.tokens, hit.local_cache),
            (Status::Ok, "result", -1, true)
        );
    }
}

#[test]
fn cache_refreshes_and_evicts_in_access_order() {
    let cache = Mutex::new(VecDeque::new());
    let key = |n: usize| ("test".into(), true, n.to_string());
    for n in 0..200 {
        cache_put(&cache, key(n), n.to_string());
    }
    assert_eq!(cache_get(&cache, &key(0)), Some("0".into()));
    cache_put(&cache, key(200), "200".into());
    assert_eq!(cache_get(&cache, &key(1)), None);
    assert_eq!(cache_get(&cache, &key(0)), Some("0".into()));
    assert_eq!(cache.lock().unwrap().len(), 200);
}

#[test]
fn provider_keys_routes_and_cache_are_isolated() {
    let cache = Mutex::new(VecDeque::new());
    for invalid in [
        "provider=unknown\napi_key=unused",
        "provider=openai\napi_key=unused",
        "provider=custom\ncustom_api_key=unused\ncustom_base_url=https://example.org",
        "provider=qwen\nqwen_api_key=two words",
    ] {
        assert!(Service::load(invalid, |_| None).is_none());
    }
    for root in ["https://a.test/v1", "https://b.test/v1"] {
        let cfg =
            format!("provider=custom\napi_key=unused\ncustom_model=small\ncustom_base_url={root}");
        let service = Service::load(&cfg, |name| {
            assert_eq!(name, "QINGKUANG_CUSTOM_API_KEY");
            Some("dummy".into())
        });
        let result = run(service, "test".into(), true, &cache, |url, key, body| {
            assert_eq!(url, format!("{root}/chat/completions"));
            assert_eq!(key, "dummy");
            let payload: serde_json::Value = serde_json::from_slice(body).unwrap();
            assert!(payload.get("temperature").is_none());
            assert_eq!(payload["model"], "small");
            Some((
                200,
                br#"{"choices":[{"message":{"content":"ok"}}]}"#.to_vec(),
            ))
        });
        assert!(!result.local_cache);
        assert_eq!(result.status, Status::Ok);
    }
    assert!(Service::load("api_key=", |_| Some("fake\r\ninjection".into())).is_none());
}

#[test]
#[ignore = "talks to the live Google and Microsoft endpoints"]
fn free_services_translate_numbered_paragraphs_online() {
    for provider in ["google", "microsoft"] {
        for (text, to_english) in [
            (
                "[1] Open settings\n[2] Name\tPrice\n[3] The file was saved.",
                false,
            ),
            ("[1] 打开设置\n[2] 文件已保存", true),
        ] {
            let config = format!("provider={provider}");
            let cache = Mutex::new(VecDeque::new());
            let result = run(
                Service::load(&config, |_| None),
                text.into(),
                to_english,
                &cache,
                request,
            );
            println!("{provider}: {:?} {:?}", result.status, result.text);
            assert_eq!(result.status, Status::Ok);
        }
    }
}
