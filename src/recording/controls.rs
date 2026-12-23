use super::{dimensions, outline, record, save, tr, AudioSwitch, Outcome};
use crate::{
    platform::windows::shortcuts::{self, Action},
    scroll_window::scale,
    settings::hotkey,
};
use std::{
    cell::{Cell, RefCell},
    mem::{size_of, zeroed},
    ptr,
    sync::{
        mpsc::{channel, Sender},
        Arc,
    },
    thread::{self, JoinHandle},
    time::Instant,
};
use windows_sys::{
    core::w,
    Win32::{
        Foundation::{
            GetLastError, ERROR_CLASS_ALREADY_EXISTS, HINSTANCE, HWND, LPARAM, RECT, WPARAM,
        },
        Graphics::Gdi::*,
        UI::{HiDpi::GetDpiForWindow, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
};

pub(crate) const STOP: usize = 2006;
pub(crate) const TIMER: usize = 2007;
const CLASS: *const u16 = w!("QingKuang.Recording");
struct Session {
    bar: HWND,
    canvas: HWND,
    outline: HWND,
    key: String,
    audio: Arc<AudioSwitch>,
    audio_displayed: Option<(bool, bool)>,
    since: Instant,
    displayed: Option<(u64, bool)>,
    tx: Option<Sender<()>>,
    worker: JoinHandle<Outcome>,
}
thread_local! {
    static SESSION: RefCell<Option<Session>> = const {RefCell::new(None)};
    static AUDIO:Cell<bool>=const{Cell::new(true)};
    static MIC_NEXT:Cell<bool>=const{Cell::new(false)};
    static PRESSED:Cell<u8>=const{Cell::new(0)};
    static SAVING: Cell<bool> = const {Cell::new(false)};
}
fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}
fn error(owner: HWND, message: &str) {
    unsafe {
        MessageBoxW(
            owner,
            wide(message).as_ptr(),
            w!("QingKuang"),
            MB_ICONERROR | MB_OK,
        );
    }
}
pub(crate) fn mic_next() -> bool {
    MIC_NEXT.get()
}
pub(crate) fn toggle_mic_next() {
    if !active() && !saving() {
        MIC_NEXT.set(!MIC_NEXT.get());
        if MIC_NEXT.get() {
            AUDIO.set(true);
        }
    }
}
pub(crate) fn audio_enabled() -> bool {
    SESSION.with_borrow(|s| s.as_ref().map_or(AUDIO.get(), |s| s.audio.state().0))
}
pub(crate) fn toggle_audio() {
    let recording = SESSION.with_borrow(|s| {
        if let Some(s) = s.as_ref() {
            if s.tx.is_some() {
                s.audio.toggle();
            }
            true
        } else {
            false
        }
    });
    if recording {
        refresh();
    } else {
        AUDIO.set(!AUDIO.get());
    }
}
pub(crate) fn active() -> bool {
    SESSION.with_borrow(|s| s.is_some())
}
pub(crate) fn saving() -> bool {
    SAVING.get()
}

// Both the tray and the stop bar send WM_COMMAND. The global hotkey and
// display changes join the same finalization path on the controller thread.
pub(crate) fn handle(owner: HWND, msg: u32, wp: WPARAM) -> bool {
    match msg {
        WM_TIMER if wp == TIMER => tick(owner),
        WM_DISPLAYCHANGE => stop(),
        WM_HOTKEY if wp == STOP => stop(),
        WM_COMMAND if wp & 0xffff == STOP => stop(),
        _ => return false,
    }
    true
}

fn stop() {
    let frame = SESSION.with_borrow_mut(|s| {
        let session = s.as_mut()?;
        let _ = session.tx.take()?.send(());
        Some((session.outline, session.canvas))
    });
    if let Some((frame, canvas)) = frame {
        unsafe {
            ShowWindow(frame, SW_HIDE);
            ShowWindow(canvas, SW_HIDE);
        }
        refresh();
    }
}
pub(crate) fn tools_rect(d: u32) -> RECT {
    let px = |n| scale(n, d);
    RECT {
        left: px(62),
        top: 0,
        right: px(62) + 2 * px(5) + 8 * px(32) + px(9),
        bottom: px(40),
    }
}
fn stop_cell(d: u32) -> RECT {
    crate::toolbar::qk_main_cell(tools_rect(d), d, 9, 1 << 6, 8)
}
pub(super) fn audio_cell(d: u32) -> RECT {
    let tools = tools_rect(d);
    RECT {
        left: tools.right,
        right: tools.right + scale(crate::toolbar::RECORD_AUDIO_CELL_WIDTH, d),
        top: 0,
        bottom: tools.bottom,
    }
}
pub(crate) fn bar_width(d: u32) -> i32 {
    audio_cell(d).right
}
unsafe extern "system" fn bar_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> isize {
    let canvas = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as HWND;
    let d = GetDpiForWindow(hwnd);
    match msg {
        WM_LBUTTONDOWN | WM_MOUSEMOVE | WM_RBUTTONUP if !canvas.is_null() => {
            let mut p = crate::platform::windows::window::lp_point(lp);
            if msg == WM_LBUTTONDOWN {
                let action = if PtInRect(&stop_cell(d), p) != 0 {
                    1
                } else if PtInRect(&audio_cell(d), p) != 0 {
                    2
                } else {
                    0
                };
                if action != 0 {
                    PRESSED.set(action);
                    SetCapture(hwnd);
                    return 0;
                }
                if p.x < tools_rect(d).left {
                    return 0;
                }
            }
            ClientToScreen(hwnd, &mut p);
            ScreenToClient(canvas, &mut p);
            SendMessageW(
                canvas,
                msg,
                wp,
                (p.x as u16 as usize | ((p.y as u16 as usize) << 16)) as isize,
            );
        }
        WM_LBUTTONUP => {
            // The selection toolbar can disappear under the initial mouse-down.
            // Never treat its orphaned button-up as a click on Stop.
            if GetCapture() == hwnd {
                let action = PRESSED.replace(0);
                ReleaseCapture();
                let p = crate::platform::windows::window::lp_point(lp);
                if action == 1 && PtInRect(&stop_cell(d), p) != 0 {
                    PostMessageW(GetWindow(hwnd, GW_OWNER), WM_COMMAND, STOP, 0);
                } else if action == 2 && PtInRect(&audio_cell(d), p) != 0 {
                    toggle_audio();
                }
            }
        }
        WM_CAPTURECHANGED => {
            PRESSED.set(0);
        }
        WM_CLOSE => {
            PostMessageW(GetWindow(hwnd, GW_OWNER), WM_COMMAND, STOP, 0);
        }
        WM_ERASEBKGND => return 1,
        WM_PAINT => {
            let mut ps = zeroed();
            let screen = BeginPaint(hwnd, &mut ps);
            let mut image = crate::scroll_window::Bitmap::default();
            if render_bar(hwnd, canvas, &mut image) {
                let r = ps.rcPaint;
                BitBlt(
                    screen,
                    r.left,
                    r.top,
                    r.right - r.left,
                    r.bottom - r.top,
                    image.dc,
                    r.left,
                    r.top,
                    SRCCOPY,
                );
            }
            EndPaint(hwnd, &ps);
        }
        _ => return DefWindowProcW(hwnd, msg, wp, lp),
    }
    0
}
// Never clear the visible window between painting the panel and the icons.
unsafe fn render_bar(hwnd: HWND, canvas: HWND, image: &mut crate::scroll_window::Bitmap) -> bool {
    let mut r = zeroed();
    GetClientRect(hwnd, &mut r);
    if canvas.is_null() || !image.make(r.right, r.bottom) {
        return false;
    }
    let dc = image.dc;
    FillRect(dc, &r, GetStockObject(WHITE_BRUSH));
    if !crate::platform::windows::overlay::paint_live_bar(canvas, hwnd, dc) {
        return false;
    }
    let px = |n| scale(n, GetDpiForWindow(hwnd));
    r.bottom = px(40);
    let font = CreateFontW(
        -px(13),
        0,
        0,
        0,
        FW_SEMIBOLD as i32,
        0,
        0,
        0,
        DEFAULT_CHARSET as u32,
        0,
        0,
        CLEARTYPE_QUALITY as u32,
        0,
        w!("Segoe UI"),
    );
    let old = SelectObject(dc, font);
    SetBkMode(dc, TRANSPARENT as i32);
    SetTextColor(dc, 0x00312921);
    let mut title = [0u16; 128];
    let n = GetWindowTextW(hwnd, title.as_mut_ptr(), 128);
    r.left = px(3);
    r.right = px(60);
    DrawTextW(
        dc,
        title.as_ptr(),
        n,
        &mut r,
        DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
    );
    SelectObject(dc, old);
    DeleteObject(font);
    GdiFlush();
    let (on, failed) =
        SESSION.with_borrow(|s| s.as_ref().map_or((AUDIO.get(), false), |s| s.audio.state()));
    draw_audio_icon(dc, GetDpiForWindow(hwnd), on, failed);
    true
}
fn draw_audio_icon(dc: HDC, dpi: u32, on: bool, failed: bool) -> Option<()> {
    use crate::gdi;
    use windows_sys::Win32::Graphics::GdiPlus::*;
    let cell = audio_cell(dpi);
    let x = (cell.left + cell.right) as f32 * 0.5;
    let y = (cell.top + cell.bottom) as f32 * 0.5;
    let unit = (dpi.max(96) as f32) / 96.;
    let color = if failed {
        0xffdc_2626
    } else if on {
        0xff12_161c
    } else {
        0xff67_7280
    };
    let graphics = gdi::canvas(dc)?;
    let pen = gdi::pen(color, 1.65 * unit)?;
    let line = |p, ax: f32, ay: f32, bx: f32, by: f32| unsafe {
        GdipDrawLine(
            graphics.ptr(),
            p,
            x + ax * unit,
            y + ay * unit,
            x + bx * unit,
            y + by * unit,
        )
    };
    let capsule = gdi::rounded(
        gdi::rect(x - 3.45 * unit, y - 9. * unit, 6.9 * unit, 12. * unit),
        3.4 * unit,
    )?;
    unsafe {
        GdipSetSmoothingMode(graphics.ptr(), SmoothingModeAntiAlias);
        GdipSetPenLineJoin(pen.ptr(), LineJoinRound);
        GdipSetPenStartCap(pen.ptr(), LineCapRound);
        GdipSetPenEndCap(pen.ptr(), LineCapRound);
        GdipDrawPath(graphics.ptr(), pen.ptr(), capsule.ptr());
        GdipDrawArc(
            graphics.ptr(),
            pen.ptr(),
            x - 6.25 * unit,
            y - 6. * unit,
            12.5 * unit,
            12.5 * unit,
            0.,
            180.,
        );
    }
    line(pen.ptr(), 0., 6.5, 0., 9.);
    line(pen.ptr(), -3.2, 9., 3.2, 9.);
    if !on || failed {
        // White separation makes the slash legible over the mic outline.
        let gap = gdi::pen(0xffff_ffff, 3.6 * unit)?;
        line(gap.ptr(), -8., 7.8, 8., -8.2);
        line(pen.ptr(), -8., 7.8, 8., -8.2);
    }
    Some(())
}

unsafe fn bar(instance: HINSTANCE, owner: HWND, r: RECT) -> HWND {
    let mut class: WNDCLASSW = zeroed();
    class.lpfnWndProc = Some(bar_proc);
    class.hInstance = instance;
    class.lpszClassName = CLASS;
    class.hCursor = LoadCursorW(ptr::null_mut(), IDC_HAND);
    if RegisterClassW(&class) == 0 && GetLastError() != ERROR_CLASS_ALREADY_EXISTS {
        return ptr::null_mut();
    }
    let mut info: MONITORINFO = zeroed();
    info.cbSize = size_of::<MONITORINFO>() as u32;
    if GetMonitorInfoW(MonitorFromRect(&r, MONITOR_DEFAULTTONEAREST), &mut info) == 0 {
        return ptr::null_mut();
    }
    let bounds = info.rcWork;
    let hwnd = CreateWindowExW(
        WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
        CLASS,
        w!("QingKuang"),
        WS_POPUP,
        bounds.left,
        bounds.top,
        1,
        1,
        owner,
        ptr::null_mut(),
        instance,
        ptr::null_mut(),
    );
    if hwnd.is_null() {
        return hwnd;
    }
    let px = |n| scale(n, GetDpiForWindow(hwnd));
    let (w, h, g) = (audio_cell(GetDpiForWindow(hwnd)).right, px(40), px(8));
    let mut x = (r.right.min(bounds.right) - w - g).max(bounds.left);
    let y = if r.bottom + g + h <= bounds.bottom {
        r.bottom + g
    } else if r.top - g - h >= bounds.top {
        r.top - g - h
    } else {
        if r.right + g + w <= bounds.right {
            x = r.right + g;
        } else if r.left - g - w >= bounds.left {
            x = r.left - g - w;
        }
        bounds.top + g
    };
    SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE);
    SetWindowPos(hwnd, HWND_TOPMOST, x, y, w, h, SWP_NOACTIVATE);
    hwnd
}
pub(crate) fn start(instance: HINSTANCE, owner: HWND, r: RECT, canvas: HWND) -> Option<HWND> {
    if active() || saving() {
        return None;
    }
    if dimensions(r).is_none() {
        error(
            owner,
            tr(
                "录制区域太小，请扩大选区。",
                "Please select a larger recording area.",
            ),
        );
        return None;
    }
    unsafe {
        let hwnd = bar(instance, owner, r);
        if hwnd.is_null() || SetTimer(owner, TIMER, 200, None) == 0 {
            if !hwnd.is_null() {
                DestroyWindow(hwnd);
            }
            error(
                owner,
                tr("无法显示录制控制条。", "Cannot display recording controls."),
            );
            return None;
        }
        let frame = outline::create(instance, owner, r);
        if frame.is_null() {
            DestroyWindow(hwnd);
            KillTimer(owner, TIMER);
            error(
                owner,
                tr("无法显示录制框。", "Cannot display recording outline."),
            );
            return None;
        }
        let audio = Arc::new(AudioSwitch::new(AUDIO.get(), MIC_NEXT.get()));
        let capture_audio = Arc::clone(&audio);
        let (tx, rx) = channel();
        let worker = thread::Builder::new().name("record".into()).spawn(move || {
            // GDI on the worker must use the overlay's physical pixel space.
            use windows_sys::Win32::UI::HiDpi::*;
            if SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2).is_null() {
                return Err(tr("无法匹配屏幕缩放。", "Cannot match display scaling.").into());
            }
            let path = save::output()?;
            let result = record(path.clone(), r, rx, &capture_audio);
            if result.is_err() && path.metadata().is_ok_and(|m| m.len() == 0) {
                let _ = std::fs::remove_file(path);
            }
            result
        });
        let Ok(worker) = worker else {
            DestroyWindow(frame);
            DestroyWindow(hwnd);
            KillTimer(owner, TIMER);
            error(owner, tr("无法启动录制。", "Cannot start recorder."));
            return None;
        };
        AUDIO.set(true);
        MIC_NEXT.set(false);
        let mut key = shortcuts::label(Action::Command(19));
        if !hotkey(&key)
            .is_some_and(|k| RegisterHotKey(owner, STOP as i32, k.mods | MOD_NOREPEAT, k.vk) != 0)
        {
            key.clear();
        }
        SESSION.set(Some(Session {
            bar: hwnd,
            canvas,
            outline: frame,
            key,
            audio,
            audio_displayed: None,
            since: Instant::now(),
            displayed: None,
            tx: Some(tx),
            worker,
        }));
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, canvas as isize);
        refresh();
        ShowWindow(frame, SW_SHOWNOACTIVATE);
        // The editor shows the bar after assigning its final layout.
        Some(hwnd)
    }
}
fn refresh() {
    refresh_at(Instant::now());
}
fn refresh_at(now: Instant) {
    let audio = SESSION.with_borrow_mut(|state| {
        let s = state.as_mut()?;
        let current = s.audio.state();
        if s.audio_displayed == Some(current) {
            return None;
        }
        s.audio_displayed = Some(current);
        Some(s.bar)
    });
    if let Some(bar) = audio {
        unsafe {
            InvalidateRect(bar, &audio_cell(GetDpiForWindow(bar)), 0);
        }
    }
    let text = SESSION.with_borrow_mut(|s| {
        s.as_mut().and_then(|s| {
            let secs = now.saturating_duration_since(s.since).as_secs();
            let stamp = (secs, s.tx.is_none());
            if s.displayed == Some(stamp) {
                return None;
            }
            s.displayed = Some(stamp);
            let label = if s.tx.is_none() {
                "…".to_owned()
            } else {
                format!("{:02}:{:02}", secs / 60, secs % 60)
            };
            Some((s.bar, label))
        })
    });
    if let Some((bar, label)) = text {
        unsafe {
            SetWindowTextW(bar, wide(&label).as_ptr());
            let d = GetDpiForWindow(bar);
            let label_rect = RECT {
                left: scale(3, d),
                top: scale(5, d),
                right: scale(60, d),
                bottom: scale(35, d),
            };
            InvalidateRect(bar, &label_rect, 0);
        }
    }
}
#[cfg(test)]
pub(crate) unsafe fn check_toolbar(bar: HWND, canvas: HWND) {
    use crate::scroll_window::Bitmap;
    let d = GetDpiForWindow(bar);
    let px = |n| scale(n, d);
    let mut image = Bitmap::default();
    let render = |image: &mut Bitmap| {
        assert!(render_bar(bar, canvas, image));
        GdiFlush();
        let pixel = |x, y| image.pixels()[(px(y) * image.w + px(x)) as usize] & 0xffffff;
        let stop = stop_cell(d);
        assert_eq!(
            image.pixels()[(px(20) * image.w + (stop.left + stop.right) / 2) as usize] & 0xffffff,
            0xdc2626
        );
        for x in [8, 60, 65, 180, 300] {
            assert_eq!(pixel(x, 3), 0xffffff);
        }
        image.pixels().to_vec()
    };
    // Exercise real Win32 handlers without moving the user's pointer.
    let audio = audio_cell(d);
    assert!(audio.left >= stop_cell(d).right && audio.right <= bar_width(d));
    let click = |x: i32, y: i32| {
        let xy = (x as u16 as usize | ((y as u16 as usize) << 16)) as isize;
        SendMessageW(bar, WM_LBUTTONDOWN, 0, xy);
        SendMessageW(bar, WM_LBUTTONUP, 0, xy);
    };
    assert!(audio_enabled(), "Recording should start with audio on");
    let icon_area = |pixels: &[u32], w: i32| -> Vec<u32> {
        pixels
            .chunks_exact(w as usize)
            .take(audio.bottom as usize)
            .flat_map(|row| {
                row[audio.left as usize..audio.right as usize]
                    .iter()
                    .copied()
            })
            .map(|p| p & 0xffffff)
            .collect()
    };
    let on = render(&mut image);
    let on = icon_area(&on, image.w);
    assert!(on.iter().any(|&p| p != 0xffffff));
    click((audio.left + audio.right) / 2, px(17));
    assert!(!audio_enabled());
    let off = render(&mut image);
    assert_ne!(on, icon_area(&off, image.w));
    click((audio.left + audio.right) / 2, px(17));
    assert!(audio_enabled());
    let restored = render(&mut image);
    assert_eq!(on, icon_area(&restored, image.w));
    let start = SESSION.with_borrow(|s| s.as_ref().unwrap().since);
    refresh_at(start);
    UpdateWindow(bar);
    let original = render(&mut image);
    if let Some(path) = std::env::var_os("QK_TOOLBAR_PREVIEW") {
        use std::os::windows::ffi::OsStrExt;
        let path: Vec<_> = path.encode_wide().chain([0]).collect();
        assert!(crate::export::encode(
            &path,
            image.pixels,
            image.w,
            image.h,
            false
        ));
    }
    // Exercise the real 200 ms polling cadence across a minute boundary.
    for tick in 1..=305 {
        refresh_at(start + std::time::Duration::from_millis(tick * 200));
        let mut dirty = zeroed();
        let changed = GetUpdateRect(bar, &mut dirty, 0) != 0;
        assert_eq!(
            changed,
            tick % 5 == 0,
            "Unexpected timer repaint at tick {tick}"
        );
        if !changed {
            continue;
        }
        assert!(
            dirty.left >= px(3) && dirty.right <= px(60),
            "Timer repainted tools"
        );
        let next = render(&mut image);
        assert_ne!(original, next);
        for (a, b) in original
            .chunks_exact(image.w as usize)
            .zip(next.chunks_exact(image.w as usize))
        {
            assert_eq!(&a[px(62) as usize..], &b[px(62) as usize..]);
        }
        UpdateWindow(bar);
    }
    refresh();
    UpdateWindow(bar);
}
fn tick(owner: HWND) {
    if SESSION.with_borrow(|s| s.as_ref().is_some_and(|s| s.worker.is_finished())) {
        shutdown(owner)
    } else {
        refresh()
    }
}
pub(crate) fn shutdown(owner: HWND) {
    stop();
    let Some(session) = SESSION.take() else {
        return;
    };
    unsafe {
        KillTimer(owner, TIMER);
        if !session.key.is_empty() {
            UnregisterHotKey(owner, STOP as i32);
        }
        DestroyWindow(session.canvas);
        DestroyWindow(session.outline);
        ShowWindow(session.bar, SW_HIDE);
        match session
            .worker
            .join()
            .unwrap_or_else(|_| Err(tr("录制异常中断。", "Recording interrupted.").into()))
        {
            Err(e) => error(owner, &e),
            Ok(path) => {
                SAVING.set(true);
                save::prompt(session.bar, &path);
                SAVING.set(false);
            }
        }
        DestroyWindow(session.bar);
    }
}
