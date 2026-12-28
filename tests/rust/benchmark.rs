//! Accuracy, table, speed and text removal scores on pictures with known text.
//! Draw them with tests/benchmark/generate.py, then run, with the models installed:
//!   QINGKUANG_BENCHMARK=<pictures> QINGKUANG_OCR=<ocr folder> cargo test --release
//!   accuracy_speed_and_removal -- --ignored --nocapture
use super::*;
use crate::ocr_job::{self, Recognition};
use std::{collections::BTreeMap, fs, path::Path, sync::atomic::AtomicBool, time::Instant};

fn load(path: &Path) -> ocr_job::Image {
    let name: Vec<_> = path.to_str().unwrap().encode_utf16().chain([0]).collect();
    unsafe {
        let mut bitmap = ptr::null_mut();
        assert_eq!(GdipCreateBitmapFromFile(name.as_ptr(), &mut bitmap), Ok);
        let (mut w, mut h) = (0, 0);
        GdipGetImageWidth(bitmap.cast(), &mut w);
        GdipGetImageHeight(bitmap.cast(), &mut h);
        let mut data: BitmapData = std::mem::zeroed();
        const ARGB: i32 = 0x0026_200a;
        GdipBitmapLockBits(bitmap, ptr::null(), 1, ARGB, &mut data);
        let mut pixels = Vec::with_capacity((w * h) as usize);
        for y in 0..h as isize {
            let row = data.Scan0.cast::<u8>().offset(y * data.Stride as isize);
            pixels.extend_from_slice(std::slice::from_raw_parts(row.cast::<u32>(), w as usize));
        }
        GdipBitmapUnlockBits(bitmap, &mut data);
        GdipDisposeImage(bitmap.cast());
        ocr_job::Image {
            pixels,
            w: w as i32,
            h: h as i32,
        }
    }
}

/// Spaces do not count, and full-width punctuation equals its half-width form.
fn plain(text: &str) -> Vec<char> {
    text.chars()
        .filter(|c| !c.is_whitespace())
        .map(|c| match c {
            '\u{ff01}'..='\u{ff5e}' => char::from_u32(c as u32 - 0xfee0).unwrap(),
            '。' => '.',
            '、' => ',',
            '“' | '”' => '"',
            '‘' | '’' => '\'',
            c => c,
        })
        .collect()
}

fn distance(a: &[char], b: &[char]) -> usize {
    let mut row: Vec<_> = (0..=b.len()).collect();
    for (i, x) in a.iter().enumerate() {
        let mut corner = std::mem::replace(&mut row[0], i + 1);
        for (j, y) in b.iter().enumerate() {
            let best = (corner + usize::from(x != y)).min(row[j].min(row[j + 1]) + 1);
            corner = std::mem::replace(&mut row[j + 1], best);
        }
    }
    row[b.len()]
}

#[derive(Default)]
struct Score {
    letters: usize,
    errors: usize,
    cells: usize,
    good_cells: usize,
    times: Vec<f64>,
}
impl Score {
    fn add(&mut self, truth: &[&str], columns: usize, result: &Recognition, time: f64) {
        let text = String::from_utf16_lossy(&result.assemble(false).0);
        self.times.push(time);
        let expected = plain(&truth.concat());
        self.letters += expected.len();
        self.errors += distance(&expected, &plain(&text)).min(expected.len());
        if columns == 0 {
            return;
        }
        let found: Vec<Vec<_>> = text.lines().map(|l| l.split('\t').collect()).collect();
        for (r, row) in truth.iter().enumerate() {
            for (c, cell) in row.split('\t').enumerate() {
                let got = found.get(r).and_then(|row| row.get(c)).copied();
                self.cells += 1;
                self.good_cells += usize::from(plain(got.unwrap_or_default()) == plain(cell));
            }
        }
    }
    fn accuracy(&self) -> f64 {
        100.0 - self.errors as f64 * 100.0 / self.letters.max(1) as f64
    }
}

/// Share of the letter pixels that end up as the empty background, within a difference that
/// cannot be seen.
fn removal(source: &ocr_job::Image, clean: &ocr_job::Image, result: &Recognition) -> [usize; 2] {
    let words: Vec<_> = result
        .words
        .iter()
        .map(|word| Word {
            rect: word.bounds,
            text: &word.text,
            tabs: word.tabs,
            doubtful: false,
        })
        .collect();
    let image = Image {
        pixels: &source.pixels,
        w: source.w,
        h: source.h,
        path: result.path,
    };
    let mut frame = source.pixels.clone();
    let mut eraser = Eraser::new(&image);
    for line in &result.lines {
        let words = &words[line.first as usize..line.end as usize];
        for part in words.chunk_by(|_, next| next.tabs == 0) {
            eraser.add(bounds(part), &mut frame);
        }
    }
    eraser.finish(&mut frame);
    let differs = |a: u32, b: u32| {
        let pairs = a.to_le_bytes().into_iter().zip(b.to_le_bytes());
        pairs.take(3).any(|(a, b)| a.abs_diff(b) > 10)
    };
    let mut count = [0; 2];
    for ((&before, &after), &empty) in source.pixels.iter().zip(&frame).zip(&clean.pixels) {
        if differs(before, empty) {
            count[0] += 1;
            count[1] += usize::from(!differs(after, empty));
        }
    }
    count
}

