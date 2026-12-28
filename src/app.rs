use crate::{
    capture_host, ocr_window,
    platform::windows::{overlay, pin},
    recording, scroll_window, settings_window, tray_icon, updates,
};
use std::{
    mem::{size_of, zeroed},
    ptr,
};
use windows_sys::{
    core::{w, PCWSTR},
    Win32::{
        Foundation::{
            CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE, HINSTANCE, HWND, LPARAM,
            POINT, WPARAM,
        },
        Graphics::GdiPlus::*,
        System::{Com::*, Threading::CreateMutexW},
        UI::{HiDpi::*, Shell::*, WindowsAndMessaging::*},
    },
};

const CONTROLLER: *const u16 = w!("QingKuang.Controller.V2");
const TRAY: u32 = WM_APP + 1;
const SETTINGS_CHANGED: u32 = WM_APP + 5;
const CAPTURE: usize = 2001;
const PIN_CLIPBOARD: usize = 2002;
const CLOSE_PINS: usize = 2003;
const SETTINGS: usize = 2004;
const MORE_TOOLS: usize = 2024;
const CHECK: usize = 2011;
const AUTO: usize = 2012;
const AUDIO: usize = 2010;
const RECORD_MIC_NEXT: usize = 2023;
const EXIT: usize = 2005;

struct Hooks {
    register_overlay: fn(HINSTANCE) -> bool,
    register_pins: fn(HINSTANCE) -> bool,
    create_tray_icon: fn(i32) -> HICON,
    controller_ready: fn(HWND),
    capture: fn(HINSTANCE, HWND),
    pin_clipboard: fn(HINSTANCE, HWND),
    pin_count: fn() -> i32,
    close_pins: fn(),
    close_ocr: fn(),
    close_scroll: fn(),
    ocr_message: fn(&MSG) -> bool,
    shutdown_overlay: fn(),
}

struct App<'a> {
    hooks: &'a Hooks,
    instance: HINSTANCE,
    icon: HICON,
    taskbar_created: u32,
}

impl Drop for App<'_> {
    fn drop(&mut self) {
        (self.hooks.shutdown_overlay)();
        if !self.icon.is_null() {
            unsafe {
                DestroyIcon(self.icon);
            }
        }
    }
}

struct Instance(HANDLE);
impl Drop for Instance {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.0);
        }
    }
}

struct Com(bool);
impl Drop for Com {
    fn drop(&mut self) {
        if self.0 {
            unsafe {
                CoUninitialize();
            }
        }
    }
}

