use std::{cmp::Reverse, collections::TryReserveError, ops::Range};

pub(crate) const BLOCK_ROWS: usize = 128;
pub(crate) const MAX_PIXELS: usize = 28 * 1024 * 1024;
const MIN_ENERGY: u16 = 24;
type Allocation<T> = Result<T, TryReserveError>;

#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Feed {
    Added,
    Unchanged,
    Backward,
    Unmatched,
    Limit,
}

#[derive(Default)]
pub struct Stitch {
    width: usize,
    height: usize,
    columns: Range<usize>,
    background: [u32; 2],
    blocks: Vec<Vec<u32>>,
    previous: Vec<Profile>,
}

struct Profile {
    raw: [u8; 64],
    shape: [u8; 64],
    coarse: [u8; 16],
    energy: u16,
}

#[derive(Clone, Copy)]
struct Candidate {
    shift: i32,
    inliers: i32,
    cost: f32,
}

impl Candidate {
    fn compare(&self, other: &Self) -> std::cmp::Ordering {
        (Reverse(self.inliers), self.cost, self.shift)
            .partial_cmp(&(Reverse(other.inliers), other.cost, other.shift))
            .expect("matching costs are finite")
    }
}

fn reserved<T>(capacity: usize) -> Allocation<Vec<T>> {
    let mut buffer = Vec::new();
    buffer.try_reserve_exact(capacity)?;
    Ok(buffer)
}

impl Stitch {
    pub fn width(&self) -> usize {
        self.width
    }
    pub fn height(&self) -> usize {
        self.height
    }

    /// Rows in the same 128-row block are contiguous for the Win32 preview.
    pub fn row(&self, y: usize) -> Option<&[u32]> {
        if y >= self.height {
            return None;
        }
        let start = y % BLOCK_ROWS * self.width;
        Some(&self.blocks[y / BLOCK_ROWS][start..start + self.width])
    }

    #[cfg(windows)]
    pub(crate) fn strips(&self) -> impl Iterator<Item = (&[u32], usize)> {
        self.blocks
            .iter()
            .map(move |block| (block.as_slice(), block.len() / self.width))
    }

    fn check_dimensions(&self, w: usize, h: usize) -> Result<usize, Feed> {
        if w < 16 || h < 32 || (self.width != 0 && (w != self.width || h != self.previous.len())) {
            Err(Feed::Unmatched)
        } else {
            w.checked_mul(h)
                .filter(|&size| size <= MAX_PIXELS)
                .ok_or(Feed::Limit)
        }
    }

    pub fn feed(&mut self, pixels: &[u32], w: usize, h: usize) -> Feed {
        match self.check_dimensions(w, h) {
            Err(result) => result,
            Ok(size) if pixels.len() != size => Feed::Unmatched,
            Ok(_) => self.try_feed(pixels, w, h).unwrap_or(Feed::Limit),
        }
    }

