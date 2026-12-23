unsafe fn cover_modes_follow_real_pointer_paths(instance: HINSTANCE) {
    use crate::annotations::{COVER, COVER_TILED};
    use crate::toolbar::COVER_PATTERN;
    let square = (point(125, 115), point(241, 206));
    let sampled = point(103, 91);
    let mut sealed_pattern = Vec::new();
    let mut sealed_solid = Vec::new();
    let click_at = |w, button: POINT| {
        pointer(w, WM_LBUTTONDOWN, button.x, button.y);
        pointer(w, WM_LBUTTONUP, button.x, button.y);
    };
    let button = |sub: RECT, d: u32, cmd| {
        let y = (sub.top + sub.bottom) / 2;
        let x = (sub.left..sub.right)
            .find(|&x| qk_toolbar_hit(sub, point(x, y), COVER, d) == cmd)
            .unwrap();
        point(x + scale(12, d), y)
    };
    let undo = |w| {
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::SetKeyboardState;
        let mut modifiers = [0; 256];
        modifiers[VK_CONTROL as usize] = 0x80;
        assert_ne!(SetKeyboardState(modifiers.as_ptr()), 0);
        SendMessageW(w, WM_KEYDOWN, b'Z' as usize, 0);
        assert_ne!(SetKeyboardState([0; 256].as_ptr()), 0);
    };
    for variant in 0..2 {
        let hwnd = open(
            instance,
            ptr::null_mut(),
            rect(-40, -20, 620, 440),
            |frame, dim| {
                frame.pixels_mut().fill(0xff506070);
                let w = frame.w as usize;
                for y in square.0.y..=square.1.y {
                    for x in square.0.x..=square.1.x {
                        frame.pixels_mut()[y as usize * w + x as usize] =
                            if variant == 0 { 0xffed0621 } else { 0x227304fd };
                    }
                }
                frame.pixels_mut()[sampled.y as usize * w + sampled.x as usize] = 0xff5699b4;
                dim.pixels_mut().fill(0xff112333);
                true
            },
        );
        assert!(!hwnd.is_null());
        pointer(hwnd, WM_LBUTTONDOWN, 31, 40);
        pointer(hwnd, WM_LBUTTONUP, 525, 300);
        SendMessageW(hwnd, WM_KEYDOWN, b'5' as usize, 0);
        let rc = state::<Overlay>(hwnd).unwrap();
        let (sub, region) = {
            let s = rc.borrow();
            (s.editor.sub, s.selected())
        };
        let d = dpi(hwnd);
        click_at(hwnd, button(sub, d, COVER_PATTERN));
        // Hovering elsewhere first must not decide the color.
        pointer(hwnd, WM_MOUSEMOVE, square.0.x, square.0.y);
        pointer(hwnd, WM_LBUTTONDOWN, sampled.x, sampled.y);
        pointer(hwnd, WM_LBUTTONUP, square.1.x, square.1.y);
        let pattern = {
            let s = rc.borrow();
            assert_eq!(s.editor.marks.0.len(), 1);
            assert_eq!(s.editor.marks.0[0].size, COVER_TILED);
            assert_eq!(
                s.editor.marks.0[0].color, 0x00706050,
                "drag-start block, ignoring the single odd pixel under the pointer"
            );
            let out = s.editor.crop(&s.snapshot, region).unwrap();
            let read = |b: &Bitmap, x: i32, y: i32| {
                b.pixels()[((y - region.top) * b.w + x - region.left) as usize]
            };
            let mut colors = std::collections::HashSet::new();
            for y in square.0.y..=square.1.y {
                for x in square.0.x..=square.1.x {
                    let [b, g, r, a] = read(&out, x, y).to_le_bytes();
                    assert_eq!(a, 255);
                    assert!(
                        b.abs_diff(0x70) <= 18 && g.abs_diff(0x60) <= 18 && r.abs_diff(0x50) <= 18
                    );
                    colors.insert((b, g, r));
                }
            }
            assert!(colors.len() > 1);
            if let Some(path) = std::env::var_os("QK_MASK_FIXTURES") {
                let dir = std::path::PathBuf::from(path);
                let file = dir.join(format!("pattern-{variant}.png"));
                let wide: Vec<u16> = file.to_string_lossy().encode_utf16().chain([0]).collect();
                assert!(crate::export::encode(
                    &wide, out.pixels, out.w, out.h, false
                ));
            }
            out
        };
        sealed_pattern.push(pattern.pixels().to_vec());
        undo(hwnd);
        assert!(!rc.borrow().editor.marks.has_redaction());
        // A chosen color stays for every following mosaic, not only the next one.
        click_at(hwnd, button(sub, d, 10));
        for (from, to) in [(sampled, square.1), (point(300, 110), point(340, 150))] {
            pointer(hwnd, WM_LBUTTONDOWN, from.x, from.y);
            pointer(hwnd, WM_LBUTTONUP, to.x, to.y);
        }
        {
            let s = rc.borrow();
            let colors: Vec<u32> = s.editor.marks.0.iter().map(|m| m.color).collect();
            assert_eq!(colors, [0x003f_3ff5; 2]);
        }
        undo(hwnd);
        undo(hwnd);
        // Clicking the chosen color again goes back to sampling.
        click_at(hwnd, button(sub, d, 10));
        click_at(hwnd, button(sub, d, COVER_PATTERN));
        pointer(hwnd, WM_LBUTTONDOWN, sampled.x, sampled.y);
        pointer(hwnd, WM_LBUTTONUP, square.1.x, square.1.y);
        {
            let s = rc.borrow();
            assert_eq!(s.editor.marks.0.len(), 1);
            assert_ne!(s.editor.marks.0[0].size, COVER_TILED);
            assert_eq!(
                s.editor.marks.0[0].color, 0x00706050,
                "solid cover samples the drag-start block by default"
            );
            let out = s.editor.crop(&s.snapshot, region).unwrap();
            for y in square.0.y..=square.1.y {
                for x in square.0.x..=square.1.x {
                    let i = (y - region.top) * out.w + x - region.left;
                    assert_eq!(out.pixels()[i as usize], 0xff506070);
                }
            }
            sealed_solid.push(out.pixels().to_vec());
        }
        undo(hwnd);
        drop(rc);
        pointer(hwnd, WM_MBUTTONDOWN, 289, 230);
        let pin_w = FindWindowW(w!("QingKuang.Pin.V2"), ptr::null());
        assert!(!pin_w.is_null());
        SendMessageW(pin_w, WM_KEYDOWN, VK_SPACE as usize, 0);
        SendMessageW(pin_w, WM_KEYDOWN, b'5' as usize, 0);
        let (bar, sub) = pin::test_swatch_bar(pin_w);
        click_at(bar, button(sub, dpi(bar), COVER_PATTERN));
        pointer(pin_w, WM_MOUSEMOVE, 27, 25);
        pointer(pin_w, WM_LBUTTONDOWN, 55, 78);
        pointer(pin_w, WM_LBUTTONUP, 118, 133);
        click_at(bar, button(sub, dpi(bar), COVER_PATTERN));
        pointer(pin_w, WM_LBUTTONDOWN, 165, 155);
        pointer(pin_w, WM_LBUTTONUP, 225, 195);
        assert_eq!(pin::inspect(pin_w).1, 2);
        DestroyWindow(pin_w);
    }
    assert_eq!(
        sealed_pattern[0], sealed_pattern[1],
        "tiled exports cannot vary with protected source with the same selected base"
    );
    assert_eq!(sealed_solid[0], sealed_solid[1]);
}
