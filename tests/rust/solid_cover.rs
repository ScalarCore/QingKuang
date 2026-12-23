// Native Windows messages on an unshown test desktop. No screen capture, clipboard
// mutation, remote OCR/translation, live recording, or production photos are used.
#[test]
fn solid_cover_flattens_synthetic_frames_across_actions() {
    use crate::annotations::COVER;
    use crate::toolbar::COVER_PATTERN;
    const DARK: u32 = 0xff1d2129;
    const BLUE: u32 = 0xff1677ff;
    let swatch = |sub: RECT, slot: i32, dpi: u32| {
        let y = (sub.top + sub.bottom) / 2;
        assert!(!empty(sub));
        let x = (sub.left..sub.right)
            .find(|&x| qk_toolbar_hit(sub, point(x, y), COVER, dpi) == 10 + slot)
            .expect("annotation swatch");
        point(x + scale(12, dpi), y)
    };
    use crate::{ocr_job, pin_paint};
    use std::{fs, mem::size_of};
    let rect_tuple = |r: RECT| (r.left, r.top, r.right, r.bottom);
    let toolbar_rect = |window: HWND| unsafe {
        let mut r = EMPTY;
        assert_ne!(GetWindowRect(window, &mut r), 0);
        rect_tuple(r)
    };
    let compare_palettes = |regular: RECT, cover: RECT, dpi: u32| {
        let step = scale(24, dpi);
        let w = cover.right - cover.left;
        assert_eq!(regular.right - regular.left - w, 2 * step);
        let h = cover.bottom - cover.top;
        // Compare the actual painted color row with equivalent hover/selection.
        let draw = |tool| {
            let mut image = Bitmap::default();
            assert!(image.make(w + 2 * step, h));
            image.pixels_mut().fill(0xff00ff00);
            crate::toolbar::qk_sub_toolbar(
                &target(image.dc),
                rect(0, 0, if tool == COVER { w } else { w + 2 * step }, h),
                tool,
                1,
                5,
                12,
                dpi,
            );
            unsafe {
                GdiFlush();
            }
            image
        };
        let ordinary = draw(1);
        let solid = draw(COVER);
        let start = scale(8, dpi) + step + scale(10, dpi);
        let stride = w + 2 * step;
        for y in 0..h {
            for x in 0..w {
                let cov = qk_toolbar_hit(cover, point(cover.left + x, cover.top + y), COVER, dpi);
                let same = point(regular.left + x + 2 * step, regular.top + y);
                let hit = qk_toolbar_hit(regular, same, 1, dpi);
                if x >= start {
                    assert_eq!(cov, hit);
                    assert_eq!(
                        ordinary.pixels()[(y * stride + x + 2 * step) as usize],
                        solid.pixels()[(y * stride + x) as usize],
                        "painted color row matches"
                    );
                } else {
                    assert!(cov == -1 || cov == COVER_PATTERN);
                }
            }
        }
        let expected = [
            0xfff53f3f, 0xffffaa00, 0xff00b42a, 0xff1677ff, 0xffffffff, 0xff1d2129,
        ];
        for (i, &rgb) in expected.iter().enumerate() {
            let x = start + step / 2 + (i as i32) * step;
            assert_eq!(solid.pixels()[((h / 2) * stride + x) as usize] | 0xff000000, rgb);
        }
    };
    let _keys = shortcuts::test_lock();
    unsafe {
        let previous = GetThreadDesktop(GetCurrentThreadId());
        let name: Vec<_> = format!("QingKuang.PrivateMaskTest.{}", std::process::id())
            .encode_utf16()
            .chain([0])
            .collect();
        let desk = CreateDesktopW(
            name.as_ptr(),
            ptr::null(),
            ptr::null(),
            0,
            GENERIC_ALL,
            ptr::null(),
        );
        assert!(!desk.is_null() && SetThreadDesktop(desk) != 0);
        let mut input: GdiplusStartupInput = std::mem::zeroed();
        input.GdiplusVersion = 1;
        let mut gdip = 0;
        assert_eq!(GdiplusStartup(&mut gdip, &input, ptr::null_mut()), Ok);
        let instance = GetModuleHandleW(ptr::null());
        assert!(register(instance) && pin::register(instance));
        shortcuts::initialize("");
        for d in [96, 120, 144, 168, 192, 225] {
            let row = |tool| {
                crate::toolbar::qk_overlay_bars(
                    rect(780, 100, 360, 400),
                    rect(-60, 0, 1600, 850),
                    d,
                    16,
                    1,
                    tool,
                )
                .sub
            };
            compare_palettes(row(1), row(COVER), d);
        }
        let tmp = std::env::var_os("QK_MASK_FIXTURES").map(std::path::PathBuf::from);
        if let Some(dir) = &tmp {
            fs::create_dir_all(dir).unwrap();
        }
        let crop = rect(80, 40, 460, 360);
        let (x0, y0, x1, y1) = (114, 102, 349, 223);
        let mut runs = Vec::new();
        for case in 0..2 {
            let hwnd = open(
                instance,
                ptr::null_mut(),
                rect(-100, -80, 640, 480),
                |frame, dim| {
                    frame.pixels_mut().fill(0x007ab354);
                    for y in y0..=y1 {
                        for x in x0..=x1 {
                            frame.pixels_mut()[(y * 640 + x) as usize] = if case == 0 {
                                if (x / 5 + y / 7) % 2 == 0 {
                                    0x00ffffff
                                } else {
                                    0x002358be
                                }
                            } else if (x / 3 + y / 13) % 3 == 0 {
                                0x44000000
                            } else {
                                0xabed1387
                            };
                        }
                    }
                    dim.pixels_mut().fill(0xff334433);
                    true
                },
            );
            assert!(!hwnd.is_null());
            // GetKeyState is per-thread. Real modifier keys on the interactive desktop
            // must not affect the shortcut dispatched to our hidden desktop.
            assert_ne!(
                windows_sys::Win32::UI::Input::KeyboardAndMouse::SetKeyboardState(
                    [0u8; 256].as_ptr()
                ),
                0
            );
            pointer(hwnd, WM_LBUTTONDOWN, crop.left, crop.top);
            pointer(hwnd, WM_LBUTTONUP, crop.right, crop.bottom);
            let toolbar_rect_for = |key: u8| {
                SendMessageW(hwnd, WM_KEYDOWN, key as usize, 0);
                state::<Overlay>(hwnd).unwrap().borrow().editor.sub
            };
            let rectangle_row = toolbar_rect_for(b'1');
            let arrow_row = toolbar_rect_for(b'3');
            assert_eq!(rect_tuple(rectangle_row), rect_tuple(arrow_row));
            SendMessageW(hwnd, WM_KEYDOWN, b'5' as usize, 0);
            let sub = {
                let st = state::<Overlay>(hwnd).unwrap();
                let s = st.borrow();
                assert_eq!(
                    s.frame.stage, LOCKED,
                    "test input selection stage, case {case}"
                );
                assert_eq!(s.editor.tool, COVER, "test shortcut dispatch, case {case}");
                let sub = s.editor.sub;
                assert!(!empty(sub), "bottom color bar");
                assert_eq!(s.editor.swatch(), 6, "no preset until one is chosen");
                let y = (sub.top + sub.bottom) / 2;
                for x in sub.left..sub.right {
                    let hit = qk_toolbar_hit(sub, point(x, y), COVER, dpi(hwnd));
                    assert!(
                        hit == -1 || hit == COVER_PATTERN || (10..=15).contains(&hit),
                        "no size controls"
                    );
                }
                sub
            };
            compare_palettes(rectangle_row, sub, dpi(hwnd));
            let click = |pt: POINT| {
                pointer(hwnd, WM_LBUTTONDOWN, pt.x, pt.y);
                pointer(hwnd, WM_LBUTTONUP, pt.x, pt.y);
            };
            // A chosen preset keeps the concealed pixels out of the color.
            click(swatch(sub, 1, dpi(hwnd)));
            // Reverse drag from bottom right; no intervening WM_MOUSEMOVE.
            pointer(hwnd, WM_LBUTTONDOWN, x1, y1);
            pointer(hwnd, WM_LBUTTONUP, x0, y0);
            let center_pixel = || {
                let rc = state::<Overlay>(hwnd).unwrap();
                let s = rc.borrow();
                let r = s.active();
                let d = s.editor.crop(&s.snapshot, r).unwrap();
                d.pixels()[((y0 - r.top) * d.w + x0 - r.left) as usize]
            };
            const ORANGE: u32 = 0xffffaa00;
            assert_eq!(center_pixel(), ORANGE);
            // Existing selected cover changes immediately; Ctrl+Z restores its old color.
            click(swatch(sub, 5, dpi(hwnd)));
            assert_eq!(center_pixel(), DARK);
            let mut ctrl = [0u8; 256];
            ctrl[VK_CONTROL as usize] = 0x80;
            assert_ne!(
                windows_sys::Win32::UI::Input::KeyboardAndMouse::SetKeyboardState(ctrl.as_ptr()),
                0
            );
            SendMessageW(hwnd, WM_KEYDOWN, b'Z' as usize, 0);
            assert_ne!(
                windows_sys::Win32::UI::Input::KeyboardAndMouse::SetKeyboardState(
                    [0u8; 256].as_ptr()
                ),
                0
            );
            assert_eq!(center_pixel(), ORANGE);
            let blue = swatch(sub, 3, dpi(hwnd));
            pointer(hwnd, WM_LBUTTONDOWN, blue.x, blue.y);
            pointer(hwnd, WM_LBUTTONUP, blue.x, blue.y);
            let rc = state::<Overlay>(hwnd).unwrap();
            let mut s = rc.borrow_mut();
            assert_eq!(s.editor.marks.0.len(), 1, "real drag created a mark");
            assert_eq!(s.editor.marks.0[0].tool, COVER);
            assert_eq!(s.editor.swatch(), 3);
            assert_eq!(
                s.editor.color(),
                0x003f3ff5,
                "regular tool color is unchanged"
            );
            let r = s.active();
            assert_eq!(
                (r.left, r.top, r.right, r.bottom),
                (crop.left, crop.top, crop.right, crop.bottom)
            );
            s.show_picker(point(x0 + 5, y0 + 5));
            assert!(
                s.picker.is_none(),
                "hidden source pixels must not be magnified/copied"
            );
            let out = s.editor.crop(&s.snapshot, r).unwrap();
            let mut preview = Bitmap::default();
            assert!(preview.make(640, 480));
            assert_ne!(
                BitBlt(preview.dc, 0, 0, 640, 480, s.snapshot.dc, 0, 0, SRCCOPY),
                0
            );
            s.editor
                .paint_marks(preview.dc, &s.snapshot, None, ptr::null_mut(), 1.);
            GdiFlush();
            for y in r.top..r.bottom {
                for x in r.left..r.right {
                    let v = out.pixels()[((y - r.top) * out.w + x - r.left) as usize];
                    let pv = preview.pixels()[(y * 640 + x) as usize];
                    assert_eq!(v >> 24, 255);
                    assert_eq!(pv & 0xffffff, v & 0xffffff, "native preview at {x},{y}");
                    if (x0..=x1).contains(&x) && (y0..=y1).contains(&y) {
                        assert_eq!(v, BLUE);
                    } else {
                        assert_eq!(v, 0xff7ab354);
                    }
                }
            }
            assert_eq!(
                s.editor.crop(&s.snapshot, r).unwrap().pixels(),
                out.pixels(),
                "repeat is stable"
            );
            let input = ocr_job::Image::copy(out.pixels, out.w, out.h).unwrap();
            assert_eq!(input.pixels, out.pixels());
            let header = size_of::<BITMAPINFOHEADER>();
            let mut payload = vec![0u8; header + out.pixels().len() * 4];
            crate::export::write_dib(out.pixels(), out.w, out.h, &mut payload);
            // The actual image-copy payload, without globally publishing it.
            for (dst, pixels) in payload[header..]
                .chunks_exact(out.w as usize * 4)
                .zip(out.pixels().chunks_exact(out.w as usize).rev())
            {
                assert!(dst
                    .chunks_exact(4)
                    .zip(pixels)
                    .all(|(bytes, p)| bytes == p.to_le_bytes()));
            }
            let mut scaled = Vec::new();
            for (width, height, hq) in [(275, 217, true), (732, 563, true), (313, 177, false)] {
                let mut image = Bitmap::default();
                assert!(image.make(width, height));
                image.pixels_mut().fill(0xff777777);
                assert!(pin_paint::qk_pin_scale(
                    image.dc, out.pixels, out.w, out.h, width, height, hq
                ));
                GdiFlush();
                scaled.push(image.pixels().to_vec());
            }
            if let Some(dir) = &tmp {
                let emit = |name: String, bitmap: &Bitmap, jpeg: bool| {
                    let path: Vec<u16> = dir
                        .join(name)
                        .to_string_lossy()
                        .encode_utf16()
                        .chain([0])
                        .collect();
                    assert!(crate::export::encode(
                        &path,
                        bitmap.pixels,
                        bitmap.w,
                        bitmap.h,
                        jpeg
                    ));
                };
                emit(format!("input-{case}.png"), &s.snapshot, false);
                emit(format!("mask-{case}.png"), &out, false);
                emit(format!("mask-{case}.jpg"), &out, true);
                fs::write(dir.join(format!("clipboard-{case}.dib")), &payload).unwrap();
            }
            // Undo still works locally; restore the mark for the real pin command.
            let saved = s.editor.marks.0[0].clone();
            s.editor.clear_marks();
            let undone = s.editor.crop(&s.snapshot, r).unwrap();
            assert_ne!(undone.pixels(), out.pixels());
            s.editor.marks.0.push(saved);
            drop(s);
            drop(rc);
            // Real pin command receives the flattened bitmap, never a hidden source layer.
            pointer(hwnd, WM_MBUTTONDOWN, x0 + 11, y0 + 11);
            assert_eq!(IsWindow(hwnd), 0);
            let pin = FindWindowW(w!("QingKuang.Pin.V2"), ptr::null());
            assert!(!pin.is_null());
            assert_eq!(pin::test_base_pixels(pin), out.pixels());
            DestroyWindow(pin);
            // Add a mask *after* pinning an unredacted image, then zoom using the
            // pin's actual presentation path. Deliberately omit all mouse-move events.
            let mut src = Bitmap::default();
            assert!(src.make(out.w, out.h));
            src.pixels_mut().copy_from_slice(undone.pixels());
            let raw_pin = pin::create(instance, src, point(20, 20), false);
            assert!(!raw_pin.is_null());
            SendMessageW(raw_pin, WM_KEYDOWN, VK_SPACE as usize, 0);
            // Compare both the pin bar window and the palette within it.
            assert!(pin::inspect(raw_pin).2);
            SendMessageW(raw_pin, WM_KEYDOWN, b'3' as usize, 0);
            let (prior_bar, prior_sub) = pin::test_swatch_bar(raw_pin);
            let prior_window = toolbar_rect(prior_bar);
            SendMessageW(raw_pin, WM_KEYDOWN, b'5' as usize, 0);
            let (bar, sub) = pin::test_swatch_bar(raw_pin);
            assert_eq!(prior_bar, bar);
            assert_eq!(prior_window, toolbar_rect(bar));
            compare_palettes(prior_sub, sub, dpi(bar));
            let blue = swatch(sub, 3, dpi(bar));
            pointer(bar, WM_LBUTTONDOWN, blue.x, blue.y);
            pointer(bar, WM_LBUTTONUP, blue.x, blue.y);
            pointer(raw_pin, WM_LBUTTONDOWN, x0 - r.left, y0 - r.top);
            pointer(raw_pin, WM_LBUTTONUP, x1 - r.left, y1 - r.top);
            scaled.push(pin::test_redaction_at_zoom(raw_pin));
            DestroyWindow(raw_pin);
            runs.push((out.pixels().to_vec(), payload, scaled));
        }
        assert!(
            runs[0] == runs[1],
            "concealed source changes cannot change the deliverables"
        );
        if let Some(dir) = &tmp {
            for ext in ["png", "jpg"] {
                assert!(
                    fs::read(dir.join(format!("mask-0.{ext}"))).unwrap()
                        == fs::read(dir.join(format!("mask-1.{ext}"))).unwrap()
                );
            }
        }
        cover_modes_follow_real_pointer_paths(instance);
        GdiplusShutdown(gdip);
        assert_ne!(SetThreadDesktop(previous), 0);
        CloseDesktop(desk);
    }
}
