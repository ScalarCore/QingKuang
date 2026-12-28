#[path = "ppocr/ort.rs"]
mod ort;

use self::ort::Runtime;
use crate::curve::Curve;
use std::{
    env,
    ffi::c_void,
    fs,
    io::Read,
    slice,
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Arc, Condvar, Mutex, OnceLock,
    },
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::Foundation::RECT;

struct Engine {
    runtime: Runtime,
    dict: Vec<Vec<u16>>,
    workers: usize,
}

/// The models sit next to the program. Tests may point to an installed copy.
fn folder() -> Option<std::path::PathBuf> {
    #[cfg(test)]
    if let Some(folder) = env::var_os("QINGKUANG_OCR") {
        return Some(folder.into());
    }
    Some(env::current_exe().ok()?.with_file_name("ocr"))
}

impl Engine {
    fn load() -> Option<Self> {
        let dir = folder()?;
        for name in ["onnxruntime.dll", "det.onnx", "rec.onnx", "dict.txt"] {
            if !dir.join(name).is_file() {
                return None;
            }
        }

        let mut bytes = Vec::new();
        fs::File::open(dir.join("dict.txt"))
            .ok()?
            .take(64 << 20)
            .read_to_end(&mut bytes)
            .ok()?;
        if bytes.len() >= 64 << 20 {
            return None;
        }
        let data = String::from_utf8_lossy(&bytes);
        let mut dict = vec![Vec::new()]; // CTC mode: class 0 is blank.
        let mut lines = data.split_terminator('\n').peekable();
        while let Some(line) = lines.next() {
            let line = line.strip_suffix('\r').unwrap_or(line);
            if !(line.is_empty() && lines.peek().is_none() && !data.ends_with('\n')) {
                dict.push(line.encode_utf16().collect());
            }
        }
        if dict.len() < 2 {
            return None;
        }
        dict.push(vec![b' ' as u16]);
        let workers = (thread::available_parallelism().map_or(1, |n| n.get()) / 2).clamp(1, 8);
        let runtime = Runtime::load(&dir, workers as i32)?;
        Some(Self {
            runtime,
            dict,
            workers,
        })
    }
}

#[derive(Default)]
struct Cache {
    engine: Option<Arc<Engine>>,
    last_used: Option<Instant>,
}

static CACHE: Mutex<Cache> = Mutex::new(Cache {
    engine: None,
    last_used: None,
});
static CHANGED: Condvar = Condvar::new();
const KEEP_WARM: Duration = Duration::from_secs(300);

fn cache_reaper() {
    let mut cache = CACHE.lock().unwrap();
    loop {
        let Some(at) = cache.last_used else {
            cache = CHANGED.wait(cache).unwrap();
            continue;
        };
        let wait = KEEP_WARM.saturating_sub(at.elapsed());
        if wait.is_zero() {
            cache.engine = None;
            cache.last_used = None;
        } else {
            cache = CHANGED.wait_timeout(cache, wait).unwrap().0;
        }
    }
}

fn engine() -> Option<Arc<Engine>> {
    static REAPER: OnceLock<()> = OnceLock::new();
    let mut cache = CACHE.lock().unwrap();
    if cache.engine.is_none() {
        cache.engine = Some(Arc::new(Engine::load()?));
    }
    cache.last_used = Some(Instant::now());
    REAPER.get_or_init(|| {
        let _ = thread::Builder::new()
            .name("OCR cache".into())
            .spawn(cache_reaper);
    });
    CHANGED.notify_one();
    cache.engine.clone()
}

struct Image<'a> {
    pixels: &'a [u32],
    w: usize,
    h: usize,
}

impl Image<'_> {
    fn row(&self, y: usize) -> &[u32] {
        &self.pixels[y * self.w..(y + 1) * self.w]
    }

    fn gray(&self, x: usize, y: usize) -> usize {
        let [b, g, r, _] = self.row(y)[x].to_le_bytes().map(usize::from);
        (77 * r + 150 * g + 29 * b) >> 8
    }

    /// Reads a pixel from a line that follows `curve` and is exact at `middle`.
    fn gray_along(&self, x: i32, y: i32, curve: &Curve, middle: f64) -> usize {
        let y = y + curve.rise(middle, f64::from(x)).round() as i32;
        self.gray(
            x.clamp(0, self.w as i32 - 1) as usize,
            y.clamp(0, self.h as i32 - 1) as usize,
        )
    }

    fn sample(
        &self,
        region: [f64; 4],
        (curve, middle): (&Curve, f64),
        width: usize,
        height: usize,
        stride: usize,
        mean: [f32; 3],
        inv: [f32; 3],
    ) -> Vec<f32> {
        let [sx, sy, sw, sh] = region;
        let axis = |i: usize, start: f64, size: f64, dst: f64, src: usize| {
            let fp = (start + (i as f64 + 0.5) * size / dst - 0.5f64).clamp(0.0, src as f64 - 1.0);
            let left = fp as usize;
            (left, (left + 1).min(src - 1), (fp - left as f64) as f32)
        };
        let xs: Vec<_> = (0..width)
            .map(|x| axis(x, sx, sw, width as f64, self.w))
            .collect();
        let column = |x: usize| sx + (x as f64 + 0.5) * sw / width as f64;
        let rises: Vec<_> = (0..width).map(|x| curve.rise(middle, column(x))).collect();
        let plane = stride * height;
        let mut output = vec![0.0; 3 * plane];
        let (blue, tail) = output.split_at_mut(plane);
        let (green, red) = tail.split_at_mut(plane);
        for y in 0..height {
            let (mut y0, mut y1, mut wy) = axis(y, sy, sh, height as f64, self.h);
            for (x, &(a, b, wx)) in xs.iter().enumerate() {
                if !curve.is_level() {
                    (y0, y1, wy) = axis(y, sy + rises[x], sh, height as f64, self.h);
                }
                let (r0, r1) = (self.row(y0), self.row(y1));
                let [p, q, r, s] = [r0[a], r0[b], r1[a], r1[b]].map(u32::to_le_bytes);
                let idx = y * stride + x;
                for (i, out) in [&mut blue[idx], &mut green[idx], &mut red[idx]]
                    .into_iter()
                    .enumerate()
                {
                    let top = f32::from(p[i]) * (1.0 - wx) + f32::from(q[i]) * wx;
                    let bottom = f32::from(r[i]) * (1.0 - wx) + f32::from(s[i]) * wx;
                    let value = (top * (1.0 - wy) + bottom * wy) / 255.0;
                    *out = (value - mean[i]) * inv[i];
                }
            }
        }
        output
    }

    fn has_ink(&self, rect: RECT) -> bool {
        let rect = intersection(rect, self.bounds());
        let mut histogram = [0usize; 256];
        for y in rect.top..rect.bottom {
            for x in rect.left..rect.right {
                histogram[self.gray(x as usize, y as usize)] += 1;
            }
        }
        let bg = median(&histogram);
        // A stroke through the full height is the border between two cells, not text.
        (rect.left..rect.right)
            .map(|x| {
                let ink = (rect.top..rect.bottom)
                    .filter(|&y| self.gray(x as usize, y as usize).abs_diff(bg) > 60)
                    .count();
                if ink as i32 * 10 >= rect_h(rect) * 9 {
                    0
                } else {
                    ink
                }
            })
            .sum::<usize>()
            >= 3
    }

    fn bounds(&self) -> RECT {
        RECT {
            left: 0,
            top: 0,
            right: self.w as i32,
            bottom: self.h as i32,
        }
    }
}

