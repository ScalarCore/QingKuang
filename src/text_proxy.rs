use crate::ffi::Wide;
use std::{ffi::c_void, mem::zeroed, ptr};
use windows_sys::{
    core::w,
    Win32::{
        Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, WPARAM},
        Graphics::Gdi::*,
        UI::{
            Controls::{EM_GETSEL, EM_SETSEL},
            Input::{Ime::*, KeyboardAndMouse::*},
            Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
            WindowsAndMessaging::*,
        },
    },
};

#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct Hooks {
    pub(crate) context: *mut c_void,
    pub(crate) sync: extern "C" fn(*mut c_void),
    pub(crate) commit: extern "C" fn(*mut c_void, bool),
    pub(crate) composing: extern "C" fn(*mut c_void, *const u16, usize, bool),
}

struct Proxy {
    hooks: Hooks,
    font: HFONT,
}
impl Drop for Proxy {
    fn drop(&mut self) {
        unsafe {
            if !self.font.is_null() {
                DeleteObject(self.font);
            }
        }
    }
}

fn composition(hwnd: HWND) -> Option<Vec<u16>> {
    unsafe {
        let ime = ImmGetContext(hwnd);
        if ime.is_null() {
            return None;
        }
        let length = ImmGetCompositionStringW(ime, GCS_COMPSTR, ptr::null_mut(), 0);
        let mut units = Vec::new();
        if length > 0 && length % 2 == 0 {
            units.resize(length as usize / 2, 0);
            let written = ImmGetCompositionStringW(
                ime,
                GCS_COMPSTR,
                units.as_mut_ptr().cast(),
                length as u32,
            );
            units.truncate(written.max(0) as usize / 2);
        }
        ImmReleaseContext(hwnd, ime);
        Some(units)
    }
}

unsafe extern "system" fn edit(
    hwnd: HWND,
    msg: u32,
    w: WPARAM,
    l: LPARAM,
    id: usize,
    data: usize,
) -> LRESULT {
    let hooks = (*(data as *const Proxy)).hooks;
    let native = || DefSubclassProc(hwnd, msg, w, l);
    let forward = || {
        let result = native();
        HideCaret(hwnd);
        result
    };
    let update = || {
        let result = forward();
        (hooks.sync)(hooks.context);
        result
    };
    match msg {
        WM_NCDESTROY => {
            RemoveWindowSubclass(hwnd, Some(edit), id);
            let proxy = Box::from_raw(data as *mut Proxy);
            let result = native();
            drop(proxy);
            result
        }
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = zeroed();
            BeginPaint(hwnd, &mut ps);
            EndPaint(hwnd, &ps);
            0
        }
        WM_SETFOCUS | EM_SETSEL => forward(),
        WM_IME_COMPOSITION => {
            if l & GCS_COMPSTR as isize != 0 {
                if let Some(units) = composition(hwnd) {
                    (hooks.composing)(hooks.context, units.as_ptr(), units.len(), true);
                }
            }
            let result = forward();
            if l & GCS_RESULTSTR as isize != 0 {
                (hooks.composing)(hooks.context, ptr::null(), 0, false);
                (hooks.sync)(hooks.context);
            }
            result
        }
        WM_IME_ENDCOMPOSITION => {
            (hooks.composing)(hooks.context, ptr::null(), 0, false);
            update()
        }
        WM_KEYDOWN if w == VK_RETURN as usize || w == VK_ESCAPE as usize => {
            (hooks.commit)(hooks.context, w == VK_RETURN as usize);
            0
        }
        WM_CHAR if w == VK_RETURN as usize || w == VK_ESCAPE as usize => 0,
        WM_KEYDOWN | WM_CHAR | WM_PASTE | WM_CUT | WM_CLEAR | WM_UNDO => update(),
        _ => native(),
    }
}

#[no_mangle]
pub(crate) unsafe extern "C" fn qk_create_text_proxy(
    instance: HINSTANCE,
    parent: HWND,
    position: POINT,
    text: *const u16,
    font_pixels: i32,
    hooks: Hooks,
) -> HWND {
    let edit_hwnd = CreateWindowExW(
        0,
        w!("EDIT"),
        text,
        WS_CHILD | WS_VISIBLE | ES_LEFT as u32 | ES_AUTOHSCROLL as u32,
        position.x,
        position.y,
        0,
        0,
        parent,
        ptr::null_mut(),
        instance,
        ptr::null(),
    );
    if edit_hwnd.is_null() {
        return edit_hwnd;
    }
    let font = CreateFontW(
        -font_pixels,
        0,
        0,
        0,
        FW_NORMAL as i32,
        0,
        0,
        0,
        DEFAULT_CHARSET as u32,
        OUT_DEFAULT_PRECIS as u32,
        CLIP_DEFAULT_PRECIS as u32,
        CLEARTYPE_QUALITY as u32,
        DEFAULT_PITCH as u32,
        w!("Microsoft YaHei UI"),
    );
    SendMessageW(edit_hwnd, WM_SETFONT, font as usize, 0);
    let data = Box::into_raw(Box::new(Proxy { hooks, font }));
    if SetWindowSubclass(edit_hwnd, Some(edit), 1, data as usize) == 0 {
        DestroyWindow(edit_hwnd);
        drop(Box::from_raw(data));
        return ptr::null_mut();
    }
    edit_hwnd
}

type TextReceive = extern "C" fn(*mut c_void, Wide, i32, i32);

#[no_mangle]
pub(crate) unsafe extern "C" fn qk_text_proxy_read(
    edit: HWND,
    context: *mut c_void,
    receive: TextReceive,
) {
    let wanted = GetWindowTextLengthW(edit).max(0);
    let mut text = vec![0; wanted as usize + 1];
    let len = GetWindowTextW(edit, text.as_mut_ptr(), wanted.saturating_add(1)).max(0) as usize;
    text.truncate(len);
    let (mut start, mut end) = (0u32, 0u32);
    SendMessageW(
        edit,
        EM_GETSEL,
        ptr::from_mut(&mut start) as usize,
        ptr::from_mut(&mut end) as isize,
    );
    receive(context, Wide::borrowed(&text), start as i32, end as i32);
}
