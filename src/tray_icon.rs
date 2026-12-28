//! Use the same embedded artwork in Explorer, the tray and the settings window.
use std::ptr;
use windows_sys::Win32::{System::LibraryLoader::GetModuleHandleW, UI::WindowsAndMessaging::*};

/// Load a private icon. The caller owns the handle and calls DestroyIcon.
pub(crate) unsafe fn load(resource: usize, size: i32) -> HICON {
    LoadImageW(
        GetModuleHandleW(ptr::null()),
        resource as _,
        IMAGE_ICON,
        size,
        size,
        LR_DEFAULTCOLOR,
    ) as HICON
}

#[no_mangle]
pub(crate) unsafe extern "C" fn qk_tray_icon(size: i32) -> HICON {
    load(1, size)
}