fn median(histogram: &[usize; 256]) -> usize {
    let midpoint = histogram.iter().sum::<usize>() / 2;
    let mut count = 0;
    histogram
        .iter()
        .position(|n| {
            count += n;
            count > midpoint
        })
        .unwrap_or(0)
}

#[derive(Clone, Copy)]
struct Crop {
    x0: f64,
    y0: f64,
    x1: f64,
    y1: f64,
    tight: RECT,
    /// Path of the line. The vertical edges above are exact at the horizontal middle.
    curve: Curve,
    /// A table border was cut off on the left.
    ruled: bool,
}

impl Crop {
    fn kernel(self) -> Kernel {
        Kernel {
            rect: self.tight,
            curve: self.curve,
        }
    }
}

fn rect_w(rect: RECT) -> i32 {
    rect.right - rect.left
}
fn rect_h(rect: RECT) -> i32 {
    rect.bottom - rect.top
}
fn intersection(a: RECT, b: RECT) -> RECT {
    RECT {
        left: a.left.max(b.left),
        top: a.top.max(b.top),
        right: a.right.min(b.right),
        bottom: a.bottom.min(b.bottom),
    }
}
fn union(a: RECT, b: RECT) -> RECT {
    RECT {
        left: a.left.min(b.left),
        top: a.top.min(b.top),
        right: a.right.max(b.right),
        bottom: a.bottom.max(b.bottom),
    }
}

fn compatible_rows(a: RECT, b: RECT) -> bool {
    let heights = [rect_h(a), rect_h(b)];
    let min = heights[0].min(heights[1]);
    let max = heights[0].max(heights[1]);
    let overlap = a.bottom.min(b.bottom) - a.top.max(b.top);
    overlap * 10 >= min * 6 && max * 10 <= min * 14
}

/// A detected area. Unless it is level, its top and bottom are exact at the horizontal middle.
#[derive(Clone, Copy)]
struct Kernel {
    rect: RECT,
    curve: Curve,
}

fn middle(rect: RECT) -> f64 {
    f64::from(rect.left + rect.right) / 2.0
}

impl Kernel {
    /// The same area with the vertical edges taken at `x`.
    fn at(self, x: f64) -> RECT {
        let rise = self.curve.rise(middle(self.rect), x).round() as i32;
        RECT {
            top: self.rect.top + rise,
            bottom: self.rect.bottom + rise,
            ..self.rect
        }
    }
    fn compatible(self, other: Self) -> bool {
        let x = (middle(self.rect) + middle(other.rect)) / 2.0;
        compatible_rows(self.at(x), other.at(x))
    }
    fn join(self, other: Self) -> Self {
        let (a, b) = (self.rect, other.rect);
        let x = f64::from(a.left.min(b.left) + a.right.max(b.right)) / 2.0;
        Self {
            rect: union(self.at(x), other.at(x)),
            curve: if rect_w(a) >= rect_w(b) {
                self.curve
            } else {
                other.curve
            },
        }
    }
}

/// One connected area of the text map: its first column and the rows used in every column.
struct Component {
    left: usize,
    spans: Vec<(u32, u32)>,
    top: usize,
    bottom: usize,
}

impl Component {
    fn width(&self) -> f64 {
        self.spans.len() as f64
    }
    fn center(&self) -> f64 {
        (self.spans.len() - 1) as f64 / 2.0
    }
    /// Least squares through the middle of every column.
    fn slope(&self) -> f64 {
        let (cx, n) = (self.center(), self.width());
        let y = |&(a, b): &(u32, u32)| f64::from(a + b) / 2.0;
        let cy = self.spans.iter().map(y).sum::<f64>() / n;
        let (mut xy, mut xx) = (0.0, 0.0);
        for (i, span) in self.spans.iter().enumerate() {
            let x = i as f64 - cx;
            xy += x * (y(span) - cy);
            xx += x * x;
        }
        if xx > 0.0 {
            xy / xx
        } else {
            0.0
        }
    }
    /// The middle of every column.
    fn path(&self) -> Vec<(f64, f64)> {
        let y = |&(a, b): &(u32, u32)| f64::from(a + b) / 2.0;
        let columns = self.spans.iter().enumerate();
        columns
            .map(|(i, span)| ((self.left + i) as f64, y(span)))
            .collect()
    }
    fn thickness(&self) -> f64 {
        let mut heights: Vec<_> = self.spans.iter().map(|s| s.1 - s.0 + 1).collect();
        let middle = heights.len() / 2;
        f64::from(*heights.select_nth_unstable(middle).1)
    }
    /// Top and bottom, both inclusive, after straightening along `curve`.
    fn extent(&self, curve: &Curve) -> (f64, f64) {
        let mut extent = (f64::MAX, f64::MIN);
        let mut edges = (Vec::new(), Vec::new());
        for (i, &(top, bottom)) in self.spans.iter().enumerate() {
            let x = (self.left + i) as f64;
            let rise = curve.rise(self.left as f64 + self.center(), x);
            edges.0.push(f64::from(top) - rise);
            edges.1.push(f64::from(bottom) - rise);
            extent.0 = extent.0.min(f64::from(top) - rise);
            extent.1 = extent.1.max(f64::from(bottom) - rise);
        }
        if curve.slope().is_none() {
            // Small errors of the path must not widen the line into its neighbours.
            let tenth = self.spans.len() / 10;
            edges.0.sort_by(f64::total_cmp);
            edges.1.sort_by(f64::total_cmp);
            return (edges.0[tenth], edges.1[edges.1.len() - 1 - tenth]);
        }
        extent
    }
    fn long(&self) -> bool {
        let (top, bottom) = self.extent(&Curve::tilted(self.slope()));
        self.width() >= (bottom - top + 1.0) * 4.0
    }
}

/// The common tilt of the lines. It takes lines that rise by a good part of their own height
/// and agree with each other: letters alone make short level lines look slightly tilted.
fn tilt(components: &[Component]) -> f64 {
    struct Vote {
        slope: f64,
        width: f64,
        clear: bool,
    }
    let mut votes: Vec<_> = components
        .iter()
        .filter(|c| c.long())
        .map(|c| {
            let (slope, width) = (c.slope(), c.width());
            Vote {
                slope,
                width,
                clear: slope.abs() * width >= c.thickness() * 0.35,
            }
        })
        .collect();
    votes.sort_by(|a, b| a.slope.total_cmp(&b.slope));
    let total: f64 = votes.iter().map(|v| v.width).sum();
    let mut sum = 0.0;
    let common = votes.iter().find(|v| {
        sum += v.width;
        sum * 2.0 >= total
    });
    let common = common.map_or(0.0, |v| v.slope);
    // On a page seen from the side, the tilt grows from the first line to the last.
    let near = (common.abs() * 0.7).max(0.01);
    let agree: f64 = votes
        .iter()
        .filter(|v| v.clear && (v.slope - common).abs() <= near)
        .map(|v| v.width)
        .sum();
    if agree * 2.0 >= total && common.abs() < 0.4 {
        common
    } else {
        0.0
    }
}

