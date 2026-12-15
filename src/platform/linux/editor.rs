//! Annotation editor for Linux (`qingkuang --edit`): one window showing the
//! captured PNG with the Windows tool set (rectangle, ellipse, arrow, pen,
//! mosaic, text), three sizes, six colours, select / move / resize, undo.
//! X11 and Wayland through winit; software rendering only.
use crate::{
    mark_paint::{paint_color, Painter},
    marks::{drag_started, mark_handles, pt, Mark, Pt, Rect, Store, Tool, PALETTE},
};
use std::{
    error::Error,
    num::NonZeroU32,
    rc::Rc,
    time::{Duration, Instant},
};
use tiny_skia::{
    FillRule, FilterQuality, PathBuilder, Pixmap, PixmapPaint, Stroke, StrokeDash, Transform,
};
use winit::{
    application::ApplicationHandler,
    dpi::{PhysicalPosition, PhysicalSize},
    event::{ElementState, Ime, KeyEvent, MouseButton, WindowEvent},
    event_loop::{ActiveEventLoop, EventLoop},
    keyboard::{Key, ModifiersState, NamedKey},
    window::{CursorIcon, Window, WindowId},
};

pub(crate) enum Outcome {
    /// Annotated PNG to copy to the clipboard.
    Copy(Vec<u8>),
    /// Annotated PNG to save to a file the user picks.
    Save(Vec<u8>),
    Cancel,
}

const BAR: f32 = 44.0;
const BUTTON: f32 = 34.0;
const GAP: f32 = 10.0;
const ACTIVE: u32 = 0x0958d9;
const INK: u32 = 0x1d2129;
const DOUBLE_CLICK: Duration = Duration::from_millis(400);

#[derive(Clone, Copy, PartialEq, Debug)]
enum Button {
    Tool(Tool),
    Size(i32),
    Color(usize),
    Undo,
    Save,
    Copy,
    Cancel,
}

const BUTTONS: [&[Button]; 4] = [
    &[
        Button::Tool(Tool::Rectangle),
        Button::Tool(Tool::Ellipse),
        Button::Tool(Tool::Arrow),
        Button::Tool(Tool::Pen),
        Button::Tool(Tool::Mosaic),
        Button::Tool(Tool::Text),
    ],
    &[Button::Size(0), Button::Size(1), Button::Size(2)],
    &[
        Button::Color(0),
        Button::Color(1),
        Button::Color(2),
        Button::Color(3),
        Button::Color(4),
        Button::Color(5),
    ],
    &[Button::Undo, Button::Save, Button::Cancel, Button::Copy],
];

fn toolbar_width(ui: f32) -> f32 {
    let n: usize = BUTTONS.iter().map(|g| g.len()).sum();
    (n as f32 * BUTTON + (BUTTONS.len() - 1) as f32 * GAP + 16.0) * ui
}

struct TextEdit {
    pos: Pt,
    text: String,
    preedit: String,
    color: u32,
    size: i32,
    /// Re-edited mark and its index, restored on Esc.
    original: Option<(usize, Mark)>,
}

#[derive(PartialEq)]
enum Drag {
    None,
    Drawing,
    Editing,
}

/// Where the image sits in the window.
#[derive(Clone, Copy)]
struct View {
    scale: f32,
    x: f32,
    y: f32,
    ui: f32,
    w: u32,
    h: u32,
}

impl View {
    fn to_image(self, x: f64, y: f64) -> Pt {
        pt(
            ((x as f32 - self.x) / self.scale).floor() as i32,
            ((y as f32 - self.y) / self.scale).floor() as i32,
        )
    }
    fn to_window(self, p: Pt) -> (f32, f32) {
        (
            self.x + p.x as f32 * self.scale,
            self.y + p.y as f32 * self.scale,
        )
    }
    fn bar_top(self) -> f32 {
        self.h as f32 - BAR * self.ui
    }
}

struct Editor {
    base: Pixmap,
    layer: Option<Pixmap>,
    painter: Painter,
    store: Store,
    tool: Option<Tool>,
    color: usize,
    sizes: [i32; 7],
    selected: Option<usize>,
    text: Option<TextEdit>,
    drag: Drag,
    cursor: (f64, f64),
    mods: ModifiersState,
    hover: Option<Button>,
    last_click: Option<(Instant, Pt)>,
    outcome: Option<Outcome>,
}

impl Editor {
    fn new(base: Pixmap) -> Self {
        Self {
            base,
            layer: None,
            painter: Painter::new(),
            store: Store::default(),
            tool: None,
            color: 0,
            sizes: [1; 7],
            selected: None,
            text: None,
            drag: Drag::None,
            cursor: (0.0, 0.0),
            mods: ModifiersState::empty(),
            hover: None,
            last_click: None,
            outcome: None,
        }
    }

    fn limits(&self) -> Rect {
        Rect::new(0, 0, self.base.width() as i32, self.base.height() as i32)
    }

    fn size_of(&self, tool: Option<Tool>) -> i32 {
        self.sizes[tool.map_or(0, |t| t as usize)]
    }