struct GdiPlus(usize);
impl Drop for GdiPlus {
    fn drop(&mut self) {
        unsafe {
            GdiplusShutdown(self.0);
        }
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

use crate::settings::tr;

fn tray(app: &App<'_>, hwnd: HWND, action: u32) {
    let key = settings_window::active_label(false);
    let title = if key.is_empty() {
        tr("轻框截图 · NerionX", "QingKuang · NerionX").into()
    } else {
        format!("{} · {key} · NerionX", tr("轻框截图", "QingKuang"))
    };
    unsafe {
        let mut data: NOTIFYICONDATAW = zeroed();
        data.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
        data.hWnd = hwnd;
        data.uID = 1;
        data.uFlags = if action == NIM_ADD {
            NIF_ICON | NIF_MESSAGE | NIF_TIP
        } else {
            NIF_TIP
        };
        data.uCallbackMessage = TRAY;
        data.hIcon = app.icon;
        // Copy at most 127 UTF-16 units, preserving the trailing zero.
        for (dst, unit) in (&mut data.szTip[..127])
            .iter_mut()
            .zip(title.encode_utf16())
        {
            *dst = unit;
        }
        Shell_NotifyIconW(action, &data);
    }
}

fn menu(app: &App<'_>, hwnd: HWND) {
    unsafe {
        let menu = CreatePopupMenu();
        if menu.is_null() {
            return;
        }
        for (cmd, label, is_pin) in [
            (CAPTURE, tr("截图", "Capture screen"), false),
            (PIN_CLIPBOARD, tr("贴图剪贴板", "Pin clipboard image"), true),
        ] {
            let key = settings_window::active_label(is_pin);
            let label = if key.is_empty() {
                label.into()
            } else {
                format!("{label}\t{key}")
            };
            AppendMenuW(menu, MF_STRING, cmd, wide(&label).as_ptr());
        }
        if recording::active() {
            AppendMenuW(
                menu,
                MF_STRING,
                recording::STOP,
                wide(tr("停止录制并保存", "Stop and save recording")).as_ptr(),
            );
        }
        {
            AppendMenuW(
                menu,
                MF_STRING
                    | if recording::audio_enabled() {
                        MF_CHECKED
                    } else {
                        0
                    },
                AUDIO,
                wide(tr("录制声音", "Record audio")).as_ptr(),
            );
        }
        if !recording::active() && !recording::saving() {
            AppendMenuW(
                menu,
                MF_STRING | if recording::mic_next() { MF_CHECKED } else { 0 },
                RECORD_MIC_NEXT,
                wide(tr(
                    "下次录制改用麦克风",
                    "Use microphone for next recording",
                ))
                .as_ptr(),
            );
        }
        let enabled = if (app.hooks.pin_count)() == 0 {
            MF_GRAYED
        } else {
            0
        };
        AppendMenuW(
            menu,
            MF_STRING | enabled,
            CLOSE_PINS,
            wide(tr("关闭所有贴图", "Close all pins")).as_ptr(),
        );
        AppendMenuW(menu, MF_SEPARATOR, 0, ptr::null());
        AppendMenuW(
            menu,
            MF_STRING,
            SETTINGS,
            wide(tr("设置…", "Settings…")).as_ptr(),
        );
        AppendMenuW(
            menu,
            MF_STRING,
            MORE_TOOLS,
            wide(tr("更多工具 · NerionX", "More tools · NerionX")).as_ptr(),
        );
        AppendMenuW(menu, MF_SEPARATOR, 0, ptr::null());
        AppendMenuW(
            menu,
            MF_STRING,
            CHECK,
            wide(tr("检查更新…", "Check for updates…")).as_ptr(),
        );
        AppendMenuW(
            menu,
            MF_STRING | if updates::enabled() { MF_CHECKED } else { 0 },
            AUTO,
            wide(tr("启动时自动检查更新", "Check for updates on startup")).as_ptr(),
        );
        AppendMenuW(menu, MF_SEPARATOR, 0, ptr::null());
        AppendMenuW(menu, MF_STRING, EXIT, wide(tr("退出", "Quit")).as_ptr());
        let mut cursor: POINT = zeroed();
        GetCursorPos(&mut cursor);
        SetForegroundWindow(hwnd);
        let selected = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_RIGHTBUTTON,
            cursor.x,
            cursor.y,
            0,
            hwnd,
            ptr::null(),
        );
        DestroyMenu(menu);
        PostMessageW(hwnd, WM_NULL, 0, 0);
        if selected != 0 {
            PostMessageW(hwnd, WM_COMMAND, selected as usize, 0);
        }
    }
}

unsafe extern "system" fn controller(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> isize {
    unsafe {
        if msg == WM_NCCREATE {
            // CreateWindowExW receives a pointer to the App in run(), which
            // outlives this window and all dispatch on its owning thread.
            let params = &*(lp as *const CREATESTRUCTW);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, params.lpCreateParams as isize);
        }
        let app = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const App<'_>;
        let Some(app) = app.as_ref() else {
            return DefWindowProcW(hwnd, msg, wp, lp);
        };
        if app.taskbar_created != 0 && msg == app.taskbar_created {
            tray(app, hwnd, NIM_ADD);
            return 0;
        }
        if recording::handle(hwnd, msg, wp) {
            return 0;
        }
        // A common dialog runs a nested message loop. Do not let a hotkey
        // spawn another capture on top of it or destroy its hidden owner.
        if recording::saving() && matches!(msg, WM_HOTKEY | WM_COMMAND | TRAY | WM_CLOSE) {
            return 0;
        }
        match msg {
            WM_HOTKEY => match wp {
                1 | 2 if settings_window::record_global_shortcut(wp == 2) => {}
                1 => (app.hooks.capture)(app.instance, hwnd),
                2 => (app.hooks.pin_clipboard)(app.instance, hwnd),
                _ => {}
            },
            WM_COMMAND => match wp & 0xffff {
                CAPTURE => (app.hooks.capture)(app.instance, hwnd),
                PIN_CLIPBOARD => (app.hooks.pin_clipboard)(app.instance, hwnd),
                CLOSE_PINS => (app.hooks.close_pins)(),
                SETTINGS => settings_window::qk_open_settings(app.instance, hwnd),
                MORE_TOOLS => settings_window::open_tools(app.instance, hwnd),
                CHECK => updates::start(hwnd, false),
                AUTO => {
                    if !updates::toggle() {
                        MessageBoxW(
                            hwnd,
                            wide(tr("无法保存设置。", "Cannot save settings.")).as_ptr(),
                            w!("QingKuang"),
                            MB_ICONERROR,
                        );
                    }
                }
                AUDIO => recording::toggle_audio(),
                RECORD_MIC_NEXT => recording::toggle_mic_next(),
                EXIT => {
                    PostMessageW(hwnd, WM_CLOSE, 0, 0);
                }
                _ => {}
            },
            updates::READY => {
                if lp == 0
                    || (!recording::active() && capture_host::qk_capture_overlay_window().is_null())
                {
                    updates::report(hwnd, wp);
                }
            }
            SETTINGS_CHANGED => tray(app, hwnd, NIM_MODIFY),
            TRAY => match lp as u32 {
                WM_LBUTTONUP => (app.hooks.capture)(app.instance, hwnd),
                WM_RBUTTONUP | WM_CONTEXTMENU => menu(app, hwnd),
                _ => {}
            },
            WM_CLOSE => {
                // Show Save As while its owner and the message loop still live.
                recording::shutdown(hwnd);
                (app.hooks.close_pins)();
                DestroyWindow(hwnd);
            }
            WM_DESTROY => {
                recording::shutdown(hwnd);
                (app.hooks.close_ocr)();
                settings_window::qk_close_settings();
                (app.hooks.close_scroll)();
                tray(app, hwnd, NIM_DELETE);
                settings_window::qk_unregister_hotkeys(hwnd);
                PostQuitMessage(0);
            }
            _ => return DefWindowProcW(hwnd, msg, wp, lp),
        }
        0
    }
}

fn run(instance: HINSTANCE, hooks: &Hooks, mutex_name: PCWSTR, hotkeys: impl FnOnce(HWND)) -> i32 {
    unsafe {
        if SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) == 0 {
            // Some launchers already set process awareness. Keep both the
            // overlay and the recording worker in physical coordinates.
            SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        }
        let handle = CreateMutexW(ptr::null(), 0, mutex_name);
        if handle.is_null() {
            return 1;
        }
        let _mutex = Instance(handle);
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let hwnd = FindWindowW(CONTROLLER, ptr::null());
            if !hwnd.is_null() {
                PostMessageW(hwnd, WM_COMMAND, CAPTURE, 0);
            }
            return 0;
        }

