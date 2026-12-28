use crate::{curve::Curve, gdi, scroll_window::Bitmap};
use std::ptr;
use windows_sys::{
    core::w,
    Win32::{
        Foundation::RECT,
        Graphics::{
            Gdi::{GdiFlush, HDC},
            GdiPlus::*,
        },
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
    // Dashes, quotes and middle dots belong to both scripts.
    let shared = |c| matches!(c, 0x2010..=0x2027 | 0xb7);
    let wide = |c| cjk(c) && !shared(c);
    a != 0
        && b != 0
        && !wide(a)
        && !wide(b)
        && !(shared(a) && shared(b))
        && !has(",.;:!?)]}%", b)
        && !has("([{", a)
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
    /// Path of the lines. Everything below works on the straightened picture.
    path: Curve,
}
#[derive(Clone, Copy)]
struct Style {
    ink: Rgb,
    height: i32,
    top: i32,
    weight: f32,
}

impl Image<'_> {
    fn exact_rise(&self, x: i32) -> f64 {
        self.path.rise(f64::from(self.w) / 2.0, f64::from(x))
    }

    fn rise(&self, x: i32) -> i32 {
        self.exact_rise(x).round() as i32
    }

    fn pixel(&self, x: i32, y: i32) -> Rgb {
        let y = (y + self.rise(x)).clamp(0, self.h - 1);
        let [b, g, r, _] = self.pixels[y as usize * self.w as usize + x as usize].to_le_bytes();
        [r, g, b]
    }

    /// The colour around a rectangle, and whether nearly all of its surroundings share it.
    fn ring(&self, r: RECT) -> (Rgb, bool) {
        let mut pixels = Vec::new();
        let mut take = |x, y| {
            if x >= 0 && y >= 0 && x < self.w && y < self.h {
                pixels.push(self.pixel(x, y));
            }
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
        let color = std::array::from_fn(|i| {
            median(&mut pixels.iter().map(|p| p[i]).collect::<Vec<_>>()).unwrap_or(255)
        });
        let same = pixels.iter().filter(|p| near(**p, color, 6)).count();
        (color, same * 10 >= pixels.len() * 6)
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
            height: (f64::from(height(r)) * 0.8) as i32,
            top: r.top + height(r) / 10,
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
        let (mut sums, mut core, mut count) = ([0u64; 3], 0, 0);
        let (mut top, mut bottom) = (i32::MAX, i32::MIN);
        let mut runs = Vec::new();
        for y in y0..y1 {
            let before = count;
            let mut run = 0.0;
            for x in x0..x1 {
                let pixel = self.pixel(x, y);
                let diff = (luma(pixel) - back).abs();
                if diff >= threshold {
                    count += 1;
                }
                // Blurred edges would wash the colour out.
                if diff * 10 >= contrast * 8 {
                    for (sum, c) in sums.iter_mut().zip(pixel) {
                        *sum += u64::from(c);
                    }
                    core += 1;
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
            style.ink = sums.map(|sum| (sum / core.max(1)) as u8);
            style.height = bottom - top;
            style.top = top;
            style.weight = float_median(&mut runs).unwrap_or(0.0) / style.height.max(1) as f32;
        }
        style
    }

    /// How far the plain background goes from `r` in one direction, and whether a straight
    /// edge such as a border stopped it there.
    fn free(&self, r: RECT, bg: Rgb, step: i32) -> (i32, bool) {
        let mut x = if step > 0 { r.right } else { r.left - 1 };
        let mut distance = 0;
        let rows = || (r.top..r.bottom).filter(|&y| y >= 0 && y < self.h);
        while x >= 0 && x < self.w {
            let other = rows().filter(|&y| !near(self.pixel(x, y), bg, 14)).count();
            if other != 0 {
                return (distance, other * 10 >= rows().count() * 8);
            }
            distance += 1;
            x += step;
        }
        (distance, false)
    }

    /// The height of the plain background below `r`.
    fn below(&self, r: RECT, bg: Rgb) -> i32 {
        (r.bottom..self.h)
            .take_while(|&y| {
                (r.left.max(0)..r.right.min(self.w))
                    .step_by(2)
                    .all(|x| near(self.pixel(x, y), bg, 14))
            })
            .count() as i32
    }
}

fn near(a: Rgb, b: Rgb, limit: u8) -> bool {
    a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= limit)
}

/// Removes the source text. Plain backgrounds get their exact colour, others a smooth blend of
/// what surrounds the text.
struct Eraser<'a> {
    image: &'a Image<'a>,
    /// 1: to be blended. 2: ink that must not colour the blend.
    mask: Vec<u8>,
    areas: Vec<(RECT, Rgb)>,
}

impl<'a> Eraser<'a> {
    fn new(image: &'a Image<'a>) -> Self {
        Self {
            image,
            mask: Vec::new(),
            areas: Vec::new(),
        }
    }

    fn each(&self, r: RECT, mut visit: impl FnMut(usize, i32, i32)) {
        let image = self.image;
        for x in r.left.max(0)..r.right.min(image.w) {
            let rise = image.rise(x);
            for y in (r.top + rise).max(0)..(r.bottom + rise).min(image.h) {
                visit(y as usize * image.w as usize + x as usize, x, y - rise);
            }
        }
    }

    fn add(&mut self, r: RECT, frame: &mut [u32]) {
        let (bg, flat) = self.image.ring(r);
        let grow = |x, y| RECT {
            left: r.left - x,
            top: r.top - y,
            right: r.right + x,
            bottom: r.bottom + y,
        };
        let pad = (height(r) * 18 / 100).max(2);
        if flat {
            self.each(self.stroke_area(r, bg, pad), |i, _, _| frame[i] = argb(bg));
            return;
        }
        let mut mask = std::mem::take(&mut self.mask);
        mask.resize(self.image.pixels.len(), 0);
        self.each(grow(height(r) / 2, height(r) / 2), |i, x, y| {
            if mask[i] == 0 && (luma(self.image.pixel(x, y)) - luma(bg)).abs() > 28 {
                mask[i] = 2;
            }
        });
        self.each(grow(3, pad), |i, _, _| mask[i] = 1);
        self.mask = mask;
        self.areas.push((grow(3, pad), bg));
    }

    /// `r` with each side moved to the end of the letters, so that lines close to them survive.
    fn stroke_area(&self, r: RECT, bg: Rgb, pad: i32) -> RECT {
        let image = self.image;
        let clean_row = |y: i32, l: i32, r: i32| {
            let ink = (l.max(0)..r.min(image.w))
                .filter(|&x| !near(image.pixel(x, y), bg, 5))
                .count() as i32;
            // Either nothing, or a line through the full width.
            ink == 0 || ink * 20 >= (r - l) * 19
        };
        let clean_column = |x: i32, t: i32, b: i32| {
            let ink = (t..b)
                .filter(|&y| x >= 0 && x < image.w && !near(image.pixel(x, y), bg, 5))
                .count() as i32;
            ink == 0 || ink * 20 >= (b - t) * 19
        };
        let mut area = r;
        let slack = height(r) / 3;
        while area.top - r.top < slack && clean_row(area.top, r.left, r.right) {
            area.top += 1;
        }
        while r.bottom - area.bottom < slack && clean_row(area.bottom - 1, r.left, r.right) {
            area.bottom -= 1;
        }
        while r.top - area.top < pad && !clean_row(area.top - 1, r.left, r.right) {
            area.top -= 1;
        }
        while area.bottom - r.bottom < pad && !clean_row(area.bottom, r.left, r.right) {
            area.bottom += 1;
        }
        while r.left - area.left < pad + 2 && !clean_column(area.left - 1, area.top, area.bottom) {
            area.left -= 1;
        }
        while area.right - r.right < pad + 2 && !clean_column(area.right, area.top, area.bottom) {
            area.right += 1;
        }
        area
    }

    fn finish(self, frame: &mut [u32]) {
        // Areas that touch are blended together, so that no seam appears between them.
        let mut areas: Vec<RECT> = Vec::new();
        for (r, _) in &self.areas {
            let rises = (r.left..=r.right).map(|x| self.image.rise(x));
            let (a, b) = (rises.clone().min().unwrap_or(0), rises.max().unwrap_or(0));
            let mut next = RECT {
                left: (r.left - 24).max(0),
                top: (r.top + a.min(b) - 24).max(0),
                right: (r.right + 24).min(self.image.w),
                bottom: (r.bottom + a.max(b) + 24).min(self.image.h),
            };
            while let Some(i) = areas.iter().position(|&o| {
                o.left < next.right
                    && next.left < o.right
                    && o.top < next.bottom
                    && next.top < o.bottom
            }) {
                next = union(next, areas.swap_remove(i));
            }
            if width(next) > 0 && height(next) > 0 {
                areas.push(next);
            }
        }
        for r in areas {
            self.blend(r, frame);
        }
    }

    fn like_background(&self, color: Rgb) -> bool {
        self.areas.iter().any(|&(_, bg)| near(color, bg, 40))
    }

    fn blend(&self, r: RECT, frame: &mut [u32]) {
        let (w, h) = (width(r) as usize, height(r) as usize);
        let index =
            |x: usize, y: usize| (r.top as usize + y) * self.image.w as usize + r.left as usize + x;
        let mut level = Vec::with_capacity(w * h);
        for y in 0..h {
            for x in 0..w {
                let i = index(x, y);
                let [b, g, r, _] = self.image.pixels[i].to_le_bytes().map(f32::from);
                let color = [r, g, b].map(|c| c as u8);
                level.push(if self.mask[i] == 0 && self.like_background(color) {
                    [r, g, b, 1.0]
                } else {
                    [0.0; 4]
                });
            }
        }
        let smooth = fill_holes(level, w, h);
        for y in 0..h {
            for x in 0..w {
                let i = index(x, y);
                if self.mask[i] == 1 {
                    let [r, g, b, _] = smooth[y * w + x];
                    frame[i] = argb([r, g, b].map(|c| c.round().clamp(0.0, 255.0) as u8));
                }
            }
        }
    }
}

/// Fills pixels of weight zero from ever coarser averages. Colours are multiplied by weight.
fn fill_holes(level: Vec<[f32; 4]>, w: usize, h: usize) -> Vec<[f32; 4]> {
    if w <= 1 && h <= 1 {
        return level;
    }
    let (cw, ch) = (w.div_ceil(2), h.div_ceil(2));
    let mut coarse = vec![[0.0f32; 4]; cw * ch];
    for y in 0..h {
        for x in 0..w {
            let target = &mut coarse[y / 2 * cw + x / 2];
            for (t, s) in target.iter_mut().zip(level[y * w + x]) {
                *t += s;
            }
        }
    }
    for pixel in &mut coarse {
        let weight = pixel[3];
        if weight > 1.0 {
            for c in pixel.iter_mut() {
                *c /= weight;
            }
        }
    }
    let coarse = fill_holes(coarse, cw, ch);
    let mut output = level;
    for y in 0..h {
        for x in 0..w {
            let pixel = &mut output[y * w + x];
            if pixel[3] >= 1.0 {
                continue;
            }
            let fx = ((x as f32 - 0.5) / 2.0).clamp(0.0, (cw - 1) as f32);
            let fy = ((y as f32 - 0.5) / 2.0).clamp(0.0, (ch - 1) as f32);
            let (x0, y0) = (fx as usize, fy as usize);
            let (x1, y1) = ((x0 + 1).min(cw - 1), (y0 + 1).min(ch - 1));
            let (wx, wy) = (fx - x0 as f32, fy - y0 as f32);
            let missing = 1.0 - pixel[3];
            for (i, c) in pixel.iter_mut().enumerate() {
                let at = |x: usize, y: usize| coarse[y * cw + x][i];
                let top = at(x0, y0) * (1.0 - wx) + at(x1, y0) * wx;
                let bottom = at(x0, y1) * (1.0 - wx) + at(x1, y1) * wx;
                *c += missing * (top * (1.0 - wy) + bottom * wy);
            }
        }
    }
    output
}

struct Word<'a> {
    rect: RECT,
    text: &'a [u16],
    tabs: u8,
    doubtful: bool,
}
struct Line<'a> {
    words: &'a [Word<'a>],
    right: i32,
    table: u16,
}
struct Group<'a> {
    lines: &'a [Line<'a>],
    original: &'a [u16],
    translation: &'a [u16],
}

