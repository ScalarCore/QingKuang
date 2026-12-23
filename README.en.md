# QingKuang

**A roughly 1.1 MB Windows screenshot tool: capture, pin, scroll, OCR, translate in place, and record — all in one frame.**

[⬇ Download the latest release](https://github.com/ScalarCore/QingKuang/releases/latest) · [简体中文](README.md) · [MIT license](LICENSE)

> Windows x64 · No installer · Single-file app · 660 KB download · Screenshots stay in memory by default

Press **Ctrl+Shift+A** and select a region. Press **Enter** to copy it, **T** to pin it above your work, or **V** to record a video. You can annotate while recording.

![Translation demo: an English page turns into Chinese in place, keeping its layout](docs/demo.webp)

The main features in 43 seconds (with sound, captions in Chinese):

https://github.com/user-attachments/assets/6d00eb4a-36ad-453e-b1de-4e231fc75c9d

QingKuang is written in Rust and uses native Windows settings controls and system fonts. OCR runs locally, and the enhanced recognition model is an optional download.

## Getting started

Download the [latest release](https://github.com/ScalarCore/QingKuang/releases/latest), unzip it, and run `QingKuang.exe` in a writable folder. The app lives in the notification area. Right-click its icon for Settings, language, hotkeys and startup options. If the release page has no binaries yet, build from source below.

| Task | Default controls |
| --- | --- |
| Capture | Ctrl+Shift+A or click the tray icon. If the shortcut is taken, try F1 or Ctrl+Alt+A. |
| Select | Drag a rectangle or hover over a window and use Tab to cycle through controls. |
| Pick a color | Hover before selection or inside a finished selection to inspect the original pixel. Ctrl+C copies the hex code before selection and the image after selection. |
| Annotate | 1 rectangle, 2 ellipse, 3 arrow, 4 pen, 5 solid cover, 6 text. Ctrl+Z undoes the latest annotation. |
| Save a screenshot | Ctrl+S for PNG or JPEG. |
| Pin | T or the middle mouse button. F3 pins an image from the clipboard. Double-click a pin to close it. |
| Scroll capture | Press L and scroll down in the original window. |
| Extract text | O opens the OCR view. Select text on either side to locate it on the other. Ctrl+C copies the selection, or all text when nothing is selected, then closes the result window on success. Ctrl+A selects all. The Copy all button keeps the window open. |
| Translate | F creates a translated pin. Tab switches between the original and translation. Ctrl+Shift+C copies translated text. |

**Accidentally started translation?** Press Esc on the translation pin or right-click it and choose **Back to editor**. This restores the selection and annotations, even while translation is pending. Closing the pin or starting a fresh capture releases that editing session.

## Region recording

1. Select a region and press V. The dashed blue outline marks a fixed area of the desktop. Existing annotations remain visible.
2. Choose a drawing tool to annotate. Click it again or right-click inside the region to resume interacting with the underlying app. Solid cover does not read the underlying image. A still-image cover does not protect a separate live recording.
3. Click the red square on the right or press Ctrl+Shift+F9. Choose MP4 video or animated GIF in the Save as type menu. GIF has no audio. Cancel discards the temporary recording.

System playback audio is on by default. Turn audio off for the next recording from the tray, or toggle it during recording from the recording toolbar. The microphone is off unless explicitly selected as the source for the next recording. The encoder targets 30 fps and uses Media Foundation for H.264 and mono AAC. The longer edge is capped at 1920 pixels and the shorter edge at 1080. Windows N may require the Media Feature Pack.

## Privacy and updates

Screenshots stay in memory by default. Windows OCR and optional PP-OCRv5 run locally. Translation sends recognized text to the configured service. Returning to the editor cannot retract data already sent. Keep `QingKuang.ini` private because it may contain credentials.

Update checks contact GitHub. Startup checks are off by default. If a newer stable release exists, the app asks before opening the download page. Installation is manual.

## Windows build

Use a recent stable Rust GNU toolchain and Zig 0.14 on PATH. In PowerShell run

```powershell
rustup toolchain install stable-x86_64-pc-windows-gnu
rustup override set stable-x86_64-pc-windows-gnu
.\build.ps1
```

The script writes `QingKuang.exe` to the project folder. Pass `-OutputPath` to build a separate candidate. See the [third-party notices](docs/third-party/NOTICES.txt).
