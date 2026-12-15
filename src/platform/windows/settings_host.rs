use super::settings_window::WindowsSettings;
use crate::{
    export,
    settings::{hotkey_label, Hotkey},
    settings_ui::{Action, Outcome, SettingsUi},
};
use egui::{
    pos2, vec2, Context, CursorIcon, Event, ImeEvent, Key, Modifiers, PointerButton, RawInput,
};
use egui_software_backend::{BufferMutRef, ColorFieldOrder, EguiSoftwareRender};
use std::{
    cell::{Cell, RefCell},
    mem::{size_of, zeroed},
    ptr,
    rc::Rc,
    sync::{Arc, OnceLock},
    time::Instant,
};
use windows_sys::{
    core::w,
    Win32::{
        Foundation::{
            GetLastError, ERROR_CLASS_ALREADY_EXISTS, HINSTANCE, HWND, LPARAM, POINT, RECT, WPARAM,
        },
        Graphics::Gdi::*,
        System::{DataExchange::*, Memory::*, Ole::CF_UNICODETEXT},
        UI::{
            Controls::WM_MOUSELEAVE,
            HiDpi::*,
            Input::{Ime::*, KeyboardAndMouse::*},
            WindowsAndMessaging::*,
        },
    },
};

const CLASS: *const u16 = w!("QingKuang.Settings.Egui");
fn title(language: crate::settings_ui::Language) -> *const u16 {
    if language == crate::settings_ui::Language::En {
        w!("QingKuang · Settings")
    } else {
        w!("轻框 · 设置")
    }
}
const REPAINT: usize = 1;
const STYLE: u32 = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_THICKFRAME | WS_MINIMIZEBOX;
const EX_STYLE: u32 = WS_EX_APPWINDOW;

thread_local! {
    static ACTIVE: Cell<HWND> = const { Cell::new(ptr::null_mut()) };
}

struct Window {
    backend: WindowsSettings,
    ui: SettingsUi,
    ctx: Context,
    painter: EguiSoftwareRender,
    pixels: Vec<[u8; 4]>,
    events: Vec<Event>,
    started: Instant,
    cursor: CursorIcon,
    tracking: bool,
    mouse_button: Option<PointerButton>,
    pointer: egui::Pos2,
    suppress_character: bool,
    high_surrogate: Option<u16>,
    ime_active: bool,
    #[cfg(test)]
    text_caret: Option<egui::Rect>,
}

fn fonts(ctx: &Context) {
    // The settings window only uses proportional text. Keep a bundled
    // Latin fallback for stripped-down Windows installations and use the
    // system's CJK and symbol coverage rather than packaging fonts twice.
    static FONTS: OnceLock<egui::FontDefinitions> = OnceLock::new();
    let fonts = FONTS.get_or_init(|| {
        let mut defs = egui::FontDefinitions::empty();
        let mut register = |name: &str, data: egui::FontData| {
            defs.font_data.insert(name.to_owned(), Arc::new(data));
            for family in defs.families.values_mut() {
                family.push(name.to_owned());
            }
        };
        if let Some(dir) = std::env::var_os("WINDIR") {
            let folder = std::path::PathBuf::from(dir).join("Fonts");
            for (name, files) in [
                ("latin", &["segoeui.ttf", "arial.ttf"][..]),
                (
                    "cjk",
                    &["msyh.ttc", "simhei.ttf", "simsun.ttc", "msjh.ttc"][..],
                ),
                ("symbols", &["seguisym.ttf"][..]),
            ] {
                if let Some(bytes) = files
                    .iter()
                    .find_map(|file| std::fs::read(folder.join(file)).ok())
                {
                    register(name, egui::FontData::from_owned(bytes));
                }
            }
        }
        register(
            "fallback",
            egui::FontData::from_static(epaint_default_fonts::UBUNTU_LIGHT),
        );
        defs
    });
    ctx.set_fonts(fonts.clone());
}
fn dpi(hwnd: HWND) -> u32 {
    match unsafe { GetDpiForWindow(hwnd) } {
        0 => 96,
        dpi => dpi,
    }
}

fn logical_point(lp: LPARAM, dpi: u32) -> egui::Pos2 {
    let ratio = 96. / dpi as f32;
    pos2(
        f32::from(lp as i16) * ratio,
        f32::from((lp >> 16) as i16) * ratio,
    )
}

