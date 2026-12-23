use super::*;

const H: i32 = 20;

/// Every line is its top edge and its words as left edge, right edge and text size.
fn page(lines: &[(i32, &[(i32, i32)])]) -> Vec<Vec<(usize, u8)>> {
    rows(lines)
        .into_iter()
        .map(|row| row.places.iter().map(|p| (p.index, p.tabs)).collect())
        .collect()
}
fn rows(lines: &[(i32, &[(i32, i32)])]) -> Vec<Row> {
    let mut items = Vec::new();
    let mut ranges = Vec::new();
    for &(top, words) in lines {
        let start = items.len();
        for &(left, right) in words {
            items.push(Item {
                rect: RECT {
                    left,
                    top,
                    right,
                    bottom: top + H,
                },
                size: (right - left) / 10,
                hard: false,
                marker: right - left < 8,
            });
        }
        let bounds = RECT {
            left: words[0].0,
            top,
            right: words[words.len() - 1].1,
            bottom: top + H,
        };
        ranges.push((bounds, start..items.len()));
    }
    arrange(&ranges, &items)
}

#[test]
fn table_columns_come_from_aligned_gaps_and_empty_cells_keep_their_place() {
    // The gap between the last two columns alone would pass for a word space.
    let lines: [(i32, &[(i32, i32)]); 4] = [
        (0, &[(0, 60), (120, 180), (196, 240)]),
        (40, &[(0, 50), (120, 170), (198, 230)]),
        (80, &[(0, 70), (197, 250)]),
        (120, &[(121, 175), (196, 240)]),
    ];
    assert_eq!(
        page(&lines),
        [
            vec![(0, 0), (1, 1), (2, 1)],
            vec![(3, 0), (4, 1), (5, 1)],
            vec![(6, 0), (7, 2)],
            vec![(8, 1), (9, 1)],
        ]
    );
    assert!(rows(&lines).iter().all(|row| row.table == 1));
}

#[test]
fn text_columns_are_read_one_after_the_other() {
    let lines: [(i32, &[(i32, i32)]); 4] = [
        (0, &[(0, 300), (360, 660)]),
        (30, &[(0, 290), (360, 650)]),
        (60, &[(0, 295), (360, 655)]),
        (90, &[(0, 100), (360, 500)]),
    ];
    assert_eq!(
        page(&lines)
            .concat()
            .iter()
            .map(|p| p.0)
            .collect::<Vec<_>>(),
        [0, 2, 4, 6, 1, 3, 5, 7]
    );
}

#[test]
fn bullets_and_word_spaces_do_not_make_a_table() {
    let lines: [(i32, &[(i32, i32)]); 3] = [
        (0, &[(0, 6), (24, 100), (108, 200)]),
        (30, &[(0, 6), (24, 90), (98, 260)]),
        (60, &[(0, 6), (24, 140), (148, 210)]),
    ];
    for row in rows(&lines) {
        assert_eq!(row.table, 0);
        assert!(row.places.iter().all(|p| p.tabs == 0));
    }
}

#[test]
fn long_cells_of_a_few_rows_do_not_move_the_column_edge() {
    let row = |i: i32| -> Vec<(i32, i32)> {
        vec![
            (0, 90),
            (120, if i % 3 == 0 { 220 } else { 160 }),
            (240, 300),
        ]
    };
    let words: Vec<_> = (0..12).map(row).collect();
    let lines: Vec<_> = words
        .iter()
        .enumerate()
        .map(|(i, words)| (i as i32 * 30, words.as_slice()))
        .collect();
    let rows = rows(&lines);
    assert_eq!(rows.len(), 12);
    for row in rows {
        assert_eq!(row.table, 1);
        assert_eq!(
            row.places.iter().map(|p| p.tabs).collect::<Vec<_>>(),
            [0, 1, 1]
        );
    }
}
