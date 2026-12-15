use crate::gdi;
use std::ptr;
use windows_sys::{
    core::w,
    Win32::{
        Foundation::RECT,
        Graphics::{Gdi::HDC, GdiPlus::*},
    },
};

pub(crate) fn cjk(c: u16) -> bool {
    matches!(c, 0x2e80..=0x9fff | 0xf900..=0xfaff | 0xfe30..=0xfe4f | 0xff00..=0xffef | 0x2010..=0x2027 | 0xb7)
}
pub(crate) fn has(chars: &str, c: u16) -> bool {
    char::from_u32(c.into()).is_some_and(|c| chars.contains(c))
}
fn closing(c: u16) -> bool {
    has("，。、！？；：）」』”’》〉…,.;:!?)]}%", c)
}
fn opening(c: u16) -> bool {
    has("（「『“‘《〈([{", c)
}
pub(crate) fn need_space(a: u16, b: u16) -> bool {
    a != 0 && b != 0 && !cjk(a) && !cjk(b) && !has(",.;:!?)]}%", b) && !has("([{", a)
}
fn trim_left(mut line: &[u16]) -> &[u16] {
    while let [32, rest @ ..] = line {
        line = rest;
    }
    line
}

fn decode_reply(text: &[u16], count: usize) -> Vec<Vec<u16>> {
    let mut output = vec![Vec::new(); count];
    let mut current = None;
    for line in text.split(|&c| c == 10) {
        let row: Vec<_> = line.iter().copied().filter(|&c| c != 13).collect();
        let mut payload = row.as_slice();
        if let Some((&open, tail)) = trim_left(&row).split_first() {
            if matches!(open, 0x005b | 0xff3b | 0x3010) {
                let mut len = 0;
                let mut number = 0usize;
                for &digit in tail.iter().take_while(|&&c| (48..=57).contains(&c)) {
                    number = number
                        .saturating_mul(10)
                        .saturating_add((digit - 48) as usize);
                    len += 1;
                }
                if (1..=count).contains(&number)
                    && matches!(tail.get(len), Some(0x005d | 0xff3d | 0x3011))
                {
                    current = Some(number - 1);
                    payload = trim_left(&tail[len + 1..]);
                }
            }
        }
        if let Some(index) = current {
            let slot: &mut Vec<u16> = &mut output[index];
            if let (Some(&a), Some(&b)) = (slot.last(), payload.first()) {
                if need_space(a, b) {
                    slot.push(32);
                }
            }
            slot.extend_from_slice(payload);
        }
    }
    output
}

fn units(text: &[u16]) -> Vec<&[u16]> {
    let splits = text.windows(2).enumerate().filter_map(|(i, pair)| {
        let (a, b) = (pair[0], pair[1]);
        let glue = closing(b) || b == 32 || opening(a);
        let latin = !cjk(b) && b != 32 && !opening(b) && !closing(b);
        let join_word = latin && !cjk(a) && a != 32 && !closing(a);
        (!glue && !join_word).then_some(i + 1)
    });
    let mut start = 0;
    splits
        .chain(std::iter::once(text.len()))
        .map(|end| {
            let part = &text[start..end];
            start = end;
            part
        })
        .filter(|part| !part.is_empty())
        .collect()
}
fn trimmed(row: &[u16]) -> &[u16] {
    &row[..row.iter().rposition(|&c| c != 32).map_or(0, |i| i + 1)]
}

type Rgb = [u8; 3];
fn argb([r, g, b]: Rgb) -> u32 {
    0xff000000 | u32::from(r) << 16 | u32::from(g) << 8 | u32::from(b)
}
fn luma([r, g, b]: Rgb) -> i32 {
    (77 * i32::from(r) + 150 * i32::from(g) + 29 * i32::from(b)) >> 8
}
fn height(r: RECT) -> i32 {
    r.bottom - r.top
}
fn width(r: RECT) -> i32 {
    r.right - r.left
}
fn union(a: RECT, b: RECT) -> RECT {
    if width(a) <= 0 || height(a) <= 0 {
        return b;
    }
    if width(b) <= 0 || height(b) <= 0 {
        return a;
    }
    RECT {
        left: a.left.min(b.left),
        top: a.top.min(b.top),
        right: a.right.max(b.right),
        bottom: a.bottom.max(b.bottom),
    }
}
fn median<T: Ord + Copy>(values: &mut [T]) -> Option<T> {
    let n = values.len() / 2;
    if values.is_empty() {
        None
    } else {
        Some(*values.select_nth_unstable(n).1)
    }
}
fn float_median(values: &mut [f32]) -> Option<f32> {
    let n = values.len() / 2;
    if values.is_empty() {
        None
    } else {
        Some(*values.select_nth_unstable_by(n, f32::total_cmp).1)
    }
}