fn same_text(a: &[u16], b: &[u16]) -> bool {
    let relevant = |&&c: &&u16| !matches!(c, 9 | 32 | 0x3000);
    a.iter().filter(relevant).eq(b.iter().filter(relevant))
}

/// Size of the font that draws `text` with strokes `ink` pixels high.
fn font_size(text: &[u16], ink: i32) -> Option<f32> {
    let part = if text
        .iter()
        .any(|&c| matches!(c, 0x3400..=0x9fff | 0xac00..=0xd7a3))
    {
        0.92
    } else {
        let tall = |&c: &u16| matches!(c, 48..=57 | 65..=90) || has("bdfhkltij%&()[]{}/|!?@#$", c);
        let deep = |&c: &u16| has("gjpqyQ()[]{}|@$", c);
        if !text
            .iter()
            .any(|&c| matches!(c, 48..=57 | 65..=90 | 97..=122))
        {
            return None;
        }
        let body = if text.iter().any(tall) { 0.72 } else { 0.52 };
        body + if text.iter().any(deep) { 0.2 } else { 0.0 }
    };
    Some(ink as f32 / part)
}

/// One piece of translated text and the place it came from.
struct Piece {
    /// One rectangle for every source line, as wide as its words.
    lines: Vec<RECT>,
    /// Space that wrapped lines may use.
    right: i32,
    text: Vec<u16>,
    letters: usize,
    table: u16,
    /// First row of a table.
    head: bool,
    size: f32,
    ink: Rgb,
    weight: f32,
    bold: bool,
}

