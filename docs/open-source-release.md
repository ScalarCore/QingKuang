# 轻框 0.1.3 发布检查

**源码和可执行文件分开发布。** 打包时只使用核验过的文件。这里的大小适用于 Windows x64 的 0.1.3 版。[下载页面](https://github.com/ScalarCore/QingKuang/releases/tag/v0.1.3)列出了实际文件大小和 SHA-256。

## Windows 体积基线

| 文件 | 字节 | 分发方式 |
| --- | ---: | --- |
| QingKuang.exe | 1,197,056 | 主程序，保留系统 OCR 回退 |
| QingKuang-0.1.3-Setup-x64.exe | 635,429 | 当前用户安装 |
| QingKuang-0.1.3-win-x64.zip | 649,860 | 便携版 |
| onnxruntime.dll | 14,855,240 | 按需下载 |
| det.onnx | 4,819,576 | 按需下载 |
| rec.onnx | 16,631,306 | 按需下载 |
| dict.txt | 74,012 | 按需下载 |

下载包约 660KB，主程序约 1.1MB。可选 OCR 模型和推理组件单独下载。发布时从空目录开始，仅放新编译的程序、许可证、说明和必要声明，重新记录大小与 SHA-256。排除旧版程序、配置、截图、日志、调试文件、模型及整个构建目录。

## 发布前要确认

- 根目录已有 MIT 文本，维护者确认适用范围和署名后再发布。Cargo 的 publish = false 保持不变。
- 发布包附带 [NOTICES.txt](third-party/NOTICES.txt) 和项目 LICENSE。程序不内嵌字体。清单的范围和重新生成的方法见[第三方许可说明](third-party/README.md)，发布前用 `-Check` 核对一次。
- src/ocr_models.rs 从 PyPI 的 onnxruntime 1.22.0 Windows x64 wheel 提取 DLL，从 ModelScope RapidAI/RapidOCR 获取 PP-OCRv5 模型和字典。首检本地四个文件与固定摘要一致。摘要仅验证内容；如需镜像或离线分发，先逐件核对上游版本、授权和 NOTICE。模型路径使用 master，建议固定版本，校验失败不得跳过。
- 首次提交前检查所有候选文件和作者信息。运行配置可能含密钥，禁止强制添加。对外截图用模拟数据。不要把备用二进制、个人目录或临时凭据当作示例。

## 复核命令（PowerShell，项目根目录）

~~~powershell
git status --short --untracked-files=all
git check-ignore -v QingKuang.ini ocr/det.onnx QingKuang.exe target/
git diff --cached --name-only
git ls-files -- '*.ini' '*.exe' '*.pdb' 'ocr/*' 'target/*' '.env*' '*.pem' '*.key'
# 上一条应无输出；有提交后再运行历史扫描
gitleaks git --redact=100 --log-opts="--all"
cargo tree --locked --target x86_64-pc-windows-gnu -e normal
(cargo metadata --locked --format-version 1 --filter-platform x86_64-pc-windows-gnu | ConvertFrom-Json).packages | Select-Object name,version,license,license_file
Get-Item .\QingKuang.exe | Select-Object Name,Length
Get-FileHash .\QingKuang.exe -Algorithm SHA256
~~~

从干净检出重新构建，在空配置下验证截图、取色、系统 OCR；再单独验证模型安装、断网回退和翻译未配置时的提示。记录实测结果。