    fn changed(&mut self) {
        self.layer = None;
        if self.selected.is_some_and(|i| i >= self.store.marks.len()) {
            self.selected = None;
        }
    }

    fn view(&self, w: u32, h: u32, ui: f32) -> View {
        let area_w = w as f32;
        let area_h = (h as f32 - BAR * ui).max(1.0);
        let (iw, ih) = (self.base.width() as f32, self.base.height() as f32);
        let scale = (area_w / iw).min(area_h / ih).min(1.0);
        View {
            scale,
            x: ((area_w - iw * scale) / 2.0).floor().max(0.0),
            y: ((area_h - ih * scale) / 2.0).floor().max(0.0),
            ui,
            w,
            h,
        }
    }

    fn buttons(&self, v: View) -> Vec<(Button, tiny_skia::Rect)> {
        let ui = v.ui;
        let mut x = ((v.w as f32 - toolbar_width(ui)) / 2.0).max(0.0) + 8.0 * ui;
        let y = v.bar_top() + (BAR - BUTTON) / 2.0 * ui;
        let mut out = Vec::new();
        for group in BUTTONS {
            for &b in group {
                if let Some(r) = tiny_skia::Rect::from_xywh(x, y, BUTTON * ui, BUTTON * ui) {
                    out.push((b, r));
                }
                x += BUTTON * ui;
            }
            x += GAP * ui;
        }
        out
    }

    fn button_at(&self, v: View, x: f64, y: f64) -> Option<Button> {
        let (x, y) = (x as f32, y as f32);
        self.buttons(v)
            .into_iter()
            .find(|(_, r)| r.left() <= x && x < r.right() && r.top() <= y && y < r.bottom())
            .map(|(b, _)| b)
    }

    /// Handle of the selected mark under the window point.
    fn handle_at(&self, v: View, x: f64, y: f64) -> Option<usize> {
        let mark = self.store.marks.get(self.selected?)?;
        let reach = 7.0 * v.ui;
        mark_handles(mark).iter().position(|&h| {
            let (hx, hy) = v.to_window(h);
            (hx - x as f32).abs() <= reach && (hy - y as f32).abs() <= reach
        })
    }

    fn press_button(&mut self, b: Button) {
        match b {
            Button::Tool(t) => self.toggle(t),
            Button::Size(s) => {
                let i = self.tool.map_or(0, |t| t as usize);
                self.sizes[i] = s;
            }
            Button::Color(c) => {
                self.color = c;
                if let Some(t) = &mut self.text {
                    t.color = PALETTE[c];
                }
            }
            Button::Undo => self.undo(),
            Button::Save => self.finish(true),
            Button::Copy => self.finish(false),
            Button::Cancel => self.outcome = Some(Outcome::Cancel),
        }
    }

    fn toggle(&mut self, tool: Tool) {
        self.commit_text();
        self.tool = if self.tool == Some(tool) {
            None
        } else {
            Some(tool)
        };
        self.selected = None;
    }

    fn undo(&mut self) {
        if self.text.is_some() {
            self.cancel_text();
        } else if self.drag == Drag::None && self.store.undo() {
            self.changed();
        }
    }

    fn finish(&mut self, save: bool) {
        self.commit_text();
        let png = self
            .painter
            .render(&self.base, &self.store.marks)
            .encode_png();
        self.outcome = Some(match png {
            Ok(png) if save => Outcome::Save(png),
            Ok(png) => Outcome::Copy(png),
            Err(_) => Outcome::Cancel,
        });
    }

    fn start_text(&mut self, pos: Pt, original: Option<(usize, Mark)>) {
        if !self.painter.has_font() {
            return;
        }
        let (text, color, size) = match &original {
            Some((_, m)) => (m.text.clone(), m.color, m.size),
            None => (
                String::new(),
                PALETTE[self.color],
                self.size_of(Some(Tool::Text)),
            ),
        };
        self.selected = None;
        self.text = Some(TextEdit {
            pos,
            text,
            preedit: String::new(),
            color,
            size,
            original,
        });
    }

    fn text_mark(&self, t: &TextEdit, with_preedit: bool) -> Mark {
        let mut mark = Mark::shape(Tool::Text, t.color, t.size, t.pos);
        mark.text = t.text.clone();
        if with_preedit {
            mark.text.push_str(&t.preedit);
        }
        if let Some((_, m)) = &t.original {
            mark.font_px = m.font_px;
        }
        let (w, h) = self.painter.measure(&mark.text, mark.text_px());
        mark.bounds = Rect::new(t.pos.x, t.pos.y, t.pos.x + w, t.pos.y + h);
        mark
    }

    fn commit_text(&mut self) {
        let Some(t) = self.text.take() else { return };
        if t.text.trim().is_empty() {
            return;
        }
        let mark = self.text_mark(&t, false);
        match t.original {
            Some((i, _)) => self.store.marks.insert(i.min(self.store.marks.len()), mark),
            None => self.store.marks.push(mark),
        }
        self.changed();
    }

