use super::*;

#[test]
fn ini_updates_preserve_other_lines_and_replace_every_duplicate() {
    for separator in ["\n", "\r\n"] {
        for name in ["model", "MODEL", "Model"] {
            let text = [
                "\u{feff}; comment",
                "# comment",
                "unrelated=汉字",
                " model = first ",
                "MODEL=second",
                "opaque line",
            ]
            .join(separator);
            let values = [
                (name.to_owned(), "new=value".to_owned()),
                ("pin_hotkey".into(), "none".into()),
            ];
            assert_eq!(lookup(&text, name), "first");
            let result = update(&text, &values);
            assert_eq!(lookup(&result, "model"), "new=value");
            assert_eq!(lookup(&result, "PIN_HOTKEY"), "none");
            assert_eq!(result.matches(&format!("{name}=new=value\r\n")).count(), 2);
            for line in [
                "\u{feff}; comment",
                "# comment",
                "unrelated=汉字",
                "opaque line",
            ] {
                assert!(result.contains(&format!("{line}\r\n")));
            }
        }
    }
}

#[test]
fn shortcuts_round_trip_all_named_and_function_keys() {
    let names = NAMED_KEYS
        .into_iter()
        .map(|(name, vk)| (name.to_owned(), vk))
        .chain((1..=24).map(|n| (format!("F{n}"), VK_F1 + n - 1)));
    for (name, vk) in names {
        for (prefix, mods) in [
            ("", 0),
            ("Ctrl+", MOD_CONTROL),
            ("Shift+Alt+", MOD_SHIFT | MOD_ALT),
            (
                "Ctrl+Shift+Alt+Win+",
                MOD_CONTROL | MOD_SHIFT | MOD_ALT | MOD_WIN,
            ),
        ] {
            let label = format!("{prefix}{name}");
            let key = hotkey(&label.to_ascii_lowercase()).unwrap();
            assert_eq!((key.vk, key.mods), (u32::from(vk), mods));
            assert_eq!(hotkey_label(key), label);
        }
    }
    for text in ["none", "", "Shift", "F25", "F00", "G+Ctrl", "Ctrl+invalid"] {
        assert!(hotkey(text).is_none(), "{text}");
    }
}

#[test]
fn an_oversize_update_keeps_the_previously_committed_ini() {
    let id = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let path = env::temp_dir().join(format!(
        "QingKuang-settings-test-{}-{id}.ini",
        std::process::id()
    ));
    let _file = fs::File::create_new(&path).unwrap();
    drop(_file);
    let first = "model=first\r\n";
    let second = "model=2\r\n";
    write(&path, first).unwrap();
    write(&path, second).unwrap();
    assert!(write(&path, &"x".repeat(MAX_CONFIG as usize)).is_err());
    let written = fs::read_to_string(&path).unwrap();
    fs::remove_file(path).unwrap();
    assert_eq!(written, second);
}

#[test]
fn features_are_on_unless_the_file_turns_them_off() {
    assert_eq!(hidden_features(""), [false; 3]);
    assert_eq!(
        hidden_features("feature_ocr=1\nfeature_translate=0\nfeature_record=0"),
        [false, true, true]
    );
}
