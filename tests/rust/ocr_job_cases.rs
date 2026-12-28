use super::*;

fn word(text: &str, left: i32, top: i32) -> Word {
    Word {
        text: text.encode_utf16().collect(),
        bounds: RECT {
            left,
            top,
            right: left + 10,
            bottom: top + 12,
        },
        ..Word::default()
    }
}

#[test]
fn stray_traditional_letters_become_simplified() {
    let read = |text: &str| {
        let mut words = vec![word(text, 0, 0)];
        simplify(&mut words);
        String::from_utf16_lossy(&words[0].text)
    };
    assert_eq!(
        read("这个版本发布於二月，欢迎下载"),
        "这个版本发布于二月，欢迎下载"
    );
    // A text that really is traditional stays as it is.
    assert_eq!(read("這個版本發佈於二月"), "這個版本發佈於二月");
    assert_eq!(
        read("乾坤未定，你我都是黑马，继续努力"),
        "乾坤未定，你我都是黑马，继续努力"
    );
}

#[test]
fn blank_half_of_punctuation_is_no_column_gap() {
    let stop = word("完。", 100, 0);
    let letter = word("完", 100, 0);
    assert_eq!(with_blank(&stop).right, stop.bounds.right + 6);
    assert_eq!(with_blank(&letter).right, letter.bounds.right);
}