    fn cancel_text(&mut self) {
        if let Some(TextEdit {
            original: Some((i, m)),
            ..
        }) = self.text.take()
        {
            self.store.marks.insert(i.min(self.store.marks.len()), m);
            self.changed();
        }
    }

    fn left_press(&mut self, v: View) -> bool {
        let (x, y) = self.cursor;
        if let Some(b) = self.button_at(v, x, y) {
            self.press_button(b);
            return true;
        }
        if y as f32 >= v.bar_top() {
            return false;
        }
        if self.text.is_some() {
            self.commit_text();
            return true;
        }
        let p = v.to_image(x, y);
        let double = self
            .last_click
            .is_some_and(|(t, q)| t.elapsed() < DOUBLE_CLICK && !drag_started(p, q, 4));
        self.last_click = Some((Instant::now(), p));
        let tolerance = (4.0 / v.scale).ceil() as i32;
        if double {
            self.last_click = None;
            if let Some(i) = self.store.find(p, tolerance) {
                if self.store.marks[i].tool == Tool::Text {
                    let m = self.store.marks.remove(i);
                    self.changed();
                    self.start_text(m.text_pos, Some((i, m)));
                }
                return true;
            }
            if self.tool.is_none() && self.limits().contains(p) {
                self.finish(false);
                return true;
            }
        }
        if let Some(h) = self.handle_at(v, x, y) {
            self.store
                .edit_begin(self.selected.unwrap_or(0), p, Some(h));
            self.drag = Drag::Editing;
            return true;
        }
        if !self.limits().contains(p) {
            self.selected = None;
            return true;
        }
        if let Some(i) = self.store.find(p, tolerance) {
            self.selected = Some(i);
            self.store.edit_begin(i, p, None);
            self.drag = Drag::Editing;
            return true;
        }
        self.selected = None;
        match self.tool {
            Some(Tool::Text) => self.start_text(p, None),
            Some(tool) => {
                self.store
                    .begin(tool, PALETTE[self.color], self.size_of(Some(tool)), p);
                self.drag = Drag::Drawing;
            }
            None => {}
        }
        true
    }

    fn left_release(&mut self) -> bool {
        match std::mem::replace(&mut self.drag, Drag::None) {
            Drag::Drawing => {
                if self.store.commit() {
                    self.changed();
                }
                true
            }
            Drag::Editing => {
                self.store.edit_end();
                self.changed();
                true
            }
            Drag::None => false,
        }
    }

    /// Right click steps back: finish text, drop the tool, then cancel.
    fn right_press(&mut self) {
        if self.drag != Drag::None {
            return;
        }
        if self.text.is_some() {
            self.commit_text();
        } else if self.tool.is_some() || self.selected.is_some() {
            self.tool = None;
            self.selected = None;
        } else {
            self.outcome = Some(Outcome::Cancel);
        }
    }

    fn moved(&mut self, v: View) -> bool {
        let (x, y) = self.cursor;
        let p = v.to_image(x, y);
        let shift = self.mods.shift_key();
        match self.drag {
            Drag::Drawing => self.store.step(p, self.limits(), shift),
            Drag::Editing => {
                let moved = self.store.edit_move(p, self.limits(), 3);
                if moved {
                    self.layer = None;
                }
                moved
            }
            Drag::None => {
                let hover = self.button_at(v, x, y);
                std::mem::replace(&mut self.hover, hover) != hover
            }
        }
    }

    fn cursor_icon(&self, v: View) -> CursorIcon {
        let (x, y) = self.cursor;
        if self.button_at(v, x, y).is_some() {
            return CursorIcon::Pointer;
        }
        if y as f32 >= v.bar_top() {
            return CursorIcon::Default;
        }
        if let Some(h) = self.handle_at(v, x, y) {
            let arrow = self
                .selected
                .and_then(|i| self.store.marks.get(i))
                .is_some_and(|m| m.tool == Tool::Arrow);
            return match (arrow, h) {
                (true, _) => CursorIcon::Move,
                (_, 0 | 4) => CursorIcon::NwseResize,
                (_, 2 | 6) => CursorIcon::NeswResize,
                (_, 1 | 5) => CursorIcon::NsResize,
                _ => CursorIcon::EwResize,
            };
        }
        let p = v.to_image(x, y);
        if self.drag == Drag::None && self.store.find(p, (4.0 / v.scale).ceil() as i32).is_some() {
            return CursorIcon::Move;
        }
        match self.tool {
            Some(Tool::Text) => CursorIcon::Text,
            Some(_) if self.limits().contains(p) => CursorIcon::Crosshair,
            _ => CursorIcon::Default,
        }
    }

