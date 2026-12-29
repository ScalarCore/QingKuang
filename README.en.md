# <img src="assets/qingkuang.svg" width="36" alt=""> QingKuang · Windows screenshot tool & screen recorder

Free and open source · Rust · Windows x64 · [简体中文](README.md)

**Capture once, then choose what to do.** Pin a reference above your editor, copy a table into Excel with local OCR, or record a region as MP4 or GIF.

**[Download installer](https://github.com/ScalarCore/QingKuang/releases/download/v0.1.4/QingKuang-0.1.4-Setup-x64.exe) · [Portable ZIP](https://github.com/ScalarCore/QingKuang/releases/download/v0.1.4/QingKuang-0.1.4-win-x64.zip) · [SHA-256](https://github.com/ScalarCore/QingKuang/releases/latest) · [Website](https://qingkuang.nerionx.com/en/)**

v0.1.4 is unsigned. Both downloads are under 650 KB. Enhanced OCR models are optional and downloaded separately.

**[One-minute walkthrough](https://youtu.be/VihlXxjdUpk)** · [中文实录](https://www.bilibili.com/video/BV1SP2gzVEsX/) · [Try ten scroll distances on the same image](docs/scroll-demo.md#english)

Press **`Ctrl + Shift + A`** and drag to select a region.

| Copy | Pin to screen | Scrolling screenshot | Local OCR | Screenshot translation | Record MP4/GIF |
| --- | --- | --- | --- | --- | --- |
| `Enter` | `T` | `L` | `O` | `F` | `V` |

[![QingKuang capture at real speed. Click to download the English demo.](docs/demo-en.webp)](https://github.com/ScalarCore/QingKuang/releases/download/v0.1.3/QingKuang-EN.mp4)

**64-second demo** · [English narration (MP4)](https://github.com/ScalarCore/QingKuang/releases/download/v0.1.3/QingKuang-EN.mp4) · [English captions](https://github.com/ScalarCore/QingKuang/releases/download/v0.1.3/QingKuang-EN.srt) · [中文视频](https://github.com/ScalarCore/QingKuang/releases/download/v0.1.3/QingKuang-ZH.mp4) · [Screenshots](https://qingkuang.nerionx.com/en/#features)

Screenshots stay in memory by default. OCR runs locally, with optional enhanced models downloaded separately. Translation sends recognized text to your chosen service.

The recording shows the default Chinese interface. To switch to English, right-click the tray icon, open **设置 → 通用**, choose **English** under **界面语言**, and click **保存**. [About](docs/about-en.png) links to the product site and [the Windows tool catalog](https://nerionx.com/en/?tool=qingkuang#products).

<details>
<summary>How do I get a long screenshot onto a second PC?</summary>

Save the PNG. On a trusted local network, open QingFerry on both Windows PCs, send the file and accept it on the other PC. QingFerry is a separate free download.

Our [Windows tools](https://nerionx.com/en/?tool=qingkuang#products) also include QingPing for display settings, QingKey for file search, QingDraft for Markdown, QingUninstall for app removal, Zhijian PDF and QingShi Start Menu. These six have free basic features and optional paid upgrades. The catalog also links to our [free browser games on itch.io](https://nerionx.com/en/games/).

</details>

[Build from source](#windows-build) · [MIT license](LICENSE)

## Getting started

Start the installed app from the Start menu, or extract the portable ZIP into a writable folder and run `QingKuang.exe`. The app lives in the notification area. Right-click its icon for settings, language, hotkeys and startup options.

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