    fn try_feed(&mut self, pixels: &[u32], w: usize, h: usize) -> Allocation<Feed> {
        let rows = |y| &pixels[y * w..(y + 1) * w];
        if self.height == 0 {
            let previous = profiles(rows, h, &sample_columns(w, &(0..w)))?;
            self.prepare_blocks(w, h)?;
            self.width = w;
            self.columns = 0..w;
            self.write(0, pixels, h);
            self.previous = previous;
            return Ok(Feed::Added);
        }

        let first_scroll = self.height == h;
        if first_scroll
            && self
                .blocks
                .iter()
                .zip(pixels.chunks(BLOCK_ROWS * w))
                .all(|(saved, input)| same_pixels(saved, input))
        {
            return Ok(Feed::Unchanged);
        }
        let columns = if first_scroll {
            self.fixed_sides(pixels, w, h)?
        } else {
            self.columns.clone()
        };
        let xs = sample_columns(w, &columns);
        if !first_scroll
            && pixels
                .chunks_exact(w)
                .zip(&self.previous)
                .all(|(row, profile)| {
                    xs.iter()
                        .zip(&profile.raw)
                        .all(|(&x, &saved)| luma(row[x]) == saved)
                })
        {
            return Ok(Feed::Unchanged);
        }
        let next = profiles(rows, h, &xs)?;
        let cropped;
        let previous = if columns != self.columns {
            cropped = profiles(|y| self.row(y).unwrap(), h, &xs)?;
            &cropped
        } else {
            &self.previous
        };

        let mut stationary = reserved(h)?;
        let mut moved = reserved(h)?;
        for (y, (a, b)) in next.iter().zip(previous).enumerate() {
            let shape = difference(&a.shape, &b.shape);
            stationary.push(shape <= 3 && difference(&a.raw, &b.raw) <= 10);
            if a.energy >= MIN_ENERGY && shape > 5 {
                moved.push(y);
            }
        }
        let same = stationary.iter().filter(|&&fixed| fixed).count();
        let fallback = |threshold| {
            if same * 10 >= h * threshold {
                Feed::Unchanged
            } else {
                Feed::Unmatched
            }
        };
        if moved.len() < 4 {
            return Ok(fallback(7));
        }

        let count = moved.len().min(48);
        let anchors: [usize; 48] =
            std::array::from_fn(|i| moved[i.min(count - 1) * (moved.len() - 1) / (count - 1)]);
        let anchors = &anchors[..count];
        let max_shift = (h - (h / 12).max(20)) as i32;
        let shift = match find_shift(&next, previous, anchors, max_shift)? {
            Match::Shift(shift) => shift,
            Match::Missing => return Ok(fallback(8)),
            Match::Ambiguous => return Ok(Feed::Unmatched),
        };
        let Some(seam) = find_seam(&next, previous, &stationary, shift)? else {
            return Ok(Feed::Unmatched);
        };
        if shift < 0 {
            return Ok(Feed::Backward);
        }
        let new_height = self.height + shift as usize;
        if new_height > 65500 || new_height * w > MAX_PIXELS {
            return Ok(Feed::Limit);
        }

        let mut background = self.background;
        if first_scroll {
            if columns.start > 0 {
                background[0] = self.side_color(0..columns.start, h)?;
            }
            if columns.end < w {
                background[1] = self.side_color(columns.end..w, h)?;
            }
        }
        self.prepare_blocks(w, new_height)?;
        self.background = background;
        self.columns = columns;
        self.write(new_height - h + seam, &pixels[seam * w..], new_height);
        self.previous = next;
        Ok(Feed::Added)
    }

    fn prepare_blocks(&mut self, width: usize, end: usize) -> Allocation<()> {
        let missing = end.div_ceil(BLOCK_ROWS).saturating_sub(self.blocks.len());
        if missing == 0 {
            return Ok(());
        }
        self.blocks.try_reserve(missing)?;
        let size = BLOCK_ROWS.min(MAX_PIXELS / width) * width;
        let mut new_blocks = reserved(missing)?;
        for _ in 0..missing {
            new_blocks.push(reserved(size)?);
        }
        self.blocks.extend(new_blocks);
        Ok(())
    }

    fn write(&mut self, first: usize, pixels: &[u32], end: usize) {
        let w = self.width;
        let viewport = self.previous.len();
        let Range {
            start: left,
            end: right,
        } = self.columns;
        if left == 0 && right == w {
            let mut y = first;
            let mut pixels = pixels;
            while y < end {
                let offset = y % BLOCK_ROWS;
                let count = (BLOCK_ROWS - offset).min(end - y);
                let (chunk, rest) = pixels.split_at(count * w);
                let block = &mut self.blocks[y / BLOCK_ROWS];
                let start = offset * w;
                let existing = (block.len() - start).min(chunk.len());
                block[start..start + existing].copy_from_slice(&chunk[..existing]);
                block.extend_from_slice(&chunk[existing..]);
                pixels = rest;
                y += count;
            }
        } else {
            for (y, src) in (first..end).zip(pixels.chunks_exact(w)) {
                let start = y % BLOCK_ROWS * w;
                let block = &mut self.blocks[y / BLOCK_ROWS];
                if start == block.len() {
                    block.extend_from_slice(src);
                }
                let dest = &mut block[start..start + w];
                if y >= viewport {
                    dest[..left].fill(self.background[0]);
                    dest[right..].fill(self.background[1]);
                }
                dest[left..right].copy_from_slice(&src[left..right]);
            }
        }
        self.height = end;
    }