    fn key(&mut self, event: &KeyEvent) -> bool {
        let ctrl = self.mods.control_key();
        if let Some(t) = &mut self.text {
            // While composing, every key (Enter, Esc, Backspace too) belongs to
            // the input method.
            if !t.preedit.is_empty() {
                return false;
            }
            match &event.logical_key {
                Key::Named(NamedKey::Enter) if self.mods.shift_key() => t.text.push('\n'),
                Key::Named(NamedKey::Enter) => self.commit_text(),
                Key::Named(NamedKey::Escape) => self.cancel_text(),
                Key::Named(NamedKey::Backspace) => {
                    t.text.pop();
                }
                _ if ctrl => match &event.logical_key {
                    Key::Character(c) if c.eq_ignore_ascii_case("z") => self.cancel_text(),
                    _ => return false,
                },
                _ => match &event.text {
                    Some(s) if !s.chars().any(char::is_control) => t.text.push_str(s),
                    _ => return false,
                },
            }
            return true;
        }
        match &event.logical_key {
            Key::Named(NamedKey::Escape) => self.outcome = Some(Outcome::Cancel),
            Key::Named(NamedKey::Enter) => self.finish(false),
            Key::Named(NamedKey::Delete | NamedKey::Backspace) => {
                if let Some(i) = self.selected.take() {
                    self.store.erase(i);
                    self.changed();
                }
            }
            Key::Character(c) if ctrl => match c.to_ascii_lowercase().as_str() {
                "z" => self.undo(),
                "c" => self.finish(false),
                "s" => self.finish(true),
                _ => return false,
            },
            Key::Character(c) => {
                match c
                    .chars()
                    .next()
                    .and_then(|d| d.to_digit(10))
                    .and_then(Tool::from_digit)
                {
                    Some(tool) => self.toggle(tool),
                    None => return false,
                }
            }
            _ => return false,
        }
        true
    }

    fn ime(&mut self, ime: Ime) -> bool {
        let Some(t) = &mut self.text else {
            return false;
        };
        match ime {
            Ime::Preedit(s, _) => t.preedit = s,
            Ime::Commit(s) => {
                t.preedit.clear();
                t.text.push_str(&s);
            }
            Ime::Disabled => t.preedit.clear(),
            Ime::Enabled => return false,
        }
        true
    }

    /// Window rectangle of the caret, for the input method's candidate box.
    fn caret(&self, v: View) -> Option<(f32, f32, f32)> {
        let t = self.text.as_ref()?;
        let mark = self.text_mark(t, true);
        let px = mark.text_px();
        let (cx, line) = self.painter.caret(&mark.text, px);
        let lh = self.painter.line_height(px);
        let (x, y) = v.to_window(t.pos);
        Some((
            x + cx * v.scale,
            y + line as f32 * lh * v.scale,
            lh * v.scale,
        ))
    }

    fn render(&mut self, v: View) -> Option<Pixmap> {
        let layer = match self.layer.take() {
            Some(l) => l,
            None => self.painter.render(&self.base, &self.store.marks),
        };
        let mut canvas = layer.clone();
        self.layer = Some(layer);
        if let Some(draft) = &self.store.draft {
            self.painter.paint(&mut canvas, &self.base, draft, true);
        }
        let text = self.text.as_ref().map(|t| self.text_mark(t, true));
        if let Some(m) = &text {
            self.painter.paint(&mut canvas, &self.base, m, false);
        }

        let mut win = Pixmap::new(v.w.max(1), v.h.max(1))?;
        win.fill(tiny_skia::Color::from_rgba8(0x2b, 0x2d, 0x31, 255));
        let quality = if v.scale < 1.0 {
            FilterQuality::Bilinear
        } else {
            FilterQuality::Nearest
        };
        win.draw_pixmap(
            0,
            0,
            canvas.as_ref(),
            &PixmapPaint {
                quality,
                ..PixmapPaint::default()
            },
            Transform::from_scale(v.scale, v.scale).post_translate(v.x, v.y),
            None,
        );

        let ui = v.ui;
        let blue = paint_color(ACTIVE, 255);
        let thin = Stroke {
            width: ui,
            ..Stroke::default()
        };
        let id = Transform::identity();
        let window_rect = |r: Rect| {
            let (l, t) = v.to_window(pt(r.left, r.top));
            let (rr, b) = v.to_window(pt(r.right, r.bottom));
            tiny_skia::Rect::from_ltrb(l - 3.0 * ui, t - 3.0 * ui, rr + 3.0 * ui, b + 3.0 * ui)
        };
        if let Some(mark) = self.selected.and_then(|i| self.store.marks.get(i)) {
            let handles = mark_handles(mark);
            if handles.is_empty() {
                if let Some(r) = window_rect(mark.extent()) {
                    let dashed = Stroke {
                        dash: StrokeDash::new(vec![4.0 * ui, 3.0 * ui], 0.0),
                        ..thin.clone()
                    };
                    win.stroke_path(&PathBuilder::from_rect(r), &blue, &dashed, id, None);
                }
            }
            for h in handles {
                let (x, y) = v.to_window(h);
                let s = 4.0 * ui;
                if let Some(r) = tiny_skia::Rect::from_ltrb(x - s, y - s, x + s, y + s) {
                    win.fill_rect(r, &paint_color(0xffffff, 255), id, None);
                    win.stroke_path(&PathBuilder::from_rect(r), &blue, &thin, id, None);
                }
            }
        }
        if let (Some(m), Some((cx, cy, ch))) = (&text, self.caret(v)) {
            let mut r = m.bounds;
            r.right = r.right.max(r.left + (m.text_px() * 0.6) as i32);
            if let Some(r) = window_rect(r) {
                let dashed = Stroke {
                    dash: StrokeDash::new(vec![4.0 * ui, 3.0 * ui], 0.0),
                    ..thin.clone()
                };
                win.stroke_path(&PathBuilder::from_rect(r), &blue, &dashed, id, None);
            }
            let mut pb = PathBuilder::new();
            pb.move_to(cx + ui, cy);
            pb.line_to(cx + ui, cy + ch);
            if let Some(path) = pb.finish() {
                let caret = Stroke {
                    width: 2.0 * ui,
                    ..Stroke::default()
                };
                win.stroke_path(&path, &paint_color(m.color, 255), &caret, id, None);
            }
        }
        self.draw_bar(&mut win, v);
        Some(win)
    }

