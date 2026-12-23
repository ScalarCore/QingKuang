//! Finds columns of text, tables and plain rows from the positions of recognized words.
use crate::ocr_text::union;
use std::ops::Range;
use windows_sys::Win32::Foundation::RECT;

/// A recognized word.
#[derive(Clone, Copy)]
pub(crate) struct Item {
    pub rect: RECT,
    /// Width of the text in Latin letters.
    pub size: i32,
    /// A table border or a wide gap separates it from the previous word.
    pub hard: bool,
    /// A bullet or a list number.
    pub marker: bool,
}
pub(crate) struct Place {
    pub index: usize,
    /// Columns to skip before this word.
    pub tabs: u8,
}
pub(crate) struct Row {
    pub places: Vec<Place>,
    pub bounds: RECT,
    /// Numbered from one; zero outside tables.
    pub table: u16,
    /// An icon or a check box stands before the text.
    pub marked: bool,
}

/// Words that certainly belong together.
#[derive(Clone)]
struct Segment {
    items: Vec<usize>,
    rect: RECT,
    marked: bool,
}
struct Band {
    rect: RECT,
    items: Vec<usize>,
    marked: bool,
}

fn height(r: RECT) -> i32 {
    (r.bottom - r.top).max(1)
}
fn width(r: RECT) -> i32 {
    r.right - r.left
}
fn median(values: impl Iterator<Item = i32>) -> i32 {
    let mut values: Vec<_> = values.collect();
    if values.is_empty() {
        return 0;
    }
    let middle = values.len() / 2;
    *values.select_nth_unstable(middle).1
}
/// Is `gap` more than a normal word space, enough to start a new column on its own?
fn wide(gap: i32, a: RECT, b: RECT) -> bool {
    gap * 2 > height(a).min(height(b)) * 3
}

fn segments(lines: &[(RECT, Range<usize>)], items: &[Item]) -> Vec<Segment> {
    let mut output: Vec<Segment> = Vec::new();
    for (bounds, range) in lines {
        let mut previous: Option<RECT> = None;
        for index in range.clone() {
            let item = items[index];
            if let Some(last) = previous
                .filter(|&last| !item.hard && !wide(item.rect.left - last.right, item.rect, last))
            {
                let segment = output.last_mut().unwrap();
                segment.items.push(index);
                segment.rect = union(segment.rect, item.rect);
                previous = Some(union(last, item.rect));
                continue;
            }
            output.push(Segment {
                items: vec![index],
                rect: item.rect,
                marked: previous.is_none()
                    && (item.rect.left - bounds.left) * 5 > height(item.rect) * 3,
            });
            previous = Some(item.rect);
        }
    }
    output
}

/// The parts of the horizontal axis that `rects` cover, from left to right.
fn covered(rects: impl Iterator<Item = RECT>) -> Vec<(i32, i32)> {
    let mut spans: Vec<_> = rects.map(|r| (r.left, r.right)).collect();
    spans.sort_unstable();
    let mut output: Vec<(i32, i32)> = Vec::new();
    for (left, right) in spans {
        match output.last_mut() {
            Some(last) if left <= last.1 => last.1 = last.1.max(right),
            _ => output.push((left, right)),
        }
    }
    output
}

/// Does this column hold running text? Its lines are long and mostly reach the same edge.
fn prose(column: &[&Segment], items: &[Item]) -> bool {
    let (Some(left), Some(right)) = (
        column.iter().map(|s| s.rect.left).min(),
        column.iter().map(|s| s.rect.right).max(),
    ) else {
        return false;
    };
    let size = |s: &Segment| s.items.iter().map(|&i| items[i].size).sum::<i32>();
    let full: Vec<_> = column
        .iter()
        .filter(|s| width(s.rect) * 4 >= (right - left) * 3)
        .collect();
    column.len() >= 3
        && full.len() * 2 >= column.len()
        && median(full.iter().map(|s| size(s))) >= 24
}

