use crate::{
    ffi::Wide,
    translation_layout::{cjk, has, need_space},
};
use windows_sys::Win32::Foundation::RECT;

#[repr(C)]
pub(crate) struct Word {
    pub bounds: RECT,
    pub text: Wide,
    pub gap: bool,
    pub space: bool,
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct Line {
    pub first: i32,
    pub end: i32,
    pub bounds: RECT,
}
#[repr(C)]
pub(crate) struct Placement {
    pub index: usize,
    pub line: i32,
    pub force_space: bool,
    pub gap: bool,
}
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(crate) struct Range {
    pub start: i32,
    pub end: i32,
}

fn width(r: RECT) -> i32 {
    r.right - r.left
}
fn height(r: RECT) -> i32 {
    r.bottom - r.top
}
pub(crate) fn union(a: RECT, b: RECT) -> RECT {
    RECT {
        left: a.left.min(b.left),
        top: a.top.min(b.top),
        right: a.right.max(b.right),
        bottom: a.bottom.max(b.bottom),
    }
}

pub(crate) fn layout(lines: &[Line]) -> (Vec<Line>, Vec<Placement>) {
    let mut order: Vec<_> = (0..lines.len()).collect();
    order.sort_by_key(|&i| lines[i].bounds.top);
    struct Band {
        bounds: RECT,
        parts: Vec<usize>,
    }
    let mut bands: Vec<Band> = Vec::new();
    for index in order {
        let b = lines[index].bounds;
        let band = bands.iter_mut().find(|band| {
            let r = band.bounds;
            let overlap = r.bottom.min(b.bottom) - r.top.max(b.top);
            overlap * 2 >= height(r).min(height(b))
        });
        if let Some(band) = band {
            band.bounds = union(band.bounds, b);
            band.parts.push(index);
        } else {
            bands.push(Band {
                bounds: b,
                parts: vec![index],
            });
        }
    }
    bands.sort_by_key(|band| band.bounds.top);
    let mut rows = Vec::with_capacity(bands.len());
    let mut words = Vec::new();
    for (row_index, mut band) in bands.into_iter().enumerate() {
        band.parts.sort_by_key(|&index| lines[index].bounds.left);
        let first = words.len() as i32;
        let mut bounds = lines[band.parts[0]].bounds;
        for (column, index) in band.parts.into_iter().enumerate() {
            let part = lines[index];
            let gap =
                part.bounds.left - bounds.right > height(part.bounds).min(height(bounds)) * 3 / 2;
            bounds = union(bounds, part.bounds);
            words.extend((part.first..part.end).map(|index| Placement {
                index: index as usize,
                line: row_index as i32,
                force_space: column != 0 && index == part.first,
                gap,
            }));
        }
        rows.push(Line {
            first,
            end: words.len() as i32,
            bounds,
        });
    }
    (rows, words)
}

fn closely_spaced(a: RECT, b: RECT) -> Option<i32> {
    let (ha, hb) = (height(a), height(b));
    let h = ha.min(hb).max(1);
    let gap = b.top - a.bottom;
    (hb * 10 >= ha * 7 && hb * 10 <= ha * 14 && gap >= -h / 3 && gap <= h).then_some(h)
}

fn column_rights(lines: &[Line], output: &mut [i32]) {
    let mut start = 0;
    while start < lines.len() {
        let mut end = start + 1;
        let mut right = lines[start].bounds.right;
        while end < lines.len() {
            let (a, b) = (lines[end - 1].bounds, lines[end].bounds);
            let Some(h) = closely_spaced(a, b) else { break };
            if (a.left - b.left).abs() > h * 3 / 2 {
                break;
            }
            right = right.max(b.right);
            end += 1;
        }
        output[start..end].fill(right);
        start = end;
    }
}

fn looks_like_list(text: &[&[u16]]) -> bool {
    let mut head = Vec::new();
    for word in text.iter().take_while(|word| !word.is_empty()) {
        head.extend_from_slice(word);
        if head.len() >= 4 {
            break;
        }
    }
    let Some(&first) = head.first() else {
        return false;
    };
    if has("•●○■□◆◇▪▫►▶-*–—>", first) {
        return true;
    }
    let digit = |c| matches!(c, 48..=57) || has("一二三四五六七八九十", c);
    let count = head.iter().take_while(|&&c| digit(c)).count();
    (count == 0 && has("(（", first))
        || (count != 0 && head.get(count).is_some_and(|&c| has(".、)）．:：", c)))
}

fn continues(words: &[Word], text: &[&[u16]], prev: Line, next: Line, right: i32) -> bool {
    for row in [prev, next] {
        if row.end <= row.first
            || words[(row.first + 1) as usize..row.end as usize]
                .iter()
                .any(|word| word.gap)
        {
            return false;
        }
    }
    let (a, b) = (prev.bounds, next.bounds);
    let Some(h) = closely_spaced(a, b) else {
        return false;
    };
    if b.left < a.left - h * 3 / 2 || b.left > a.left + h * 3 {
        return false;
    }
    let first = next.first as usize;
    let lead = if cjk(text[first].first().copied().unwrap_or(0)) {
        h
    } else {
        width(words[first].bounds).min(h * 6)
    };
    a.right + lead + h / 3 >= right && !looks_like_list(&text[first..next.end as usize])
}

pub(crate) unsafe fn assemble(
    words: &[Word],
    lines: &[Line],
    exact: bool,
    offsets: &mut [Range],
    right: &mut [i32],
    breaks: &mut [u8],
) -> Vec<u16> {
    let text: Vec<_> = words.iter().map(|word| word.text.read()).collect();
    column_rights(lines, right);
    let mut out = Vec::new();
    for (i, &row) in lines.iter().enumerate() {
        let mut line_start = i == 0;
        if i != 0 {
            line_start = exact || !continues(words, &text, lines[i - 1], row, right[i - 1]);
            if line_start {
                out.extend([13, 10]);
            } else if need_space(
                out.last().copied().unwrap_or(0),
                text[row.first as usize].first().copied().unwrap_or(0),
            ) {
                out.push(32);
            }
        }
        breaks[i] = u8::from(line_start);
        for j in row.first as usize..row.end as usize {
            if j > row.first as usize && words[j].gap {
                out.push(9);
            } else if j > row.first as usize
                && words[j].space
                && need_space(
                    out.last().copied().unwrap_or(0),
                    text[j].first().copied().unwrap_or(0),
                )
            {
                out.push(32);
            }
            offsets[j].start = out.len() as i32;
            out.extend_from_slice(text[j]);
            offsets[j].end = out.len() as i32;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
        RECT {
            left,
            top,
            right,
            bottom,
        }
    }

    #[test]
    fn band_order_and_column_gaps_hold_for_shuffled_translated_rows() {
        for shift in [-4000, 0, 4500] {
            for far in [25, 55, 500] {
                let a = Line {
                    first: 0,
                    end: 1,
                    bounds: rect(shift + far, 8, shift + far + 20, 24),
                };
                let b = Line {
                    first: 1,
                    end: 2,
                    bounds: rect(shift, 9, shift + 20, 25),
                };
                let c = Line {
                    first: 2,
                    end: 3,
                    bounds: rect(shift, 55, shift + 50, 71),
                };
                for order in [[a, c, b], [b, a, c], [c, b, a]] {
                    let (rows, positions) = layout(&order);
                    assert_eq!(
                        (rows[0].first, rows[0].end, rows[1].first, rows[1].end),
                        (0, 2, 2, 3)
                    );
                    assert_eq!(
                        positions.iter().map(|p| p.index).collect::<Vec<_>>(),
                        [1, 0, 2]
                    );
                    assert!(positions[1].force_space);
                    assert_eq!(positions[1].gap, far - 20 > 24);
                }
            }
        }
    }

    #[test]
    fn list_prefix_can_end_after_the_first_four_units() {
        for heading in ["123456. Entry", "第二", "十一、", "• Item", "(4)"] {
            let word: Vec<_> = heading.encode_utf16().collect();
            assert_eq!(looks_like_list(&[&word]), heading != "第二");
        }
    }
}