    fn draw_bar(&self, win: &mut Pixmap, v: View) {
        let ui = v.ui;
        let id = Transform::identity();
        if let Some(r) = tiny_skia::Rect::from_xywh(0.0, v.bar_top(), v.w as f32, BAR * ui) {
            win.fill_rect(r, &paint_color(0xf7f8fa, 255), id, None);
        }
        if let Some(r) = tiny_skia::Rect::from_xywh(0.0, v.bar_top(), v.w as f32, ui) {
            win.fill_rect(r, &paint_color(0xd9dce1, 255), id, None);
        }
        let size = self.size_of(self.tool);
        for (b, r) in self.buttons(v) {
            let active = match b {
                Button::Tool(t) => self.tool == Some(t),
                Button::Size(s) => s == size,
                Button::Color(c) => c == self.color,
                _ => false,
            };
            let bg = if matches!(b, Button::Tool(_)) && active {
                Some(0xdbe7ff)
            } else if self.hover == Some(b) {
                Some(0xeaeef4)
            } else {
                None
            };
            if let (Some(bg), Some(inner)) = (
                bg,
                tiny_skia::Rect::from_xywh(
                    r.x() + 2.0 * ui,
                    r.y() + 2.0 * ui,
                    r.width() - 4.0 * ui,
                    r.height() - 4.0 * ui,
                ),
            ) {
                if let Some(path) = rounded(inner, 5.0 * ui) {
                    win.fill_path(&path, &paint_color(bg, 255), FillRule::Winding, id, None);
                }
            }
            icon(win, b, r, ui, active);
        }
    }
}

fn rounded(r: tiny_skia::Rect, radius: f32) -> Option<tiny_skia::Path> {
    let (l, t, rr, b) = (r.left(), r.top(), r.right(), r.bottom());
    let k = radius.min(r.width() / 2.0).min(r.height() / 2.0);
    let mut pb = PathBuilder::new();
    pb.move_to(l + k, t);
    pb.line_to(rr - k, t);
    pb.quad_to(rr, t, rr, t + k);
    pb.line_to(rr, b - k);
    pb.quad_to(rr, b, rr - k, b);
    pb.line_to(l + k, b);
    pb.quad_to(l, b, l, b - k);
    pb.line_to(l, t + k);
    pb.quad_to(l, t, l + k, t);
    pb.close();
    pb.finish()
}