struct Image<'a> {
    pixels: &'a [u32],
    w: i32,
    h: i32,
}
#[derive(Clone, Copy)]
struct Style {
    ink: Rgb,
    bold: bool,
    height: i32,
    top: i32,
    left: i32,
    weight: f32,
}

impl Image<'_> {
    fn pixel(&self, x: i32, y: i32) -> Rgb {
        let [b, g, r, _] = self.pixels[y as usize * self.w as usize + x as usize].to_le_bytes();
        [r, g, b]
    }

    fn ring(&self, r: RECT) -> Rgb {
        let mut bins = [[0usize; 256]; 3];
        let mut samples = 0;
        let mut take = |x, y| {
            if x < 0 || y < 0 || x >= self.w || y >= self.h {
                return;
            }
            for (i, c) in self.pixel(x, y).into_iter().enumerate() {
                bins[i][c as usize] += 1;
            }
            samples += 1;
        };
        for ring in [2, 3] {
            let (l, t, r, b) = (r.left - ring, r.top - ring, r.right + ring, r.bottom + ring);
            for x in l.max(0)..r.min(self.w) {
                take(x, t);
                take(x, b - 1);
            }
            for y in t.max(0)..b.min(self.h) {
                take(l, y);
                take(r - 1, y);
            }
        }
        bins.map(|hist| {
            let mut sum = 0;
            hist.iter()
                .position(|n| {
                    sum += n;
                    sum > samples / 2
                })
                .unwrap_or(255) as u8
        })
    }

    fn ink(&self, r: RECT, bg: Rgb) -> Style {
        let (x0, x1, y0, y1) = (
            r.left.max(0),
            r.right.min(self.w),
            r.top.max(0),
            r.bottom.min(self.h),
        );
        let back = luma(bg);
        let mut style = Style {
            ink: if back > 128 { [20; 3] } else { [240; 3] },
            bold: false,
            height: (f64::from(height(r)) * 0.8) as i32,
            top: r.top + height(r) / 10,
            left: r.left,
            weight: 0.0,
        };
        let mut contrast = 0;
        for y in y0..y1 {
            for x in x0..x1 {
                contrast = contrast.max((luma(self.pixel(x, y)) - back).abs());
            }
        }
        if contrast < 24 {
            return style;
        }
        let threshold = 20.max(contrast / 2);
        let (mut sums, mut count) = ([0u64; 3], 0);
        let (mut top, mut bottom, mut left) = (i32::MAX, i32::MIN, x1);
        let mut runs = Vec::new();
        for y in y0..y1 {
            let before = count;
            let mut run = 0.0;
            for x in x0..x1 {
                let pixel = self.pixel(x, y);
                let diff = (luma(pixel) - back).abs();
                if diff >= threshold {
                    for (sum, c) in sums.iter_mut().zip(pixel) {
                        *sum += u64::from(c);
                    }
                    count += 1;
                    left = left.min(x);
                }
                let cover = (diff as f32 / contrast as f32).min(1.0);
                if cover >= 0.25 {
                    run += cover;
                } else if run > 0.0 {
                    runs.push(run);
                    run = 0.0;
                }
            }
            if run > 0.0 {
                runs.push(run);
            }
            if count > before {
                top = top.min(y);
                bottom = y + 1;
            }
        }
        if count != 0 {
            style.ink = sums.map(|sum| (sum / count) as u8);
            style.height = bottom - top;
            style.top = top;
            style.left = left;
            style.weight = float_median(&mut runs).unwrap_or(0.0) / style.height.max(1) as f32;
        }
        style
    }
}