fn modifiers() -> Modifiers {
    let pressed = |key| unsafe { GetKeyState(i32::from(key)) < 0 };
    let ctrl = pressed(VK_CONTROL);
    Modifiers {
        alt: pressed(VK_MENU),
        ctrl,
        shift: pressed(VK_SHIFT),
        command: ctrl,
        mac_cmd: false,
    }
}

fn key(vk: u16) -> Option<Key> {
    let name = match vk {
        VK_LEFT => "ArrowLeft",
        VK_UP => "ArrowUp",
        VK_RIGHT => "ArrowRight",
        VK_DOWN => "ArrowDown",
        VK_ESCAPE => "Escape",
        VK_TAB => "Tab",
        VK_BACK => "Backspace",
        VK_RETURN => "Enter",
        VK_SPACE => "Space",
        VK_INSERT => "Insert",
        VK_DELETE => "Delete",
        VK_HOME => "Home",
        VK_END => "End",
        VK_PRIOR => "PageUp",
        VK_NEXT => "PageDown",
        0x30..=0x39 | 0x41..=0x5a => return Key::from_name(&char::from(vk as u8).to_string()),
        VK_F1..=VK_F24 => return Key::from_name(&format!("F{}", vk - VK_F1 + 1)),
        _ => return None,
    };
    Key::from_name(name)
}

unsafe fn clipboard_text(hwnd: HWND) -> Option<String> {
    if OpenClipboard(hwnd) == 0 {
        return None;
    }
    let handle = GetClipboardData(u32::from(CF_UNICODETEXT));
    let text = if handle.is_null() {
        None
    } else {
        let size = GlobalSize(handle) / size_of::<u16>();
        let address = GlobalLock(handle).cast::<u16>();
        if address.is_null() {
            None
        } else {
            let units = std::slice::from_raw_parts(address, size.min(isize::MAX as usize / 2));
            let end = units
                .iter()
                .position(|&unit| unit == 0)
                .unwrap_or(units.len());
            let text = String::from_utf16_lossy(&units[..end]);
            GlobalUnlock(handle);
            Some(text)
        }
    };
    CloseClipboard();
    text
}

unsafe fn ime_text(ime: HIMC, kind: u32) -> String {
    let size = ImmGetCompositionStringW(ime, kind, ptr::null_mut(), 0);
    if size <= 0 {
        return String::new();
    }
    let mut units = vec![0u16; (size as usize).div_ceil(2)];
    let read = ImmGetCompositionStringW(ime, kind, units.as_mut_ptr().cast(), size as u32);
    units.truncate(read.max(0) as usize / 2);
    String::from_utf16_lossy(&units)
}

impl Window {
    fn new(backend: WindowsSettings) -> Self {
        let ctx = Context::default();
        let mut theme = egui::Visuals::light();
        theme.weak_text_color = Some(egui::Color32::from_rgb(93, 105, 118));
        ctx.set_visuals(theme);
        fonts(&ctx);
        let ui = SettingsUi::new(&backend);
        Self {
            backend,
            ui,
            ctx,
            painter: EguiSoftwareRender::new(ColorFieldOrder::Bgra),
            pixels: Vec::new(),
            events: Vec::new(),
            started: Instant::now(),
            cursor: CursorIcon::Default,
            tracking: false,
            mouse_button: None,
            pointer: pos2(0., 0.),
            suppress_character: false,
            high_surrogate: None,
            ime_active: false,
            #[cfg(test)]
            text_caret: None,
        }
    }