    fn fixed_sides(&self, pixels: &[u32], w: usize, h: usize) -> Allocation<Range<usize>> {
        let min_side = (w / 12).max(32);
        if w < min_side + 48 || h < 96 {
            return Ok(0..w);
        }

        let first = h / 8;
        let span = h - 2 * first;
        let step = (span / 300).max(1);
        let ys = (first..first + span).step_by(step);
        let samples = ys.len();
        let mut changes = reserved(w)?;
        changes.resize(w, 0u32);
        for (y, old) in ys.clone().map(|y| (y, self.row(y).unwrap())) {
            count_changes(&mut changes, old, &pixels[y * w..(y + 1) * w]);
        }

        let motion = (samples as u32 / 40).max(4);
        let search_end = w - (w / 12).min(20);
        let mut active = changes[..search_end]
            .windows(8)
            .enumerate()
            .filter_map(|(x, band)| {
                (band[0] >= motion && band.iter().filter(|&&n| n >= motion).count() >= 3)
                    .then_some(x)
            });
        let Some(start) = active.next() else {
            return Ok(0..w);
        };
        let mut end = active.last().unwrap_or(start) + 1;
        end += changes[end..search_end]
            .iter()
            .take_while(|&&n| n >= motion)
            .count();
        if end - start < 24 {
            return Ok(0..w);
        }

        let fixed = |range: Range<usize>| {
            let needed = (range.len() / 12).max(8);
            range.len() >= min_side
                && range
                    .filter(|&x| {
                        changes[x] <= (samples as u32 / 100).max(1)
                            && ys
                                .clone()
                                .filter(|&y| {
                                    color_differs(
                                        self.row(y).unwrap()[x],
                                        self.row(y - step).unwrap()[x],
                                    )
                                })
                                .take((samples / 55).max(3))
                                .count()
                                >= (samples / 55).max(3)
                    })
                    .take(needed)
                    .count()
                    >= needed
        };
        let divider = |x: &usize| {
            ys.clone()
                .filter(|&y| {
                    let row = self.row(y).unwrap();
                    color_differs(row[*x - 1], row[*x])
                })
                .take((4 * samples).div_ceil(5))
                .count()
                >= (4 * samples).div_ceil(5)
        };

        let radius = (w / 12).min(80);
        let left = if fixed(0..start) {
            ((start.saturating_sub(radius)).max(min_side)..=start)
                .rev()
                .find(divider)
                .unwrap_or(start)
        } else {
            0
        };
        let right = if fixed(end..w) {
            (end..=(end + radius).min(w - min_side))
                .find(divider)
                .unwrap_or(end)
        } else {
            w
        };
        Ok(if right.saturating_sub(left) >= 32 {
            left..right
        } else {
            0..w
        })
    }

    fn side_color(&self, columns: Range<usize>, h: usize) -> Allocation<u32> {
        let step = (columns.len() / 24).max(1);
        let ys = (h / 8..h).step_by((h / 32).max(1));
        let xs = columns.step_by(step);
        let mut colors = reserved(ys.len() * xs.len())?;
        for y in ys {
            let row = self.row(y).unwrap();
            colors.extend(xs.clone().map(|x| row[x] | 0xff000000));
        }
        colors.sort_unstable();
        Ok(colors
            .chunk_by(|a, b| a == b)
            .max_by_key(|pixels| (pixels.len(), Reverse(pixels[0])))
            .map_or(0xffffffff, |pixels| pixels[0]))
    }
}

fn color_differs(a: u32, b: u32) -> bool {
    let [b1, g1, r1, _] = a.to_le_bytes();
    let [b2, g2, r2, _] = b.to_le_bytes();
    (b1.abs_diff(b2) > 10) | (g1.abs_diff(g2) > 10) | (r1.abs_diff(r2) > 10)
}