/// The common path of all lines: level, tilted, or bent if the long lines clearly agree on it.
fn path(components: &[Component]) -> Curve {
    let straight = Curve::tilted(tilt(components));
    let long: Vec<_> = components
        .iter()
        .filter(|c| c.width() >= c.thickness() * 10.0)
        .collect();
    let paths: Vec<_> = long.iter().map(|c| c.path()).collect();
    let mut lines: Vec<_> = paths.iter().map(Vec::as_slice).collect();
    if lines.is_empty() {
        return straight;
    }
    let mut heights: Vec<_> = long.iter().map(|c| c.thickness()).collect();
    let middle = heights.len() / 2;
    let height = *heights.select_nth_unstable_by(middle, f64::total_cmp).1;
    let median = |rest: &[f64]| {
        let mut rest = rest.to_vec();
        let middle = rest.len() / 2;
        *rest.select_nth_unstable_by(middle, f64::total_cmp).1
    };
    let (_, rest) = Curve::fit(&lines, 3);
    let limit = median(&rest) * 2.5 + height * 0.1;
    let mut keep = rest.iter().map(|&rest| rest <= limit);
    lines.retain(|_| keep.next().unwrap());
    let (_, plain) = Curve::fit(&lines, 1);
    let (bent, rest) = Curve::fit(&lines, 3);
    if median(&plain) > height * 0.18 && median(&rest) < median(&plain) * 0.6 {
        bent
    } else {
        straight
    }
}

/// Joins the parts of bent lines, so that one path is fitted to the whole line.
fn join_along(components: &mut Vec<Component>, page: &Curve) {
    // Average middle of the columns at one end, moved along the page to `x`.
    let end = |c: &Component, last: bool, x: f64| {
        let path = c.path();
        let count = (c.thickness() as usize).clamp(1, path.len());
        let part = if last {
            &path[path.len() - count..]
        } else {
            &path[..count]
        };
        part.iter().map(|p| p.1 + page.rise(p.0, x)).sum::<f64>() / count as f64
    };
    loop {
        let pair = (0..components.len()).find_map(|i| {
            (0..components.len()).find_map(|j| {
                let (a, b) = (&components[i], &components[j]);
                let (ha, hb) = (a.thickness(), b.thickness());
                let gap = b.left as f64 - (a.left as f64 + a.width());
                if i == j
                    || b.left <= a.left
                    || gap.abs() > ha.max(hb)
                    || ha.max(hb) > ha.min(hb) * 1.8
                {
                    return None;
                }
                let x = b.left as f64;
                let off = (end(a, true, x) - end(b, false, x)).abs();
                (off <= ha.min(hb) * 0.5).then_some((i, j))
            })
        });
        let Some((i, j)) = pair else { break };
        let b = components.remove(j);
        let a = &mut components[i - usize::from(j < i)];
        let (from, to) = (*a.spans.last().unwrap(), b.spans[0]);
        let gap = b.left.saturating_sub(a.left + a.spans.len());
        for k in 1..=gap {
            let mix = |p: u32, q: u32| {
                let part = k as f64 / (gap + 1) as f64;
                (f64::from(p) * (1.0 - part) + f64::from(q) * part).round() as u32
            };
            a.spans.push((mix(from.0, to.0), mix(from.1, to.1)));
        }
        for (k, span) in b.spans.iter().enumerate() {
            let column = b.left + k - a.left;
            if let Some(own) = a.spans.get_mut(column) {
                *own = (own.0.min(span.0), own.1.max(span.1));
            } else {
                a.spans.push(*span);
            }
        }
        a.top = a.top.min(b.top);
        a.bottom = a.bottom.max(b.bottom);
    }
}

/// The path of one line, which may differ a little from that of the page.
fn own_path(component: &Component, page: &Curve) -> Curve {
    if page.is_level() {
        return *page;
    }
    if let Some(tilt) = page.slope() {
        let own = component.slope();
        return if component.long() && (own - tilt).abs() < 0.08 {
            Curve::tilted(own)
        } else {
            *page
        };
    }
    let thickness = component.thickness();
    if component.width() < thickness * 8.0 {
        return *page;
    }
    let (from, to) = (
        component.left as f64,
        component.left as f64 + component.width(),
    );
    let rest: Vec<_> = component
        .path()
        .into_iter()
        .map(|(x, y)| (x, y - page.rise(from, x)))
        .collect();
    let (extra, _) = Curve::fit(&[&rest], 3);
    let middle = (from + to) / 2.0;
    let largest = extra
        .rise(from, middle)
        .abs()
        .max(extra.rise(middle, to).abs());
    if largest <= thickness * 2.0 {
        page.plus(&extra)
    } else {
        *page
    }
}

fn kernels(prob: &[f32], w: usize, h: usize) -> (Vec<Kernel>, Curve) {
    let mut mask = vec![false; w * h];
    for y in 0..h {
        for x in 0..w {
            let p = y * w + x;
            mask[p] = prob[p] > 0.3
                || (x > 0 && prob[p - 1] > 0.3)
                || (y > 0 && prob[p - w] > 0.3)
                || (x > 0 && y > 0 && prob[p - w - 1] > 0.3);
        }
    }

    let mut stack = Vec::new();
    let mut pixels = Vec::new();
    let mut components = Vec::new();
    for y in 0..h {
        for x in 0..w {
            let p = y * w + x;
            if !std::mem::replace(&mut mask[p], false) {
                continue;
            }
            let (mut left, mut right, mut top, mut bottom) = (x, x, y, y);
            stack.push(p);
            pixels.clear();
            while let Some(p) = stack.pop() {
                let (x, y) = (p % w, p / w);
                pixels.push((x, y as u32));
                left = left.min(x);
                right = right.max(x);
                top = top.min(y);
                bottom = bottom.max(y);
                for y in y.saturating_sub(1)..=(y + 1).min(h - 1) {
                    for x in x.saturating_sub(1)..=(x + 1).min(w - 1) {
                        let p = y * w + x;
                        if std::mem::replace(&mut mask[p], false) {
                            stack.push(p);
                        }
                    }
                }
            }
            if (right - left + 1).min(bottom - top + 1) < 3 || components.len() >= 4000 {
                continue;
            }
            let mut spans = vec![(u32::MAX, 0); right - left + 1];
            for &(x, y) in &pixels {
                let span = &mut spans[x - left];
                *span = (span.0.min(y), span.1.max(y));
            }
            components.push(Component {
                left,
                spans,
                top,
                bottom,
            });
        }
    }

    let page = path(&components);
    if page.slope().is_none() {
        join_along(&mut components, &page);
    }
    let mut boxes: Vec<Kernel> = components
        .iter()
        .filter_map(|c| {
            let curve = own_path(c, &page);
            let (top, bottom) = if curve.is_level() {
                (c.top as f64, c.bottom as f64)
            } else {
                c.extent(&curve)
            };
            let (mut sum, mut count) = (0.0, 0usize);
            // Only the text itself counts. The box around a tilted line is mostly empty.
            for (x, &(from, to)) in (c.left..).zip(&c.spans) {
                for y in from as usize..=(to as usize).min(h - 1) {
                    sum += f64::from(prob[y * w + x]);
                    count += 1;
                }
            }
            (count != 0 && sum / count as f64 >= 0.5).then_some(Kernel {
                rect: RECT {
                    left: c.left as i32,
                    top: top.round() as i32,
                    right: (c.left + c.spans.len()) as i32,
                    bottom: bottom.round() as i32 + 1,
                },
                curve,
            })
        })
        .collect();

    loop {
        let pair = (0..boxes.len()).find_map(|i| {
            ((i + 1)..boxes.len()).find_map(|j| {
                let (a, b) = (boxes[i].rect, boxes[j].rect);
                let gap = a.left.max(b.left) - a.right.min(b.right);
                (gap * 10 <= rect_h(a).max(rect_h(b)) * 8 && boxes[i].compatible(boxes[j]))
                    .then_some((i, j))
            })
        });
        let Some((i, j)) = pair else { break };
        boxes[i] = boxes[i].join(boxes[j]);
        boxes.remove(j);
    }
    (boxes, page)
}