struct Word<'a> {
    rect: RECT,
    text: &'a [u16],
    gap: bool,
}
struct Line<'a> {
    rect: RECT,
    words: &'a [Word<'a>],
    right: i32,
}
struct Group<'a> {
    lines: &'a [Line<'a>],
    original: &'a [u16],
    translation: &'a [u16],
    word_height: i32,
}
struct Cell {
    rect: RECT,
    original: Vec<u16>,
}
#[derive(Clone, Copy)]
struct Slot {
    rect: RECT,
    bg: Rgb,
    width: f32,
}

fn same_text(a: &[u16], b: &[u16]) -> bool {
    let relevant = |&&c: &&u16| !matches!(c, 9 | 32 | 0x3000);
    a.iter().filter(relevant).eq(b.iter().filter(relevant))
}

impl Group<'_> {
    fn changes(&self) -> bool {
        !self.translation.is_empty() && !same_text(self.original, self.translation)
    }
    fn table(&self) -> bool {
        self.lines.len() == 1 && self.lines[0].words.iter().skip(1).any(|w| w.gap)
    }
    fn icon(&self, r: RECT) -> bool {
        height(r) > self.word_height * 13 / 10
    }
    fn cells(&self) -> Vec<Cell> {
        let mut cells: Vec<Cell> = Vec::new();
        for w in self.lines[0].words {
            if cells.is_empty() || w.gap {
                cells.push(Cell {
                    rect: w.rect,
                    original: Vec::new(),
                });
            }
            let cell = cells.last_mut().unwrap();
            cell.rect = union(cell.rect, w.rect);
            cell.original.extend_from_slice(w.text);
        }
        cells
    }

    fn style(&self, image: &Image<'_>) -> Style {
        let first = self.lines[0].rect;
        let mut style = image.ink(first, image.ring(first));
        let (mut weights, mut ink_height) = (Vec::new(), 0);
        for line in self.lines {
            let (mut top, mut bottom) = (i32::MAX, i32::MIN);
            for word in line.words.iter().filter(|w| !self.icon(w.rect)) {
                let ink = image.ink(word.rect, image.ring(word.rect));
                top = top.min(ink.top);
                bottom = bottom.max(ink.top + ink.height);
                if ink.weight > 0.0 {
                    weights.push(ink.weight);
                }
            }
            if bottom > top {
                ink_height = ink_height.max(bottom - top);
            }
        }
        if ink_height > 0 {
            style.height = ink_height;
        }
        if let Some(weight) = float_median(&mut weights) {
            style.weight = weight;
        }
        style
    }
}

struct Painter {
    graphics: gdi::Owned<GpGraphics>,
    family: gdi::Owned<GpFontFamily>,
    format: gdi::Owned<GpStringFormat>,
}

impl Painter {
    fn new(dc: HDC, english: bool) -> Option<Self> {
        let graphics = gdi::canvas(dc)?;
        unsafe {
            GdipSetSmoothingMode(graphics.ptr(), SmoothingModeAntiAlias);
            GdipSetTextRenderingHint(graphics.ptr(), TextRenderingHintAntiAliasGridFit);
        }
        let family = gdi::family(if english {
            w!("Segoe UI")
        } else {
            w!("Microsoft YaHei UI")
        })?;
        Some(Self {
            graphics,
            family,
            format: gdi::typographic(false)?,
        })
    }

    fn fill(&self, bg: Rgb, x: f32, y: f32, width: f32, height: f32) {
        if let Some(brush) = gdi::solid(argb(bg)) {
            unsafe {
                GdipFillRectangle(self.graphics.ptr(), brush.ptr(), x, y, width, height);
            }
        }
    }

    fn measure(&self, font: &gdi::Owned<GpFont>, text: &[u16]) -> f32 {
        if text.is_empty() {
            return 0.0;
        }
        let origin = gdi::rect(0.0, 0.0, 0.0, 0.0);
        let mut bounds = origin;
        unsafe {
            GdipMeasureString(
                self.graphics.ptr(),
                text.as_ptr(),
                text.len() as i32,
                font.ptr(),
                &origin,
                self.format.ptr(),
                &mut bounds,
                ptr::null_mut(),
                ptr::null_mut(),
            );
        }
        bounds.Width
    }

