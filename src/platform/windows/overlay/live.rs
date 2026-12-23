//! Reuse the selection editor, keeping only its ink on the live desktop.
//! The controls are in a separate, capture-excluded window.
use super::*;
const TOOLS: [u32; 9] = [1, 2, 3, 4, 5, 6, 0, 7, 19];

pub(crate) unsafe fn paint_live_bar(canvas: HWND, bar: HWND, dc: HDC) -> bool {
    let Some(rc) = state::<Overlay>(canvas) else {
        return false;
    };
    let Ok(mut s) = rc.try_borrow_mut() else {
        return false;
    };
    if s.live_bar != bar {
        return false;
    }
    let mut p = ZERO;
    ClientToScreen(bar, &mut p);
    ScreenToClient(canvas, &mut p);
    let offset = point(-p.x, -p.y);
    let e = &mut s.editor;
    let (main, sub) = (e.main, e.sub);
    e.main = shift(main, offset);
    if !empty(sub) {
        e.sub = shift(sub, offset);
    }
    e.paint_bars(&target(dc), &TOOLS.map(button), dpi(bar), true, true, false);
    e.main = main;
    e.sub = sub;
    true
}

impl Overlay {
    pub(super) unsafe fn enter_live(&mut self, bar: HWND) {
        qk_forget_capture_window(0, self.hwnd);
        KillTimer(self.hwnd, HOVER_TIMER);
        self.live_bar = bar;
        self.editor.reset_cover_mode();
        self.editor.tool = 0;
        self.editor.selected = -1;
        self.editor.hover_main = -1;
        self.editor.hover_sub = -1;
        self.dim = Bitmap::default();
        GdiFlush();
        self.buffer.pixels_mut().fill(0);
        self.layout();
        self.render_ink();
        ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
        ShowWindow(bar, SW_SHOWNOACTIVATE);
        SetWindowPos(
            bar,
            HWND_TOPMOST,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        );
    }
    pub(super) fn live_layout(&mut self) {
        unsafe {
            let hwnd = self.hwnd;
            let bar = self.live_bar;
            let pass = self.editor.tool == 0;
            let mut style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 | WS_EX_LAYERED;
            if pass {
                style |= WS_EX_TRANSPARENT;
                self.editor.selected = -1;
            } else {
                style &= !WS_EX_TRANSPARENT;
            }
            SetWindowLongW(hwnd, GWL_EXSTYLE, style as i32);
            let d = dpi(bar);
            let px = |n| scale(n, d);
            let mut b = EMPTY;
            GetWindowRect(bar, &mut b);
            let tools = crate::recording::tools_rect(d);
            let w = crate::recording::bar_width(d);
            let h = px(40);
            let sub_width = crate::toolbar::sub_toolbar_width(self.editor.tool, d);
            let extra = if sub_width == 0 { 0 } else { px(34) + px(5) };
            let bounds = monitor(origin(b), true).unwrap_or(self.virtual_bounds);
            let y = b.top.min(bounds.bottom - h - extra).max(bounds.top);
            let x = b.left.min(bounds.right - w).max(bounds.left);
            SetWindowPos(bar, HWND_TOPMOST, x, y, w, h + extra, SWP_NOACTIVATE);
            let region = CreateRoundRectRgn(0, 0, w + 1, h + 1, px(16), px(16));
            if extra > 0 {
                let sub = CreateRoundRectRgn(
                    w - sub_width,
                    h + px(5),
                    w + 1,
                    h + extra + 1,
                    px(14),
                    px(14),
                );
                CombineRgn(region, region, sub, RGN_OR);
                DeleteObject(sub);
            }
            if SetWindowRgn(bar, region, 1) == 0 {
                DeleteObject(region);
            }
            let mut p = point(x, y);
            ScreenToClient(hwnd, &mut p);
            self.editor.main = shift(tools, p);
            self.editor.sub = if extra > 0 {
                rect(p.x + w - sub_width, p.y + h + px(5), sub_width, px(34))
            } else {
                EMPTY
            };
            if !pass {
                SetForegroundWindow(hwnd);
                SetFocus(hwnd);
                SetWindowPos(
                    bar,
                    HWND_TOPMOST,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                );
            }
            redraw(bar);
        }
    }
    pub(super) fn paint_live(&mut self) {
        validate_paint(self.hwnd);
        unsafe {
            self.render_ink();
        }
        let e = &self.editor;
        let state = (
            e.tool,
            e.hover_main,
            e.hover_sub,
            e.cover_paint(),
            e.swatch(),
            e.current_size(),
            !e.marks.0.is_empty(),
        );
        if self.live_ui != Some(state) {
            self.live_ui = Some(state);
            redraw(self.live_bar);
        }
    }
    unsafe fn render_ink(&mut self) {
        let r = self.selected();
        let dc = self.buffer.dc;
        // A one-alpha background accepts mouse input only while drawing.
        // Fully transparent pixels and WS_EX_TRANSPARENT pass clicks through,
        // including clicks on existing marks after deselecting the tool.
        let stride = self.buffer.w as usize;
        let rows = r.top as usize * stride..r.bottom as usize * stride;
        let columns = r.left as usize..r.right as usize;
        GdiFlush();
        let bg = if self.editor.tool == 0 { 0 } else { 0x01000000 };
        for row in self.buffer.pixels_mut()[rows.clone()].chunks_exact_mut(stride) {
            row[columns.clone()].fill(bg);
        }
        if !self.editor.marks.0.is_empty() || self.editor.drawing {
            let draw = crate::annotations::Draw {
                dc,
                source: source(&self.snapshot),
                origin: ZERO,
                clip: &r,
                region: ptr::null_mut(),
                zoom: 1.,
                preview: true,
            };
            if crate::annotations::paint_live_marks(
                &self.editor.marks,
                &draw,
                self.editor.drawing,
                self.buffer.pixels,
            )
            .is_none()
            {
                PostMessageW(self.owner, WM_COMMAND, crate::recording::STOP, 0);
                return;
            }
        }
        if self.editor.text.active() {
            let saved = SaveDC(dc);
            IntersectClipRect(dc, r.left, r.top, r.right, r.bottom);
            self.editor.paint_text(dc, 1., dpi(self.hwnd));
            RestoreDC(dc, saved);
            GdiFlush();
            // The text editing UI uses a GDI device context, which clears alpha.
            for row in self.buffer.pixels_mut()[rows].chunks_exact_mut(stride) {
                for pixel in &mut row[columns.clone()] {
                    if *pixel >> 24 == 0 {
                        *pixel |= 0xff000000;
                    }
                }
            }
        }
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        if UpdateLayeredWindow(
            self.hwnd,
            ptr::null_mut(),
            &origin(self.virtual_bounds),
            &size(self.virtual_bounds),
            dc,
            &ZERO,
            0,
            &blend,
            ULW_ALPHA,
        ) == 0
        {
            ShowWindow(self.hwnd, SW_HIDE);
            PostMessageW(self.owner, WM_COMMAND, crate::recording::STOP, 0);
        }
    }
}
