# 第三方许可说明（Windows GNU x64）

发布时把 [NOTICES.txt](NOTICES.txt) 和项目 [LICENSE](../../LICENSE) 与 `QingKuang.exe` 放在一起。清单由脚本生成，不要手工修改。

## 清单包含什么

- **Rust 依赖包**：只列编进 `QingKuang.exe` 的包，附各包自带的许可原文。提供多种许可的包保留原始许可表达式，附其中一份原文（有 MIT 时用 MIT）。
- **Rust 标准库**：包括随它编译的小型库、来自 LLVM 的部分和 Unicode 数据表。
- **GNU 工具链运行库**：MinGW-w64 启动代码，以及 libgcc 的异常处理支持。libgcc 适用 GCC 运行库例外条款，不影响本项目使用 MIT 许可。
- **仅构建时使用的包**：只列名称，它们不在程序里。

## 没有随程序分发的内容

- **识别组件**：ONNX Runtime（MIT）和 PP-OCRv5 模型、字典（Apache-2.0）由用户在设置里自行下载。如果以后改成随包附带或自建镜像，必须另附它们各自的许可和第三方声明。
- **字体**：使用 Windows 已安装的字体，程序里没有嵌入字体。

## 重新生成

修改 `Cargo.lock`、依赖功能开关或升级 Rust 工具链后，在 PowerShell 7 里运行。`-MingwLicense` 指向 MinGW-w64 的许可文件，Zig 自带一份：

```powershell
.\tools\third-party-notices.ps1 -MingwLicense 'C:\zig\lib\libc\mingw\COPYING'
```

加 `-Check` 只核对、不写入；清单过期时会报错。清单里包含标准库版本，所以换一个 Rust 版本也会提示过期，重新生成即可。

如果把别人的源码直接复制进本项目，脚本查不到，需要手工补充声明。
