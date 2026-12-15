# 轻框截图 · Linux / macOS · Preview

A one-shot capture helper. No resident daemon, embedded web engine or bundled OCR model.
使用系统选区工具；无后台常驻进程。Linux 可在框选后标注（`--edit`）。此预览版不包含 Windows 的贴图、取色、滚动截图、托盘或完整设置界面；macOS 暂不支持标注。

## Build / 构建

With stable Rust installed, in the project directory:

    cargo test --locked
    sh tools/build-portable.sh
    ./target/release/qingkuang --help
    ./target/release/qingkuang --menu

Linux adapter smoke test (Python 3, offline fixtures, not a desktop test):

    python3 tests/portable_smoke.py target/release/qingkuang

Annotation editor on a virtual X display (needs xvfb, xdotool, libxkbcommon-x11-0; skips without them):

    python3 tests/portable_edit_x11.py target/release/qingkuang

## System tools / 系统工具

- macOS: screencapture + osascript (system supplied). Allow screen recording for the launching application in Privacy & Security. 首次需给启动应用授予屏幕录制权限。
- Linux X11: maim or ImageMagick import, plus xclip to copy. GNOME: gnome-screenshot where supported. KDE: Spectacle.
- Wayland: wlroots compositors supporting grim + slurp, or the supported desktop's screenshot utility. wl-copy (wl-clipboard) for clipboard. No X11 fallback on Wayland. 不绕过桌面权限限制，不保证所有混成器兼容。
- Linux annotation editor (`--edit`): X11 or Wayland, libxkbcommon (X11 also libxkbcommon-x11; Debian/Ubuntu `libxkbcommon-x11-0`), and a CJK font found through fontconfig, such as Noto Sans CJK or WenQuanYi, for the text tool. Saving asks for a file name with zenity. 标注窗口需要以上系统库；缺少时会提示安装命令。
- Linux menu only: zenity. OCR only: tesseract with eng data by default. For English + simplified Chinese install both datasets and set QINGKUANG_OCR_LANG=chi_sim+eng.
- Online translation only: curl with header-file support (7.55+), an API key and a compatible service. 仅联网翻译需要密钥，可能产生服务费用。

## Run / 使用

Bind the absolute path to the binary in your desktop shortcut settings; no arguments = select and copy. 可在系统快捷键里绑定程序绝对路径，无需常驻。

| Argument | Action |
|---|---|
| (none) or --copy | 框选复制 PNG / Copy PNG |
| --save FILE.png | 框选保存，不覆盖已有文件 / Create only |
| --edit | 框选后标注，再复制或保存 / Annotate, then copy or save (Linux) |
| --ocr | 文字识别，仅本机 / Local OCR to stdout |
| --translate | 将识别出的文本发送给选定服务，译为简体中文 / Send OCR text, not pixels |
| --menu | 双语操作菜单 / Bilingual copy, OCR and translation menu |

### Annotate / 标注（Linux）

`--edit` opens the capture in a window with the Windows tool set. 与 Windows 相同的工具、尺寸和颜色：

| Key / mouse | Action |
|---|---|
| `1`–`6` | 矩形、椭圆、箭头、画笔、马赛克、文字；再按一次退出工具 / Rectangle, ellipse, arrow, pen, mosaic, text (again to leave) |
| `Shift` + drag | 正方形、正圆、45° 箭头 / Square, circle, 45° arrow |
| Click a mark, drag | 选中并移动；拖控制点缩放 / Select and move; drag a handle to resize |
| `Delete` | 删除选中标注 / Delete the selected mark |
| `Ctrl+Z` | 撤销最后一个标注 / Remove the newest mark |
| Text: `Enter` / `Shift+Enter` / `Esc` | 完成 / 换行 / 放弃；双击文字重新编辑 / Done, new line, discard; double-click text to edit it |
| `Enter`, `Ctrl+C`, double-click | 复制并退出 / Copy and close |
| `Ctrl+S` | 另存为 PNG，不覆盖已有文件 / Save as PNG, never overwriting |
| Right click | 完成文字 → 退出工具 → 取消 / Finish text, leave the tool, then cancel |
| `Esc` | 取消，不复制 / Cancel without copying |

Marks are drawn at the capture's full resolution; large captures are shown scaled down. Input methods (fcitx, IBus) are supported through winit but have not been tested on a real desktop yet.

Translation uses QINGKUANG_PROVIDER (default deepseek). Each provider reads only its own key:
deepseek → DEEPSEEK_API_KEY, openai → OPENAI_API_KEY, qwen → DASHSCOPE_API_KEY,
siliconflow → SILICONFLOW_API_KEY, custom → QINGKUANG_CUSTOM_API_KEY.
Set QINGKUANG_MODEL to override the default. For custom endpoints both QINGKUANG_BASE_URL
(HTTPS API root, e.g. https://example.org/v1) and QINGKUANG_MODEL are required.
Never commit keys. 请通过安全的环境变量管理密钥，不要把密钥写进代码或命令参数。

The app uses a private temporary directory for the PNG and optional request/result files,
removed on normal exit (including cancellation). A crash or forced termination may leave files.
Use trusted system tools on PATH. 再次运行不会自动上传上次的截图。

## Manual CI / 手动检查

After the workflow is on the default branch, use Actions → Portable native checks →
Run workflow. Only manual dispatch runs the Ubuntu and macOS jobs. The jobs run the
commands above, print the executable size and do not upload artifacts or publish releases.
The Linux smoke test substitutes fixture commands. Before distributing a release, test
real selection, cancellation and clipboard on each desktop, macOS screen recording
permission, installed OCR languages and explicit provider routing using non-sensitive text.
工作流不会在推送时启动，构建通过也不代表真机交互已验收。