    fn rows(&self, font: &gdi::Owned<GpFont>, units: &[&[u16]], slots: &[Slot]) -> Vec<Vec<u16>> {
        let mut rows = Vec::new();
        let mut next = units.iter().peekable();
        while next.peek().is_some() {
            let width = slots
                .get(rows.len())
                .unwrap_or_else(|| slots.last().unwrap())
                .width;
            let mut row = Vec::new();
            while let Some(&unit) = next.peek() {
                let previous = row.len();
                row.extend_from_slice(unit);
                if previous != 0 && self.measure(font, trimmed(&row)) > width {
                    row.truncate(previous);
                    break;
                }
                next.next();
            }
            row.truncate(trimmed(&row).len());
            rows.push(row);
        }
        rows
    }

    fn paint(&self, mut slots: Vec<Slot>, text: &[u16], style: Style, pitch: f32) {
        if slots.is_empty() || text.is_empty() {
            return;
        }
        let units = units(text);
        let base = (style.height as f32 * 1.02).max(9.0);
        let mut size = base;
        let (font, rows) = loop {
            let Some(font) = gdi::font(&self.family, size, style.bold) else {
                return;
            };
            let rows = self.rows(&font, &units, &slots);
            if rows.len() <= slots.len() || size * 0.95 < base * 0.72 {
                break (font, rows);
            }
            size *= 0.95;
        };
        while slots.len() < rows.len() {
            let mut extra = *slots.last().unwrap();
            let delta = pitch.round() as i32;
            extra.rect.top += delta;
            extra.rect.bottom += delta;
            slots.push(extra);
        }
        for (i, slot) in slots.iter().enumerate() {
            let measured = rows.get(i).map_or(0.0, |row| self.measure(&font, row));
            let rect = slot.rect;
            let right = (rect.right as f32).max(rect.left as f32 + measured);
            self.fill(
                slot.bg,
                rect.left as f32 - 2.0,
                rect.top as f32 - 2.0,
                right - rect.left as f32 + 4.0,
                height(rect) as f32 + 4.0,
            );
        }
        let Some(brush) = gdi::solid(argb(style.ink)) else {
            return;
        };
        unsafe {
            let mut cell = 0.0;
            GdipGetFontHeight(font.ptr(), self.graphics.ptr(), &mut cell);
            for (row, slot) in rows.iter().zip(slots) {
                if row.is_empty() {
                    continue;
                }
                let r = slot.rect;
                let bounds = gdi::rect(
                    r.left as f32,
                    r.top as f32 + (height(r) as f32 - cell) / 2.0,
                    0.0,
                    0.0,
                );
                GdipDrawString(
                    self.graphics.ptr(),
                    row.as_ptr(),
                    row.len() as i32,
                    font.ptr(),
                    &bounds,
                    self.format.ptr(),
                    brush.ptr(),
                );
            }
        }
    }
}