fn bounds(words: &[Word<'_>]) -> RECT {
    let mut words = words.iter();
    let first = words.next().map_or(
        RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        },
        |w| w.rect,
    );
    words.fold(first, |r, w| union(r, w.rect))
}

impl Group<'_> {
    fn changes(&self) -> bool {
        !self.translation.is_empty()
            && !same_text(self.original, self.translation)
            // The picture says more than the translation of misread text.
            && !self.lines.iter().flat_map(|l| l.words).all(|w| w.doubtful)
    }

    /// The parts of this group whose text changed.
    fn pieces(&self, image: &Image<'_>, head: bool) -> Vec<Piece> {
        let first = &self.lines[0];
        let cells: Vec<_> = if self.lines.len() == 1 {
            first
                .words
                .chunk_by(|_, next| next.tabs == 0)
                .collect::<Vec<_>>()
        } else {
            Vec::new()
        };
        let parts: Vec<_> = self
            .translation
            .split(|&c| c == 9)
            .filter(|part| !trimmed(trim_left(part)).is_empty())
            .collect();
        if cells.len() > 1 && cells.len() == parts.len() {
            return cells
                .iter()
                .zip(parts)
                .filter(|(cell, part)| {
                    let original: Vec<_> = cell.iter().flat_map(|w| w.text).copied().collect();
                    !same_text(&original, part) && !cell.iter().all(|w| w.doubtful)
                })
                .map(|(cell, part)| {
                    let text = trimmed(trim_left(part)).to_vec();
                    let r = bounds(cell);
                    Piece {
                        head,
                        ..Piece::new(image, &[cell], r.right, text, first.table)
                    }
                })
                .collect();
        }
        let mut text: Vec<_> = self
            .translation
            .iter()
            .map(|&c| if c == 9 { 32 } else { c })
            .collect();
        let mut words: Vec<_> = self.lines.iter().map(|line| line.words).collect();
        // A bullet or a number stays as it is in the picture.
        if let [mark, rest @ ..] = words[0] {
            if !rest.is_empty()
                && crate::ocr_text::is_marker(mark.text)
                && trim_left(&text).starts_with(mark.text)
            {
                words[0] = rest;
                text = trim_left(&trim_left(&text)[mark.text.len()..]).to_vec();
            }
        }
        let right = self.lines.iter().map(|line| line.right).max().unwrap_or(0);
        vec![Piece {
            head,
            ..Piece::new(image, &words, right, text, first.table)
        }]
    }
}