    fn key_event(&mut self, hwnd: HWND, vk: u16, pressed: bool, repeat: bool) {
        let mods = modifiers();
        if pressed {
            self.suppress_character = false;
        }
        if self.ui.recording() {
            if !pressed
                || repeat
                || matches!(
                    vk,
                    VK_SHIFT
                        | VK_CONTROL
                        | VK_MENU
                        | VK_LWIN
                        | VK_RWIN
                        | VK_LSHIFT
                        | VK_RSHIFT
                        | VK_LCONTROL
                        | VK_RCONTROL
                        | VK_LMENU
                        | VK_RMENU
                        | VK_PROCESSKEY
                )
            {
                return;
            }
            self.suppress_character = true;
            let windows = unsafe {
                GetKeyState(i32::from(VK_LWIN)) < 0 || GetKeyState(i32::from(VK_RWIN)) < 0
            };
            let mode = |active, mask| if active { mask } else { 0 };
            let flags = mode(mods.ctrl, MOD_CONTROL)
                | mode(mods.shift, MOD_SHIFT)
                | mode(mods.alt, MOD_ALT)
                | mode(windows, MOD_WIN);
            let label = match (vk, flags) {
                (VK_ESCAPE, 0) => None,
                (VK_BACK, 0) => Some("none".into()),
                _ => {
                    let label = hotkey_label(Hotkey {
                        mods: flags,
                        vk: vk.into(),
                    });
                    if label == "none" {
                        return;
                    }
                    Some(label)
                }
            };
            self.ui.record_shortcut(label);
            return;
        }
        if pressed && !mods.alt {
            let clipboard = match (vk, mods.ctrl, mods.shift) {
                (0x43 | VK_INSERT, true, false) => Some(Event::Copy),
                (0x58, true, false) | (VK_DELETE, false, true) => Some(Event::Cut),
                (0x56, true, false) | (VK_INSERT, false, true) => unsafe {
                    clipboard_text(hwnd).map(Event::Paste)
                },
                _ => None,
            };
            if let Some(event) = clipboard {
                self.events.push(event);
                return;
            }
        }
        if let Some(key) = key(vk) {
            self.events.push(Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat,
                modifiers: mods,
            });
        }
    }

    fn character(&mut self, unit: u16) {
        if self.suppress_character || self.ui.recording() || self.ime_active {
            return;
        }
        if (0xd800..=0xdbff).contains(&unit) {
            self.high_surrogate = Some(unit);
            return;
        }
        let pair = [self.high_surrogate.take().unwrap_or(0), unit];
        for ch in char::decode_utf16(pair.into_iter().filter(|&u| u != 0)).filter_map(Result::ok) {
            if !ch.is_control() {
                self.events.push(Event::Text(ch.to_string()));
            }
        }
    }

    unsafe fn paint(&mut self, hwnd: HWND, dc: HDC) -> Outcome {
        let mut client: RECT = zeroed();
        GetClientRect(hwnd, &mut client);
        let (w, h) = (client.right, client.bottom);
        if w <= 0 || h <= 0 || dc.is_null() {
            return Outcome::Open;
        }
        let ratio = dpi(hwnd) as f32 / 96.;
        // A synchronous Win32 focus message can arrive during window creation
        // or while state is borrowed. Read the actual keyboard focus each paint.
        let focused = GetFocus() == hwnd;
        let mut input = RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                pos2(0., 0.),
                vec2(w as f32 / ratio, h as f32 / ratio),
            )),
            time: Some(self.started.elapsed().as_secs_f64()),
            modifiers: modifiers(),
            focused,
            events: std::mem::take(&mut self.events),
            ..RawInput::default()
        };
        if let Some(viewport) = input.viewports.get_mut(&egui::ViewportId::ROOT) {
            viewport.native_pixels_per_point = Some(ratio);
            viewport.focused = Some(focused);
        }
        self.ui.refresh_ocr(&self.backend);
        let language = self.ui.draft.language;
        let mut action = Action::None;
        let output = self.ctx.run_ui(input, |root| {
            let chosen = self.ui.show(root);
            if action == Action::None {
                action = chosen;
            }
        });
        if self.ui.draft.language != language {
            SetWindowTextW(hwnd, title(self.ui.draft.language));
        }
        match action {
            Action::Cancel => return Outcome::Close,
            Action::Save if self.ui.save(&self.backend) == Outcome::Close => return Outcome::Close,
            Action::Download => self.ui.download(&self.backend),
            _ => {}
        }
        self.cursor = output.platform_output.cursor_icon;
        for command in output.platform_output.commands {
            match command {
                egui::OutputCommand::CopyText(text) => {
                    export::copy_text(hwnd, &text.encode_utf16().collect::<Vec<_>>());
                }
                egui::OutputCommand::OpenUrl(url)
                    if url.url == env!("CARGO_PKG_REPOSITORY")
                        && url.url.starts_with("https://github.com/ScalarCore/") =>
                {
                    let target: Vec<_> = url.url.encode_utf16().chain([0]).collect();
                    windows_sys::Win32::UI::Shell::ShellExecuteW(
                        hwnd,
                        w!("open"),
                        target.as_ptr(),
                        ptr::null(),
                        ptr::null(),
                        SW_SHOWNORMAL,
                    );
                }
                _ => {}
            }
        }
        #[cfg(test)]
        {
            self.text_caret = output
                .platform_output
                .ime
                .as_ref()
                .map(|ime| ime.cursor_rect);
        }
        if let Some(target) = output.platform_output.ime {
            let ime = ImmGetContext(hwnd);
            if !ime.is_null() {
                let mut form: CANDIDATEFORM = zeroed();
                form.dwStyle = CFS_CANDIDATEPOS;
                form.ptCurrentPos = POINT {
                    x: (target.cursor_rect.left() * ratio) as i32,
                    y: (target.cursor_rect.bottom() * ratio) as i32,
                };
                ImmSetCandidateWindow(ime, &form);
                ImmReleaseContext(hwnd, ime);
            }
        }
        let dimensions = (w as usize, h as usize);
        self.pixels.resize(dimensions.0 * dimensions.1, [255; 4]);
        self.pixels.fill([255; 4]);
        let mut buffer = BufferMutRef::new(&mut self.pixels, dimensions.0, dimensions.1);
        let meshes = self.ctx.tessellate(output.shapes, output.pixels_per_point);
        self.painter.render(
            &mut buffer,
            &meshes,
            &output.textures_delta,
            output.pixels_per_point,
        );

        let mut bitmap: BITMAPINFO = zeroed();
        bitmap.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
        bitmap.bmiHeader.biWidth = w;
        bitmap.bmiHeader.biHeight = -h;
        bitmap.bmiHeader.biPlanes = 1;
        bitmap.bmiHeader.biBitCount = 32;
        StretchDIBits(
            dc,
            0,
            0,
            w,
            h,
            0,
            0,
            w,
            h,
            self.pixels.as_ptr().cast(),
            &bitmap,
            DIB_RGB_COLORS,
            SRCCOPY,
        );
        KillTimer(hwnd, REPAINT);
        let delay = output
            .viewport_output
            .get(&egui::ViewportId::ROOT)
            .map(|viewport| viewport.repaint_delay);
        if action != Action::None {
            SetTimer(hwnd, REPAINT, 16, None);
        } else if let Some(delay) = delay.filter(|delay| *delay != std::time::Duration::MAX) {
            SetTimer(
                hwnd,
                REPAINT,
                delay.as_millis().clamp(16, i32::MAX as u128) as u32,
                None,
            );
        }
        Outcome::Open
    }
}