fn render(image: &Image<'_>, painter: &Painter, groups: &[Group<'_>]) {
    for group in groups.iter().filter(|g| g.changes()) {
        let mut areas = Vec::new();
        if group.table() {
            let cells = group.cells();
            let after: Vec<_> = group.translation.split(|&c| c == 9).collect();
            let matching = after.len() == cells.len();
            for (i, cell) in cells.iter().enumerate() {
                if group.icon(cell.rect) || (matching && same_text(after[i], &cell.original)) {
                    continue;
                }
                areas.push(cell.rect);
            }
        } else {
            areas.extend(group.lines.iter().map(|line| line.rect));
        }
        for r in areas {
            let pad = (height(r) as f32 * 0.18).max(2.0);
            painter.fill(
                image.ring(r),
                r.left as f32 - 3.0,
                r.top as f32 - pad,
                width(r) as f32 + 6.0,
                height(r) as f32 + pad * 2.0,
            );
        }
    }

    let mut styles: Vec<_> = groups.iter().map(|group| group.style(image)).collect();
    let lightest = styles
        .iter()
        .map(|s| s.weight)
        .filter(|&w| w > 0.0)
        .fold(1.0, f32::min);
    let mut table_heights = Vec::new();
    for (group, style) in groups.iter().zip(&mut styles) {
        style.bold = style.weight > 0.22 || (style.weight > 0.0 && style.weight > lightest * 1.4);
        if group.table() {
            table_heights.push(style.height);
        }
    }
    if table_heights.len() >= 2 {
        let height = median(&mut table_heights).unwrap();
        for (group, style) in groups.iter().zip(&mut styles) {
            if group.table() {
                style.height = height;
            }
        }
    }

    for (group, style) in groups.iter().zip(styles).filter(|(g, _)| g.changes()) {
        let mut heights: Vec<_> = group.lines.iter().map(|line| height(line.rect)).collect();
        let h = median(&mut heights).unwrap();
        let first = group.lines[0].rect;
        let pitch = if group.lines.len() > 1 {
            (group.lines.last().unwrap().rect.top - first.top) as f32
                / (group.lines.len() - 1) as f32
        } else {
            h as f32 * 1.5
        };
        if group.table() {
            let cells = group.cells();
            let parts: Vec<_> = group.translation.split(|&c| c == 9).collect();
            if parts.len() == cells.len() {
                for (i, cell) in cells.iter().enumerate() {
                    if group.icon(cell.rect) || same_text(parts[i], &cell.original) {
                        continue;
                    }
                    let mut rect = RECT {
                        top: first.top,
                        bottom: first.bottom,
                        ..cell.rect
                    };
                    let limit = cells
                        .get(i + 1)
                        .map_or(image.w - 2, |next| next.rect.left - h / 2);
                    let bg = image.ring(rect);
                    rect.left = rect.left.max(image.ink(rect, bg).left);
                    let ink = image.ink(rect, bg).ink;
                    painter.paint(
                        vec![Slot {
                            rect,
                            bg,
                            width: width(rect).max(limit - rect.left) as f32,
                        }],
                        parts[i],
                        Style { ink, ..style },
                        pitch,
                    );
                }
                continue;
            }
        }
        let text: Vec<_> = group
            .translation
            .iter()
            .map(|&c| if c == 9 { 32 } else { c })
            .collect();
        let right = group
            .lines
            .iter()
            .map(|line| line.rect.right)
            .max()
            .unwrap_or(0)
            .max(0);
        let slots = group
            .lines
            .iter()
            .map(|line| {
                let mut rect = line.rect;
                rect.left = rect.left.max(image.ink(rect, image.ring(rect)).left);
                let limit = right.max(line.right.min(image.w - 2));
                Slot {
                    rect,
                    bg: image.ring(rect),
                    width: width(rect).max(limit - rect.left) as f32,
                }
            })
            .collect();
        painter.paint(slots, &text, style, pitch);
    }
}

pub(crate) fn render_ocr(
    dc: HDC,
    image: &crate::ocr_job::Image,
    english: bool,
    result: &crate::ocr_job::Recognition,
    rights: &[i32],
    paragraphs: &[(std::ops::Range<usize>, &[u16])],
    reply: &[u16],
) -> Vec<u16> {
    let image = Image {
        pixels: &image.pixels,
        w: image.w,
        h: image.h,
    };
    let words: Vec<_> = result
        .words
        .iter()
        .map(|word| Word {
            rect: word.bounds,
            text: &word.text,
            gap: word.gap,
        })
        .collect();
    let lines: Vec<_> = result
        .lines
        .iter()
        .zip(rights)
        .map(|(line, right)| Line {
            rect: line.bounds,
            words: &words[line.first as usize..line.end as usize],
            right: *right,
        })
        .collect();
    let translations = decode_reply(reply, paragraphs.len());
    let groups: Vec<_> = paragraphs
        .iter()
        .zip(&translations)
        .map(|((range, original), translation)| {
            let lines = &lines[range.clone()];
            let mut heights: Vec<_> = lines
                .iter()
                .flat_map(|line| line.words.iter().map(|word| height(word.rect)))
                .collect();
            Group {
                lines,
                original,
                translation,
                word_height: median(&mut heights).unwrap_or(0),
            }
        })
        .collect();
    if let Some(painter) = Painter::new(dc, english) {
        render(&image, &painter, &groups);
    }
    translations.join(&[13, 10][..])
}

#[cfg(test)]
#[path = "../tests/rust/translation_layout_cases.rs"]
mod tests;