/// Vector icons in an 18 px box at the button centre.
fn icon(win: &mut Pixmap, b: Button, r: tiny_skia::Rect, ui: f32, active: bool) {
    let (cx, cy) = (r.x() + r.width() / 2.0, r.y() + r.height() / 2.0);
    let u = 9.0 * ui;
    let ink = if active { ACTIVE } else { INK };
    let paint = paint_color(ink, 255);
    let stroke = Stroke {
        width: 1.6 * ui,
        line_cap: tiny_skia::LineCap::Round,
        line_join: tiny_skia::LineJoin::Round,
        ..Stroke::default()
    };
    let id = Transform::identity();
    let mut pb = PathBuilder::new();
    let line = |pb: &mut PathBuilder, pts: &[(f32, f32)]| {
        pb.move_to(cx + pts[0].0 * u, cy + pts[0].1 * u);
        for p in &pts[1..] {
            pb.line_to(cx + p.0 * u, cy + p.1 * u);
        }
    };
    let rect = |x: f32, y: f32, w: f32, h: f32| {
        tiny_skia::Rect::from_xywh(cx + x * u, cy + y * u, w * u, h * u)
    };
    match b {
        Button::Tool(Tool::Rectangle) => {
            if let Some(r) = rect(-0.8, -0.65, 1.6, 1.3) {
                pb.push_rect(r);
            }
        }
        Button::Tool(Tool::Ellipse) => {
            if let Some(r) = rect(-0.85, -0.7, 1.7, 1.4) {
                pb.push_oval(r);
            }
        }
        Button::Tool(Tool::Arrow) => {
            line(&mut pb, &[(-0.75, 0.75), (0.7, -0.7)]);
            line(&mut pb, &[(0.0, -0.75), (0.75, -0.75), (0.75, 0.0)]);
        }
        Button::Tool(Tool::Pen) => {
            line(
                &mut pb,
                &[
                    (-0.8, 0.5),
                    (-0.4, -0.3),
                    (0.0, 0.3),
                    (0.4, -0.5),
                    (0.8, 0.1),
                ],
            );
        }
        Button::Tool(Tool::Mosaic) => {
            for (i, j) in [(0, 0), (2, 0), (1, 1), (0, 2), (2, 2)] {
                if let Some(r) = rect(-0.8 + i as f32 * 0.55, -0.8 + j as f32 * 0.55, 0.5, 0.5) {
                    win.fill_rect(r, &paint, id, None);
                }
            }
            if let Some(r) = rect(-0.8, -0.8, 1.6, 1.6) {
                pb.push_rect(r);
            }
        }
        Button::Tool(Tool::Text) => {
            line(
                &mut pb,
                &[(-0.7, -0.6), (-0.7, -0.75), (0.7, -0.75), (0.7, -0.6)],
            );
            line(&mut pb, &[(0.0, -0.75), (0.0, 0.8)]);
            line(&mut pb, &[(-0.3, 0.8), (0.3, 0.8)]);
        }
        Button::Size(s) => {
            let radius = [2.0, 3.5, 5.5][s as usize] * ui;
            if let Some(c) = PathBuilder::from_circle(cx, cy, radius) {
                win.fill_path(&c, &paint, FillRule::Winding, id, None);
            }
        }
        Button::Color(c) => {
            if let Some(dot) = PathBuilder::from_circle(cx, cy, 7.0 * ui) {
                win.fill_path(
                    &dot,
                    &paint_color(PALETTE[c], 255),
                    FillRule::Winding,
                    id,
                    None,
                );
                let edge = Stroke {
                    width: ui,
                    ..Stroke::default()
                };
                win.stroke_path(&dot, &paint_color(0xc9cdd4, 255), &edge, id, None);
            }
            if active {
                if let Some(ring) = PathBuilder::from_circle(cx, cy, 10.5 * ui) {
                    let ring_stroke = Stroke {
                        width: 2.0 * ui,
                        ..Stroke::default()
                    };
                    win.stroke_path(&ring, &paint_color(ACTIVE, 255), &ring_stroke, id, None);
                }
            }
        }
        Button::Undo => {
            pb.move_to(cx - 0.5 * u, cy - 0.35 * u);
            pb.line_to(cx + 0.2 * u, cy - 0.35 * u);
            pb.quad_to(cx + 0.85 * u, cy - 0.35 * u, cx + 0.85 * u, cy + 0.2 * u);
            pb.quad_to(cx + 0.85 * u, cy + 0.75 * u, cx + 0.2 * u, cy + 0.75 * u);
            pb.line_to(cx - 0.3 * u, cy + 0.75 * u);
            line(&mut pb, &[(-0.2, -0.75), (-0.6, -0.35), (-0.2, 0.05)]);
        }
        Button::Save => {
            line(&mut pb, &[(0.0, -0.8), (0.0, 0.35)]);
            line(&mut pb, &[(-0.45, -0.1), (0.0, 0.35), (0.45, -0.1)]);
            line(&mut pb, &[(-0.8, 0.3), (-0.8, 0.8), (0.8, 0.8), (0.8, 0.3)]);
        }
        Button::Cancel => {
            line(&mut pb, &[(-0.6, -0.6), (0.6, 0.6)]);
            line(&mut pb, &[(0.6, -0.6), (-0.6, 0.6)]);
        }
        Button::Copy => {
            let green = paint_color(ACTIVE, 255);
            let mut tick = PathBuilder::new();
            line(&mut tick, &[(-0.75, 0.0), (-0.2, 0.55), (0.8, -0.55)]);
            if let Some(path) = tick.finish() {
                let bold = Stroke {
                    width: 2.2 * ui,
                    ..stroke.clone()
                };
                win.stroke_path(&path, &green, &bold, id, None);
            }
        }
    }
    if let Some(path) = pb.finish() {
        win.stroke_path(&path, &paint, &stroke, id, None);
    }
}

struct App {
    editor: Editor,
    window: Option<Rc<Window>>,
    surface: Option<softbuffer::Surface<Rc<Window>, Rc<Window>>>,
    error: Option<String>,
}

impl App {
    fn view(&self) -> Option<View> {
        let w = self.window.as_ref()?;
        let size = w.inner_size();
        Some(
            self.editor
                .view(size.width, size.height, w.scale_factor() as f32),
        )
    }