/// Do most rows on the shorter side have a partner at the same height on the other side?
fn aligned(a: &[&Segment], b: &[&Segment]) -> bool {
    let (few, many) = if a.len() <= b.len() { (a, b) } else { (b, a) };
    let partners = few
        .iter()
        .filter(|s| {
            many.iter().any(|o| {
                let distance = (s.rect.top + s.rect.bottom - o.rect.top - o.rect.bottom).abs();
                distance * 3 <= height(s.rect).min(height(o.rect)) * 2
            })
        })
        .count();
    partners * 2 >= few.len()
}

/// Where to cut `segments` into a left and a right column that are read one after the other.
fn vertical_cut(segments: &[&Segment], items: &[Item]) -> Option<i32> {
    let h = median(segments.iter().map(|s| height(s.rect)));
    let columns = covered(segments.iter().map(|s| s.rect));
    let side = |from: i32, to: i32| -> Vec<&Segment> {
        segments
            .iter()
            .filter(|s| s.rect.left >= from && s.rect.left < to)
            .copied()
            .collect()
    };
    let mut best: Option<(i32, i32)> = None;
    for pair in columns.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        let gap = b.0 - a.1;
        if gap * 5 < h * 6 || best.is_some_and(|best| best.0 >= gap) {
            continue;
        }
        let (left, right) = (side(i32::MIN, b.0), side(b.0, i32::MAX));
        if left.len() < 2 || right.len() < 2 {
            continue;
        }
        let split = prose(&side(a.0, a.1), items)
            || prose(&side(b.0, b.1), items)
            || (left.len() >= 3 && right.len() >= 3 && !aligned(&left, &right));
        if split {
            best = Some((gap, (a.1 + b.0) / 2));
        }
    }
    best.map(|b| b.1)
}

/// Splits the page into areas in reading order.
fn blocks(mut segments: Vec<Segment>, items: &[Item], depth: usize) -> Vec<Vec<Segment>> {
    segments.sort_by_key(|s| (s.rect.top, s.rect.left));
    let h = median(segments.iter().map(|s| height(s.rect)));
    // Rows with blank space between them.
    let mut starts = Vec::new();
    let mut bottom = i32::MIN;
    for (i, s) in segments.iter().enumerate() {
        if bottom == i32::MIN || s.rect.top > bottom + h / 5 {
            starts.push(i);
        }
        bottom = bottom.max(s.rect.bottom);
    }
    starts.push(segments.len());
    let count = starts.len() - 1;
    if depth < 6 && count <= 400 {
        for i in 0..count {
            for j in (i + 1..=count).rev() {
                let part: Vec<_> = segments[starts[i]..starts[j]].iter().collect();
                if part.len() < 4 {
                    break;
                }
                let Some(x) = vertical_cut(&part, items) else {
                    continue;
                };
                let rest = segments.split_off(starts[j]);
                let part = segments.split_off(starts[i]);
                let (left, right) = part.into_iter().partition(|s| s.rect.left < x);
                let mut output = Vec::new();
                if !segments.is_empty() {
                    output.push(segments);
                }
                output.extend(blocks(left, items, depth + 1));
                output.extend(blocks(right, items, depth + 1));
                if !rest.is_empty() {
                    output.extend(blocks(rest, items, depth + 1));
                }
                return output;
            }
        }
    }
    vec![segments]
}

fn bands(segments: Vec<Segment>, items: &[Item]) -> Vec<Band> {
    let mut output: Vec<Band> = Vec::new();
    for segment in segments {
        let b = segment.rect;
        let band = output.iter_mut().find(|band| {
            let overlap = band.rect.bottom.min(b.bottom) - band.rect.top.max(b.top);
            overlap * 2 >= height(band.rect).min(height(b))
        });
        if let Some(band) = band {
            if b.left < band.rect.left {
                band.marked = segment.marked;
            }
            band.rect = union(band.rect, b);
            band.items.extend(segment.items);
        } else {
            output.push(Band {
                rect: b,
                items: segment.items,
                marked: segment.marked,
            });
        }
    }
    output.sort_by_key(|band| band.rect.top);
    for band in &mut output {
        band.items.sort_by_key(|&i| items[i].rect.left);
    }
    output
}