fn detect_at(engine: &Engine, image: &Image<'_>, ratio: f64) -> Option<(Vec<Crop>, Curve)> {
    let resized = |n| ((n as f64 * ratio / 32.0).round() as usize * 32).max(32);
    let (w, h) = (resized(image.w), resized(image.h));
    let mut input = image.sample(
        [0.0, 0.0, image.w as f64, image.h as f64],
        (&Curve::default(), 0.0),
        w,
        h,
        w,
        [0.485, 0.456, 0.406],
        [1.0 / 0.229, 1.0 / 0.224, 1.0 / 0.225],
    );
    let result = engine.runtime.run(
        &engine.runtime.detect,
        &mut input,
        [1, 3, h as i64, w as i64],
    )?;
    if result.shape.len() != 4 || result.shape[2] != h as i64 || result.shape[3] != w as i64 {
        return None;
    }
    let (kernels, page) = kernels(result.data().get(..w * h)?, w, h);
    let (sx, sy) = (image.w as f64 / w as f64, image.h as f64 / h as f64);
    let (max_x, max_y) = (image.w as f64, image.h as f64);
    let mut boxes = Vec::new();
    for Kernel {
        rect: kernel,
        curve,
    } in kernels
    {
        let (bw, bh) = (rect_w(kernel) as f64, rect_h(kernel) as f64);
        let distance = bw * bh * 1.6 / (2.0 * (bw + bh));
        if bw.min(bh) + 2.0 * distance < 5.0 {
            continue;
        }
        let y0 = ((kernel.top as f64 - distance) * sy).max(0.0);
        let y1 = ((kernel.bottom as f64 + distance) * sy).min(max_y);
        let pad = (y1 - y0) * 0.25;
        let x0 = (((kernel.left as f64 - distance) * sx).max(0.0) - pad).max(0.0);
        let x1 = (((kernel.right as f64 + distance) * sx).min(max_x) + pad).min(max_x);
        let grow = distance * 0.45;
        let tight = RECT {
            left: ((kernel.left as f64 - grow) * sx).max(0.0) as i32,
            top: ((kernel.top as f64 - grow) * sy).max(0.0) as i32,
            right: ((kernel.right as f64 + grow) * sx).min(max_x) as i32,
            bottom: ((kernel.bottom as f64 + grow) * sy).min(max_y) as i32,
        };
        if x1 - x0 >= 2.0 && y1 - y0 >= 2.0 {
            boxes.push(Crop {
                x0,
                y0,
                x1,
                y1,
                tight,
                curve: curve.scaled(sx, sy),
                ruled: false,
            });
        }
    }
    loop {
        let pair = (0..boxes.len()).find_map(|i| {
            (0..boxes.len()).find_map(|j| {
                if i == j {
                    return None;
                }
                let (a, b) = (boxes[i].tight, boxes[j].tight);
                let gap = b.left - a.right;
                if gap <= 0 || gap > rect_h(a).max(rect_h(b)) * 4 {
                    return None;
                }
                let x = f64::from(a.right + b.left) / 2.0;
                let (a, b) = (boxes[i].kernel().at(x), boxes[j].kernel().at(x));
                let between = RECT {
                    left: a.right,
                    top: a.top.max(b.top),
                    right: b.left,
                    bottom: a.bottom.min(b.bottom),
                };
                (b.left >= a.left && compatible_rows(a, b) && image.has_ink(between))
                    .then_some((i, j))
            })
        });
        let Some((i, j)) = pair else { break };
        let (a, b) = (boxes[i], boxes[j]);
        let joined = a.kernel().join(b.kernel());
        let rise = |c: Crop| c.curve.rise(middle(c.tight), middle(joined.rect));
        boxes[i] = Crop {
            x0: a.x0.min(b.x0),
            x1: a.x1.max(b.x1),
            y0: (a.y0 + rise(a)).min(b.y0 + rise(b)),
            y1: (a.y1 + rise(a)).max(b.y1 + rise(b)),
            tight: joined.rect,
            curve: joined.curve,
            ruled: false,
        };
        boxes.remove(j);
    }
    for i in 0..boxes.len() {
        extend(image, &mut boxes, i);
    }
    let boxes = boxes.into_iter().flat_map(|c| split_at_rules(image, c));
    Some((boxes.collect(), page.scaled(sx, sy)))
}

/// Is column `x` a line that differs from both of its sides? A shadow differs from one at most.
fn stands_out(gray: impl Fn(i32, i32) -> usize, x: i32, rows: std::ops::Range<i32>) -> bool {
    let reach = (rows.len() as i32 / 8).max(3);
    let count = rows.len();
    [-reach, reach].iter().all(|side| {
        let differs = |&y: &i32| gray(x, y).abs_diff(gray(x + side, y)) > 12;
        rows.clone().filter(differs).count() * 10 >= count * 7
    })
}

/// Cuts an area at the vertical borders of a table, which read like brackets or the letter l.
fn split_at_rules(image: &Image<'_>, crop: Crop) -> Vec<Crop> {
    let (tight, h, center) = (crop.tight, rect_h(crop.tight), middle(crop.tight));
    let gray = |x: i32, y: i32| image.gray_along(x, y, &crop.curve, center);
    let (from, to) = (crop.x0 as i32, crop.x1.ceil() as i32);
    let mut tones = [0; 256];
    for x in from..to {
        // The first two rows alone may hold more strokes than background.
        for y in [
            tight.top,
            tight.bottom - 1,
            crop.y0 as i32,
            crop.y1 as i32 - 1,
        ] {
            tones[gray(x, y)] += 1;
        }
    }
    let background = median(&tones);
    let rule = |x: i32| {
        let rows = tight.top - h / 3..tight.bottom + h / 3;
        rows.clone().all(|y| gray(x, y).abs_diff(background) > 16) && stands_out(gray, x, rows)
    };
    // Wide dark areas are pictures or the end of a button.
    let columns: Vec<bool> = (from..to).map(rule).collect();
    let mut cuts = vec![(from, from)];
    let mut x = 0;
    while x < columns.len() {
        let run = columns[x..].iter().take_while(|&&rule| rule).count();
        if run != 0 && run as i32 * 4 <= h {
            cuts.push((from + x as i32, from + (x + run) as i32));
        }
        x += run.max(1);
    }
    if cuts.len() == 1 {
        return vec![crop];
    }
    cuts.push((to, to));
    cuts.windows(2)
        .filter_map(|pair| {
            let (left, right) = (pair[0].1, pair[1].0);
            let area = RECT {
                left: tight.left.max(left),
                right: tight.right.min(right),
                ..tight
            };
            if rect_w(area) * 4 < h {
                return None;
            }
            let rise = crop.curve.rise(center, middle(area));
            Some(Crop {
                x0: crop.x0.max(f64::from(left)),
                x1: crop.x1.min(f64::from(right)),
                y0: crop.y0 + rise,
                y1: crop.y1 + rise,
                tight: RECT {
                    top: area.top + rise.round() as i32,
                    bottom: area.bottom + rise.round() as i32,
                    ..area
                },
                curve: crop.curve,
                ruled: left != from,
            })
        })
        .collect()
}