    fn redraw(&mut self) {
        let Some(v) = self.view() else { return };
        let (Some(window), Some(surface)) = (&self.window, &mut self.surface) else {
            return;
        };
        let (Some(w), Some(h)) = (NonZeroU32::new(v.w), NonZeroU32::new(v.h)) else {
            return;
        };
        if surface.resize(w, h).is_err() {
            return;
        }
        let Some(frame) = self.editor.render(v) else {
            return;
        };
        let Ok(mut buffer) = surface.buffer_mut() else {
            return;
        };
        for (dst, src) in buffer.iter_mut().zip(frame.pixels()) {
            *dst = u32::from(src.red()) << 16 | u32::from(src.green()) << 8 | u32::from(src.blue());
        }
        window.pre_present_notify();
        let _ = buffer.present();
        if let Some((x, y, h)) = self.editor.caret(v) {
            window.set_ime_cursor_area(
                PhysicalPosition::new(x as f64, y as f64),
                PhysicalSize::new(2.0, h as f64),
            );
        }
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let monitor = el
            .primary_monitor()
            .or_else(|| el.available_monitors().next());
        let ui = monitor.as_ref().map_or(1.0, |m| m.scale_factor()) as f32;
        let (max_w, max_h) = monitor.map_or((1600.0, 1000.0), |m| {
            let s = m.size();
            (s.width as f32 * 0.92, s.height as f32 * 0.88)
        });
        let (iw, ih) = (
            self.editor.base.width() as f32,
            self.editor.base.height() as f32,
        );
        let bar = BAR * ui;
        let fit = (max_w / iw).min((max_h - bar) / ih).min(1.0);
        let width = (iw * fit)
            .max(toolbar_width(ui))
            .min(max_w.max(toolbar_width(ui)));
        let height = ih * fit + bar;
        let attrs = Window::default_attributes()
            .with_title("轻框 QingKuang · 标注 / Annotate")
            .with_inner_size(PhysicalSize::new(width.ceil() as u32, height.ceil() as u32))
            .with_min_inner_size(PhysicalSize::new(
                toolbar_width(ui) as u32,
                (bar * 3.0) as u32,
            ));
        let window = match el.create_window(attrs) {
            Ok(w) => Rc::new(w),
            Err(e) => {
                self.error = Some(format!("window: {e}"));
                el.exit();
                return;
            }
        };
        let surface = softbuffer::Context::new(window.clone())
            .and_then(|c| softbuffer::Surface::new(&c, window.clone()));
        match surface {
            Ok(s) => self.surface = Some(s),
            Err(e) => {
                self.error = Some(format!("surface: {e}"));
                el.exit();
                return;
            }
        }
        window.set_ime_allowed(true);
        window.request_redraw();
        self.window = Some(window);
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        let Some(v) = self.view() else { return };
        let redraw = match event {
            WindowEvent::CloseRequested => {
                self.editor.outcome = Some(Outcome::Cancel);
                false
            }
            WindowEvent::RedrawRequested => {
                self.redraw();
                false
            }
            WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => true,
            WindowEvent::ModifiersChanged(m) => {
                self.editor.mods = m.state();
                false
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.editor.cursor = (position.x, position.y);
                let changed = self.editor.moved(v);
                if let Some(w) = &self.window {
                    w.set_cursor(self.editor.cursor_icon(v));
                }
                changed
            }
            WindowEvent::CursorLeft { .. } => self.editor.hover.take().is_some(),
            WindowEvent::MouseInput { state, button, .. } => match (state, button) {
                (ElementState::Pressed, MouseButton::Left) => self.editor.left_press(v),
                (ElementState::Released, MouseButton::Left) => self.editor.left_release(),
                (ElementState::Pressed, MouseButton::Right) => {
                    self.editor.right_press();
                    true
                }
                _ => false,
            },
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => {
                self.editor.key(&event)
            }
            WindowEvent::Ime(ime) => self.editor.ime(ime),
            _ => false,
        };
        if self.editor.outcome.is_some() {
            el.exit();
            return;
        }
        if redraw {
            if let Some(w) = &self.window {
                w.request_redraw();
            }
        }
    }
}

/// winit aborts the process if the keyboard libraries it loads at run time are
/// missing, so look for them first and explain what to install.
fn check_libraries() -> Result<(), String> {
    let wayland = std::env::var_os("WAYLAND_DISPLAY").is_some();
    let mut needed = vec![(["libxkbcommon.so.0", "libxkbcommon.so"], "libxkbcommon0")];
    if !wayland {
        needed.push((
            ["libxkbcommon-x11.so.0", "libxkbcommon-x11.so"],
            "libxkbcommon-x11-0",
        ));
    }
    let missing: Vec<&str> = needed
        .into_iter()
        .filter(|(names, _)| {
            // SAFETY: the same system libraries winit itself loads next.
            !names
                .iter()
                .any(|n| unsafe { libloading::Library::new(n) }.is_ok())
        })
        .map(|(_, package)| package)
        .collect();
    if missing.is_empty() {
        return Ok(());
    }
    Err(format!(
        "标注窗口缺少系统库 / Annotation window needs: {0}\n\
         Debian/Ubuntu: sudo apt install {0}",
        missing.join(" ")
    ))
}