impl Piece {
    fn new(
        image: &Image<'_>,
        lines: &[&[Word<'_>]],
        right: i32,
        text: Vec<u16>,
        table: u16,
    ) -> Self {
        let (mut sizes, mut weights, mut inks) = (Vec::new(), Vec::new(), Vec::new());
        let mut letters = 0;
        for line in lines {
            // Letters of one line share their height; joining them also evens out CJK text.
            let area = bounds(line);
            let bg = image.ring(area).0;
            for word in line.iter() {
                let ink = image.ink(word.rect, bg);
                letters += word.text.len();
                // A capital read as a small letter would give far too large a font.
                let most = height(area) as f32 * 1.15;
                let size = font_size(word.text, ink.height).map(|size| size.min(most));
                if ink.weight > 0.0 {
                    inks.push(ink.ink);
                    weights.extend(size.map(|size| ink.weight * ink.height as f32 / size));
                }
                sizes.extend(size);
            }
        }
        let lines: Vec<_> = lines.iter().map(|line| bounds(line)).collect();
        let fallback = lines[0];
        inks.sort_by_key(|&ink| luma(ink));
        Self {
            size: float_median(&mut sizes).unwrap_or(height(fallback) as f32 * 0.8),
            ink: if inks.is_empty() {
                image.ink(fallback, image.ring(fallback).0).ink
            } else {
                inks[inks.len() / 2]
            },
            weight: float_median(&mut weights).unwrap_or(0.0),
            right: right.max(lines.iter().map(|r| r.right).max().unwrap_or(0)),
            lines,
            text,
            letters,
            table,
            head: false,
            bold: false,
        }
    }
}

/// Gives text of nearly the same size, weight and colour exactly the same look.
fn unify(pieces: &mut [Piece], photo: bool) {
    let limit = if photo { 2.0 } else { 1.22 };
    let mut order: Vec<_> = (0..pieces.len()).collect();
    order.sort_by(|&a, &b| pieces[a].size.total_cmp(&pieces[b].size));
    let mut start = 0;
    while start < order.len() {
        let smallest = pieces[order[start]].size;
        let end = start + order[start..].partition_point(|&i| pieces[i].size <= smallest * limit);
        let class = &order[start..end];
        let mut sizes: Vec<_> = class
            .iter()
            .flat_map(|&i| std::iter::repeat_n(pieces[i].size, pieces[i].letters.clamp(1, 60)))
            .collect();
        let size = float_median(&mut sizes).unwrap_or(smallest);
        for &i in class {
            pieces[i].size = size;
        }
        start = end;
    }
    // Bold strokes start where the weights make their largest jump.
    let mut weights: Vec<_> = pieces
        .iter()
        .map(|p| p.weight)
        .filter(|&w| w > 0.0)
        .collect();
    weights.sort_by(f32::total_cmp);
    let jump = weights
        .windows(2)
        .filter(|pair| pair[1] > weights[0] * 1.3)
        .max_by(|a, b| (a[1] / a[0]).total_cmp(&(b[1] / b[0])))
        .filter(|pair| pair[1] > pair[0] * 1.1)
        .map_or(f32::MAX, |pair| pair[1]);
    for piece in pieces.iter_mut() {
        piece.bold = !photo && (piece.weight > 0.17 || piece.weight >= jump);
    }
    // The cells of a table agree on their weight, except that its first row may differ.
    let tables = pieces.iter().map(|p| p.table).max().unwrap_or(0);
    for table in 1..=tables {
        let mut sizes: Vec<_> = pieces
            .iter()
            .filter(|p| p.table == table)
            .map(|p| p.size)
            .collect();
        let size = float_median(&mut sizes).unwrap_or(0.0);
        for piece in pieces.iter_mut().filter(|p| p.table == table) {
            piece.size = size;
        }
        for head in [true, false] {
            let cells = |p: &&mut Piece| p.table == table && p.head == head;
            let (mut bold, mut all) = (0, 0);
            for piece in pieces.iter_mut().filter(cells) {
                all += 1;
                bold += usize::from(piece.bold);
            }
            for piece in pieces.iter_mut().filter(cells) {
                piece.bold = bold * 2 > all;
            }
        }
    }
    for i in 0..pieces.len() {
        let same = |p: &Piece| {
            let range = if photo { 70 } else { 34 };
            p.size == pieces[i].size && near(p.ink, pieces[i].ink, range)
        };
        let mut inks: Vec<_> = pieces.iter().filter(|p| same(p)).map(|p| p.ink).collect();
        inks.sort_by_key(|&ink| luma(ink));
        if photo {
            pieces[i].ink = inks[inks.len() / 2];
        }
    }
}

/// Where the text of a piece goes.
struct Frame {
    left: f32,
    /// The first line starts further to the right by this much.
    indent: f32,
    width: f32,
    centered: bool,
    /// Middle of the first line and the distance between lines.
    middle: f32,
    pitch: f32,
    rows: usize,
}

impl Frame {
    fn new(piece: &Piece, image: &Image<'_>) -> Self {
        let lines = &piece.lines;
        let n = lines.len();
        let mid = |r: RECT| (r.top + r.bottom) as f32 / 2.0;
        let (first, last) = (lines[0], lines[n - 1]);
        let left = lines.iter().map(|r| r.left).min().unwrap();
        let right = lines.iter().map(|r| r.right).max().unwrap();
        let spread = |f: fn(&RECT) -> i32| {
            let values = lines.iter().map(f);
            values.clone().max().unwrap() - values.min().unwrap()
        };
        let mut frame = Self {
            left: left as f32,
            indent: 0.0,
            width: (piece.right.min(image.w - 2) - left).max(right - left) as f32,
            centered: false,
            middle: mid(first),
            pitch: piece.size * 1.45,
            rows: n,
        };
        if n > 1 {
            frame.pitch = (mid(last) - mid(first)) / (n - 1) as f32;
            let em = piece.size as i32;
            if spread(|r| r.left) > em && spread(|r| (r.left + r.right) / 2) * 2 < em {
                frame.centered = true;
                frame.width = (right - left) as f32;
            } else if first.left - left > em && lines[1..].iter().all(|r| r.left - left < em) {
                frame.indent = (first.left - left) as f32;
            }
        }
        let (bg, flat) = image.ring(first);
        if n == 1 && flat {
            let ((before, edge_a), (after, edge_b)) =
                (image.free(first, bg, -1), image.free(first, bg, 1));
            let boxed = edge_a && edge_b;
            if boxed && (before - after).abs() <= 4.max((before + after) / 6) && before > 2 {
                // Centered inside a button or a cell.
                let margin = (before.min(after) / 3).max(2);
                frame.centered = true;
                frame.left = (first.left - before + margin) as f32;
                frame.width = (width(first) + before + after - margin * 2) as f32;
            } else {
                let spare = after - (piece.size * 0.4) as i32;
                frame.width = frame.width.max((width(first) + spare) as f32);
                if after <= 2 {
                    frame.width = width(first) as f32;
                }
            }
        }
        if image.ring(last).1 {
            let wide = RECT {
                left,
                right: left + frame.width as i32,
                ..last
            };
            let below = image.below(wide, bg) as f32 - piece.size * 0.5;
            let extra = (below / frame.pitch.max(piece.size * 1.2)).clamp(0.0, 40.0);
            frame.rows += extra as usize;
        }
        frame
    }
    fn width(&self, row: usize) -> f32 {
        self.width - if row == 0 { self.indent } else { 0.0 }
    }
    /// A tight stack when more rows than before must share the space.
    fn pitch(&self, size: f32) -> f32 {
        self.pitch.max(size * 1.18)
    }
}

struct Painter {
    graphics: gdi::Owned<GpGraphics>,
    family: gdi::Owned<GpFontFamily>,
    format: gdi::Owned<GpStringFormat>,
}

impl Painter {
    fn new(dc: HDC, english: bool, path: &Curve, middle: f64) -> Option<Self> {
        // Bent text is drawn level and bent afterwards.
        let tilt = path.slope().unwrap_or(0.0);
        let graphics = gdi::canvas(dc)?;
        unsafe {
            GdipSetSmoothingMode(graphics.ptr(), SmoothingModeAntiAlias);
            GdipSetTextRenderingHint(
                graphics.ptr(),
                if path.is_level() {
                    TextRenderingHintAntiAliasGridFit
                } else {
                    TextRenderingHintAntiAlias
                },
            );
        }
        if tilt != 0.0 {
            let (rise, down) = (tilt as f32, (-tilt * middle) as f32);
            let matrix = gdi::Owned::make(GdipDeleteMatrix, |out| unsafe {
                GdipCreateMatrix2(1.0, rise, 0.0, 1.0, 0.0, down, out)
            })?;
            unsafe {
                GdipSetWorldTransform(graphics.ptr(), matrix.ptr());
            }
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

    fn rows(&self, font: &gdi::Owned<GpFont>, units: &[&[u16]], frame: &Frame) -> Vec<Vec<u16>> {
        let mut rows = Vec::new();
        let mut next = units.iter().peekable();
        while next.peek().is_some() {
            let width = frame.width(rows.len());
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

    fn font(&self, piece: &Piece, scale: f32) -> Option<gdi::Owned<GpFont>> {
        gdi::font(&self.family, (piece.size * scale).max(8.0), piece.bold)
    }

    fn fits(&self, piece: &Piece, frame: &Frame, scale: f32) -> bool {
        let Some(font) = self.font(piece, scale) else {
            return true;
        };
        let rows = self.rows(&font, &units(&piece.text), frame);
        let mut allowed = frame.rows;
        // Smaller letters may sit closer together inside the same height.
        if piece.lines.len() > 1 {
            let space = frame.pitch * (allowed - 1) as f32;
            allowed = allowed.max((space / (piece.size * scale * 1.18)) as usize + 1);
        }
        rows.len() <= allowed
            && rows
                .iter()
                .enumerate()
                .all(|(i, row)| self.measure(&font, row) <= frame.width(i) + 1.0)
    }

    /// The largest scale at which the text fits.
    fn scale(&self, piece: &Piece, frame: &Frame) -> f32 {
        let mut scale = 1.0;
        while scale > 0.55 && !self.fits(piece, frame, scale) {
            scale *= 0.95;
        }
        scale
    }

    fn paint(&self, piece: &Piece, frame: &Frame, scale: f32) {
        let (Some(font), Some(brush)) = (self.font(piece, scale), gdi::solid(argb(piece.ink)))
        else {
            return;
        };
        let rows = self.rows(&font, &units(&piece.text), frame);
        let mut pitch = frame.pitch(piece.size * scale);
        if rows.len() > frame.rows && frame.rows > 1 {
            pitch = (frame.pitch * (frame.rows - 1) as f32 / (rows.len() - 1) as f32)
                .max(piece.size * scale * 1.1);
        }
        unsafe {
            let mut cell = 0.0;
            GdipGetFontHeight(font.ptr(), self.graphics.ptr(), &mut cell);
            for (i, row) in rows.iter().enumerate().filter(|(_, row)| !row.is_empty()) {
                let left = if frame.centered {
                    frame.left + (frame.width - self.measure(&font, row)) / 2.0
                } else {
                    frame.left + if i == 0 { frame.indent } else { 0.0 }
                };
                let top = frame.middle + pitch * i as f32 - cell / 2.0;
                let bounds = gdi::rect(left, top.round(), 0.0, 0.0);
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

/// Cells of one table column start at exactly the same place.
fn align_edges(pieces: &[Piece], frames: &mut [Frame]) {
    let lefts: Vec<_> = frames.iter().map(|f| f.left).collect();
    for i in 0..pieces.len() {
        if pieces[i].table == 0 || frames[i].centered {
            continue;
        }
        let mut column: Vec<_> = (0..pieces.len())
            .filter(|&j| {
                pieces[j].table == pieces[i].table
                    && !frames[j].centered
                    && (lefts[j] - lefts[i]).abs() < pieces[i].size * 0.7
            })
            .map(|j| lefts[j])
            .collect();
        if column.len() >= 3 {
            let left = float_median(&mut column).unwrap();
            frames[i].width += frames[i].left - left;
            frames[i].left = left;
        }
    }
}

fn render(image: &Image<'_>, frame: &mut Bitmap, english: bool, groups: &[Group<'_>]) {
    let mut table = 0;
    let mut pieces = Vec::new();
    for group in groups {
        let next = group.lines[0].table;
        let head = next != 0 && next != std::mem::replace(&mut table, next);
        if group.changes() {
            pieces.extend(group.pieces(image, head));
        }
    }
    let mut eraser = Eraser::new(image);
    for r in pieces.iter().flat_map(|p| &p.lines) {
        eraser.add(*r, frame.pixels_mut());
    }
    let photo = !image.path.is_level() || eraser.areas.len() * 2 > pieces.len();
    eraser.finish(frame.pixels_mut());

    unify(&mut pieces, photo);
    let middle = f64::from(image.w) / 2.0;
    let mut layer = Bitmap::default();
    let bent = image.path.slope().is_none();
    if bent {
        if !layer.make(image.w, image.h) {
            return;
        }
        straighten(image, frame.pixels_mut(), layer.pixels_mut());
    }
    let level = if bent {
        layer.pixels_mut().to_vec()
    } else {
        Vec::new()
    };
    let target = if bent { layer.dc } else { frame.dc };
    let Some(painter) = Painter::new(target, english, &image.path, middle) else {
        return;
    };
    let mut frames: Vec<_> = pieces.iter().map(|p| Frame::new(p, image)).collect();
    align_edges(&pieces, &mut frames);
    let scales: Vec<_> = pieces
        .iter()
        .zip(&frames)
        .map(|(piece, frame)| painter.scale(piece, frame))
        .collect();
    for (i, piece) in pieces.iter().enumerate() {
        // Text of one size shrinks together, unless a single piece needs far more.
        let common = pieces
            .iter()
            .zip(&scales)
            .filter(|(other, _)| other.size == piece.size && other.bold == piece.bold)
            .map(|(_, &scale)| scale)
            .filter(|&scale| scale >= 0.8)
            .fold(1.0, f32::min);
        painter.paint(piece, &frames[i], scales[i].min(common));
    }
    if bent {
        drop(painter);
        unsafe {
            GdiFlush();
        }
        bend(image, &level, layer.pixels_mut(), frame.pixels_mut());
    }
}

/// Copies the picture so that its lines are level.
fn straighten(image: &Image<'_>, source: &[u32], target: &mut [u32]) {
    let w = image.w as usize;
    for x in 0..image.w {
        let rise = image.rise(x);
        for y in 0..image.h {
            let from = (y + rise).clamp(0, image.h - 1) as usize;
            target[y as usize * w + x as usize] = source[from * w + x as usize];
        }
    }
}

/// Adds what was drawn between `before` and `after` to `target`, along the bent lines.
fn bend(image: &Image<'_>, before: &[u32], after: &[u32], target: &mut [u32]) {
    let (w, h) = (image.w as usize, image.h);
    let change = |x: usize, y: i32| -> [f32; 3] {
        if y < 0 || y >= h {
            return [0.0; 3];
        }
        let i = y as usize * w + x;
        if (before[i] ^ after[i]) & 0xff_ffff == 0 {
            return [0.0; 3];
        }
        let (a, b) = (before[i].to_le_bytes(), after[i].to_le_bytes());
        std::array::from_fn(|c| f32::from(b[c]) - f32::from(a[c]))
    };
    for x in 0..w {
        let rise = image.exact_rise(x as i32);
        for y in 0..h {
            let from = f64::from(y) - rise;
            let (row, part) = (from.floor() as i32, from.fract().rem_euclid(1.0) as f32);
            let (a, b) = (change(x, row), change(x, row + 1));
            if a == [0.0; 3] && b == [0.0; 3] {
                continue;
            }
            let pixel = &mut target[y as usize * w + x];
            let old = pixel.to_le_bytes();
            let new: [u8; 3] = std::array::from_fn(|c| {
                let add = a[c] * (1.0 - part) + b[c] * part;
                (f32::from(old[c]) + add).round().clamp(0.0, 255.0) as u8
            });
            *pixel = u32::from_le_bytes([new[0], new[1], new[2], 255]);
        }
    }
}

/// Draws the translation over the picture in `frame` and returns it as text.
pub(crate) fn render_ocr(
    frame: &mut Bitmap,
    image: &crate::ocr_job::Image,
    english: bool,
    result: &crate::ocr_job::Recognition,
    rights: &[i32],
    paragraphs: &[(std::ops::Range<usize>, Vec<u16>)],
    reply: &[u16],
) -> Vec<u16> {
    let image = Image {
        pixels: &image.pixels,
        w: image.w,
        h: image.h,
        path: result.path,
    };
    let words: Vec<_> = result
        .words
        .iter()
        .map(|word| Word {
            rect: word.bounds,
            text: &word.text,
            tabs: word.tabs,
            doubtful: word.doubtful,
        })
        .collect();
    let lines: Vec<_> = result
        .lines
        .iter()
        .zip(rights)
        .map(|(line, right)| Line {
            words: &words[line.first as usize..line.end as usize],
            right: *right,
            table: line.table,
        })
        .collect();
    let translations = decode_reply(reply, paragraphs.len());
    let groups: Vec<_> = paragraphs
        .iter()
        .zip(&translations)
        .map(|((range, original), translation)| Group {
            lines: &lines[range.clone()],
            original,
            translation,
        })
        .collect();
    render(&image, frame, english, &groups);
    let texts: Vec<_> = groups.iter().map(copied_text).collect();
    texts.join(&[13, 10][..])
}

/// The translation with the empty cells of its table row put back.
fn copied_text(group: &Group<'_>) -> Vec<u16> {
    let tabs: Vec<_> = group.lines[0].words.iter().map(|w| w.tabs).collect();
    let skips: Vec<_> = std::iter::once(tabs[0])
        .chain(tabs[1..].iter().copied().filter(|&tabs| tabs != 0))
        .collect();
    let parts: Vec<_> = group.translation.split(|&c| c == 9).collect();
    if group.lines[0].table == 0 || parts.len() != skips.len() {
        return group.translation.to_vec();
    }
    let mut output = Vec::new();
    for (part, skip) in parts.into_iter().zip(skips) {
        output.extend(std::iter::repeat_n(9, skip.into()));
        output.extend_from_slice(part);
    }
    output
}

#[cfg(test)]
#[path = "../tests/rust/benchmark.rs"]
mod benchmark;
#[cfg(test)]
#[path = "../tests/rust/translation_layout_cases.rs"]
mod tests;