        // Only the single running instance rewrites the settings file.
        crate::settings::migrate_secrets();
        crate::ocr_models::cleanup();

        let _com = Com(CoInitializeEx(ptr::null(), COINIT_APARTMENTTHREADED as u32) >= 0);
        let mut gdip = 0;
        let mut input: GdiplusStartupInput = zeroed();
        input.GdiplusVersion = 1;
        if GdiplusStartup(&mut gdip, &input, ptr::null_mut()) != Ok {
            return 1;
        }
        let _graphics = GdiPlus(gdip);

        let mut class: WNDCLASSW = zeroed();
        class.lpfnWndProc = Some(controller);
        class.hInstance = instance;
        class.lpszClassName = CONTROLLER;
        if RegisterClassW(&class) == 0
            || !(hooks.register_overlay)(instance)
            || !(hooks.register_pins)(instance)
        {
            return 1;
        }
        let app = App {
            hooks,
            instance,
            icon: (hooks.create_tray_icon)(32),
            taskbar_created: RegisterWindowMessageW(w!("TaskbarCreated")),
        };
        let hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW,
            CONTROLLER,
            w!("轻框截图"),
            WS_POPUP,
            0,
            0,
            0,
            0,
            ptr::null_mut(),
            ptr::null_mut(),
            instance,
            (&app as *const App<'_>).cast(),
        );
        if hwnd.is_null() {
            return 1;
        }
        (hooks.controller_ready)(hwnd);
        hotkeys(hwnd);
        tray(&app, hwnd, NIM_ADD);

