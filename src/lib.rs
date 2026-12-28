mod annotations;
mod app;
mod capture_host;
mod curve;
mod detector;
mod export;
mod ffi;
mod free_translate;
mod gdi;
mod hover_selection;
mod http;
mod ocr_job;
mod ocr_models;
mod ocr_text;
mod ocr_window;
mod pin_paint;
mod platform;
mod ppocr;
pub mod provider;
mod recording;
mod scroll_preview;
mod scroll_window;
mod secret;
mod selection_paint;
pub mod settings_ui;
mod stitch;
mod structure;
mod text_paint;
mod text_proxy;
mod theme;
mod toolbar;
mod translate_json;
mod translation;
mod translation_job;
mod translation_layout;
mod tray_icon;
mod updates;
mod windows_ocr;

use platform::windows::{settings, settings_window};
pub use stitch::{Feed, Stitch};

pub fn run() -> i32 {
    app::launch()
}