#[cfg(target_arch = "x86_64")]
fn same_pixels(a: &[u32], b: &[u32]) -> bool {
    use std::arch::x86_64::*;
    let (left, right) = (a.chunks_exact(16), b.chunks_exact(16));
    let tails_match = left.remainder() == right.remainder();
    a.len() == b.len()
        && tails_match
        && left.zip(right).all(|(a, b)| {
            // SAFETY: SSE2 is available on x86-64. Both chunks hold 16 pixels.
            unsafe {
                let mut differences = _mm_setzero_si128();
                for i in [0, 4, 8, 12] {
                    let a = _mm_loadu_si128(a.as_ptr().add(i).cast());
                    let b = _mm_loadu_si128(b.as_ptr().add(i).cast());
                    differences = _mm_or_si128(differences, _mm_xor_si128(a, b));
                }
                _mm_movemask_epi8(_mm_cmpeq_epi8(differences, _mm_setzero_si128())) == 0xffff
            }
        })
}

#[cfg(not(target_arch = "x86_64"))]
fn same_pixels(a: &[u32], b: &[u32]) -> bool {
    a == b
}

fn count_changes(counts: &mut [u32], a: &[u32], b: &[u32]) {
    #[cfg(target_arch = "x86_64")]
    let (counts, a, b) = {
        use std::arch::x86_64::*;
        let length = counts.len().min(a.len()).min(b.len()) / 4 * 4;
        // SAFETY: Every load and store is within a group of four pixels.
        // SSE2 is available on x86-64. Mask the alpha byte before comparing.
        unsafe {
            let threshold = _mm_set1_epi8(10);
            let rgb = _mm_set1_epi32(0x00ffffff);
            let zero = _mm_setzero_si128();
            let ones = _mm_set1_epi32(-1);
            for i in (0..length).step_by(4) {
                let lhs = _mm_loadu_si128(a.as_ptr().add(i).cast());
                let rhs = _mm_loadu_si128(b.as_ptr().add(i).cast());
                let distance = _mm_or_si128(_mm_subs_epu8(lhs, rhs), _mm_subs_epu8(rhs, lhs));
                let excess = _mm_and_si128(_mm_subs_epu8(distance, threshold), rgb);
                let changed = _mm_xor_si128(_mm_cmpeq_epi32(excess, zero), ones);
                let dest = counts.as_mut_ptr().add(i).cast();
                _mm_storeu_si128(dest, _mm_sub_epi32(_mm_loadu_si128(dest), changed));
            }
        }
        (&mut counts[length..], &a[length..], &b[length..])
    };
    for ((count, &left), &right) in counts.iter_mut().zip(a).zip(b) {
        *count += u32::from(color_differs(left, right));
    }
}

fn luma(pixel: u32) -> u8 {
    let [b, g, r, _] = pixel.to_le_bytes().map(u16::from);
    ((r * 77 + g * 150 + b * 29) >> 8) as u8
}

fn sample_columns(w: usize, columns: &Range<usize>) -> [usize; 64] {
    let margin = if columns.end == w && w >= 180 {
        (w / 12).min(20)
    } else {
        0
    };
    let width = columns.len().saturating_sub(margin).max(16);
    // The cropped range is at least 32 pixels and its margin at most 20.
    // Like the original, the 16-pixel floor can sample into the scrollbar margin.
    std::array::from_fn(|i| columns.start + (i * width + width / 2) / 64)
}

fn profiles<'a>(
    row: impl Fn(usize) -> &'a [u32],
    h: usize,
    xs: &[usize; 64],
) -> Allocation<Vec<Profile>> {
    let mut output = reserved(h)?;
    for y in 0..h {
        let pixels = row(y);
        let raw: [u8; 64] = xs.map(|x| luma(pixels[x]));
        let energy = raw.windows(2).map(|p| u16::from(p[0].abs_diff(p[1]))).sum();
        let mean = (raw.iter().copied().map(i16::from).sum::<i16>() + 32) / 64;
        let shape = raw.map(|value| ((i16::from(value) - mean).clamp(-127, 127) + 128) as u8);
        let coarse = std::array::from_fn(|i| {
            let sum = shape[4 * i..4 * i + 4]
                .iter()
                .copied()
                .map(i16::from)
                .sum::<i16>();
            ((sum - 512) / 4 + 128) as u8
        });
        output.push(Profile {
            raw,
            shape,
            coarse,
            energy,
        });
    }
    Ok(output)
}

