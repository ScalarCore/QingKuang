#[cfg(windows)]
mod annotations;
#[cfg(windows)]
mod app;
#[cfg(windows)]
mod capture_host;
#[cfg(windows)]
mod detector;
#[cfg(windows)]
mod export;
#[cfg(windows)]
mod ffi;
#[cfg(windows)]
mod gdi;
#[cfg(windows)]
mod hover_selection;
#[cfg(windows)]
mod http;
#[cfg(windows)]
mod ocr_job;
#[cfg(windows)]
mod ocr_models;
#[cfg(windows)]
mod ocr_text;
#[cfg(windows)]
mod ocr_window;
#[cfg(windows)]
mod pin_paint;
#[cfg(target_os = "linux")]
mod mark_paint;
#[cfg(target_os = "linux")]
mod marks;
mod platform;
pub mod provider;
#[cfg(windows)]
mod ppocr;
#[cfg(windows)]
mod scroll_preview;
#[cfg(windows)]
mod scroll_window;
#[cfg(windows)]
mod selection_paint;
#[cfg(windows)]
pub mod settings_ui;
#[cfg(windows)]
use platform::windows::{settings, settings_window};
mod stitch;
#[cfg(windows)]
mod text_paint;
#[cfg(windows)]
mod text_proxy;
#[cfg(windows)]
mod toolbar;
mod translate_json;
#[cfg(windows)]
mod translation;
#[cfg(windows)]
mod translation_job;
#[cfg(windows)]
mod translation_layout;
#[cfg(windows)]
mod tray_icon;
#[cfg(windows)]
mod windows_ocr;

pub use stitch::{Feed, Stitch};

#[cfg(windows)]
pub fn run() -> i32 {
    app::launch()
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[path = "platform/portable.rs"]
pub mod portable;

#[cfg(windows)]
mod recording;
#[cfg(windows)]
mod updates;
