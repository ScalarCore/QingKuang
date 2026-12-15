# QingKuang

[简体中文](README.md) · [Releases](https://github.com/ScalarCore/QingKuang/releases) · [MIT license](LICENSE)

Press **Ctrl+Shift+A** and select a region. Press **Enter** to copy it, **T** to pin it above your work, or **V** to record a video. You can annotate while recording.

QingKuang is a Windows x64 screen capture utility written in Rust by [ScalarCore](https://github.com/ScalarCore). The standalone executable is about 4 MB. Optional OCR models are separate.

## Getting started

Run `QingKuang.exe` in a writable folder. The app lives in the notification area. Right-click its icon for Settings, language, hotkeys and startup options. If the release page has no binaries yet, build from source below.

| Task | Default controls |
| --- | --- |
| Capture | Ctrl+Shift+A or click the tray icon. If the shortcut is taken, try F1 or Ctrl+Alt+A. |
| Select | Drag a rectangle or hover over a window and use Tab to cycle through controls. |
| Pick a color | Hover before selection or inside a finished selection to inspect the original pixel. Ctrl+C copies the hex code before selection and the image after selection. |
| Annotate | 1 rectangle, 2 ellipse, 3 arrow, 4 pen, 5 mosaic, 6 text. Ctrl+Z undoes the latest annotation. |
| Save a screenshot | Ctrl+S for PNG or JPEG. |
| Pin | T or the middle mouse button. F3 pins an image from the clipboard. Double-click a pin to close it. |
| Scroll capture | Press L and scroll down in the original window. |
| Extract text | O opens the OCR view. Select text on either side to locate it on the other. |
| Translate | F creates a translated pin. Tab switches between the original and translation. Ctrl+Shift+C copies translated text. |

**Accidentally started translation?** Press Esc on the translation pin or right-click it and choose **Back to editor**. This restores the selection and annotations, even while translation is pending. Closing the pin or starting a fresh capture releases that editing session.

## Region recording

1. Select a region and press V. The dashed blue outline marks a fixed area of the desktop. Existing annotations remain visible.
2. Choose a drawing tool to annotate. Click it again or right-click inside the region to resume interacting with the underlying app. Mosaic uses the initial image as a fixed cover.
3. Click the red square on the right or press Ctrl+Shift+F9. Choose an MP4 destination. Cancel discards the temporary recording.

Recording is silent by default. Select **Use microphone for next recording** in the tray menu to add narration once. The timer turns red. Audio comes from the default input device, with no system playback capture. The encoder targets 30 fps and uses Media Foundation for H.264 and optional mono AAC. The longer edge is capped at 1920 pixels and the shorter edge at 1080. Windows N may require the Media Feature Pack.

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

The script writes `QingKuang.exe` to the project folder. Pass `-OutputPath` to build a separate candidate. See [third-party notices](docs/third-party/NOTICES.txt) and the [macOS and Linux preview](docs/portable.md).