#[cfg(target_arch = "x86_64")]
#[inline]
fn difference<const N: usize>(a: &[u8; N], b: &[u8; N]) -> u16 {
    use std::arch::x86_64::*;
    assert!(N == 16 || N == 64);
    // SAFETY: x86-64 guarantees SSE2. Each unaligned load is exactly 16 bytes
    // within its input array. The maximum accumulated SAD is 64 * 255.
    unsafe {
        let mut sum = _mm_setzero_si128();
        for i in (0..N).step_by(16) {
            let a = _mm_loadu_si128(a.as_ptr().add(i).cast());
            let b = _mm_loadu_si128(b.as_ptr().add(i).cast());
            sum = _mm_add_epi64(sum, _mm_sad_epu8(a, b));
        }
        _mm_cvtsi128_si32(_mm_add_epi64(sum, _mm_srli_si128(sum, 8))) as u16 / N as u16
    }
}

#[cfg(not(target_arch = "x86_64"))]
fn difference<const N: usize>(a: &[u8; N], b: &[u8; N]) -> u16 {
    a.iter()
        .zip(b)
        .map(|(&a, &b)| u16::from(a.abs_diff(b)))
        .sum::<u16>()
        / N as u16
}

#[derive(Debug, PartialEq, Eq)]
enum Match {
    Shift(i32),
    Missing,
    Ambiguous,
}

fn find_shift(
    next: &[Profile],
    previous: &[Profile],
    anchors: &[usize],
    max_shift: i32,
) -> Allocation<Match> {
    if next.len() >= 384 {
        if let Some(shift) = unique_exact_shift(next, previous, anchors, max_shift) {
            return Ok(Match::Shift(shift));
        }
    }
    find_shift_exhaustive(next, previous, anchors, max_shift)
}

fn find_shift_exhaustive(
    next: &[Profile],
    previous: &[Profile],
    anchors: &[usize],
    max_shift: i32,
) -> Allocation<Match> {
    let h = next.len();
    let separation = (h as i32 / 45).max(4);
    let evaluate = |shift, fine| score(next, previous, anchors, shift, fine);
    let mut coarse = reserved((2 * max_shift) as usize)?;
    coarse.extend(
        (-max_shift..=max_shift)
            .filter(|&s| s != 0)
            .map(|s| evaluate(s, false))
            .filter(|c| c.inliers >= 3),
    );
    coarse.sort_unstable_by(Candidate::compare);

    let mut peaks = [0i32; 8];
    let mut fine = reserved(peaks.len())?;
    let mut peak_count = 0;
    for c in coarse {
        if peaks[..peak_count]
            .iter()
            .any(|p| (c.shift - p).abs() < separation)
        {
            continue;
        }
        peaks[peak_count] = c.shift;
        peak_count += 1;
        let best = ((c.shift - 1).max(-max_shift)..=(c.shift + 1).min(max_shift))
            .filter(|&s| s != 0)
            .map(|s| evaluate(s, true))
            .filter(|c| c.inliers >= 3)
            .min_by(Candidate::compare);
        fine.extend(best);
        if peak_count == peaks.len() {
            break;
        }
    }
    fine.sort_unstable_by(Candidate::compare);
    let Some(best) = fine.first() else {
        return Ok(Match::Missing);
    };
    if let Some(rival) = fine
        .iter()
        .find(|c| (c.shift - best.shift).abs() >= separation)
    {
        if rival.inliers * 10 >= best.inliers * 7 && rival.cost <= best.cost * 1.35 + 2.0 {
            return Ok(Match::Ambiguous);
        }
    }
    Ok(Match::Shift(best.shift))
}