fn middle(times: &mut [f64]) -> f64 {
    times.sort_by(f64::total_cmp);
    times.get(times.len() / 2).copied().unwrap_or(0.0)
}

#[test]
#[ignore = "needs the pictures and the OCR models"]
fn accuracy_speed_and_removal() {
    let folder = std::env::var("QINGKUANG_BENCHMARK").expect("QINGKUANG_BENCHMARK");
    let folder = Path::new(&folder);
    let show = std::env::var_os("QINGKUANG_BENCHMARK_SHOW").is_some();
    unsafe {
        let mut token = 0;
        let mut setup: GdiplusStartupInput = std::mem::zeroed();
        setup.GdiplusVersion = 1;
        assert_eq!(GdiplusStartup(&mut token, &setup, ptr::null_mut()), Ok);
    }
    let truth = fs::read_to_string(folder.join("truth.txt")).unwrap();
    let truth = truth.replace('\r', "");
    let cancel = AtomicBool::new(false);
    // Both engines run on the fast cores.
    let _fast = crate::ppocr::fast_cores();
    let mut scores: BTreeMap<&str, ([Score; 2], [usize; 2])> = BTreeMap::new();
    let mut warm = false;
    for part in truth.split("#\t").skip(1) {
        let (head, body) = part.split_once('\n').unwrap();
        let head: Vec<_> = head.split('\t').collect();
        let (name, kind, columns) = (head[0], head[1], head[2].parse().unwrap());
        let body: Vec<_> = body.trim_end_matches('\n').split('\n').collect();
        let source = load(&folder.join(format!("{name}.png")));
        let clean = load(&folder.join(format!("{name}.clean.png")));
        let (scores, removed) = scores.entry(kind).or_default();
        for (engine, score) in scores.iter_mut().enumerate() {
            let read = || {
                if engine == 0 {
                    ocr_job::model(&source, &cancel).unwrap_or_default()
                } else {
                    ocr_job::windows_only(&source, &cancel)
                }
            };
            if !std::mem::replace(&mut warm, true) {
                read();
            }
            let mut times = [0.0; 3];
            let mut result = Recognition::default();
            for time in &mut times {
                let start = Instant::now();
                result = read();
                *time = start.elapsed().as_secs_f64() * 1000.0;
            }
            let before = (score.errors, score.cells - score.good_cells);
            score.add(&body, columns, &result, middle(&mut times));
            if engine == 0 {
                let [ink, gone] = removal(&source, &clean, &result);
                removed[0] += ink;
                removed[1] += gone;
                let wrong = score.errors - before.0;
                if show
                    && (wrong > 0
                        || score.cells - score.good_cells > before.1
                        || gone * 1000 < ink * 995)
                {
                    let text = String::from_utf16_lossy(&result.assemble(false).0);
                    println!(
                        "---- {name}: {wrong} letters, removed {:.2}%",
                        gone as f64 * 100.0 / ink.max(1) as f64
                    );
                    let read = text.lines().collect::<Vec<_>>();
                    for line in body.iter().filter(|line| !read.contains(line)) {
                        println!("  expected {line}");
                    }
                    for line in read.iter().filter(|line| !body.contains(line)) {
                        println!("  read     {line}");
                    }
                }
            }
        }
    }
    println!("| Pictures | Letters | QingKuang | Windows OCR | QingKuang time | Windows time | Text removed |");
    println!("| --- | ---: | ---: | ---: | ---: | ---: | ---: |");
    let mut total = [[0usize; 2]; 3];
    for (kind, ([own, windows], removed)) in &mut scores {
        for (sum, add) in total.iter_mut().zip([
            [own.letters, own.errors],
            [windows.letters, windows.errors],
            *removed,
        ]) {
            sum[0] += add[0];
            sum[1] += add[1];
        }
        println!(
            "| {kind} | {} | {:.2}% | {:.2}% | {:.0} ms | {:.0} ms | {:.2}% |",
            own.letters,
            own.accuracy(),
            windows.accuracy(),
            middle(&mut own.times),
            middle(&mut windows.times),
            removed[1] as f64 * 100.0 / removed[0].max(1) as f64,
        );
        if own.cells != 0 {
            let share = |s: &Score| s.good_cells as f64 * 100.0 / s.cells as f64;
            println!(
                "| {kind}, whole cells | {} | {:.2}% | {:.2}% | | | |",
                own.cells,
                share(own),
                share(windows)
            );
        }
    }
    let share = |[all, wrong]: [usize; 2]| 100.0 - wrong as f64 * 100.0 / all.max(1) as f64;
    println!(
        "| all | {} | {:.2}% | {:.2}% | | | {:.2}% |",
        total[0][0],
        share(total[0]),
        share(total[1]),
        total[2][1] as f64 * 100.0 / total[2][0].max(1) as f64
    );
}
