use super::*;

const TEXT: &str = "[1] Open settings\n[2] Name\tPrice\t\n[3] a & b\n[9] still three";

#[test]
fn numbers_and_tabs_survive_both_services() {
    let (url, body) = request(Provider::Microsoft, "https://m.test/t", false, TEXT);
    assert_eq!(
        url,
        "https://m.test/t?from=&to=zh-Hans&isEnterpriseClient=false"
    );
    let sent: Vec<String> = serde_json::from_slice(&body).unwrap();
    assert_eq!(
        sent,
        ["Open settings", "Name", "Price", "a & b\n[9] still three"]
    );
    let reply: Vec<_> = ["甲", "乙", "丙", "丁"]
        .map(|t| serde_json::json!({"translations": [{"text": t}]}))
        .into();
    assert_eq!(
        response(
            Provider::Microsoft,
            Value::from(reply).to_string().as_bytes(),
            TEXT
        )
        .unwrap(),
        "[1] 甲\n[2] 乙\t丙\t\n[3] 丁"
    );

    let (url, body) = request(Provider::Google, "https://g.test/t", true, "[1] a & 中");
    assert_eq!(url, "https://g.test/t?client=dict-chrome-ex&sl=auto&tl=en");
    assert_eq!(body, b"q=a%20%26%20%E4%B8%AD");
    let reply = r#"[["x","zh-CN"]]"#.as_bytes();
    assert_eq!(response(Provider::Google, reply, "[1] y").unwrap(), "[1] x");
    assert!(response(Provider::Google, reply, "[1] y\n[2] z").is_none());
    assert!(response(Provider::Google, b"<html>", "y").is_none());
}
