use crate::{
    curve::Curve,
    ffi::Wide,
    ocr_text, ocr_window as window,
    ppocr::{self, Char},
    structure, windows_ocr,
};
use std::{
    ffi::c_void,
    ptr, slice,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    thread,
};
use windows_sys::Win32::{
    Foundation::{HINSTANCE, HWND, RECT},
    Graphics::Gdi::GdiFlush,
};

pub(crate) struct Image {
    pub pixels: Vec<u32>,
    pub w: i32,
    pub h: i32,
}
impl Image {
    pub(crate) unsafe fn copy(pixels: *const u32, w: i32, h: i32) -> Option<Self> {
        if pixels.is_null() || w <= 0 || h <= 0 {
            return None;
        }
        let size = (w as usize).checked_mul(h as usize)?.checked_mul(4)?;
        if size > isize::MAX as usize {
            return None;
        }
        let mut copy = Vec::new();
        copy.try_reserve_exact(size / 4).ok()?;
        GdiFlush();
        copy.extend_from_slice(slice::from_raw_parts(pixels, size / 4));
        Some(Self { pixels: copy, w, h })
    }
}

/// Below this score the text of handwriting and blurred photos is mostly wrong.
const DOUBT: f32 = 0.8;

#[derive(Default)]
pub(crate) struct Recognition {
    pub words: Vec<Word>,
    pub lines: Vec<ocr_text::Line>,
    /// Path of the lines in the picture. All rectangles are already level.
    pub path: Curve,
    width: i32,
    state: i32,
    model: bool,
}

#[derive(Clone)]
pub(crate) struct Word {
    pub text: Vec<u16>,
    pub bounds: RECT,
    pub line: i32,
    pub space: bool,
    /// Columns to skip before this word.
    pub tabs: u8,
    /// The model was hardly able to read this line.
    pub doubtful: bool,
}
impl Default for Word {
    fn default() -> Self {
        Self {
            text: Vec::new(),
            bounds: RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            },
            line: 0,
            space: false,
            tabs: 0,
            doubtful: false,
        }
    }
}
/// The place that a word takes up. Full-width punctuation is as wide as a letter, and the blank
/// half of it is not a gap between two columns.
fn with_blank(word: &Word) -> RECT {
    let mut rect = word.bounds;
    if let Some(0x3001 | 0x3002 | 0xff01 | 0xff0c | 0xff1a | 0xff1b | 0xff1f) = word.text.last() {
        rect.right += (rect.bottom - rect.top) / 2;
    }
    rect
}

impl Recognition {
    fn normalize(&mut self) {
        let items: Vec<_> = self
            .words
            .iter()
            .map(|word| structure::Item {
                rect: with_blank(word),
                size: word
                    .text
                    .iter()
                    .map(|&c| {
                        if crate::translation_layout::cjk(c) {
                            2
                        } else {
                            1
                        }
                    })
                    .sum(),
                hard: word.tabs != 0,
                marker: ocr_text::is_marker(&word.text),
            })
            .collect();
        let lines: Vec<_> = self
            .lines
            .iter()
            .map(|line| (line.bounds, line.first as usize..line.end as usize))
            .collect();
        let firsts: Vec<_> = self.lines.iter().map(|line| line.first as usize).collect();
        let mut source = std::mem::take(&mut self.words);
        self.lines.clear();
        for row in structure::arrange(&lines, &items) {
            let first = self.words.len() as i32;
            for (i, place) in row.places.into_iter().enumerate() {
                let mut word = std::mem::take(&mut source[place.index]);
                word.line = self.lines.len() as i32;
                word.space |= i != 0 && firsts.contains(&place.index);
                word.tabs = place.tabs;
                self.words.push(word);
            }
            self.lines.push(ocr_text::Line {
                first,
                end: self.words.len() as i32,
                bounds: self.words[first as usize..]
                    .iter()
                    .map(|word| word.bounds)
                    .reduce(ocr_text::union)
                    .unwrap_or(row.bounds),
                table: row.table,
                marked: row.marked,
            });
        }
    }
    fn model_record(&mut self, bounds: RECT, chars: &[Char], score: f32) {
        let first = self.words.len();
        let line = self.lines.len() as i32;
        let (mut space, mut gap) = (false, false);
        for unit in chars {
            match unit.code {
                32 => {
                    space = true;
                    continue;
                }
                9 => {
                    gap = true;
                    continue;
                }
                _ => {}
            }
            let code = if unit.code == 0xffe5 { 0xa5 } else { unit.code };
            let start = self.words.len() == first;
            let previous = self
                .words
                .last()
                .and_then(|w| w.text.last())
                .copied()
                .unwrap_or(0);
            if start
                || space
                || gap
                || crate::translation_layout::cjk(code)
                || crate::translation_layout::cjk(previous)
            {
                self.words.push(Word {
                    text: Vec::new(),
                    bounds: unit.bounds,
                    line,
                    space,
                    tabs: gap.into(),
                    doubtful: score < DOUBT,
                });
            }
            let word = self.words.last_mut().expect("word allocated before use");
            word.text.push(code);
            word.bounds = ocr_text::union(word.bounds, unit.bounds);
            (space, gap) = (false, false);
        }
        if self.words.len() != first {
            self.lines.push(ocr_text::Line {
                first: first as i32,
                end: self.words.len() as i32,
                bounds,
                table: 0,
                marked: false,
            });
        }
    }
    pub(crate) fn assemble(
        &self,
        exact: bool,
    ) -> (Vec<u16>, Vec<ocr_text::Range>, Vec<i32>, Vec<u8>) {
        let views: Vec<_> = self
            .words
            .iter()
            .map(|word| ocr_text::Word {
                bounds: word.bounds,
                text: Wide::borrowed(&word.text),
                tabs: word.tabs,
                space: word.space,
            })
            .collect();
        let (mut offsets, mut rights, mut breaks) = (
            vec![ocr_text::Range::default(); self.words.len()],
            vec![0; self.lines.len()],
            vec![0; self.lines.len()],
        );
        let text = unsafe {
            ocr_text::assemble(
                &views,
                &self.lines,
                exact,
                &mut offsets,
                &mut rights,
                &mut breaks,
            )
        };
        (text, offsets, rights, breaks)
    }
}