        let mut msg: MSG = zeroed();
        loop {
            let result = GetMessageW(&mut msg, ptr::null_mut(), 0, 0);
            if result <= 0 {
                if IsWindow(hwnd) != 0 {
                    DestroyWindow(hwnd);
                }
                return if result < 0 { 1 } else { msg.wParam as i32 };
            }
            if settings_window::handle_message(&msg) || (hooks.ocr_message)(&msg) {
                continue;
            }
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

pub(crate) fn launch() -> i32 {
    let instance =
        unsafe { windows_sys::Win32::System::LibraryLoader::GetModuleHandleW(ptr::null()) };
    let hooks = Hooks {
        register_overlay: overlay::register,
        register_pins: pin::register,
        create_tray_icon: |size| unsafe { tray_icon::qk_tray_icon(size) },
        controller_ready: |_| {},
        capture: overlay::start,
        pin_clipboard: pin::from_clipboard,
        pin_count: || capture_host::qk_pin_window_count(),
        close_pins: || unsafe { capture_host::qk_close_pin_windows() },
        close_ocr: || ocr_window::qk_close_ocr_window(),
        close_scroll: || scroll_window::qk_close_scroll(),
        ocr_message: |msg| unsafe { ocr_window::qk_handle_ocr_message(msg) },
        shutdown_overlay: overlay::shutdown,
    };
    run(
        instance,
        &hooks,
        w!("Local\\QingKuang.Screenshot.V2"),
        |hwnd| {
            settings_window::qk_register_hotkeys(hwnd);
            if updates::enabled() {
                updates::start(hwnd, true);
            }
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;

    static EVENTS: AtomicU32 = AtomicU32::new(0);
    fn register(_: HINSTANCE) -> bool {
        true
    }
    fn icon(_: i32) -> HICON {
        ptr::null_mut()
    }
    fn ready(hwnd: HWND) {
        unsafe {
            PostMessageW(hwnd, WM_COMMAND, CAPTURE, 0);
            PostMessageW(hwnd, WM_COMMAND, EXIT, 0);
        }
    }
    fn capture(_: HINSTANCE, _: HWND) {
        EVENTS.fetch_or(1, Ordering::Relaxed);
    }
    fn pin(_: HINSTANCE, _: HWND) {}
    fn pins() -> i32 {
        0
    }
    fn close_pins() {
        EVENTS.fetch_or(2, Ordering::Relaxed);
    }
    fn close_ocr() {
        EVENTS.fetch_or(4, Ordering::Relaxed);
    }
    fn close_scroll() {
        EVENTS.fetch_or(8, Ordering::Relaxed);
    }
    fn message(_: &MSG) -> bool {
        false
    }
    fn shutdown() {
        EVENTS.fetch_or(16, Ordering::Relaxed);
    }

    #[test]
    fn win32_host_dispatches_commands_and_shuts_down_in_its_own_process() {
        let hooks = Hooks {
            register_overlay: register,
            register_pins: register,
            create_tray_icon: icon,
            controller_ready: ready,
            capture,
            pin_clipboard: pin,
            pin_count: pins,
            close_pins,
            close_ocr,
            close_scroll,
            ocr_message: message,
            shutdown_overlay: shutdown,
        };
        let module = unsafe { GetModuleHandleW(ptr::null()) };
        let name = wide(&format!("Local\\QingKuang.AppTest.{}", std::process::id()));
        assert_eq!(run(module, &hooks, name.as_ptr(), |_| {}), 0);
        assert_eq!(EVENTS.load(Ordering::Relaxed), 31);
    }
}
