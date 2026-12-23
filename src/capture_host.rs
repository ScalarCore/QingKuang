use std::{
    cell::{Cell, RefCell},
    ffi::c_void,
    mem::{size_of, zeroed},
    ptr,
};
use windows_sys::{
    core::{w, PCWSTR},
    Win32::{
        Foundation::{
            GetLastError, ERROR_CLASS_ALREADY_EXISTS, HINSTANCE, HWND, POINT, RECT, SIZE,
        },
        Graphics::Gdi::{GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTONEAREST},
        UI::WindowsAndMessaging::*,
    },
};

const CLASSES: [PCWSTR; 3] = [
    w!("QingKuang.Overlay.V2"),
    w!("QingKuang.Pin.V2"),
    w!("QingKuang.PinBar.V2"),
];
const CURSORS: [PCWSTR; 3] = [IDC_CROSS, IDC_SIZEALL, IDC_HAND];
const CAPTIONS: [PCWSTR; 3] = [w!("轻框截图"), w!("轻框贴图"), w!("")];
const STYLES: [u32; 3] = [0, WS_EX_LAYERED, WS_EX_LAYERED | WS_EX_NOACTIVATE];

thread_local! {
    static PIN_WINDOWS:RefCell<Vec<HWND>>=const {RefCell::new(Vec::new())};
    static RETURN_TO_EDITOR:Cell<Option<(HWND,HWND)>>=const{Cell::new(None)};
    static OVERLAY:Cell<HWND>=const {Cell::new(ptr::null_mut())};
}

// Retain at most one frozen desktop, only until the next capture.
pub(crate) unsafe fn suspend_editor(editor: HWND, preview: HWND) {
    RETURN_TO_EDITOR.set(Some((editor, preview)));
    ShowWindow(editor, SW_HIDE);
}
pub(crate) fn can_return(preview: HWND) -> bool {
    RETURN_TO_EDITOR.get().is_some_and(|(_, p)| p == preview)
}
pub(crate) unsafe fn finish_preview(preview: HWND, restore: bool) {
    if !can_return(preview) {
        return;
    }
    if let Some((editor, _)) = RETURN_TO_EDITOR.take() {
        if restore {
            ShowWindow(editor, SW_SHOW);
            SetForegroundWindow(editor);
            windows_sys::Win32::UI::Input::KeyboardAndMouse::SetFocus(editor);
            windows_sys::Win32::Graphics::Gdi::InvalidateRect(editor, ptr::null(), 0);
        } else {
            DestroyWindow(editor);
        }
    }
}

#[no_mangle]
pub(crate) unsafe extern "C" fn qk_register_capture_window(
    instance: HINSTANCE,
    index: usize,
    proc: WNDPROC,
) -> bool {
    let Some(&class) = CLASSES.get(index) else {
        return false;
    };
    let mut spec: WNDCLASSW = zeroed();
    spec.hInstance = instance;
    spec.lpszClassName = class;
    spec.lpfnWndProc = proc;
    spec.hCursor = LoadCursorW(ptr::null_mut(), CURSORS[index]);
    RegisterClassW(&spec) != 0 || GetLastError() == ERROR_CLASS_ALREADY_EXISTS
}

#[no_mangle]
pub(crate) unsafe extern "C" fn qk_create_capture_window(
    instance: HINSTANCE,
    index: usize,
    r: RECT,
    owner: HWND,
    state: *mut c_void,
) -> HWND {
    let Some(&class) = CLASSES.get(index) else {
        return ptr::null_mut();
    };
    let window = CreateWindowExW(
        WS_EX_TOPMOST | WS_EX_TOOLWINDOW | STYLES[index],
        class,
        CAPTIONS[index],
        WS_POPUP,
        r.left,
        r.top,
        r.right - r.left,
        r.bottom - r.top,
        owner,
        ptr::null_mut(),
        instance,
        state,
    );
    if !window.is_null() {
        match index {
            0 => OVERLAY.with(|slot| slot.set(window)),
            1 => PIN_WINDOWS.with(|pins| pins.borrow_mut().push(window)),
            _ => {}
        }
    }
    window
}

#[no_mangle]
pub(crate) extern "C" fn qk_forget_capture_window(index: usize, window: HWND) {
    match index {
        0 => OVERLAY.with(|slot| {
            if slot.get() == window {
                RETURN_TO_EDITOR.set(None);
                slot.set(ptr::null_mut());
            }
        }),
        1 => PIN_WINDOWS.with(|pins| pins.borrow_mut().retain(|&pin| pin != window)),
        _ => {}
    }
}

#[no_mangle]
pub(crate) extern "C" fn qk_capture_overlay_window() -> HWND {
    OVERLAY.with(Cell::get)
}
#[no_mangle]
extern "C" fn qk_has_pin_window(window: HWND) -> bool {
    PIN_WINDOWS.with(|pins| pins.borrow().contains(&window))
}
#[no_mangle]
pub(crate) extern "C" fn qk_pin_window_count() -> i32 {
    PIN_WINDOWS.with(|pins| pins.borrow().len() as i32)
}
#[no_mangle]
pub(crate) unsafe extern "C" fn qk_close_pin_windows() {
    let snapshot = PIN_WINDOWS.with(|pins| std::mem::take(&mut *pins.borrow_mut()));
    for window in snapshot {
        if IsWindow(window) != 0 {
            DestroyWindow(window);
        }
    }
}

fn monitor_work(at: POINT) -> Option<RECT> {
    unsafe {
        let mut monitor: MONITORINFO = zeroed();
        monitor.cbSize = size_of::<MONITORINFO>() as u32;
        (GetMonitorInfoW(MonitorFromPoint(at, MONITOR_DEFAULTTONEAREST), &mut monitor) != 0)
            .then_some(monitor.rcWork)
    }
}

#[repr(C)]
pub(crate) struct Fit {
    pub(crate) zoom: f64,
    pub(crate) bounds: RECT,
    pub(crate) ok: bool,
}

#[no_mangle]
pub(crate) extern "C" fn qk_fit_pin_to_work(at: POINT, image: SIZE) -> Fit {
    let empty = RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    let Some(work) = monitor_work(at) else {
        return Fit {
            zoom: 1.,
            bounds: empty,
            ok: false,
        };
    };
    let width = work.right - work.left;
    let height = work.bottom - work.top;
    let zoom = 1f64
        .min(f64::from(width) / f64::from(image.cx))
        .min(f64::from((height - 100).max(32)) / f64::from(image.cy));
    let dst_w = ((f64::from(image.cx) * zoom).round() as i32).max(1);
    let dst_h = ((f64::from(image.cy) * zoom).round() as i32).max(1);
    let left = work.left + (width - dst_w) / 2;
    Fit {
        zoom,
        bounds: RECT {
            left,
            top: work.top,
            right: left + dst_w,
            bottom: work.top + dst_h,
        },
        ok: true,
    }
}

#[no_mangle]
pub(crate) unsafe extern "C" fn qk_pin_clipboard_origin(image: SIZE) -> POINT {
    let mut pt = POINT { x: 0, y: 0 };
    GetCursorPos(&mut pt);
    let work = monitor_work(pt).unwrap_or(RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    });
    POINT {
        x: (pt.x - image.cx / 2).clamp(
            work.left + 8,
            (work.right - image.cx - 8).max(work.left + 8),
        ),
        y: (pt.y - image.cy / 2)
            .clamp(work.top + 8, (work.bottom - image.cy - 8).max(work.top + 8)),
    }
}
