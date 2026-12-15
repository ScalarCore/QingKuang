# 随包声明核验（Windows GNU x64）

把 [NOTICES.txt](NOTICES.txt) 与项目 LICENSE 一起放进发布包，勿打包整个工作区。这里不替项目选择许可。清单覆盖本次 Cargo 解析的 85 个第三方包，含构建期依赖，不代表这些包全部链接进主程序。原文按相同内容合并，统一换行并去除行末空白。

- 依赖来源：以 Cargo.lock 为准。注册表包缺少根目录许可文本时，使用包中 .cargo_vcs_info.json 指向的固定提交，原始网址列在对应声明中（AccessKit、egui、egui_software_backend、profiling）。OR 选项只列一份可选文本；保留原始许可表达式。没有添加上游未声明的作者。
- Windows 字体：关闭 egui 默认字体，使用空字体集，在运行时读取 Segoe UI、微软雅黑等中文字体和 Segoe UI Symbol，不随包复制。对 3,998,208 字节的候选程序逐一检索 epaint_default_fonts 0.34.3 的四个 TTF；仅匹配到 Ubuntu-Light.ttf（361,676 字节，声明 17），作为内置回退。署名来自字体 name 表，许可来自 fonts/UFL.txt。
- 源码依赖：Hack、Noto Emoji、emoji-icon 仍存在于上游包，未嵌入此 Windows 程序。保留标明来源的声明 16、18、19 仅作参考。包级许可表达式不等同于分发字体清单。
- 生成表：unicode-ident 的 src/tables.rs 标注由 UCD 生成，附 LICENSE-UNICODE；unicode-segmentation 附 COPYRIGHT 和 src/tables.rs 文件头。软件包与生成数据的声明分别保留。
- OCR：ort-sys 绑定已列入；另行下载的 ONNX Runtime DLL、检测模型、识别模型及字典未纳入。若改成预装或镜像，须单独核对并提交对应版本的许可、第三方声明和模型来源，见[发布检查](../open-source-release.md)。

每次改目标、依赖、功能开关或字体后，按最终构建重核。以下从仓库根目录执行，只验证依赖清单是否过期，不替代逐文件审查：

~~~powershell
$meta = cargo metadata --locked --format-version 1 --filter-platform x86_64-pc-windows-gnu | ConvertFrom-Json
if ($LASTEXITCODE -ne 0) { throw 'cargo metadata failed' }
$actual = $meta.packages | Where-Object source | ForEach-Object { "$($_.name) $($_.version) | $($_.license)" }
$notices = Get-Content -Encoding UTF8 docs/third-party/NOTICES.txt
$listed = $notices | Where-Object { $_ -match '^[A-Za-z0-9_-]+ [0-9][^ ]* \| .+ \| [0-9, ]+$' } | ForEach-Object { $_ -replace ' \| [0-9, ]+$','' }
Compare-Object $actual $listed
~~~

无输出表示包名、版本和许可表达式一致。仍须核对最终二进制、工具链运行库及单独附带的文件。不要把此 Windows 清单直接作为其他平台的发布声明。

核验样本 SHA-256：932607c57b89f968dbd7e440c8b76135f6b23581fe79a6f3a96a3d03afd073a8。换包后须重新核对，不能用样本摘要代替正式发布摘要。
