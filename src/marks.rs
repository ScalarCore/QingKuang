//! Platform-neutral annotation model for the Linux editor.
//!
//! Geometry and editing rules follow `annotations.rs` (Windows, GDI+), so marks
//! behave the same on both: hit tolerances, handle order, Shift constraints,
//! resize limits and "undo removes the newest mark".
//! All coordinates are image pixels.

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Pt {
    pub(crate) x: i32,
    pub(crate) y: i32,
}

pub(crate) const fn pt(x: i32, y: i32) -> Pt {
    Pt { x, y }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Rect {
    pub(crate) left: i32,
    pub(crate) top: i32,
    pub(crate) right: i32,
    pub(crate) bottom: i32,
}

impl Rect {
    pub(crate) fn new(left: i32, top: i32, right: i32, bottom: i32) -> Self {
        Self {
            left,
            top,
            right,
            bottom,
        }
    }
    pub(crate) fn span(a: Pt, b: Pt) -> Self {
        Self::new(a.x.min(b.x), a.y.min(b.y), a.x.max(b.x), a.y.max(b.y))
    }
    pub(crate) fn contains(self, p: Pt) -> bool {
        self.left <= p.x && p.x < self.right && self.top <= p.y && p.y < self.bottom
    }
    pub(crate) fn expanded(self, n: i32) -> Self {
        Self::new(self.left - n, self.top - n, self.right + n, self.bottom + n)
    }
    pub(crate) fn is_empty(self) -> bool {
        self.left >= self.right || self.top >= self.bottom
    }
    pub(crate) fn width(self) -> i32 {
        self.right - self.left
    }
    pub(crate) fn height(self) -> i32 {
        self.bottom - self.top
    }
    fn clamp(self, p: Pt) -> Pt {
        if self.is_empty() {
            return p;
        }
        pt(
            p.x.clamp(self.left, self.right - 1),
            p.y.clamp(self.top, self.bottom - 1),
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Tool {
    Rectangle = 1,
    Ellipse,
    Arrow,
    Pen,
    Mosaic,
    Text,
}

impl Tool {
    pub(crate) const ALL: [Tool; 6] = [
        Tool::Rectangle,
        Tool::Ellipse,
        Tool::Arrow,
        Tool::Pen,
        Tool::Mosaic,
        Tool::Text,
    ];
    /// Keys `1`..`6`, as on Windows.
    pub(crate) fn from_digit(d: u32) -> Option<Self> {
        Self::ALL.get((d as usize).checked_sub(1)?).copied()
    }
}

/// Same order and colours as the Windows toolbar (0xRRGGBB).
pub(crate) const PALETTE: [u32; 6] = [0xf53f3f, 0xffaa00, 0x00b42a, 0x1677ff, 0xffffff, 0x1d2129];
pub(crate) const TEXT_SIZES: [f32; 3] = [36.0, 54.0, 78.0];

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Mark {
    pub(crate) tool: Tool,
    pub(crate) color: u32,
    pub(crate) size: i32,
    pub(crate) font_px: f32,
    pub(crate) points: Vec<Pt>,
    pub(crate) text: String,
    pub(crate) text_pos: Pt,
    /// Text marks: measured box. Shapes: span of the first and last point.
    pub(crate) bounds: Rect,
}

impl Mark {
    pub(crate) fn shape(tool: Tool, color: u32, size: i32, start: Pt) -> Self {
        Self {
            tool,
            color,
            size,
            font_px: 0.0,
            points: vec![start],
            text: String::new(),
            text_pos: start,
            bounds: Rect::new(start.x, start.y, start.x + 1, start.y + 1),
        }
    }
    pub(crate) fn stroke(&self) -> i32 {
        stroke(self.size)
    }
    pub(crate) fn text_px(&self) -> f32 {
        if self.font_px >= 10.0 {
            self.font_px
        } else {
            TEXT_SIZES[self.size.clamp(0, 2) as usize]
        }
    }
    fn ends(&self) -> Option<(Pt, Pt)> {
        Some((*self.points.first()?, *self.points.last()?))
    }
    /// Box that contains everything the mark paints, for selection outlines.
    pub(crate) fn extent(&self) -> Rect {
        if self.tool == Tool::Text {
            return self.bounds;
        }
        let mut r = match self.points.first() {
            Some(&p) => Rect::new(p.x, p.y, p.x, p.y),
            None => return Rect::default(),
        };
        for p in &self.points {
            r = Rect::new(
                r.left.min(p.x),
                r.top.min(p.y),
                r.right.max(p.x),
                r.bottom.max(p.y),
            );
        }
        r
    }
}

pub(crate) fn stroke(size: i32) -> i32 {
    [2, 4, 7][size.clamp(0, 2) as usize]
}

fn dist(p: Pt, a: Pt, b: Pt) -> f64 {
    let (dx, dy) = (f64::from(b.x - a.x), f64::from(b.y - a.y));
    let (x, y) = (f64::from(p.x - a.x), f64::from(p.y - a.y));
    let len = dx * dx + dy * dy;
    if len < 1e-6 {
        return x.hypot(y);
    }
    let t = ((x * dx + y * dy) / len).clamp(0.0, 1.0);
    (x - t * dx).hypot(y - t * dy)
}

pub(crate) fn hit(mark: &Mark, p: Pt, tolerance: i32) -> bool {
    if mark.tool == Tool::Text {
        return mark.bounds.expanded(5).contains(p);
    }
    let points = &mark.points;
    if points.len() < 2 {
        return false;
    }
    let (a, b) = (points[0], points[points.len() - 1]);
    let r = Rect::span(a, b);
    let tolerance = tolerance + mark.stroke() / 2;
    match mark.tool {
        Tool::Mosaic => r.contains(p),
        Tool::Rectangle => r.expanded(tolerance).contains(p) && !r.expanded(-tolerance).contains(p),
        Tool::Ellipse => {
            let rx = f64::from(r.width()) * 0.5;
            let ry = f64::from(r.height()) * 0.5;
            if rx < 2.0 || ry < 2.0 {
                return false;
            }
            let dx = f64::from(p.x - r.left) - rx;
            let dy = f64::from(p.y - r.top) - ry;
            let tol = f64::from(tolerance);
            let scaled = |x: f64, y: f64| dx * dx / (x * x) + dy * dy / (y * y);
            if scaled(rx + tol, ry + tol) > 1.0 {
                return false;
            }
            rx - tol <= 1.0 || ry - tol <= 1.0 || scaled(rx - tol, ry - tol) >= 1.0
        }
        Tool::Arrow => dist(p, a, b) <= f64::from(tolerance) + 4.0,
        Tool::Pen => points
            .windows(2)
            .any(|w| dist(p, w[0], w[1]) <= f64::from(tolerance) + 2.0),
        Tool::Text => false,
    }
}

/// Eight resize handles, clockwise from the top-left corner.
pub(crate) fn handles(r: Rect) -> [Pt; 8] {
    let (mx, my) = ((r.left + r.right) / 2, (r.top + r.bottom) / 2);
    [
        pt(r.left, r.top),
        pt(mx, r.top),
        pt(r.right, r.top),
        pt(r.right, my),
        pt(r.right, r.bottom),
        pt(mx, r.bottom),
        pt(r.left, r.bottom),
        pt(r.left, my),
    ]
}

/// Arrows have two endpoint handles; boxes have eight; pen and text none.
pub(crate) fn mark_handles(mark: &Mark) -> Vec<Pt> {
    let Some((a, b)) = mark.ends().filter(|_| mark.points.len() >= 2) else {
        return Vec::new();
    };
    match mark.tool {
        Tool::Arrow => vec![a, b],
        Tool::Rectangle | Tool::Ellipse | Tool::Mosaic => handles(Rect::span(a, b)).to_vec(),
        Tool::Pen | Tool::Text => Vec::new(),
    }
}

/// Shift: squares and circles, arrows in 45 degree steps.
pub(crate) fn constrain(tool: Tool, start: Pt, end: Pt) -> Pt {
    let (dx, dy) = (end.x - start.x, end.y - start.y);
    match tool {
        Tool::Rectangle | Tool::Ellipse => {
            let side = dx.abs().max(dy.abs());
            pt(
                start.x + if dx >= 0 { side } else { -side },
                start.y + if dy >= 0 { side } else { -side },
            )
        }
        Tool::Arrow => {
            let (dx, dy) = (f64::from(dx), f64::from(dy));
            let step = std::f64::consts::FRAC_PI_4;
            let angle = (dy.atan2(dx) / step).round() * step;
            let len = dx.hypot(dy);
            pt(
                start.x + (angle.cos() * len).round() as i32,
                start.y + (angle.sin() * len).round() as i32,
            )
        }
        _ => end,
    }
}

pub(crate) fn resize(tool: Tool, a: Pt, b: Pt, handle: usize, p: Pt, limits: Rect) -> (Pt, Pt) {
    let p = limits.clamp(p);
    if tool == Tool::Arrow {
        return (
            if handle == 0 { p } else { a },
            if handle == 1 { p } else { b },
        );
    }
    let mut r = Rect::span(a, b);
    if matches!(handle, 0 | 6 | 7) {
        r.left = p.x;
    }
    if matches!(handle, 2..=4) {
        r.right = p.x;
    }
    if matches!(handle, 0..=2) {
        r.top = p.y;
    }
    if matches!(handle, 4..=6) {
        r.bottom = p.y;
    }
    let (left, right) = (r.left.min(r.right), r.left.max(r.right));
    let (top, bottom) = (r.top.min(r.bottom), r.top.max(r.bottom));
    (pt(left, top), pt(right.max(left + 4), bottom.max(top + 4)))
}

pub(crate) fn drag_started(p: Pt, origin: Pt, threshold: i32) -> bool {
    p.x.abs_diff(origin.x) >= threshold as u32 || p.y.abs_diff(origin.y) >= threshold as u32
}

struct Edit {
    original: Mark,
    index: usize,
    anchor: Pt,
    handle: Option<usize>,
    moved: bool,
}

#[derive(Default)]
pub(crate) struct Store {
    pub(crate) marks: Vec<Mark>,
    pub(crate) draft: Option<Mark>,
    edit: Option<Edit>,
}

impl Store {
    pub(crate) fn begin(&mut self, tool: Tool, color: u32, size: i32, start: Pt) {
        self.draft = Some(Mark::shape(tool, color, size, start));
    }

    /// Returns false when the draft did not change.
    pub(crate) fn step(&mut self, p: Pt, limits: Rect, shift: bool) -> bool {
        let Some(draft) = self.draft.as_mut() else {
            return false;
        };
        let p = limits.clamp(p);
        if draft.tool == Tool::Pen {
            if draft.points.last() == Some(&p) {
                return false;
            }
            draft.points.push(p);
        } else {
            let start = draft.points[0];
            let p = if shift {
                limits.clamp(constrain(draft.tool, start, p))
            } else {
                p
            };
            if draft.points.len() == 1 {
                draft.points.push(p);
            } else {
                draft.points[1] = p;
            }
            draft.bounds = Rect::span(start, p);
        }
        true
    }

    /// Keeps the draft if it is drawable: any pen stroke, or a shape that moved.
    pub(crate) fn commit(&mut self) -> bool {
        let Some(draft) = self.draft.take() else {
            return false;
        };
        let keep = draft.tool == Tool::Pen || draft.points.len() > 1;
        if keep {
            self.marks.push(draft);
        }
        keep
    }

    /// Topmost mark under the point.
    pub(crate) fn find(&self, p: Pt, tolerance: i32) -> Option<usize> {
        self.marks.iter().rposition(|m| hit(m, p, tolerance))
    }

    /// `handle`: resize with that handle; `None`: move the whole mark.
    pub(crate) fn edit_begin(&mut self, index: usize, anchor: Pt, handle: Option<usize>) {
        self.edit = self.marks.get(index).cloned().map(|original| Edit {
            original,
            index,
            anchor,
            handle,
            moved: handle.is_some(),
        });
    }

    #[cfg(test)]
    pub(crate) fn editing(&self) -> bool {
        self.edit.is_some()
    }

    /// Every event works from the geometry the edit began with.
    pub(crate) fn edit_move(&mut self, p: Pt, limits: Rect, threshold: i32) -> bool {
        let Some(edit) = self.edit.as_mut() else {
            return false;
        };
        let Some(current) = self.marks.get_mut(edit.index) else {
            return false;
        };
        edit.moved |= drag_started(p, edit.anchor, threshold);
        if !edit.moved {
            return false;
        }
        let original = &edit.original;
        match edit.handle {
            Some(handle) if original.points.len() >= 2 => {
                let tail = original.points.len() - 1;
                let (a, b) = resize(
                    original.tool,
                    original.points[0],
                    original.points[tail],
                    handle,
                    p,
                    limits,
                );
                if original.tool == Tool::Arrow {
                    current.points.clone_from(&original.points);
                    current.points[0] = a;
                    current.points[tail] = b;
                } else {
                    current.points = vec![a, b];
                }
                current.bounds = Rect::span(a, b);
            }
            _ => {
                let (dx, dy) = (p.x - edit.anchor.x, p.y - edit.anchor.y);
                let shift = |q: Pt| pt(q.x + dx, q.y + dy);
                current.clone_from(original);
                if current.tool == Tool::Text {
                    current.text_pos = shift(original.text_pos);
                    let b = original.bounds;
                    current.bounds =
                        Rect::new(b.left + dx, b.top + dy, b.right + dx, b.bottom + dy);
                } else {
                    current.points.iter_mut().for_each(|q| *q = shift(*q));
                    if let Some((a, b)) = current.ends() {
                        current.bounds = Rect::span(a, b);
                    }
                }
            }
        }
        true
    }

    /// True if the mark actually moved.
    pub(crate) fn edit_end(&mut self) -> bool {
        self.edit.take().is_some_and(|e| e.moved)
    }

    /// Ctrl+Z removes the newest mark, as on Windows.
    pub(crate) fn undo(&mut self) -> bool {
        self.edit = None;
        self.marks.pop().is_some()
    }

    pub(crate) fn erase(&mut self, index: usize) -> bool {
        if index < self.marks.len() {
            self.edit = None;
            self.marks.remove(index);
            true
        } else {
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mark(tool: Tool, a: Pt, b: Pt) -> Mark {
        let mut m = Mark::shape(tool, 0, 1, a);
        m.points.push(b);
        m.bounds = Rect::span(a, b);
        m
    }

    // Mirrors tests/rust/annotations_cases.rs so both platforms agree.
    #[test]
    fn handles_and_outlines_preserve_hit_order() {
        let (a, b) = (pt(10, 10), pt(90, 70));
        let mut m = mark(Tool::Rectangle, a, b);
        assert!(hit(&m, pt(50, 9), 7));
        assert!(!hit(&m, pt(50, 40), 7));
        let list = handles(m.bounds);
        assert_eq!((list[0], list[3]), (pt(10, 10), pt(90, 40)));
        m.tool = Tool::Ellipse;
        assert!(hit(&m, pt(88, 40), 7));
        assert!(!hit(&m, pt(50, 40), 7));
        m.tool = Tool::Mosaic;
        assert!(hit(&m, pt(50, 40), 7));
        m.tool = Tool::Pen;
        assert!(hit(&m, pt(50, 40), 7));
        m.tool = Tool::Arrow;
        assert!(hit(&m, pt(50, 40), 7));
        assert!(!hit(&m, pt(80, 20), 7));
    }

    #[test]
    fn resize_edges_can_cross_and_shift_constraints_keep_shape() {
        let (a, b) = (pt(10, 20), pt(90, 80));
        let limits = Rect::new(0, 0, 300, 300);
        assert_eq!(
            resize(Tool::Rectangle, a, b, 0, pt(110, 100), limits),
            (pt(90, 80), pt(110, 100))
        );
        assert_eq!(constrain(Tool::Rectangle, a, pt(35, 30)), pt(35, 45));
        assert_eq!(constrain(Tool::Arrow, pt(0, 0), pt(100, 8)), pt(100, 0));
        assert_eq!(
            resize(Tool::Arrow, a, b, 1, pt(400, -5), limits),
            (a, pt(299, 0))
        );
        let (_, tiny) = resize(Tool::Ellipse, a, b, 4, pt(11, 21), limits);
        assert_eq!(tiny, pt(14, 24));
    }

    #[test]
    fn editing_a_mark_uses_the_original_geometry_for_each_mouse_event() {
        let limit = Rect::new(0, 0, 500, 500);
        for tool in [
            Tool::Rectangle,
            Tool::Ellipse,
            Tool::Arrow,
            Tool::Pen,
            Tool::Mosaic,
        ] {
            let mut store = Store::default();
            let base = pt(30, 25);
            store.begin(tool, 0, 1, base);
            assert!(store.step(pt(90, 100), limit, false));
            assert!(store.commit());
            store.edit_begin(0, base, None);
            assert!(!store.edit_move(pt(32, 27), limit, 3));
            assert!(store.edit_move(pt(38, 43), limit, 3));
            assert_eq!(store.marks[0].points[0], pt(38, 43));
            assert!(store.edit_move(pt(53, 52), limit, 3));
            assert_eq!(store.marks[0].points[0], pt(53, 52));
            assert!(store.edit_end());
            assert!(!store.editing());
        }
    }

    #[test]
    fn drafts_clamp_to_the_image_and_tiny_shapes_are_dropped() {
        let limit = Rect::new(0, 0, 100, 80);
        let mut store = Store::default();
        store.begin(Tool::Rectangle, 0, 1, pt(10, 10));
        assert!(!store.commit(), "a click without a drag draws nothing");
        store.begin(Tool::Pen, 0, 1, pt(10, 10));
        assert!(store.commit(), "a pen click leaves a dot");
        store.begin(Tool::Ellipse, 0, 1, pt(10, 10));
        store.step(pt(500, 500), limit, false);
        assert!(store.commit());
        assert_eq!(store.marks[1].points[1], pt(99, 79));
        store.begin(Tool::Rectangle, 0, 1, pt(10, 10));
        store.step(pt(30, 60), limit, true);
        store.commit();
        assert_eq!(store.marks[2].points[1], pt(60, 60));
        assert_eq!(store.find(pt(60, 35), 4), Some(2));
        assert!(store.undo());
        assert_eq!(store.marks.len(), 2);
        assert!(store.erase(0));
        assert!(!store.erase(5));
        assert_eq!(store.marks[0].tool, Tool::Ellipse);
    }

    #[test]
    fn text_marks_move_with_their_box() {
        let mut store = Store::default();
        store.marks.push(Mark {
            text: "你好".into(),
            bounds: Rect::new(20, 20, 120, 70),
            ..Mark::shape(Tool::Text, 0xffffff, 1, pt(20, 20))
        });
        assert_eq!(store.find(pt(17, 18), 0), Some(0));
        store.edit_begin(0, pt(30, 30), None);
        store.edit_move(pt(40, 45), Rect::new(0, 0, 500, 500), 3);
        store.edit_end();
        let m = &store.marks[0];
        assert_eq!(
            (m.text_pos, m.bounds),
            (pt(30, 35), Rect::new(30, 35, 130, 85))
        );
        assert_eq!(m.text_px(), 54.0);
        assert!(mark_handles(m).is_empty());
        assert_eq!(Tool::from_digit(6), Some(Tool::Text));
        assert_eq!(Tool::from_digit(0), None);
    }
}