/// Widens an area whose edge cuts through or closely follows more ink of the same line.
fn extend(image: &Image<'_>, boxes: &mut [Crop], index: usize) {
    let crop = boxes[index];
    let (tight, h, center) = (crop.tight, rect_h(crop.tight), middle(crop.tight));
    let gray = |x: i32, y: i32| image.gray_along(x, y, &crop.curve, center);
    let mut border = [0; 256];
    for x in tight.left..tight.right {
        border[gray(x, tight.top)] += 1;
        border[gray(x, tight.bottom - 1)] += 1;
    }
    let background = median(&border);
    let ink = |x: i32| {
        let marked = (tight.top..tight.bottom)
            .filter(|&y| gray(x, y).abs_diff(background) > 60)
            .count() as i32;
        if marked * 10 >= h * 9 {
            None
        } else {
            Some(marked > 0)
        }
    };
    let reach = |from: i32, step: i32| {
        let (mut edge, mut blank, mut x) = (from, 0, from);
        while (x - from).abs() < h * 3 / 2 && blank * 4 <= h {
            x += step;
            if x < 0 || x >= image.w as i32 {
                break;
            }
            let taken = boxes.iter().enumerate().any(|(i, other)| {
                let t = other.kernel().at(f64::from(x));
                i != index && (t.left..t.right).contains(&x) && {
                    let own = crop.kernel().at(f64::from(x));
                    t.top < own.bottom && own.top < t.bottom
                }
            });
            if taken {
                break;
            }
            match ink(x) {
                None => break,
                Some(true) => (edge, blank) = (x, 0),
                Some(false) => blank += 1,
            }
        }
        edge
    };
    let (left, right) = (reach(tight.left, -1), reach(tight.right - 1, 1) + 1);
    let target = &mut boxes[index];
    // The edges were exact at the old middle; move them along the line.
    let rise = crop.curve.rise(center, f64::from(left + right) / 2.0);
    target.x0 = (crop.x0 - f64::from(tight.left - left)).max(0.0);
    target.x1 = (crop.x1 + f64::from(right - tight.right)).min(image.w as f64);
    target.y0 += rise;
    target.y1 += rise;
    target.tight = RECT {
        left,
        top: tight.top + rise.round() as i32,
        right,
        bottom: tight.bottom + rise.round() as i32,
    };
}

/// The text areas and the common path of the lines.
fn detect(engine: &Engine, image: &Image<'_>) -> Option<(Vec<Crop>, Curve)> {
    let longest = image.w.max(image.h) as f64;
    let limit = 4000.0 / longest;
    let first = (960.0 / longest).min(3.0).min(limit);
    let (boxes, page) = detect_at(engine, image, first)?;
    let second = if boxes.is_empty() {
        (first * 2.0)
            .max(736.0 / image.w.min(image.h) as f64)
            .min(limit)
    } else {
        let mut heights: Vec<_> = boxes.iter().map(|crop| rect_h(crop.tight)).collect();
        let mid = heights.len() / 2;
        let px = f64::from(*heights.select_nth_unstable(mid).1) * first;
        if px < 16.0 {
            (first * 24.0 / px.max(1.0)).min(limit)
        } else {
            0.0
        }
    };
    if second > first * 1.15 {
        detect_at(engine, image, second)
    } else {
        Some((boxes, page))
    }
}

#[repr(C)]
pub(crate) struct Char {
    pub code: u16,
    pub bounds: RECT,
}

struct Line {
    bounds: RECT,
    curve: Curve,
    chars: Vec<Char>,
    score: f32,
}

#[derive(Clone, Copy)]
struct Run {
    class: usize,
    first: usize,
    last: usize,
    prob: f32,
}

fn ctc(prob: &[f32], classes: usize) -> Vec<Run> {
    let mut runs: Vec<Run> = Vec::new();
    let mut previous = 0;
    for (step, row) in prob.chunks_exact(classes).enumerate() {
        let mut best = 0;
        for i in 1..classes {
            if row[best] < row[i] {
                best = i;
            }
        }
        if best != 0 {
            if best == previous {
                let last = runs.last_mut().unwrap();
                last.last = step;
                if last.prob < row[best] {
                    last.prob = row[best];
                }
            } else {
                runs.push(Run {
                    class: best,
                    first: step,
                    last: step,
                    prob: row[best],
                });
            }
        }
        previous = best;
    }
    runs
}

#[link(name = "msvcrt")]
extern "C" {
    fn iswgraph(value: u16) -> i32;
    fn iswalnum(value: u16) -> i32;
}

#[derive(Clone, Copy, PartialEq)]
enum Column {
    Blank,
    Ink,
    /// A table border: it runs past the line at both ends.
    Rule,
}

fn column_profile(image: &Image<'_>, crop: Crop) -> Vec<Column> {
    let tight = crop.tight;
    let x0 = crop.x0 as usize;
    let x1 = (crop.x1 as usize).max(x0 + 1);
    let y0 = crop.y0 as i32;
    let y1 = (crop.y1 as i32).max(y0 + 1) - 1;
    let center = middle(tight);
    let gray = |x: i32, y: i32| image.gray_along(x, y, &crop.curve, center);
    let mut border = [0; 256];
    for x in x0..x1 {
        border[gray(x as i32, y0)] += 1;
        border[gray(x as i32, y1)] += 1;
    }
    let background = median(&border);
    let reach = rect_h(tight) / 4;
    (0..rect_w(tight).max(1))
        .map(|offset| {
            let x = tight.left + offset;
            let ink = |y| gray(x, y).abs_diff(background) > 24;
            let tones = (tight.top..tight.bottom).map(|y| gray(x, y));
            let range = tones.clone().max().unwrap_or(0) - tones.min().unwrap_or(0);
            let rows = tight.top - reach..tight.bottom + reach;
            if !(tight.top..tight.bottom).any(ink) {
                Column::Blank
            } else if rows.clone().all(ink) && stands_out(gray, x, rows) {
                Column::Rule
            } else if range <= 24 {
                // Evenly dark from top to bottom: a shadow on the paper.
                Column::Blank
            } else {
                Column::Ink
            }
        })
        .collect()
}

