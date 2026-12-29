# <img src="assets/qingkuang.svg" width="36" alt=""> 轻框截图 · Windows 截图工具与录屏软件

**[English quick start](README.en.md#start-in-english)** · [Windows downloads](https://github.com/ScalarCore/QingKuang/releases/latest) · [Pin a snip in 21 seconds](https://www.youtube.com/shorts/Zd1_9yHDEbs) · [Try the OCR table test](https://nerionx.com/en/guides/qingkuang/#ocr-check)

QingKuang is a free, open-source Windows screenshot tool written in Rust. Press `Ctrl + Shift + A`, drag around an error message, then press **T**. Close the dialog and the snip stays on top.

免费开源 · Rust · Windows x64 · [MIT](LICENSE)

**框选一次，就能贴图、提取文字或录屏。** 写笔记时把参考图置顶，遇到表格用本地 OCR 识别后直接粘贴到 Excel，演示操作时只录选区。

**[下载安装版](https://github.com/ScalarCore/QingKuang/releases/download/v0.1.4/QingKuang-0.1.4-Setup-x64.exe) · [便携版 ZIP](https://github.com/ScalarCore/QingKuang/releases/download/v0.1.4/QingKuang-0.1.4-win-x64.zip) · [版本与校验](https://github.com/ScalarCore/QingKuang/releases/latest) · [官网](https://qingkuang.nerionx.com/)**

v0.1.4 两种下载包均不到 650 KB，程序未签名。增强 OCR 模型可按需另行下载。

**[一分钟实录](https://www.bilibili.com/video/BV1SP2gzVEsX/)** · [长截图怎么拼？拿同一张图试 10 种滚动距离](docs/scroll-demo.md)

按 **`Ctrl + Shift + A`** 拖出选区，再按一个键。

| 复制截图 | 置顶贴图 | 滚动长截图 | OCR 文字识别 | 截图翻译 | MP4/GIF 录屏 |
| --- | --- | --- | --- | --- | --- |
| `Enter` | `T` | `L` | `O` | `F` | `V` |

[![轻框快捷截图原速预览，点击观看中文演示](docs/demo.webp)](https://qingkuang.nerionx.com/#speed)

**64 秒原速演示**　[在线观看](https://qingkuang.nerionx.com/#speed) · [中文配音 MP4](https://github.com/ScalarCore/QingKuang/releases/download/v0.1.3/QingKuang-ZH.mp4) · [English video](https://github.com/ScalarCore/QingKuang/releases/download/v0.1.3/QingKuang-EN.mp4) · [界面实拍](https://qingkuang.nerionx.com/#features)

截图默认只在内存中编辑，不自动保存或记录截图历史。OCR 在本机进行，增强模型按需下载。使用翻译时，识别文字会发送给所选服务。

[表格截图粘贴后会串列吗？](https://nerionx.com/guides/qingkuang/#ocr-check) 对照两份实测结果，点开标错的单元格看原文。也可以[自己粘贴两份表格比对](https://nerionx.com/en/guides/qingkuang/compare/)，支持离线使用。[8 张样例和复测方法](https://github.com/ScalarCore/QingKuang/tree/main/docs/ocr-check#中文)

默认简体中文，支持英文。[关于页](docs/about-zh.png)可直达轻框官网，也可以打开 [NerionX 软件工具墙](https://nerionx.com/?tool=qingkuang#products)。

<details>
<summary>要把长截图传到另一台电脑？看看其他独立工具</summary>

同一个可信局域网里，两台 Windows 电脑都打开轻传舟。把存好的 PNG 发过去，在另一端确认接收就行。轻传舟免费，单独下载。

[工具墙](https://nerionx.com/?tool=qingkuang#products)上还有轻屏护眼（亮度与色温）、轻启键（文件搜索）、轻写笺（Markdown）、轻卸（卸载与缓存核对）、纸简 PDF 和轻始开始菜单。这六款有免费基础功能和可选的付费功能。想歇会儿，可以从墙顶进 [itch.io 小游戏专区](https://nerionx.com/games/)。

</details>

[从源码构建](#构建) · [Windows 打包](packaging/README.md) · [MIT 许可](LICENSE)

## 第一次使用

安装后从开始菜单启动，或将便携版完整解压到可写文件夹，双击 `QingKuang.exe`。右键托盘图标可以设置快捷键、界面语言和开机启动。也可以[从源码构建](#构建)。

- **误点翻译**时，在翻译贴图上按 `Esc`，或右键选择「返回截图编辑」。识别中、翻译完成或失败时都能返回。原选区和标注会保留到关闭贴图或开始下一次截图为止。
- **需要录旁白**时，右键托盘勾选「下次录制改用麦克风」。只对下一次录屏启用。默认录制系统播放的声音，不启用麦克风。可在托盘关闭下一次录屏的声音，也可在录屏期间点击工具栏的声音开关。
- **更新**可从托盘手动检查，也可开启「启动时自动检查更新」。默认关闭。检查会连接 GitHub，发现新版后经确认打开发布页，下载和替换由你决定。

## 操作一览

| 操作 | 方式 |
| --- | --- |
| **开始截图** | `Ctrl+Shift+A`（首次运行若被占用自动改用 `F1` / `Ctrl+Alt+A`，可在设置里改）或单击托盘图标 |
| **录制选区** | 框选后按 `V` 或点摄像机。继续操作桌面、截图、贴图或翻译；选区内出现的内容都会被录下。点录屏工具栏最右侧的红色方块、右键托盘选停止，或按 `Ctrl+Shift+F9` 停止，在另存为窗口的「保存类型」里选 MP4 或 GIF。 |
| **向下长截图** | 框选（或悬停）后按 `L` 或点「向下长截图」图标，在原窗口向下滚动。点 ✓ 复制，也可保存或标注。全屏选区可再按截图快捷键调出操作栏，Esc 取消。 |
| **贴图剪贴板** | `F3`（可在设置里改） |
| **取色** | 截图后、框选前默认显示像素放大镜、色块和屏幕坐标。按 `Ctrl+C` 复制 `#RRGGBB` 并退出，按 `Enter` 复制悬停区域图片。框选完成后，在选区内移动鼠标即可查看原图色号。拖动选区、使用标注工具或指向工具栏时隐藏放大镜。框选后 `Ctrl+C` 仍复制图片。 |
| **提取文字** | 框选后按 `O` 或点「提取文字」图标。窗口左边是原图、右边是识别文字：点或拖选图上文字，右边同步选中；在右边点或选中文字，图上同步标出位置，方便逐行核对。右边可直接修改，默认把自动换行拼成段落（勾「保留原换行」则按原样分行），`Ctrl+C` 默认复制全文；有选区时只复制选中文字。`Ctrl+A` 后再按 `Ctrl+C` 也可复制全文。快捷键复制成功会关闭结果窗口；点「复制全部」则保留窗口。自动区分正文、列表、多栏文章和表格：多栏文章逐栏输出，表格按行列输出、空单元格保留位置、各栏用 Tab 隔开，可直接粘贴进 Excel。倾斜的照片和弯曲的书页会先拉平再识别。 |
| **截图翻译** | 框选后按 `F` 或点「翻译」图标：直接变成贴图，译文原位重新排版——相近的字号统一成一档，颜色、粗细、背景沿用原图，表格按列对齐、按钮文字居中，勾选框、项目符号、表格线、编号和金额保留原像素；手写或模糊到认不准的内容保留原图；中英方向自动判断（中文为主译成英文，其他译成中文）。贴图上按 `Tab` 在译文/原文间切换，`Ctrl+Shift+C` 复制译文。 |
| **窗口/元素定位** | 悬停自动吸附窗口与 UI 控件；**滚轮**或 `Tab` 切换嵌套层级；单击选中或拖框自由选区 |
| **一键贴图** | 框选后（或悬停时）按一下**鼠标中键**，或按 `T` / 点击图钉图标 |
| **复制 / 保存** | 复制：`Enter`、`Ctrl+C`、选区内**双击左键**或点击对勾；保存：`Ctrl+S` 或点击保存图标（PNG/JPG） |
| **标注工具** | 纯矢量图标栏：`1` 矩形、`2` 椭圆、`3` 箭头、`4` 画笔、`5` 色块遮盖、`6` 文字；选中标注可拖拽控制点缩放或移动，`Delete` 删除，`Ctrl+Z` 撤销 |
| **贴图交互** | **双击左键**直接销毁；左键拖动；滚轮以鼠标为中心高清缩放；`Ctrl+滚轮` 调透明度；**中键**恢复 100%；`Space` 或右键进入标注；`Ctrl+C` 原图复制 |
| **取消 / 返回** | 截图内右键逐级返回（退出工具 → 重新选区 → 关闭截图），`Esc` 直接退出 |

## 选区录屏（Windows）

录制期间显示可穿透的蓝色直角虚线框，只录框内的固定屏幕位置和鼠标，不跟随移动的窗口。录制开始时保留已有标注，默认可直接操作桌面。点击计时条右侧的矩形、椭圆、箭头、画笔、色块或文字工具可在选区内标注。再次点击当前工具或在选区内右键即可恢复桌面操作，已有标注仍保留。色块不会读取底图；录屏与静态截图相互独立，不要用静态截图的色块保护新录屏。停止后在系统另存为窗口选择 MP4 视频或 GIF 动图、文件名和位置。GIF 格式没有声音。取消或关闭该窗口会删除本次临时录屏，不会另存副本。

使用系统 Media Foundation 编码 H.264 MP4，AAC 单声道音轨，目标 30 帧/秒，长边不超过 1920、短边不超过 1080，等比缩小至偶数尺寸；缩放后两边至少 64 像素。Windows N 需安装媒体功能包。受保护的视频可能显示黑屏。退出轻框或显示配置变化会停止录制。

开始和停止键都可以在设置里修改。停止键仅在录制时全局注册，修改后下次录制生效。若快捷键已被占用，可点工具栏最右侧的红色方块停止。

## 设置

右键托盘图标 →「设置」，改完点「保存」立即生效，不用重启。设置存在 exe 旁边的 `QingKuang.ini`。

- **快捷键**：截图、贴图剪贴板两个全局快捷键。点击按键后按下新组合键，退格清除，Esc 取消录入。修改截图、贴图和录制操作时，先从下拉列表选择操作，再点右侧按键。
- **开机自动启动**。
- **文字识别模型**：exe 不带模型，默认用 Windows 自带 OCR（准确率较低，提取文字窗口会标「系统 OCR」）。在设置里点「下载模型」装 PP-OCRv5（约 34 MB），文件放在 exe 旁的 `ocr\` 文件夹。模型安装完成后，文字识别在本机运行。
- **截图翻译**：填 DeepSeek API Key（也可用环境变量 `DEEPSEEK_API_KEY`），模型默认 `deepseek-chat`。Key 用 Windows DPAPI 加密后写入 `QingKuang.ini`，换电脑或换 Windows 账号需重新填写。翻译服务也可以选「谷歌翻译（免费）」或「微软翻译（免费）」，不需要 Key；两者都是非官方网页接口，可能限流或随时失效，谷歌需要网络能访问谷歌。

设置页使用 [Windows 原生控件](src/platform/windows/settings_host.rs) 和系统字体，通过 [SettingsBackend](src/settings_ui.rs) 读取、应用设置和查询 OCR 下载进度。Windows 发布构建使用体积优化和完整链接时优化，不需要压缩壳。

## 文字识别引擎

- PP-OCRv5 中文模型，ONNX Runtime 推理：`onnxruntime.dll`、`det.onnx`、`rec.onnx`、`dict.txt`。
- 按截图快捷键时在后台预加载模型，用完保留 5 分钟再释放。识别时间取决于设备、选区和图片内容。
- 下载来源：模型来自 ModelScope `RapidAI/RapidOCR`（`ch_PP-OCRv5_det_mobile`、`ch_PP-OCRv5_rec_mobile`、`ppocrv5_dict.txt`）；`onnxruntime.dll` 取自 PyPI 官方包 `onnxruntime` 1.22.0（失败时改用阿里云镜像）。每个文件都按程序里写死的 SHA-256 校验，不一致就不安装。

## 翻译说明

- 截图翻译会将识别出的文字发送给配置的翻译服务。截图本身留在本机。返回编辑会取消尚未发送的请求，已发出的内容无法撤回。请勿分享含有 API Key 的 `QingKuang.ini`。
- 缓存：同一段文字、同一方向再翻译时直接用本机内存里的结果（最近 200 条，程序退出即清空，不写硬盘），不联网不计费；提示词开头固定，发出的请求能命中 DeepSeek 的服务器缓存，本机缓存命中时贴图左下角会标「缓存」。

## 构建

应用由近期稳定版 Rust/Cargo 构建，目标为 `x86_64-pc-windows-gnu`。Windows GNU 工具链需要 `dlltool` 生成导入库，构建脚本可用 Zig 0.14 代替。使用 rustup 时，可通过 `rustup toolchain install stable-x86_64-pc-windows-gnu` 安装，并在构建前运行 `rustup override set stable-x86_64-pc-windows-gnu`。

```powershell
.\build.ps1
```

生成的 `QingKuang.exe` 可直接运行，识别模型在设置里下载。若原程序正在运行，可通过 `-OutputPath .\QingKuang-Rust.exe` 将编译结果写到另一个文件。

Rust 测试覆盖托盘消息循环、截图选区、贴图交互、窗口定位、长截图、设置、OCR 和翻译。`tests/native` 保留历史 C++ 对照测试的适配代码。窗口测试使用独立设置文件和模拟模型下载。

```powershell
.\tests\check_stitch.ps1
.\tests\check_stitch.ps1 -Baseline '..\QingKuang-cpp' -Benchmark
.\tests\check_stitch.ps1 -Baseline '..\QingKuang-cpp' -ModelsDirectory '.\ocr'
```

第二条命令与旧 C++ 版源码（示例放在 `..\QingKuang-cpp`）比较拼接基准。第三条命令使用已安装的 PP-OCRv5 对同一张合成中英文图片识别，比较字符、坐标和置信度。可用 `-Zig` 指定 Zig 路径。构建和测试默认将中间文件写入临时目录。若临时目录包含非 ASCII 字符，可用 `-BuildDirectory` 指定一个仅含 ASCII 字符的路径。

<details>
<summary>开发笔记与回归用例</summary>

## 长截图的约束与反例

- **采样下标在帧内。** 全宽或裁剪范围宽度至少为 16，右侧扣减最多 20。扣减后的取样宽度即使上调到 16，也不会超出原范围。64 个下标均按整数公式 `left + floor((i × width + floor(width / 2)) / 64)` 计算，且 `0 ≤ i ≤ 63`，所以最后一个下标也小于 `left + width`。
- **接受的拼接恰好增长位移行数。** 设已提交高度为 `H`、视口为 `h`、向下位移为 `s > 0`。接缝 `y` 在已验证重叠区 `[0, h - s)` 内。从 `H - h + s + y` 写入 `h - y` 行，末端恰为 `H + s`。起点小于 `H`，因此写入没有空行。所有待用分块先分配成功，再更新像素和参考帧。
- **静止帧可提前判定。** 首次拼接前，如果输入与已提交首帧逐像素相等，侧栏检测的运动计数全为零。同一采样区的行特征随之相等。首次拼接后，采样区固定，若每行采样亮度与已提交参考相等，形状和能量也相等。这两种路径都满足原算法返回 `Unchanged` 的条件。
- **像素可以对应多个真实位移。** 若内容每 11 行重复，位移 0、11、22 都能得到相同视口。原版和 Rust 版均会把完全相同的视口判为 `Unchanged`。有两组近似同分的远距离候选时仍执行歧义拒绝。Rust 对同分候选按位移从小到大排序，旧 C++ 比较器未规定这一顺序。
- **精确位移可跳过候选排序。** 任意细匹配行的 64 个形状差值总和至多为 511。四个形状值合并为整数平均时，每组平均值的差至多为该组差值总和除以 4 再向上取整。16 组差值总和至多为 `(511 + 16 × 3) / 4`，整数平均不超过粗匹配阈值 8。精确位移只有在所有其它位移的粗匹配行数都低于原有 70% 歧义门槛时才直接进入接缝验证。周期纹理、噪声和无法证明唯一的情况走原候选排序。
- **65,500 行适用于拼接后的输出。** 宽为 16、高为 65,501 的首帧低于像素上限，两个版本都会接收。若已匹配的后续向下拼接会超过 65,500 行，程序返回 `Limit`。

## 翻译 JSON 回归用例

旧版从第一个 `"message"` 开始找 `"content"`。遇到 `{"metadata":{"message":{"content":"internal"}},"choices":[{"message":{"content":"expected"}}]}` 会取到 `internal`。现在按结构读取 `choices[0].message.content`，并从 `usage.prompt_cache_hit_tokens` 读取缓存命中数。本地测试覆盖字段混淆、无效响应、Unicode、制表符、换行和错误消息。

## 拼接性能

以 1920×1080 合成视口、每次向下滚动 37 行测量 `feed`。同一台机器上分别运行备份的 C++ 实现和当前 Rust 实现。预热后取 7 轮的每帧平均时间中位数，单位为微秒。计时范围是拼接模块，屏幕抓取、界面绘制、OCR 和翻译均在计时范围外。

| 操作 | 原始 C++ | 上一版 Rust | 当前 Rust |
| --- | ---: | ---: | ---: |
| 接收首帧 | 1,770.24 | 1,741.96 | 1,716.03 |
| 开始滚动前的静止帧 | 1,996.33 | 284.18 | 288.61 |
| 首次拼接 | 2,046.67 | 609.52 | 533.00 |
| 持续向下滚动 | 622.35 | 440.59 | 370.21 |
| 滚动后的静止帧 | 175.00 | 111.69 | 111.38 |

</details>

## 许可证

MIT，见 [LICENSE](LICENSE)。程序用到的第三方代码及其许可见 [第三方许可说明](docs/third-party/README.md)。可选下载的 PP-OCRv5 模型（Apache-2.0）通过 ONNX Runtime（MIT，Microsoft）运行。