fn unique_exact_shift(
    next: &[Profile],
    old: &[Profile],
    anchors: &[usize],
    max_shift: i32,
) -> Option<i32> {
    let probe = anchors[anchors.len() / 2] as i32;
    let start = (probe - max_shift).max(0) as usize;
    let end = (probe + max_shift + 1).min(old.len() as i32) as usize;
    let offset = old[start..end].iter().enumerate().find_map(|(i, row)| {
        let shift = (start + i) as i32 - probe;
        (shift != 0 && row.raw == next[probe as usize].raw).then_some(shift)
    })?;
    let mut exact = 0usize;
    for &y in anchors {
        if let Some(row) = old.get((y as i32 + offset) as usize) {
            if row.raw != next[y].raw {
                return None;
            }
            exact += 1;
        }
    }
    if exact < 12 {
        return None;
    }

    // Every fine inlier is a coarse inlier: if its 64 shape differences total
    // at most 511, the sum of the 16 coarse differences is at most (511+48)/4.
    // Reject the shortcut if any rival can reach the existing 70% ambiguity
    // threshold. Otherwise the exact shift wins both rankings at zero cost.
    let threshold = (exact * 7).div_ceil(10);
    for shift in -max_shift..=max_shift {
        if shift == 0 || shift == offset {
            continue;
        }
        let mut misses = anchors.len() - threshold + 1;
        for &y in anchors {
            let inlier = old
                .get((y as i32 + shift) as usize)
                .is_some_and(|row| difference(&row.coarse, &next[y].coarse) <= 8);
            misses -= usize::from(!inlier);
            if misses == 0 {
                break;
            }
        }
        if misses != 0 {
            return None;
        }
    }
    Some(offset)
}

fn score(
    next: &[Profile],
    old: &[Profile],
    anchors: &[usize],
    shift: i32,
    fine: bool,
) -> Candidate {
    let mut inliers = 0;
    let mut sum = 0;
    let mut count = 0;
    for &y in anchors {
        let Some(aligned) = old.get((y as i32 + shift) as usize) else {
            continue;
        };
        let current = &next[y];
        let (matched, cost) = if fine {
            let shape = difference(&current.shape, &aligned.shape);
            let raw = difference(&current.raw, &aligned.raw);
            (shape <= 7 && raw <= 16, shape + (raw >> 2))
        } else {
            let shape = difference(&current.coarse, &aligned.coarse);
            (shape <= 8, shape)
        };
        inliers += i32::from(matched);
        sum += cost.min(24);
        count += 1;
    }
    if count < 4 {
        return Candidate {
            shift,
            inliers: 0,
            cost: 1e9,
        };
    }
    Candidate {
        shift,
        inliers,
        cost: f32::from(sum) / count as f32,
    }
}

fn find_seam(
    next: &[Profile],
    old: &[Profile],
    fixed: &[bool],
    shift: i32,
) -> Allocation<Option<usize>> {
    let h = next.len();
    let overlap = h - shift.unsigned_abs() as usize;
    let first = (-shift).max(0) as usize;
    let mut matches = reserved(overlap)?;
    let (mut informative, mut consistent, mut total_shape) = (0, 0, 0);
    for y in first..first + overlap {
        let aligned_y = (y as i32 + shift) as usize;
        let (a, b) = (&next[y], &old[aligned_y]);
        if a.energy < MIN_ENERGY && b.energy < MIN_ENERGY {
            continue;
        }
        let shape = difference(&a.shape, &b.shape);
        let raw = difference(&a.raw, &b.raw);
        if shape > 7 || raw > 16 {
            informative += usize::from(!fixed[y] || !fixed[aligned_y]);
            continue;
        }
        informative += 1;
        consistent += 1;
        if a.energy >= MIN_ENERGY && difference(&a.shape, &old[y].shape) > 5 {
            matches.push((y, raw));
            total_shape += u32::from(shape);
        }
    }
    let count = matches.len();
    let min_span = (overlap / 12).max(10).min(informative / 3);
    if count < if h < 250 { 4 } else { 6 }
        || consistent * 4 < informative
        || matches[count - 1].0 - matches[0].0 < min_span
        || total_shape as usize * 2 > count * 11
    {
        return Ok(None);
    }
    let middle = matches[count / 2];
    let seam = matches[count / 3..2 * count / 3]
        .iter()
        .copied()
        .min_by_key(|&(_, raw)| raw)
        .filter(|&(_, raw)| raw < middle.1)
        .unwrap_or(middle);
    Ok(Some(seam.0))
}

#[path = "stitch/ffi.rs"]
mod ffi;

#[cfg(test)]
#[path = "../tests/rust/stitch_properties.rs"]
mod tests;