fn build_line(image: &Image<'_>, crop: Crop, runs: &[Run], dict: &[Vec<u16>], to_src: f64) -> Line {
    let tight = crop.tight;
    let ink = column_profile(image, crop);
    let widest_gap = |a: f64, b: f64| {
        let start = (a as i32 - tight.left).clamp(0, ink.len() as i32) as usize;
        let end = (b as i32 - tight.left).clamp(0, ink.len() as i32) as usize;
        let (mut best, mut current) = (0, 0);
        for &column in ink.get(start..end).unwrap_or_default() {
            match column {
                Column::Blank => current += 1,
                Column::Ink => current = 0,
                Column::Rule => return i32::MAX,
            }
            best = best.max(current);
        }
        best
    };
    // The model places characters roughly; the picture knows where their strokes end.
    let shrink = |left: i32, right: i32| {
        let column = |x: i32| {
            usize::try_from(x - tight.left)
                .ok()
                .and_then(|i| ink.get(i))
        };
        let blank = |x: i32| column(x) != Some(&Column::Ink);
        let first = (left..right).find(|&x| !blank(x));
        let last = (left..right).rev().find(|&x| !blank(x));
        match (first, last) {
            (Some(a), Some(b)) => (a, b + 1),
            _ => (left, right),
        }
    };
    let center = |run: Run| crop.x0 + (run.first + run.last + 1) as f64 * 0.5 * to_src;
    // The model sometimes sees a space inside a word, mostly after "fi". The real spaces of the
    // line show how wide one is.
    let space = |i: usize| {
        let text = dict.get(runs[i].class).map(Vec::as_slice);
        (i != 0 && i + 1 < runs.len() && matches!(text, Some([32 | 0x3000])))
            .then(|| widest_gap(center(runs[i - 1]), center(runs[i + 1])))
    };
    let mut spaces: Vec<_> = (0..runs.len()).filter_map(space).collect();
    spaces.sort_unstable();
    let usual = spaces.get(spaces.len() / 2).copied().unwrap_or(0);
    let false_space = |i: usize| {
        usual * 5 >= rect_h(tight) && space(i).is_some_and(|gap| gap.saturating_mul(3) <= usual)
    };
    let mut chars: Vec<Char> = Vec::new();
    let mut total = 0.0;
    for (i, run) in runs.iter().enumerate() {
        total += f64::from(run.prob);
        if false_space(i) {
            continue;
        }
        let left = if i == 0 {
            ((run.first as f64 - 0.5) * to_src).max(0.0)
        } else {
            (runs[i - 1].last + 1 + run.first) as f64 * 0.5 * to_src
        };
        let right = if let Some(next) = runs.get(i + 1) {
            (run.last + 1 + next.first) as f64 * 0.5 * to_src
        } else {
            ((run.last as f64 + 1.5) * to_src).min(crop.x1 - crop.x0)
        };
        let text = dict.get(run.class).map(Vec::as_slice).unwrap_or_default();
        if let (Some(previous), Some(&next)) = (chars.last(), text.first()) {
            if i > 0 && previous.code != 32 && next != 32 {
                let prev = previous.code;
                let latin = prev < 0x2e80
                    && next < 0x2e80
                    && unsafe { iswgraph(prev) != 0 && iswgraph(next) != 0 };
                let gap = widest_gap(center(runs[i - 1]), center(*run));
                let height = rect_h(tight);
                let code = if gap / 5 > height / 2 {
                    9
                } else if latin && (gap as f64) > f64::from(height) * 0.4 {
                    32
                } else {
                    0
                };
                if code != 0 {
                    chars.push(Char {
                        code,
                        bounds: unsafe { std::mem::zeroed() },
                    });
                }
            }
        }
        if let ([code], Some(previous)) = (text, chars.last()) {
            let half = |ch: u16| {
                if (0xff01..=0xff5e).contains(&ch) {
                    ch - 0xfee0
                } else {
                    ch
                }
            };
            if previous.code != *code
                && half(previous.code) == half(*code)
                && unsafe { iswalnum(half(*code)) == 0 }
            {
                continue;
            }
        }
        let left = (crop.x0 + left) as i32;
        let (left, right) = shrink(left, (left + 1).max((crop.x0 + right) as i32));
        let bounds = RECT {
            left,
            top: tight.top,
            right,
            bottom: tight.bottom,
        };
        chars.extend(text.iter().map(|&code| Char {
            code: if code == 0x3000 { 32 } else { code },
            bounds,
        }));
    }
    // The first and last letter of every word reach to the end of their strokes.
    let stroke = |x: i32| {
        usize::try_from(x - tight.left)
            .ok()
            .and_then(|i| ink.get(i))
            .is_some_and(|&column| column == Column::Ink)
    };
    let gap = |c: Option<&Char>| c.is_none_or(|c| c.code == 32 || c.code == 9);
    let limit = rect_h(tight);
    for i in 0..chars.len() {
        if gap(chars.get(i)) {
            continue;
        }
        if gap(i.checked_sub(1).and_then(|i| chars.get(i))) {
            let wall = chars[..i].iter().rev().find(|c| !gap(Some(c)));
            let wall = wall.map_or(i32::MIN, |c| c.bounds.right);
            let start = chars[i].bounds.left;
            let mut left = start;
            while start - left < limit && left > wall && stroke(left - 1) {
                left -= 1;
            }
            chars[i].bounds.left = left;
        }
        if gap(chars.get(i + 1)) {
            let wall = chars[i + 1..].iter().find(|c| !gap(Some(c)));
            let wall = wall.map_or(i32::MAX, |c| c.bounds.left);
            let start = chars[i].bounds.right;
            let mut right = start;
            while right - start < limit && right < wall && stroke(right) {
                right += 1;
            }
            chars[i].bounds.right = right;
        }
    }
    // Nothing next to it shows the size of the letter, and a lone zero is far more common.
    if let [only] = &mut chars[..] {
        if only.code == u16::from(b'o') {
            only.code = u16::from(b'0');
        }
    }
    if crop.ruled {
        let bounds = unsafe { std::mem::zeroed() };
        chars.insert(0, Char { code: 9, bounds });
    }
    // Strokes between two ideographs, but no letter for them: one was left out.
    let ideograph = |i: usize| {
        let text = dict.get(runs[i].class).map(Vec::as_slice);
        matches!(text, Some([0x4e00..=0x9fff]))
    };
    let left_out = (1..runs.len()).any(|i| {
        let (a, b) = (center(runs[i - 1]), center(runs[i]));
        let h = rect_h(tight);
        ideograph(i - 1)
            && ideograph(i)
            && b - a > f64::from(h) * 1.6
            && widest_gap(a, b) * 10 < h * 6
    });
    let certainty = if left_out { 0.9 } else { 1.0 };
    Line {
        bounds: tight,
        curve: crop.curve,
        chars,
        score: (total / runs.len() as f64 * certainty) as f32,
    }
}