unsafe extern "system" fn procedure(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> isize {
    if msg == WM_NCCREATE {
        let creation = &*(lp as *const CREATESTRUCTW);
        Rc::increment_strong_count(creation.lpCreateParams as *const RefCell<Window>);
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, creation.lpCreateParams as isize);
        return 1;
    }
    let raw = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const RefCell<Window>;
    if raw.is_null() {
        return DefWindowProcW(hwnd, msg, wp, lp);
    }
    if msg == WM_NCDESTROY {
        crate::capture_host::finish_preview(hwnd, true);
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
        ACTIVE.with(|active| {
            if active.get() == hwnd {
                active.set(ptr::null_mut());
            }
        });
        drop(Rc::from_raw(raw));
        return DefWindowProcW(hwnd, msg, wp, lp);
    }
    if msg == WM_CLOSE {
        DestroyWindow(hwnd);
        return 0;
    }
    if msg == WM_ERASEBKGND {
        return 1;
    }
    Rc::increment_strong_count(raw);
    let window = Rc::from_raw(raw);
    if msg == WM_PAINT {
        let mut paint: PAINTSTRUCT = zeroed();
        let dc = BeginPaint(hwnd, &mut paint);
        let outcome = window
            .try_borrow_mut()
            .ok()
            .map(|mut state| state.paint(hwnd, dc));
        EndPaint(hwnd, &paint);
        if outcome == Some(Outcome::Close) {
            DestroyWindow(hwnd);
        }
        return 0;
    }
    if msg == WM_PRINTCLIENT {
        if let Ok(mut state) = window.try_borrow_mut() {
            state.paint(hwnd, wp as HDC);
        }
        return 0;
    }
    if msg == WM_DPICHANGED {
        let suggested = &*(lp as *const RECT);
        SetWindowPos(
            hwnd,
            ptr::null_mut(),
            suggested.left,
            suggested.top,
            suggested.right - suggested.left,
            suggested.bottom - suggested.top,
            SWP_NOZORDER | SWP_NOACTIVATE,
        );
        InvalidateRect(hwnd, ptr::null(), 0);
        return 0;
    }
    if msg == WM_GETMINMAXINFO {
        let info = &mut *(lp as *mut MINMAXINFO);
        let factor = dpi(hwnd) as i32;
        info.ptMinTrackSize.x = 410 * factor / 96;
        info.ptMinTrackSize.y = 335 * factor / 96;
        return 0;
    }
    let Ok(mut state) = window.try_borrow_mut() else {
        return DefWindowProcW(hwnd, msg, wp, lp);
    };
    match msg {
        WM_TIMER if wp == REPAINT => {
            KillTimer(hwnd, REPAINT);
        }
        WM_SIZE => {}
        WM_SETFOCUS | WM_KILLFOCUS => {
            let focused = msg == WM_SETFOCUS;
            state.events.push(Event::WindowFocused(focused));
            if !focused {
                state.ui.record_shortcut(None);
                state.ime_active = false;
            }
        }
        WM_MOUSEMOVE => {
            if !state.tracking {
                state.tracking = TrackMouseEvent(&mut TRACKMOUSEEVENT {
                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                }) != 0;
            }
            let pos = logical_point(lp, dpi(hwnd));
            state.pointer = pos;
            state.events.push(Event::PointerMoved(pos));
        }
        WM_MOUSELEAVE => {
            state.tracking = false;
            if state.mouse_button.is_none() {
                state.events.push(Event::PointerGone);
            }
        }
        WM_LBUTTONDOWN | WM_LBUTTONUP | WM_LBUTTONDBLCLK | WM_RBUTTONDOWN | WM_RBUTTONUP
        | WM_RBUTTONDBLCLK => {
            let pressed = matches!(
                msg,
                WM_LBUTTONDOWN | WM_LBUTTONDBLCLK | WM_RBUTTONDOWN | WM_RBUTTONDBLCLK
            );
            let button = if matches!(msg, WM_LBUTTONDOWN | WM_LBUTTONDBLCLK | WM_LBUTTONUP) {
                PointerButton::Primary
            } else {
                PointerButton::Secondary
            };
            let pos = logical_point(lp, dpi(hwnd));
            state.pointer = pos;
            state.mouse_button = pressed.then_some(button);
            state.events.push(Event::PointerButton {
                pos,
                button,
                pressed,
                modifiers: modifiers(),
            });
            drop(state);
            if pressed {
                SetFocus(hwnd);
                SetCapture(hwnd);
            } else if GetCapture() == hwnd {
                ReleaseCapture();
            }
            InvalidateRect(hwnd, ptr::null(), 0);
            // Resolve egui focus before any subsequent native key message is delivered.
            UpdateWindow(hwnd);
            return 0;
        }
        WM_CAPTURECHANGED => {
            if let Some(button) = state.mouse_button.take() {
                let pos = state.pointer;
                state.events.push(Event::PointerButton {
                    pos,
                    button,
                    pressed: false,
                    modifiers: modifiers(),
                });
                state.events.push(Event::PointerGone);
            }
        }
        WM_MOUSEWHEEL | WM_MOUSEHWHEEL => {
            let amount = f32::from((wp >> 16) as i16) / 120.;
            let delta = if msg == WM_MOUSEWHEEL {
                vec2(0., amount)
            } else {
                vec2(-amount, 0.)
            };
            state.events.push(Event::MouseWheel {
                unit: egui::MouseWheelUnit::Line,
                delta,
                modifiers: modifiers(),
                phase: egui::TouchPhase::Move,
            });
        }
        WM_SETCURSOR if lp as u16 == HTCLIENT as u16 => {
            let icon = match state.cursor {
                CursorIcon::Text | CursorIcon::VerticalText => IDC_IBEAM,
                CursorIcon::PointingHand => IDC_HAND,
                _ => IDC_ARROW,
            };
            SetCursor(LoadCursorW(ptr::null_mut(), icon));
            return 1;
        }
        WM_KEYDOWN | WM_KEYUP | WM_SYSKEYDOWN | WM_SYSKEYUP => {
            let system = matches!(msg, WM_SYSKEYDOWN | WM_SYSKEYUP);
            if system && !state.ui.recording() {
                return DefWindowProcW(hwnd, msg, wp, lp);
            }
            if !state.ime_active || matches!(msg, WM_KEYUP | WM_SYSKEYUP) {
                state.key_event(
                    hwnd,
                    wp as u16,
                    matches!(msg, WM_KEYDOWN | WM_SYSKEYDOWN),
                    (lp & (1 << 30)) != 0,
                );
            }
        }
        WM_SYSCHAR if !state.ui.recording() && !state.suppress_character => {
            return DefWindowProcW(hwnd, msg, wp, lp);
        }
        WM_CHAR | WM_SYSCHAR => state.character(wp as u16),
        WM_IME_STARTCOMPOSITION => {
            if !state.ui.recording() {
                state.ime_active = true;
                state.events.push(Event::Ime(ImeEvent::Enabled));
            }
        }
        WM_IME_COMPOSITION => {
            if !state.ui.recording() {
                let ime = ImmGetContext(hwnd);
                if !ime.is_null() {
                    if lp & GCS_RESULTSTR as isize != 0 {
                        state
                            .events
                            .push(Event::Ime(ImeEvent::Commit(ime_text(ime, GCS_RESULTSTR))));
                    }
                    if lp & GCS_COMPSTR as isize != 0 {
                        state
                            .events
                            .push(Event::Ime(ImeEvent::Preedit(ime_text(ime, GCS_COMPSTR))));
                    }
                    ImmReleaseContext(hwnd, ime);
                }
            }
        }
        WM_IME_ENDCOMPOSITION => {
            if state.ime_active {
                state.ime_active = false;
                state.events.push(Event::Ime(ImeEvent::Disabled));
            }
        }
        WM_IME_SETCONTEXT => {
            return DefWindowProcW(hwnd, msg, wp, lp & !(ISC_SHOWUICOMPOSITIONWINDOW as isize))
        }
        _ => return DefWindowProcW(hwnd, msg, wp, lp),
    }
    InvalidateRect(hwnd, ptr::null(), 0);
    0
}