extern "C" fn model_output(
    context: *mut c_void,
    bounds: RECT,
    chars: *const Char,
    count: usize,
    score: f32,
    path: Curve,
) -> bool {
    if count > 0 {
        unsafe {
            let out = &mut *context.cast::<Recognition>();
            out.path = path;
            out.model_record(bounds, slice::from_raw_parts(chars, count), score);
        }
    }
    true
}
extern "C" fn is_canceled(flag: *const c_void) -> bool {
    unsafe { (*flag.cast::<AtomicBool>()).load(Ordering::Relaxed) }
}
extern "C" fn native_word(
    context: *mut c_void,
    start: bool,
    bounds: RECT,
    text: *const u16,
    size: usize,
) -> bool {
    let out = unsafe { &mut *context.cast::<Recognition>() };
    let index = out.words.len() as i32;
    if start {
        out.lines.push(ocr_text::Line {
            first: index,
            end: index,
            bounds,
            table: 0,
            marked: false,
        });
    }
    let line = out.lines.len() as i32 - 1;
    let Some(row) = out.lines.last_mut() else {
        return false;
    };
    row.bounds = ocr_text::union(row.bounds, bounds);
    row.end = index + 1;
    out.words.push(Word {
        text: if size == 0 {
            Vec::new()
        } else {
            unsafe { slice::from_raw_parts(text, size).to_vec() }
        },
        bounds,
        line,
        space: !start,
        tabs: 0,
        doubtful: false,
    });
    true
}

/// The model sometimes reads the traditional form of a character that looks almost the same.
/// Text with only a few of them was written in simplified characters.
fn simplify(words: &mut [Word]) {
    use windows_sys::Win32::Globalization::{LCMapStringEx, LCMAP_SIMPLIFIED_CHINESE};
    let ideograph = |c: &u16| (0x4e00..=0x9fff).contains(c);
    let text: Vec<u16> = words
        .iter()
        .flat_map(|w| w.text.iter().copied())
        .filter(ideograph)
        .collect();
    let mut simple = vec![0u16; text.len()];
    let size = text.len() as i32;
    let written = unsafe {
        LCMapStringEx(
            windows_sys::core::w!("zh-CN"),
            LCMAP_SIMPLIFIED_CHINESE,
            text.as_ptr(),
            size,
            simple.as_mut_ptr(),
            size,
            ptr::null(),
            ptr::null(),
            0,
        )
    };
    if size == 0 || written != size {
        return;
    }
    // Missing from the table of Windows.
    for (&from, to) in text.iter().zip(&mut simple) {
        if from == 0x65bc {
            *to = 0x4e8e; // 於, 于
        }
    }
    // These are also used in simplified text.
    let keep = |c: u16| "乾著徵藉瞭覆噁麼餘".encode_utf16().any(|k| k == c);
    let differs = |(&a, &b): &(&u16, &u16)| a != b && !keep(a);
    let changed = text.iter().zip(&simple).filter(differs).count();
    if changed == 0 || changed * 8 > text.len() {
        return;
    }
    let mut next = simple.into_iter();
    for c in words.iter_mut().flat_map(|w| &mut w.text) {
        if ideograph(c) {
            let simple = next.next().unwrap_or(*c);
            if !keep(*c) {
                *c = simple;
            }
        }
    }
}

pub(crate) fn model(image: &Image, canceled: &AtomicBool) -> Result<Recognition, i32> {
    let mut out = Recognition::default();
    let code = unsafe {
        ppocr::qk_ppocr_recognize(
            image.pixels.as_ptr(),
            image.w,
            image.h,
            is_canceled,
            ptr::from_ref(canceled).cast(),
            model_output,
            ptr::from_mut(&mut out).cast(),
        )
    };
    if code != 2 {
        return Err(code);
    }
    out.model = true;
    out.width = image.w;
    simplify(&mut out.words);
    out.state = if out.words.is_empty() { 2 } else { 3 };
    out.normalize();
    Ok(out)
}
fn recognize(image: &Image, canceled: &AtomicBool) -> Recognition {
    if let Ok(model) = model(image, canceled) {
        return model;
    }
    windows(image, canceled)
}

