use super::*;

#[test]
fn exact_alignment_shortcut_agrees_with_exhaustive_ranking() {
    let (w, h) = (64, 480);
    let xs = sample_columns(w, &(0..w));
    let max_shift = (h - h / 12) as i32;
    let anchors: Vec<_> = (0..h).step_by(10).collect();
    let mut shortcuts = 0;
    for seed in [52941u32, 83155, 65324] {
        let mut state = seed;
        let mut data = vec![[0u32; 64]; 2 * h];
        for row in &mut data {
            for group in row.chunks_exact_mut(4) {
                state ^= state << 13;
                state ^= state >> 17;
                state ^= state << 5;
                group.fill(if state & 1 == 0 {
                    0xff000000
                } else {
                    0xffeeeeee
                });
            }
        }
        for offset in [1, 17, 67, 121] {
            for reverse in [false, true] {
                let (a, b) = if reverse { (offset, 0) } else { (0, offset) };
                let old = profiles(|y| &data[a + y], h, &xs).unwrap();
                let next = profiles(|y| &data[b + y], h, &xs).unwrap();
                let expected = find_shift_exhaustive(&next, &old, &anchors, max_shift).unwrap();
                let fast = find_shift(&next, &old, &anchors, max_shift).unwrap();
                shortcuts +=
                    usize::from(unique_exact_shift(&next, &old, &anchors, max_shift).is_some());
                assert_eq!(fast, expected);
            }
        }
        let old = profiles(|y| &data[y % 11], h, &xs).unwrap();
        let next = profiles(|y| &data[(y + 3) % 11], h, &xs).unwrap();
        assert_eq!(unique_exact_shift(&next, &old, &anchors, max_shift), None);
        assert_eq!(
            find_shift(&next, &old, &anchors, max_shift).unwrap(),
            find_shift_exhaustive(&next, &old, &anchors, max_shift).unwrap()
        );
    }
    assert!(shortcuts > 0);
}

#[test]
fn row_distance_matches_scalar_definition() {
    let mut seed = 0xdebaf123u32;
    let mut byte = || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed as u8
    };
    fn check<const N: usize>(a: [u8; N], b: [u8; N]) {
        let sum: u16 = a
            .into_iter()
            .zip(b)
            .map(|(a, b)| u16::from(a.abs_diff(b)))
            .sum();
        assert_eq!(difference(&a, &b), sum / N as u16);
    }
    for _ in 0..2048 {
        check::<16>(
            std::array::from_fn(|_| byte()),
            std::array::from_fn(|_| byte()),
        );
        check::<64>(
            std::array::from_fn(|_| byte()),
            std::array::from_fn(|_| byte()),
        );
    }
    check([0; 16], [255; 16]);
    check([255; 64], [0; 64]);
}

#[test]
fn exact_frame_comparison_detects_every_changed_pixel() {
    for len in 0..=65 {
        let a = vec![0x12345678; len];
        let mut b = a.clone();
        assert!(same_pixels(&a, &b));
        for i in 0..len {
            for mask in [0x01, 0x100, 0x10000, 0x1000000] {
                b[i] ^= mask;
                assert!(!same_pixels(&a, &b));
                b[i] ^= mask;
            }
        }
        b.push(1);
        assert!(!same_pixels(&a, &b));
    }
}

#[test]
fn column_motion_counts_match_rgb_threshold() {
    for width in 16..=41 {
        let mut counts = vec![0; width];
        let mut expected = counts.clone();
        for offset in 0..=24u32 {
            let a: Vec<_> = (0..width as u32).map(|x| x * 0x654321).collect();
            let b: Vec<_> = a
                .iter()
                .enumerate()
                .map(|(x, &value)| value.wrapping_add(offset << (8 * (x % 4))))
                .collect();
            count_changes(&mut counts, &a, &b);
            for (count, (&a, &b)) in expected.iter_mut().zip(a.iter().zip(&b)) {
                *count += u32::from(color_differs(a, b));
            }
            assert_eq!(counts, expected);
        }
    }
}

#[test]
fn invalid_safe_slices_leave_committed_image_unchanged() {
    let mut stitch = Stitch::default();
    let frame = [0x12345678; 16 * 32];
    assert_eq!(stitch.feed(&frame, 16, 32), Feed::Added);
    for len in 0..frame.len() {
        assert_eq!(stitch.feed(&frame[..len], 16, 32), Feed::Unmatched);
        assert_eq!(stitch.height(), 32);
        assert!(stitch.row(32).is_none());
        assert!((0..32).all(|y| stitch.row(y) == Some(&frame[..16])));
    }
}