fn recognize_crop(engine: &Engine, image: &Image<'_>, crop: Crop) -> Result<Option<Line>, ()> {
    const HEIGHT: usize = 48;
    let (w, h) = (crop.x1 - crop.x0, crop.y1 - crop.y0);
    let resized = ((HEIGHT as f64 * w / h).ceil() as usize).max(1);
    let stride = resized.max(320);
    let mut input = image.sample(
        [crop.x0, crop.y0, w, h],
        (&crop.curve, middle(crop.tight)),
        resized,
        HEIGHT,
        stride,
        [0.5; 3],
        [2.0; 3],
    );
    let result = engine
        .runtime
        .run(
            &engine.runtime.recognize,
            &mut input,
            [1, 3, HEIGHT as i64, stride as i64],
        )
        .ok_or(())?;
    let [_, steps, classes] = result.shape.as_slice() else {
        return Err(());
    };
    if *steps <= 0 || *classes <= 1 {
        return Err(());
    }
    let (steps, classes) = (*steps as usize, *classes as usize);
    let probs = result
        .data()
        .get(..steps.checked_mul(classes).ok_or(())?)
        .ok_or(())?;
    let runs = ctc(probs, classes);
    if runs.is_empty() {
        return Ok(None);
    }
    let to_src = (stride as f64 / steps as f64) * (w / resized as f64);
    let line = build_line(image, crop, &runs, &engine.dict, to_src);
    let visible = line
        .chars
        .iter()
        .any(|glyph| glyph.code != 32 && glyph.code != 9);
    Ok((visible && line.score >= 0.5).then_some(line))
}

/// The same line with little space above and below, so that its letters become larger.
fn trimmed(image: &Image<'_>, crop: Crop) -> Option<Crop> {
    let (tight, center) = (crop.tight, middle(crop.tight));
    let gray = |x: i32, y: i32| image.gray_along(x, y, &crop.curve, center);
    let mut tones = [0; 256];
    for x in tight.left..tight.right {
        tones[gray(x, crop.y0 as i32)] += 1;
        tones[gray(x, crop.y1 as i32 - 1)] += 1;
    }
    let background = median(&tones);
    let ink = |&y: &i32| (tight.left..tight.right).any(|x| gray(x, y).abs_diff(background) > 48);
    let top = (tight.top..tight.bottom).find(ink)?;
    let bottom = (tight.top..tight.bottom).rev().find(ink)? + 1;
    let space = f64::from(bottom - top) * 0.16;
    let (y0, y1) = (f64::from(top) - space, f64::from(bottom) + space);
    let next = Crop {
        y0: y0.max(crop.y0),
        y1: y1.min(crop.y1),
        ..crop
    };
    let (old, new) = (crop.y1 - crop.y0, next.y1 - next.y0);
    (new >= 6.0 && new <= old * 0.93).then_some(next)
}

/// Reads a line again, closer, when the first result is not certain.
fn recognize_twice(engine: &Engine, image: &Image<'_>, crop: Crop) -> Result<Option<Line>, ()> {
    const CERTAIN: f32 = 0.95;
    let first = recognize_crop(engine, image, crop)?;
    if first.as_ref().is_some_and(|line| line.score >= CERTAIN) {
        return Ok(first);
    }
    let Some(closer) = trimmed(image, crop) else {
        return Ok(first);
    };
    let second = recognize_crop(engine, image, closer)?;
    let score = |line: &Option<Line>| line.as_ref().map_or(0.0, |line| line.score);
    // The score only covers the letters that were found, not one that was left out.
    let letters = |line: &Option<Line>| {
        line.as_ref().map_or(0, |line| {
            let visible = |c: &&Char| c.code != 32 && c.code != 9;
            line.chars.iter().filter(visible).count()
        })
    };
    Ok(
        if score(&second) > score(&first) && letters(&second) >= letters(&first) {
            second
        } else {
            first
        },
    )
}

/// Part of a line and the empty space in front of it.
struct Piece {
    line: usize,
    crop: Crop,
    gap: i32,
}

/// Cuts a long line between words. The time to read a line grows much faster than its length,
/// and the pieces can be read at the same time.
fn pieces(image: &Image<'_>, line: usize, crop: Crop) -> Vec<Piece> {
    let (tight, h) = (crop.tight, rect_h(crop.tight));
    let whole = |crop| Piece { line, crop, gap: 0 };
    if rect_w(tight) < h * 20 {
        return vec![whole(crop)];
    }
    let columns = column_profile(image, crop);
    // Blank runs wide enough to be a space or to follow a punctuation mark.
    let mut gaps = Vec::new();
    let mut start = None;
    for (x, &column) in columns.iter().enumerate() {
        match (column == Column::Blank, start) {
            (true, None) => start = Some(x as i32),
            (false, Some(from)) => {
                let width = x as i32 - from;
                if width * 100 >= h * 24 {
                    gaps.push((from, width));
                }
                start = None;
            }
            _ => {}
        }
    }
    let mut cuts = vec![(0, 0)];
    loop {
        let from = cuts.last().map_or(0, |&(x, width)| x + width);
        if rect_w(tight) - from < h * 18 {
            break;
        }
        // The widest gap at a good distance, or else the next one after it.
        let near = gaps
            .iter()
            .filter(|gap| (h * 9..h * 18).contains(&(gap.0 - from)))
            .max_by_key(|gap| gap.1);
        let next = near.or_else(|| gaps.iter().find(|gap| gap.0 - from >= h * 18));
        match next {
            Some(&gap) if rect_w(tight) - gap.0 - gap.1 > h => cuts.push(gap),
            _ => break,
        }
    }
    let center = middle(tight);
    cuts.iter()
        .enumerate()
        .map(|(i, &(x, width))| {
            let left = tight.left + x + width;
            let right = cuts
                .get(i + 1)
                .map_or(tight.right, |next| tight.left + next.0);
            let end = cuts.get(i + 1).map_or(0, |next| next.1);
            let area = RECT {
                left,
                right,
                ..tight
            };
            let rise = crop.curve.rise(center, middle(area));
            let (first, last) = (i == 0, i + 1 == cuts.len());
            Piece {
                line,
                gap: width,
                crop: Crop {
                    x0: if first {
                        crop.x0
                    } else {
                        f64::from(left) - f64::from(width) / 2.0
                    },
                    x1: if last {
                        crop.x1
                    } else {
                        f64::from(right) + f64::from(end) / 2.0
                    },
                    y0: crop.y0 + rise,
                    y1: crop.y1 + rise,
                    tight: RECT {
                        top: tight.top + rise.round() as i32,
                        bottom: tight.bottom + rise.round() as i32,
                        ..area
                    },
                    curve: crop.curve,
                    ruled: crop.ruled && first,
                },
            }
        })
        .collect()
}