fn windows(image: &Image, canceled: &AtomicBool) -> Recognition {
    let mut out = Recognition::default();
    if !canceled.load(Ordering::Relaxed) {
        out.state = unsafe {
            windows_ocr::qk_windows_ocr(
                image.pixels.as_ptr(),
                image.w,
                image.h,
                is_canceled,
                ptr::from_ref(canceled).cast(),
                native_word,
                ptr::from_mut(&mut out).cast(),
            )
        };
        if out.state == 3 {
            out.normalize();
        }
    }
    out
}

#[cfg(test)]
pub(crate) fn windows_only(image: &Image, canceled: &AtomicBool) -> Recognition {
    windows(image, canceled)
}

struct Job {
    canceled: AtomicBool,
    done: Mutex<Option<Recognition>>,
}
/// What the text looks like, for the status line of the window.
fn describe(result: &Recognition, text: &[u16], breaks: &[u8]) -> String {
    let tr = crate::settings::tr;
    let mut parts = Vec::new();
    let tables = result.lines.iter().map(|l| l.table).max().unwrap_or(0);
    for table in 1..=tables {
        let rows = result.lines.iter().filter(|l| l.table == table);
        let columns = rows.clone().map(|l| {
            let words = &result.words[l.first as usize..l.end as usize];
            words.iter().map(|w| usize::from(w.tabs)).sum::<usize>() + 1
        });
        parts.push(format!(
            "{} {}×{}",
            tr("表格", "Table"),
            rows.clone().count(),
            columns.max().unwrap_or(0)
        ));
    }
    let paragraphs = result
        .lines
        .iter()
        .zip(breaks)
        .filter(|(line, &start)| line.table == 0 && start != 0)
        .count();
    if paragraphs != 0 && !text.is_empty() {
        parts.push(format!("{} {paragraphs}", tr("段落", "Paragraphs")));
    }
    parts.join(tr("，", ", "))
}

extern "C" fn poll(job: *mut c_void, target: *mut c_void, receive: window::Receive) -> bool {
    let job = unsafe { &*job.cast::<Job>() };
    let Some(result) = job.done.lock().unwrap().take() else {
        return false;
    };
    let (text, range, _, breaks) = result.assemble(false);
    let summary: Vec<_> = describe(&result, &text, &breaks).encode_utf16().collect();
    let middle = result.width as f64 / 2.0;
    let tilted = |r: RECT| {
        let x = f64::from(r.left + r.right) / 2.0;
        let rise = result.path.rise(middle, x).round() as i32;
        RECT {
            top: r.top + rise,
            bottom: r.bottom + rise,
            ..r
        }
    };
    let (exact, exact_range, _, _) = result.assemble(true);
    let words: Vec<_> = result
        .words
        .iter()
        .zip(range)
        .zip(exact_range)
        .map(|((word, a), b)| window::Word {
            box_: tilted(word.bounds),
            line: word.line,
            start: [a.start, b.start],
            end: [a.end, b.end],
        })
        .collect();
    let lines: Vec<_> = result
        .lines
        .iter()
        .map(|line| window::Line {
            first: line.first,
            end: line.end,
            box_: tilted(line.bounds),
        })
        .collect();
    let payload = window::Payload {
        state: result.state,
        model: result.model,
        words: words.as_ptr(),
        word_count: words.len(),
        lines: lines.as_ptr(),
        line_count: lines.len(),
        text: [Wide::borrowed(&text), Wide::borrowed(&exact)],
        summary: Wide::borrowed(&summary),
    };
    receive(target, &payload);
    true
}
extern "C" fn cancel(job: *mut c_void) {
    let job = unsafe { Arc::from_raw(job.cast::<Job>()) };
    job.canceled.store(true, Ordering::Relaxed);
}

#[no_mangle]
pub(crate) unsafe extern "C" fn qk_begin_ocr(
    instance: HINSTANCE,
    owner: HWND,
    pixels: *const u32,
    w: i32,
    h: i32,
    selection: RECT,
) -> bool {
    let Some(image) = Image::copy(pixels, w, h) else {
        return false;
    };
    let job = Arc::new(Job {
        canceled: AtomicBool::new(false),
        done: Mutex::new(None),
    });
    let worker = Arc::clone(&job);
    if thread::Builder::new()
        .name("Screenshot OCR".into())
        .spawn(move || {
            let result = recognize(&image, &worker.canceled);
            *worker.done.lock().unwrap() = Some(result);
        })
        .is_err()
    {
        return false;
    }
    let input = window::Input {
        pixels,
        w,
        h,
        selection,
        job: Arc::into_raw(job) as *mut c_void,
        hooks: window::Hooks { poll, cancel },
    };
    window::qk_open_ocr_window(instance, owner, &input)
}

#[cfg(test)]
#[path = "../tests/rust/ocr_job_cases.rs"]
mod tests;