pub(super) fn open(instance: HINSTANCE, backend: WindowsSettings) {
    unsafe {
        let previous = ACTIVE.with(Cell::get);
        if !previous.is_null() && IsWindow(previous) != 0 {
            ShowWindow(previous, SW_RESTORE);
            SetForegroundWindow(previous);
            return;
        }
        let mut class: WNDCLASSW = zeroed();
        class.lpfnWndProc = Some(procedure);
        class.style = CS_DBLCLKS;
        class.hInstance = instance;
        class.lpszClassName = CLASS;
        class.hCursor = LoadCursorW(ptr::null_mut(), IDC_ARROW);
        if RegisterClassW(&class) == 0 && GetLastError() != ERROR_CLASS_ALREADY_EXISTS {
            return;
        }
        let state = Rc::new(RefCell::new(Window::new(backend)));
        let mut cursor = POINT { x: 0, y: 0 };
        GetCursorPos(&mut cursor);
        let initial_title = title(state.borrow().ui.draft.language);
        let hwnd = CreateWindowExW(
            EX_STYLE,
            CLASS,
            initial_title,
            STYLE,
            cursor.x,
            cursor.y,
            520,
            565,
            ptr::null_mut(),
            ptr::null_mut(),
            instance,
            Rc::as_ptr(&state).cast(),
        );
        if hwnd.is_null() {
            return;
        }
        ACTIVE.with(|active| active.set(hwnd));
        let factor = dpi(hwnd) as i32;
        let mut bounds = RECT {
            left: 0,
            top: 0,
            right: 520 * factor / 96,
            bottom: 610 * factor / 96,
        };
        AdjustWindowRectExForDpi(&mut bounds, STYLE, 0, EX_STYLE, dpi(hwnd));
        let mut monitor: MONITORINFO = zeroed();
        monitor.cbSize = size_of::<MONITORINFO>() as u32;
        if GetMonitorInfoW(
            MonitorFromPoint(cursor, MONITOR_DEFAULTTONEAREST),
            &mut monitor,
        ) != 0
        {
            let work = monitor.rcWork;
            let w = (bounds.right - bounds.left).min(work.right - work.left);
            let h = (bounds.bottom - bounds.top).min(work.bottom - work.top);
            SetWindowPos(
                hwnd,
                ptr::null_mut(),
                (work.left + work.right - w) / 2,
                (work.top + work.bottom - h) / 2,
                w,
                h,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
        ShowWindow(hwnd, SW_SHOW);
        SetForegroundWindow(hwnd);
    }
}

#[cfg(not(test))]
pub(super) fn active_window() -> HWND {
    ACTIVE.get()
}
pub(super) fn close() {
    let hwnd = ACTIVE.with(Cell::get);
    if !hwnd.is_null() {
        unsafe {
            DestroyWindow(hwnd);
        }
    }
}

pub(super) fn record_global_shortcut(label: String) -> bool {
    let hwnd = ACTIVE.with(Cell::get);
    if hwnd.is_null() || unsafe { GetForegroundWindow() } != hwnd {
        return false;
    }
    let raw = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *const RefCell<Window>;
    let Some(window) = (unsafe { raw.as_ref() }) else {
        return false;
    };
    let Ok(mut state) = window.try_borrow_mut() else {
        return false;
    };
    if !state.ui.recording() {
        return false;
    }
    state.ui.record_shortcut(Some(label));
    unsafe {
        InvalidateRect(hwnd, ptr::null(), 0);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{settings, settings_ui::Language, settings_window::qk_open_settings};
    use windows_sys::Win32::{
        Foundation::GENERIC_ALL,
        System::{
            LibraryLoader::GetModuleHandleW,
            StationsAndDesktops::{
                CloseDesktop, CreateDesktopW, GetThreadDesktop, SetThreadDesktop,
            },
            Threading::GetCurrentThreadId,
        },
    };

    #[test]
    fn settings_window_switches_languages_and_reloads_on_private_desktop() {
        use crate::platform::windows::shortcuts;
        let _keys = shortcuts::TEST_LOCK.lock().unwrap();
        unsafe {
            let previous = GetThreadDesktop(GetCurrentThreadId());
            let name = format!("QingKuang.SettingsTest.{}", std::process::id());
            let file = std::env::temp_dir().join(format!("{name}.ini"));
            std::fs::File::create_new(&file).unwrap();
            std::fs::write(
                &file,
                "api_key=legacy-test\nmodel=legacy-model\nopenai_api_key=second-test\n",
            )
            .unwrap();
            settings::TEST_PATH.with(|p| *p.borrow_mut() = Some(file.clone()));
            let name: Vec<_> = name.encode_utf16().chain([0]).collect();
            let desktop = CreateDesktopW(
                name.as_ptr(),
                ptr::null(),
                ptr::null(),
                0,
                GENERIC_ALL,
                ptr::null(),
            );
            assert!(!desktop.is_null() && SetThreadDesktop(desktop) != 0);
            let instance = GetModuleHandleW(ptr::null());
            let open_window = || {
                qk_open_settings(instance, ptr::null_mut());
                let hwnd = ACTIVE.with(Cell::get);
                assert!(!hwnd.is_null());
                UpdateWindow(hwnd);
                hwnd
            };
            let hwnd = open_window();
            let raw = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const RefCell<Window>;
            assert_eq!((*raw).borrow().ui.draft.language, Language::Zh);
            let mut area: RECT = zeroed();
            GetClientRect(hwnd, &mut area);
            let d = dpi(hwnd) as i32;
            let click = |x: i32, y: i32| {
                let at = (x | y << 16) as isize;
                for msg in [WM_MOUSEMOVE, WM_LBUTTONDOWN, WM_LBUTTONUP] {
                    SendMessageW(hwnd, msg, 0, at);
                    UpdateWindow(hwnd);
                }
            };
            click(area.right - 50 * d / 96, 25 * d / 96);
            assert_eq!((*raw).borrow().ui.draft.language, Language::En);
            InvalidateRect(hwnd, ptr::null(), 0);
            UpdateWindow(hwnd);
            {
                let mut host = (*raw).borrow_mut();
                host.ui.switch_provider(crate::provider::Provider::OpenAI);
                assert_eq!(host.ui.draft.api_key, "second-test");
                host.ui.draft.model = "test-model".into();
                host.ui.draft.api_key.clear();
            }
            InvalidateRect(hwnd, ptr::null(), 0);
            UpdateWindow(hwnd);
            let redraw = || {
                InvalidateRect(hwnd, ptr::null(), 0);
                UpdateWindow(hwnd);
            };
            let assert_caret = || {
                let host = (*raw).borrow();
                let caret = host
                    .text_caret
                    .expect("API Key must have an insertion point");
                let scale = d as f32 / 96.0;
                let x = (caret.center().x * scale).round() as usize;
                let y = (caret.center().y * scale).round() as usize;
                let stride = area.right as usize;
                assert!(
                    (x.saturating_sub(2)..=x + 2).any(|x| {
                        let [b, g, r, _] = host.pixels[y * stride + x];
                        r < 45 && g > 65 && g > b
                    }),
                    "insertion point must be painted, not just focused"
                );
            };
            let area_key = (*raw)
                .borrow()
                .ui
                .key_field_rect
                .expect("API Key is visible");
            let x = (area_key.center().x * d as f32 / 96.0) as i32;
            let y = (area_key.center().y * d as f32 / 96.0) as i32;
            let at = (x | y << 16) as isize;
            click(x, y);
            assert_caret();
            SendMessageW(hwnd, WM_LBUTTONDBLCLK, 0, at);
            SendMessageW(hwnd, WM_LBUTTONUP, 0, at);
            // Advance to the old caret's invisible phase without waiting in the test.
            (*raw).borrow_mut().started -= std::time::Duration::from_millis(700);
            redraw();
            assert_caret();
            SendMessageW(hwnd, WM_CHAR, 'T' as usize, 0);
            redraw();
            assert_eq!((*raw).borrow().ui.draft.api_key, "T");
            let click_rect = |index: usize| {
                let pos = (*raw).borrow().ui.shortcut_rects[index].unwrap().center();
                click(
                    (pos.x * d as f32 / 96.) as i32,
                    (pos.y * d as f32 / 96.) as i32,
                );
            };
            click_rect(0);
            (*raw).borrow_mut().started -= std::time::Duration::from_millis(300);
            redraw();
            click_rect(1);
            assert!((*raw).borrow().ui.recording());
            SendMessageW(hwnd, WM_KEYDOWN, VK_F8 as usize, 0);
            SendMessageW(hwnd, WM_KEYUP, VK_F8 as usize, 0);
            redraw();
            assert_eq!((*raw).borrow().ui.draft.local_keys[0], "F8");
            click(area.right - 56 * d / 96, area.bottom - 27 * d / 96);
            assert_eq!(IsWindow(hwnd), 0);
            let reopened = open_window();
            let raw = GetWindowLongPtrW(reopened, GWLP_USERDATA) as *const RefCell<Window>;
            assert_eq!((*raw).borrow().ui.draft.language, Language::En);
            assert_eq!(
                (*raw).borrow().ui.draft.provider,
                crate::provider::Provider::OpenAI
            );
            assert_eq!((*raw).borrow().ui.draft.model, "test-model");
            let saved = settings::read();
            assert_eq!(settings::lookup(&saved, "language"), "en");
            assert_eq!(settings::lookup(&saved, "key_color"), "F8");
            assert_eq!((*raw).borrow().ui.draft.local_keys[0], "F8");
            assert_eq!(
                shortcuts::resolve(VK_F8 as usize, shortcuts::HOVER),
                Some(shortcuts::Action::Color)
            );
            assert_eq!(
                shortcuts::resolve(VK_F8 as usize, shortcuts::SELECTED),
                None
            );
            shortcuts::initialize("");
            assert_eq!(settings::lookup(&saved, "api_key"), "legacy-test");
            assert_eq!(settings::lookup(&saved, "model"), "legacy-model");
            assert_eq!(settings::lookup(&saved, "openai_api_key"), "T");
            close();
            settings::set_language(Language::Zh);
            settings::TEST_PATH.with(|p| *p.borrow_mut() = None);
            std::fs::remove_file(file).unwrap();
            SetThreadDesktop(previous);
            CloseDesktop(desktop);
        }
    }
}