/// The space between two columns.
struct River {
    from: i32,
    to: i32,
    /// The middle of its emptiest part.
    edge: i32,
}

/// The space between the columns of `rows`. In long tables a few rows may reach into it.
fn rivers(rows: &[Band], items: &[Item]) -> Vec<River> {
    let allowed = rows.len() as i32 / if rows.len() < 8 { 5 } else { 3 };
    let mut edges = Vec::new();
    for row in rows {
        for (left, right) in covered(row.items.iter().map(|&i| items[i].rect)) {
            edges.push((left, 1));
            edges.push((right, -1));
        }
    }
    edges.sort_unstable();
    let mut output = Vec::new();
    // Start of the river, then depth, start and end of its emptiest part.
    let mut open: Option<(i32, (i32, i32, i32))> = None;
    let mut started = false;
    let mut depth = 0;
    for pair in edges.windows(2) {
        let ((x, change), (next, _)) = (pair[0], pair[1]);
        depth += change;
        if x == next {
            continue;
        }
        if depth > allowed {
            if let Some((from, (_, a, b))) = open.take() {
                output.push(River {
                    from,
                    to: x,
                    edge: (a + b) / 2,
                });
            }
        } else if let Some((_, best)) = &mut open {
            if depth < best.0 || (depth == best.0 && next - x > best.2 - best.1) {
                *best = (depth, x, next);
            }
        } else if started {
            open = Some((x, (depth, x, next)));
        }
        started |= depth > allowed;
    }
    output
}

fn cell(item: Item, edges: &[i32]) -> usize {
    let middle = (item.rect.left + item.rect.right) / 2;
    edges.partition_point(|&edge| edge <= middle)
}

/// The left edges of the second and later columns shared by these rows.
fn table_columns(rows: &[Band], items: &[Item]) -> Vec<i32> {
    let h = median(
        rows.iter()
            .flat_map(|row| row.items.iter().map(|&i| height(items[i].rect))),
    );
    let mut edges: Vec<i32> = Vec::new();
    let mut strong = false;
    for River { from, to, edge } in rivers(rows, items) {
        let mut gaps = Vec::new();
        let (mut left, mut right, mut markers) = (0, 0, 0);
        for row in rows {
            let split = row.items.partition_point(|&i| cell(items[i], &[edge]) == 0);
            let column = edges.len();
            let before: Vec<_> = row.items[..split]
                .iter()
                .filter(|&&i| cell(items[i], &edges) == column)
                .collect();
            left += usize::from(!before.is_empty());
            right += usize::from(split < row.items.len());
            markers += usize::from(before.len() == 1 && items[*before[0]].marker);
            if split != 0 && split < row.items.len() {
                let (a, b) = (items[row.items[split - 1]], items[row.items[split]]);
                gaps.push(if b.hard {
                    i32::MAX
                } else {
                    b.rect.left - a.rect.right
                });
            }
        }
        let ruled = gaps.iter().filter(|&&gap| gap == i32::MAX).count();
        let narrow = (to - from) * 10 < h * 7 && ruled * 2 < rows.len();
        if narrow || markers * 2 >= left.max(1) || left == 0 || right == 0 || gaps.is_empty() {
            continue;
        }
        let enough = |n: usize| n >= 2 && n * 3 >= rows.len();
        let apart = gaps.iter().all(|&gap| gap / 3 >= h / 2);
        let shared = enough(left)
            && enough(right)
            && gaps.len() * 2 >= rows.len()
            && i64::from(median(gaps.into_iter())) * 10 >= i64::from(h) * 7
            && (rows.len() > 2 || apart);
        strong |= shared;
        if shared || apart {
            edges.push(edge);
        }
    }
    if strong {
        // Two edges next to each other would leave a column without any text.
        let mut used = vec![false; edges.len() + 1];
        for &i in rows.iter().flat_map(|row| &row.items) {
            used[cell(items[i], &edges)] = true;
        }
        let mut column = 0;
        edges.retain(|_| {
            column += 1;
            used[column]
        });
        edges
    } else {
        Vec::new()
    }
}

