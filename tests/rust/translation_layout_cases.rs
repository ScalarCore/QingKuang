use super::*;

fn u(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

#[test]
fn reply_routing_accepts_brackets_and_keeps_unmatched_paragraphs_empty() {
    let reply = u("preface\n【3】 甲\n continued\r\n[1] hello\nworld\n［4］末");
    let expected = ["hello world", "", "甲 continued", "末"].map(u);
    assert_eq!(decode_reply(&reply, 4), expected);
    assert_eq!(
        decode_reply(&u("[999999999999999999999999] overflow"), 1),
        vec![Vec::<u16>::new()]
    );
}

#[test]
fn word_wrap_keeps_cjk_punctuation_and_latin_tokens_attached() {
    let text = u("中文，英文 Test（甲） abc.");
    let tokens: Vec<_> = units(&text)
        .into_iter()
        .map(String::from_utf16_lossy)
        .collect();
    assert_eq!(tokens.concat(), String::from_utf16_lossy(&text));
    assert!(tokens.contains(&"文，".into()));
    assert!(tokens.contains(&"（甲） ".into()));
    assert!(tokens.contains(&"abc.".into()));
    assert!(same_text(&u("42\tkg"), &u("4 2　kg")));
}

#[test]
fn ink_and_ring_have_original_background_and_stroke_extents() {
    let mut pixels = [0xfff4f4f4; 20 * 24];
    for y in 9..15 {
        for x in 8..12 {
            pixels[y * 20 + x] = 0xff111111;
        }
    }
    let image = Image {
        pixels: &pixels,
        w: 20,
        h: 24,
    };
    let bounds = RECT {
        left: 6,
        top: 6,
        right: 15,
        bottom: 18,
    };
    let bg = image.ring(bounds);
    assert_eq!(bg, [244; 3]);
    let ink = image.ink(bounds, bg);
    assert_eq!((ink.ink, ink.top, ink.left, ink.height), ([17; 3], 9, 8, 6));
    assert!((ink.weight - 4.0 / 6.0).abs() < 0.0001);
}

#[test]
fn translating_one_table_cell_preserves_the_other_cells_pixels() {
    use crate::scroll_window::Bitmap;
    use windows_sys::Win32::Graphics::Gdi::GdiFlush;

    unsafe {
        let mut token = 0;
        let mut setup: GdiplusStartupInput = std::mem::zeroed();
        setup.GdiplusVersion = 1;
        assert_eq!(GdiplusStartup(&mut token, &setup, ptr::null_mut()), Ok);
        for (w, h) in [(240, 80), (360, 120)] {
            let mut frame = Bitmap::default();
            assert!(frame.make(w, h));
            let mut pixels = vec![0xfff2f2f2; w as usize * h as usize];
            let a = RECT {
                left: 20,
                top: 25,
                right: 90,
                bottom: 45,
            };
            let b = RECT {
                left: 130,
                top: 25,
                right: 185,
                bottom: 45,
            };
            for r in [a, b] {
                for y in 30..38 {
                    for x in r.left + 4..r.left + 25 {
                        pixels[(y * w + x) as usize] = 0xff010101;
                    }
                }
            }
            frame.pixels_mut().copy_from_slice(&pixels);
            let image = Image {
                pixels: &pixels,
                w,
                h,
            };
            let (first, second, original, translated) =
                (u("Name"), u("123"), u("Name\t123"), u("Label\t123"));
            let words = [
                Word {
                    rect: a,
                    text: &first,
                    gap: false,
                },
                Word {
                    rect: b,
                    text: &second,
                    gap: true,
                },
            ];
            let lines = [Line {
                rect: RECT {
                    right: b.right,
                    ..a
                },
                words: &words,
                right: b.right,
            }];
            let group = Group {
                lines: &lines,
                original: &original,
                translation: &translated,
                word_height: 20,
            };
            {
                let painter = Painter::new(frame.dc, true).expect("Native text painter");
                render(&image, &painter, &[group]);
            }
            GdiFlush();
            let output = frame.pixels_mut();
            let mut changed = false;
            for y in 0..h {
                for x in 0..w {
                    let i = (y * w + x) as usize;
                    if x >= b.left {
                        assert_eq!(output[i] & 0xffffff, pixels[i] & 0xffffff);
                    } else {
                        changed |= output[i] & 0xffffff != pixels[i] & 0xffffff;
                    }
                }
            }
            assert!(changed);
        }
        GdiplusShutdown(token);
    }
}