/// Puts the pieces of one line together again.
fn join_pieces(crop: Crop, parts: Vec<(i32, Line)>) -> Option<Line> {
    let mut chars: Vec<Char> = Vec::new();
    let (mut total, mut count) = (0.0, 0);
    let last = parts.len().saturating_sub(1);
    for (i, (gap, mut part)) in parts.into_iter().enumerate() {
        // The cuts follow the ink, which places the letters next to them exactly.
        let visible = |c: &&mut Char| c.code != 32 && c.code != 9;
        if i != 0 {
            if let Some(c) = part.chars.iter_mut().find(visible) {
                c.bounds.left = part.bounds.left;
                c.bounds.right = c.bounds.right.max(c.bounds.left + 1);
            }
        }
        if i != last {
            if let Some(c) = part.chars.iter_mut().rev().find(visible) {
                c.bounds.right = part.bounds.right;
                c.bounds.left = c.bounds.left.min(c.bounds.right - 1);
            }
        }
        let latin = |c: &Char| c.code < 0x2e80 && unsafe { iswgraph(c.code) != 0 };
        let wide = gap / 5 > rect_h(crop.tight) / 2;
        let words = chars.last().is_some_and(latin) && part.chars.first().is_some_and(latin);
        if words || (wide && !chars.is_empty()) {
            let bounds = unsafe { std::mem::zeroed() };
            let code = if wide { 9 } else { 32 };
            chars.push(Char { code, bounds });
        }
        total += part.score * part.chars.len() as f32;
        count += part.chars.len();
        chars.extend(part.chars.into_iter().map(|mut c| {
            c.bounds.top = crop.tight.top;
            c.bounds.bottom = crop.tight.bottom;
            c
        }));
    }
    (count != 0).then(|| Line {
        bounds: crop.tight,
        curve: crop.curve,
        chars,
        score: total / count as f32,
    })
}

/// Asks Windows for the fast cores while text is read. The capture window is hidden by then,
/// and a program without windows is otherwise moved to the slow ones.
struct FastCores;
static FAST: AtomicUsize = AtomicUsize::new(0);
impl FastCores {
    fn set(control: u32) {
        use windows_sys::Win32::System::Threading::*;
        let state = PROCESS_POWER_THROTTLING_STATE {
            Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
            ControlMask: control,
            StateMask: 0,
        };
        unsafe {
            SetProcessInformation(
                GetCurrentProcess(),
                ProcessPowerThrottling,
                (&raw const state).cast(),
                size_of::<PROCESS_POWER_THROTTLING_STATE>() as u32,
            );
        }
    }
    fn request() -> Self {
        if FAST.fetch_add(1, Ordering::AcqRel) == 0 {
            Self::set(
                windows_sys::Win32::System::Threading::PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
            );
        }
        Self
    }
}
#[cfg(test)]
pub(crate) fn fast_cores() -> impl Drop {
    FastCores::request()
}
impl Drop for FastCores {
    fn drop(&mut self) {
        // The last one leaves the decision to Windows again.
        if FAST.fetch_sub(1, Ordering::AcqRel) == 1 {
            Self::set(0);
        }
    }
}

fn recognize(
    engine: &Engine,
    image: &Image<'_>,
    canceled: impl Fn() -> bool + Sync,
) -> Option<(Vec<Line>, Curve)> {
    let _fast = FastCores::request();
    let (mut crops, page) = detect(engine, image)?;
    crops.sort_by_key(|crop| (crop.tight.top, crop.tight.left));
    let mut pieces: Vec<_> = crops
        .iter()
        .enumerate()
        .flat_map(|(line, &crop)| pieces(image, line, crop))
        .collect();
    // The longest first, so that no worker is left alone with one at the end.
    pieces.sort_by_key(|piece| std::cmp::Reverse(rect_w(piece.crop.tight)));
    let slots: Vec<OnceLock<Line>> = pieces.iter().map(|_| OnceLock::new()).collect();
    let next = AtomicUsize::new(0);
    let failed = AtomicBool::new(false);
    let work = || loop {
        let i = next.fetch_add(1, Ordering::Relaxed);
        let Some(piece) = pieces.get(i) else { break };
        if failed.load(Ordering::Relaxed) || canceled() {
            break;
        }
        match recognize_twice(engine, image, piece.crop) {
            Ok(Some(line)) => {
                let _ = slots[i].set(line);
            }
            Ok(None) => {}
            Err(()) => {
                failed.store(true, Ordering::Relaxed);
                break;
            }
        }
    };
    thread::scope(|scope| {
        let helpers = engine.workers.min(pieces.len()).saturating_sub(1);
        for _ in 0..helpers {
            if thread::Builder::new().spawn_scoped(scope, &work).is_err() {
                break;
            }
        }
        work();
    });
    if failed.load(Ordering::Relaxed) || canceled() {
        return None;
    }
    CACHE.lock().unwrap().last_used = Some(Instant::now());
    CHANGED.notify_one();
    let mut parts: Vec<Vec<(i32, i32, Line)>> = crops.iter().map(|_| Vec::new()).collect();
    for (piece, slot) in pieces.iter().zip(slots) {
        if let Some(line) = slot.into_inner() {
            parts[piece.line].push((piece.crop.tight.left, piece.gap, line));
        }
    }
    let mut lines: Vec<Line> = crops
        .iter()
        .zip(parts)
        .filter_map(|(&crop, mut parts)| {
            parts.sort_by_key(|part| part.0);
            let parts = parts.into_iter().map(|(_, gap, line)| (gap, line));
            join_pieces(crop, parts.collect())
        })
        .collect();
    // Straighten the page: every edge moves to where it would be on level lines.
    let center = image.w as f64 / 2.0;
    for line in lines.iter_mut().filter(|_| !page.is_level()) {
        let middle_x = middle(line.bounds);
        let shift = |rect: &mut RECT, x: f64| {
            let along = line.curve.rise(middle_x, x);
            let rise = (page.rise(center, x) - along).round() as i32;
            rect.top -= rise;
            rect.bottom -= rise;
        };
        shift(&mut line.bounds, middle_x);
        for glyph in &mut line.chars {
            let x = middle(glyph.bounds);
            shift(&mut glyph.bounds, x);
        }
    }
    Some((lines, page))
}

type Canceled = extern "C" fn(*const c_void) -> bool;
/// Rectangles are level; the last value is the path that was taken out of them.
type Output = extern "C" fn(*mut c_void, RECT, *const Char, usize, f32, Curve) -> bool;

#[no_mangle]
pub(crate) unsafe extern "C" fn qk_ppocr_recognize(
    pixels: *const u32,
    w: i32,
    h: i32,
    cancel: Canceled,
    flag: *const c_void,
    output: Output,
    context: *mut c_void,
) -> i32 {
    if pixels.is_null() || w <= 0 || h <= 0 {
        return 1;
    }
    let (w, h) = (w as usize, h as usize);
    let Some(size) = w
        .checked_mul(h)
        .filter(|&size| size <= isize::MAX as usize / size_of::<u32>())
    else {
        return 1;
    };
    let Some(engine) = engine() else { return 0 };
    let image = Image {
        pixels: unsafe { slice::from_raw_parts(pixels, size) },
        w,
        h,
    };
    // The native caller retains the cancellation atomic and BGRA frame until
    // this call returns. The callback performs a thread-safe atomic load.
    let flag = flag as usize;
    let Some((lines, page)) = recognize(&engine, &image, || cancel(flag as *const c_void)) else {
        return 1;
    };
    for line in lines {
        if !output(
            context,
            line.bounds,
            line.chars.as_ptr(),
            line.chars.len(),
            line.score,
            page,
        ) {
            return 1;
        }
    }
    2
}

/// Drops the cached engine before its model files are removed.
pub(crate) fn release() {
    let mut cache = CACHE.lock().unwrap();
    cache.engine = None;
    cache.last_used = None;
    CHANGED.notify_one();
}

#[cfg(test)]
#[path = "../tests/rust/ppocr_cases.rs"]
mod tests;