/// The first row, the end row and the column edges of the best table.
fn table(rows: &[Band], items: &[Item]) -> Option<(Range<usize>, Vec<i32>)> {
    let filled = |row: &Band, edges: &[i32]| {
        let mut cells: Vec<_> = row.items.iter().map(|&i| cell(items[i], edges)).collect();
        cells.dedup();
        cells.len()
    };
    // Words of a proper row keep away from the edges between the columns.
    let clean = |row: &Band, edges: &[i32]| {
        row.items.windows(2).all(|pair| {
            let (a, b) = (items[pair[0]], items[pair[1]]);
            cell(a, edges) == cell(b, edges)
                || b.hard
                || (b.rect.left - a.rect.right) * 10 >= height(b.rect) * 5
        }) && row.items.iter().all(|&i| {
            let r = items[i].rect;
            !edges.iter().any(|&edge| r.left < edge && edge < r.right)
        })
    };
    let mut best: Option<(usize, Range<usize>, Vec<i32>)> = None;
    for i in 0..rows.len() {
        for j in i + 2..=rows.len().min(i + 300) {
            let (a, b) = (rows[j - 2].rect, rows[j - 1].rect);
            let (small, large) = (height(a).min(height(b)), height(a).max(height(b)));
            if b.top - a.bottom > large * 5 / 2 || large * 10 > small * 17 {
                break;
            }
            let part = &rows[i..j];
            // Another row can only narrow the space between columns.
            if part.len() < 5 && rivers(part, items).is_empty() {
                break;
            }
            let edges = table_columns(part, items);
            if edges.is_empty() || (part.len() < 3 && edges.len() < 2) {
                continue;
            }
            let proper = |row: &Band| filled(row, &edges) >= 2 && clean(row, &edges);
            if !proper(&part[0]) || !proper(&part[part.len() - 1]) {
                continue;
            }
            let full = part.iter().filter(|row| proper(row)).count();
            if full * 2 < part.len() {
                continue;
            }
            let score = full * edges.len();
            if best.as_ref().is_none_or(|best| score > best.0) {
                best = Some((score, i..j, edges));
            }
        }
    }
    best.map(|(_, range, edges)| (range, edges))
}

fn emit(rows: &[Band], items: &[Item], tables: &mut u16, output: &mut Vec<Row>) {
    if let Some((range, edges)) = table(rows, items) {
        emit(&rows[..range.start], items, tables, output);
        *tables += 1;
        for row in &rows[range.clone()] {
            let mut column = 0;
            let places = row
                .items
                .iter()
                .map(|&index| {
                    let next = cell(items[index], &edges).max(column);
                    let tabs = (next - column).min(255) as u8;
                    column = next;
                    Place { index, tabs }
                })
                .collect();
            output.push(Row {
                places,
                bounds: row.rect,
                table: *tables,
                marked: false,
            });
        }
        emit(&rows[range.end..], items, tables, output);
        return;
    }
    for row in rows {
        let mut previous: Option<RECT> = None;
        let places = row
            .items
            .iter()
            .map(|&index| {
                let item = items[index];
                let tabs = previous.is_some_and(|last| {
                    item.hard || wide(item.rect.left - last.right, item.rect, last)
                });
                previous = Some(item.rect);
                Place {
                    index,
                    tabs: tabs.into(),
                }
            })
            .collect();
        output.push(Row {
            places,
            bounds: row.rect,
            table: 0,
            marked: row.marked,
        });
    }
}

/// Puts recognized lines into reading order. Each line is its bounds and its words.
pub(crate) fn arrange(lines: &[(RECT, Range<usize>)], items: &[Item]) -> Vec<Row> {
    let mut output = Vec::new();
    let mut tables = 0;
    for block in blocks(segments(lines, items), items, 0) {
        emit(&bands(block, items), items, &mut tables, &mut output);
    }
    output
}

#[cfg(test)]
#[path = "../tests/rust/structure_cases.rs"]
mod tests;
