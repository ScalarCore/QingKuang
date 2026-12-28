param(
    [string]$Zig = '',
    [string]$OutputPath = (Join-Path $PSScriptRoot 'QingKuang.exe'),
    [string]$BuildDirectory = $env:CARGO_TARGET_DIR
)

$ErrorActionPreference = 'Stop'

. (Join-Path $PSScriptRoot 'tools/windows-cargo.ps1')

if (-not $Zig -and -not (Get-Command dlltool.exe -ErrorAction SilentlyContinue)) {
    $cmd = Get-Command zig -ErrorAction SilentlyContinue
    if ($cmd) {
        $Zig = $cmd.Source
    } elseif (Test-Path "$env:TEMP\qingkuang-build-tools\ziglang\zig.exe") {
        $Zig = "$env:TEMP\qingkuang-build-tools\ziglang\zig.exe"
    } else {
        throw "zig.exe not found. Pass -Zig C:\path\to\zig.exe"
    }
}

$rustTarget = 'x86_64-pc-windows-gnu'
if (-not $BuildDirectory) {
    # GNU ld cannot reliably write build-script executables under a Chinese path.
    $BuildDirectory = Join-Path $env:TEMP 'QingKuang-build'
}
$targetDir = $BuildDirectory
Invoke-QingKuangWindowsCargo -Zig $Zig -CargoArguments @('rustc', '--release', '--locked', '--bin', 'qingkuang', '--manifest-path', (Join-Path $PSScriptRoot 'Cargo.toml'), '--target', $rustTarget, '--target-dir', $targetDir, '--', '-C', 'strip=symbols')
if ($LASTEXITCODE -ne 0) {
    throw "Rust build failed with exit code $LASTEXITCODE."
}
$binary = Join-Path $targetDir "$rustTarget/release/qingkuang.exe"
Copy-Item -LiteralPath $binary -Destination $OutputPath -Force
Get-Item -LiteralPath $OutputPath | Select-Object Name, @{n='KB';e={[math]::Round($_.Length/1KB,1)}}, LastWriteTime
