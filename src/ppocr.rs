#[path = "ppocr/ort.rs"]
mod ort;

use self::ort::Runtime;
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

impl Engine {
    fn load() -> Option<Self> {
        let dir = env::current_exe().ok()?.with_file_name("ocr");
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
        let workers = (thread::available_parallelism().map_or(1, |n| n.get()) / 2).clamp(1, 4);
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

    fn sample(
        &self,
        region: [f64; 4],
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
        let plane = stride * height;
        let mut output = vec![0.0; 3 * plane];
        let (blue, tail) = output.split_at_mut(plane);
        let (green, red) = tail.split_at_mut(plane);
        for y in 0..height {
            let (y0, y1, wy) = axis(y, sy, sh, height as f64, self.h);
            let (r0, r1) = (self.row(y0), self.row(y1));
            for (x, &(a, b, wx)) in xs.iter().enumerate() {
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
        histogram
            .iter()
            .enumerate()
            .filter(|(tone, _)| tone.abs_diff(bg) > 60)
            .map(|(_, count)| count)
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

fn kernels(prob: &[f32], w: usize, h: usize) -> Vec<RECT> {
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
    let mut boxes = Vec::new();
    for y in 0..h {
        for x in 0..w {
            let p = y * w + x;
            if !std::mem::replace(&mut mask[p], false) {
                continue;
            }
            let (mut left, mut right, mut top, mut bottom) = (x, x, y, y);
            stack.push(p);
            while let Some(p) = stack.pop() {
                let (x, y) = (p % w, p / w);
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
            let (bw, bh) = (right - left + 1, bottom - top + 1);
            if bw.min(bh) < 3 {
                continue;
            }
            let mut sum = 0.0;
            for y in top..=bottom {
                for &confidence in &prob[y * w + left..=y * w + right] {
                    sum += f64::from(confidence);
                }
            }
            if sum / ((bw * bh) as f64) < 0.5 {
                continue;
            }
            boxes.push(RECT {
                left: left as i32,
                top: top as i32,
                right: (right + 1) as i32,
                bottom: (bottom + 1) as i32,
            });
            if boxes.len() >= 4000 {
                break;
            }
        }
    }

    loop {
        let pair = (0..boxes.len()).find_map(|i| {
            ((i + 1)..boxes.len()).find_map(|j| {
                let (a, b) = (boxes[i], boxes[j]);
                let gap = a.left.max(b.left) - a.right.min(b.right);
                (compatible_rows(a, b) && gap * 10 <= rect_h(a).max(rect_h(b)) * 8)
                    .then_some((i, j))
            })
        });
        let Some((i, j)) = pair else { break };
        boxes[i] = union(boxes[i], boxes[j]);
        boxes.remove(j);
    }
    boxes
}

fn detect_at(engine: &Engine, image: &Image<'_>, ratio: f64) -> Option<Vec<Crop>> {
    let resized = |n| ((n as f64 * ratio / 32.0).round() as usize * 32).max(32);
    let (w, h) = (resized(image.w), resized(image.h));
    let mut input = image.sample(
        [0.0, 0.0, image.w as f64, image.h as f64],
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
    let kernels = kernels(result.data().get(..w * h)?, w, h);
    let (sx, sy) = (image.w as f64 / w as f64, image.h as f64 / h as f64);
    let (max_x, max_y) = (image.w as f64, image.h as f64);
    let mut boxes = Vec::new();
    for kernel in kernels {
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
                let between = RECT {
                    left: a.right,
                    top: a.top.max(b.top),
                    right: b.left,
                    bottom: a.bottom.min(b.bottom),
                };
                (b.left >= a.left
                    && compatible_rows(a, b)
                    && gap > 0
                    && gap <= rect_h(a).max(rect_h(b)) * 4
                    && image.has_ink(between))
                .then_some((i, j))
            })
        });
        let Some((i, j)) = pair else { break };
        let (a, b) = (boxes[i], boxes[j]);
        boxes[i] = Crop {
            x0: a.x0.min(b.x0),
            x1: a.x1.max(b.x1),
            y0: a.y0.min(b.y0),
            y1: a.y1.max(b.y1),
            tight: union(a.tight, b.tight),
        };
        boxes.remove(j);
    }
    Some(boxes)
}

fn detect(engine: &Engine, image: &Image<'_>) -> Option<Vec<Crop>> {
    let longest = image.w.max(image.h) as f64;
    let limit = 4000.0 / longest;
    let first = (960.0 / longest).min(3.0).min(limit);
    let boxes = detect_at(engine, image, first)?;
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
        Some(boxes)
    }
}

#[repr(C)]
pub(crate) struct Char {
    pub code: u16,
    pub bounds: RECT,
}

struct Line {
    bounds: RECT,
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

fn column_profile(image: &Image<'_>, crop: Crop) -> Vec<bool> {
    let tight = crop.tight;
    let x0 = crop.x0 as usize;
    let x1 = (crop.x1 as usize).max(x0 + 1);
    let y0 = crop.y0 as usize;
    let y1 = (crop.y1 as usize).max(y0 + 1) - 1;
    let mut border = [0; 256];
    for x in x0..x1 {
        border[image.gray(x, y0)] += 1;
        border[image.gray(x, y1)] += 1;
    }
    let background = median(&border);
    (0..rect_w(tight).max(1))
        .map(|offset| {
            let x = ((tight.left + offset) as usize).min(image.w - 1);
            (tight.top..tight.bottom).any(|y| {
                image
                    .gray(x, (y as usize).min(image.h - 1))
                    .abs_diff(background)
                    > 24
            })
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
        for &ink in ink.get(start..end).unwrap_or_default() {
            current = if ink { 0 } else { current + 1 };
            best = best.max(current);
        }
        best
    };
    let center = |run: Run| crop.x0 + (run.first + run.last + 1) as f64 * 0.5 * to_src;
    let mut chars: Vec<Char> = Vec::new();
    let mut total = 0.0;
    for (i, run) in runs.iter().enumerate() {
        total += f64::from(run.prob);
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
                let code = if gap > height * 5 / 2 {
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
        let bounds = RECT {
            left,
            top: tight.top,
            right: (left + 1).max((crop.x0 + right) as i32),
            bottom: tight.bottom,
        };
        chars.extend(text.iter().map(|&code| Char {
            code: if code == 0x3000 { 32 } else { code },
            bounds,
        }));
    }
    Line {
        bounds: tight,
        chars,
        score: (total / runs.len() as f64) as f32,
    }
}

fn recognize_crop(engine: &Engine, image: &Image<'_>, crop: Crop) -> Result<Option<Line>, ()> {
    const HEIGHT: usize = 48;
    let (w, h) = (crop.x1 - crop.x0, crop.y1 - crop.y0);
    let resized = ((HEIGHT as f64 * w / h).ceil() as usize).max(1);
    let stride = resized.max(320);
    let mut input = image.sample(
        [crop.x0, crop.y0, w, h],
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

fn recognize(
    engine: &Engine,
    image: &Image<'_>,
    canceled: impl Fn() -> bool + Sync,
) -> Option<Vec<Line>> {
    let mut crops = detect(engine, image)?;
    crops.sort_by_key(|crop| (crop.tight.top, crop.tight.left));
    let slots: Vec<OnceLock<Line>> = (0..crops.len()).map(|_| OnceLock::new()).collect();
    let next = AtomicUsize::new(0);
    let failed = AtomicBool::new(false);
    let work = || loop {
        let i = next.fetch_add(1, Ordering::Relaxed);
        let Some(&crop) = crops.get(i) else { break };
        if failed.load(Ordering::Relaxed) || canceled() {
            break;
        }
        match recognize_crop(engine, image, crop) {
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
        let helpers = engine.workers.min(crops.len()).saturating_sub(1);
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
    Some(slots.into_iter().filter_map(OnceLock::into_inner).collect())
}

type Canceled = extern "C" fn(*const c_void) -> bool;
type Output = extern "C" fn(*mut c_void, RECT, *const Char, usize, f32) -> bool;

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
    let Some(lines) = recognize(&engine, &image, || cancel(flag as *const c_void)) else {
        return 1;
    };
    for line in lines {
        if !output(
            context,
            line.bounds,
            line.chars.as_ptr(),
            line.chars.len(),
            line.score,
        ) {
            return 1;
        }
    }
    2
}

#[no_mangle]
pub(crate) extern "C" fn qk_ppocr_prewarm() {
    let _ = thread::Builder::new()
        .name("OCR prewarm".into())
        .spawn(engine);
}

#[cfg(test)]
#[path = "../tests/rust/ppocr_cases.rs"]
mod tests;
