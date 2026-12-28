# 轻框截图 · Windows x64

在 Windows 上使用 PowerShell 7、Rust GNU x64、NSIS 3 Unicode 和 7-Zip。将 cargo、rustc、dlltool、makensis.exe、7z.exe 放入本次会话的 PATH。没有单独的 dlltool 时可传入 -Zig。GNU 工具链可使用 Rust 自带的链接器，避免同时引入其他版本的 MinGW。安装程序采用 NSIS 通用 32 位引导，检查 64 位 Windows 10 或更高版本后，安装 AMD64 主程序。

```powershell
# 从项目根目录执行
. ./tools/windows-cargo.ps1
Invoke-QingKuangWindowsCargo -Zig 'zig' -CargoArguments @('test','--locked','--target','x86_64-pc-windows-gnu','--','--test-threads=1')
./packaging/package.ps1 -OutputDir "$PWD/target/release-files"
```

打包脚本先编译，再从空目录按清单打包，输出 Setup、便携 ZIP、portable 文件夹和 SHA256SUMS.txt。可指定 -Binary 复用已构建的主程序。图标、清单及版本信息已编译到 assets/app.o。正常构建不依赖 Node.js、图像处理库或外部 UI 框架。

更新版本时同步 Cargo.toml、Cargo.lock、assets/app.rc、assets/app.manifest、网站版本和产品记录，重新编译资源。在更改编译器或依赖后按 [许可说明](../docs/third-party/README.md) 再生并核对许可文件。

```powershell
# 仅用于重新生成资源。需要 Node.js、sharp 和 LLVM-MinGW 的 llvm-windres
npm.cmd install --prefix ./target/icon-tools sharp
$env:NODE_PATH = (Resolve-Path ./target/icon-tools/node_modules).Path
node tools/icons.cjs
node packaging/welcome.cjs
Push-Location assets
llvm-windres -c 65001 -i app.rc -o app.o -O coff
Pop-Location
```

启动时仍使用轻框原来的单实例锁。测试前在托盘退出已有轻框，不强制结束正在录制或编辑的进程。安装到当前用户的 `%LOCALAPPDATA%\Programs\NerionX\QingKuang`。安装和卸载支持 /S。程序占用时安装流程会停止并返回 2。卸载仅清除安装文件、快捷方式和指向此副本的启动项，保留配置及用户下载的模型。

[轻框官网](https://qingkuang.nerionx.com/)