/// Shows the editor for a captured PNG and waits until the user finishes.
pub(crate) fn edit(png: &[u8]) -> Result<Outcome, Box<dyn Error>> {
    check_libraries()?;
    let base = Pixmap::decode_png(png).map_err(|e| format!("PNG: {e}"))?;
    let event_loop = EventLoop::new().map_err(|e| format!("display: {e}"))?;
    let mut app = App {
        editor: Editor::new(base),
        window: None,
        surface: None,
        error: None,
    };
    event_loop.run_app(&mut app)?;
    if let Some(e) = app.error {
        return Err(e.into());
    }
    Ok(app.editor.outcome.unwrap_or(Outcome::Cancel))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn editor() -> Editor {
        let mut base = Pixmap::new(400, 300).unwrap();
        base.fill(tiny_skia::Color::WHITE);
        Editor::new(base)
    }

    #[test]
    fn view_maps_window_and_image_points_both_ways() {
        let e = editor();
        // 1:1 when the image fits, centred above the toolbar.
        let v = e.view(800, 344 + 44, 1.0);
        assert_eq!((v.scale, v.x, v.y), (1.0, 200.0, 22.0));
        assert_eq!(v.to_image(250.0, 72.0), pt(50, 50));
        assert_eq!(v.to_window(pt(50, 50)), (250.0, 72.0));
        // Scaled down when the window is smaller than the image.
        let v = e.view(200, 150 + 88, 2.0);
        assert_eq!(v.scale, 0.5);
        assert_eq!(v.to_image(100.0, 75.0), pt(200, 150));
        // Buttons stay inside the window and never overlap.
        let v = e.view(toolbar_width(2.0) as u32, 400, 2.0);
        let b = e.buttons(v);
        assert_eq!(b.len(), 19);
        assert!(b.windows(2).all(|w| w[0].1.right() <= w[1].1.left()));
        assert!(b.last().unwrap().1.right() <= v.w as f32);
        let (_, r) = b[0];
        assert_eq!(
            e.button_at(v, r.x() as f64 + 1.0, r.y() as f64 + 1.0),
            Some(Button::Tool(Tool::Rectangle))
        );
    }

    #[test]
    fn input_method_text_is_committed_as_a_mark() {
        let mut e = editor();
        if !e.painter.has_font() {
            eprintln!("no system font; skipped");
            return;
        }
        e.toggle(Tool::Text);
        e.start_text(pt(20, 30), None);
        assert!(e.ime(Ime::Preedit("biao".into(), Some((4, 4)))));
        let with_preedit = e.text_mark(e.text.as_ref().unwrap(), true);
        assert_eq!(with_preedit.text, "biao");
        assert!(e.ime(Ime::Commit("标注".into())));
        assert!(e.ime(Ime::Commit("\n第二行".into())));
        let t = e.text.as_ref().unwrap();
        assert_eq!((t.text.as_str(), t.preedit.as_str()), ("标注\n第二行", ""));
        e.commit_text();
        let m = &e.store.marks[0];
        assert_eq!(
            (m.tool, m.text.as_str(), m.text_pos),
            (Tool::Text, "标注\n第二行", pt(20, 30))
        );
        assert!(
            m.bounds.width() > 100 && m.bounds.height() > 100,
            "{:?}",
            m.bounds
        );
        // Blank text leaves nothing behind.
        e.start_text(pt(5, 5), None);
        e.ime(Ime::Commit("  ".into()));
        e.commit_text();
        assert_eq!(e.store.marks.len(), 1);
    }

    #[test]
    fn reediting_text_restores_it_on_escape() {
        let mut e = editor();
        if !e.painter.has_font() {
            return;
        }
        for word in ["一", "二"] {
            e.start_text(pt(10, 10), None);
            e.ime(Ime::Commit(word.into()));
            e.commit_text();
        }
        let first = e.store.marks.remove(0);
        e.start_text(first.text_pos, Some((0, first)));
        e.ime(Ime::Commit("改".into()));
        e.cancel_text();
        let texts: Vec<_> = e.store.marks.iter().map(|m| m.text.as_str()).collect();
        assert_eq!(texts, ["一", "二"], "original text back in its place");
    }

    #[test]
    fn right_click_steps_back_before_cancelling() {
        let mut e = editor();
        e.toggle(Tool::Arrow);
        e.right_press();
        assert_eq!(e.tool, None);
        assert!(e.outcome.is_none());
        e.right_press();
        assert!(matches!(e.outcome, Some(Outcome::Cancel)));
    }

    #[test]
    fn finishing_exports_the_annotated_image_at_full_size() {
        let mut e = editor();
        e.store.begin(Tool::Rectangle, 0xf53f3f, 1, pt(10, 10));
        e.store.step(pt(100, 100), e.limits(), false);
        assert!(e.store.commit());
        e.finish(true);
        let Some(Outcome::Save(png)) = &e.outcome else {
            panic!("expected a PNG to save");
        };
        let out = Pixmap::decode_png(png).unwrap();
        assert_eq!((out.width(), out.height()), (400, 300));
        let c = out.pixel(10, 50).unwrap();
        assert_eq!((c.red(), c.green(), c.blue()), (0xf5, 0x3f, 0x3f));
    }
}
