param(
    [string]$Zig = 'zig',
    [string]$Baseline,
    [string]$BuildDirectory = $env:CARGO_TARGET_DIR,
    [string]$ModelsDirectory,
    [switch]$Benchmark
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
. (Join-Path $root 'tools/windows-cargo.ps1')
$target = 'x86_64-pc-windows-gnu'
if (-not $BuildDirectory) {
    # GNU ld on Windows can fail to open an output path containing Chinese characters.
    $sha = [Security.Cryptography.SHA256]::Create()
    try {
        $id = [BitConverter]::ToString($sha.ComputeHash([Text.Encoding]::UTF8.GetBytes($root)))
        $BuildDirectory = Join-Path $env:TEMP "QingKuang-tests-$($id.Substring(0, 23))"
    } finally {
        $sha.Dispose()
    }
}
$buildDir = $BuildDirectory
$manifest = Join-Path $root 'Cargo.toml'

function Assert-ExitCode {
    if ($LASTEXITCODE -ne 0) {
        throw "Previous command exited with $LASTEXITCODE."
    }
}

Invoke-QingKuangWindowsCargo -Zig $Zig -CargoArguments @('test', '--locked', '--manifest-path', $manifest, '--target', $target, '--target-dir', $buildDir)
Assert-ExitCode
Invoke-QingKuangWindowsCargo -Zig $Zig -CargoArguments @('rustc', '--release', '--locked', '--lib', '--crate-type', 'staticlib', '--manifest-path', $manifest, '--target', $target, '--target-dir', $buildDir)
Assert-ExitCode
$stitchLibrary = Join-Path $buildDir "$target/release/libqingkuang_stitch.a"
$native = @($stitchLibrary, '-lkernel32', '-lntdll', '-luserenv', '-lws2_32', '-ldbghelp', '-lapi-ms-win-core-synch-l1-2-0',
    '-ladvapi32', '-luser32', '-lwinhttp', '-lgdi32', '-lcomctl32', '-lgdiplus', '-lole32', '-lshell32', '-ldwmapi',
    '-loleaut32', '-limm32', '-lpropsys', '-lcomdlg32', '-lapi-ms-win-core-winrt-error-l1-1-0',
    '-lapi-ms-win-core-winrt-l1-1-0', '-lapi-ms-win-core-winrt-string-l1-1-0')

function Invoke-StitchCheck($File, $Include, $Variant, $Link) {
    $exe = Join-Path $buildDir "$([IO.Path]::GetFileNameWithoutExtension($File))-$Variant.exe"
    & $Zig c++ -target x86_64-windows-gnu -std=c++20 -O2 -I $Include (Join-Path $PSScriptRoot $File) @Link -o $exe
    Assert-ExitCode
    Write-Host "$Variant $File"
    & $exe
    Assert-ExitCode
}

$checks = @('scroll_stitch_test.cpp')
if ($Benchmark) {
    $checks += 'stitch_bench.cpp'
}
foreach ($file in $checks) {
    if ($Baseline) {
        Invoke-StitchCheck $file (Join-Path $Baseline 'src') 'cpp' @()
    }
    Invoke-StitchCheck $file (Join-Path $PSScriptRoot 'native') 'rust' $native
}
$bridgeDir = Join-Path $buildDir "bridge-$([Guid]::NewGuid())"
New-Item -ItemType Directory -Path $bridgeDir | Out-Null
$bridge = Join-Path $bridgeDir 'settings_bridge_test.exe'
$src = Join-Path $PSScriptRoot 'native'
& $Zig c++ -target x86_64-windows-gnu -std=c++20 -O2 -I $src (Join-Path $PSScriptRoot 'settings_bridge_test.cpp') (Join-Path $src 'settings.cpp') (Join-Path $src 'translate.cpp') @native -o $bridge
Assert-ExitCode
& $bridge
Assert-ExitCode
$windowTest = Join-Path $bridgeDir 'settings_window_test.exe'
& $Zig c++ -target x86_64-windows-gnu -std=c++20 -O2 -DUNICODE -D_UNICODE -I $src (Join-Path $PSScriptRoot 'settings_window_test.cpp') (Join-Path $src 'settings.cpp') @native -o $windowTest
Assert-ExitCode
& $windowTest
Assert-ExitCode
$detectorTest = Join-Path $bridgeDir 'detector_window_test.exe'
& $Zig c++ -target x86_64-windows-gnu -std=c++20 -O2 -I $src (Join-Path $PSScriptRoot 'detector_window_test.cpp') (Join-Path $src 'detector.cpp') @native -o $detectorTest
Assert-ExitCode
& $detectorTest
Assert-ExitCode
$scrollTest = Join-Path $bridgeDir 'scroll_window_test.exe'
& $Zig c++ -target x86_64-windows-gnu -std=c++20 -O2 -I $src (Join-Path $PSScriptRoot 'scroll_window_test.cpp') @native -o $scrollTest
Assert-ExitCode
& $scrollTest
Assert-ExitCode
$windowsOcrTest = Join-Path $bridgeDir 'windows_ocr_test.exe'
& $Zig c++ -target x86_64-windows-gnu -std=c++20 -O2 -I $src (Join-Path $PSScriptRoot 'windows_ocr_test.cpp') @native -o $windowsOcrTest
Assert-ExitCode
& $windowsOcrTest
Assert-ExitCode
$ocrWindowTest = Join-Path $bridgeDir 'ocr_result_window_test.exe'
& $Zig c++ -target x86_64-windows-gnu -std=c++20 -O2 -I $src (Join-Path $PSScriptRoot 'ocr_window_test.cpp') @native -o $ocrWindowTest
Assert-ExitCode
& $ocrWindowTest
Assert-ExitCode

$marks = Join-Path $bridgeDir 'render_marks_rust.exe'
$marksSource = Join-Path $PSScriptRoot 'render_marks_test.cpp'
& $Zig c++ -target x86_64-windows-gnu -std=c++20 -O2 -DUNICODE -D_UNICODE -DQK_RUST_MARK_STORE -I $src $marksSource (Join-Path $src 'renderer.cpp') @native -o $marks
Assert-ExitCode
$currentMarks = @(& $marks)
Assert-ExitCode
if ($Baseline) {
    $oldSrc = Join-Path $Baseline 'src'
    $oldMarks = Join-Path $bridgeDir 'render_marks_baseline.exe'
    & $Zig c++ -target x86_64-windows-gnu -std=c++20 -O2 -DUNICODE -D_UNICODE -I $oldSrc $marksSource (Join-Path $oldSrc 'renderer.cpp') -lgdi32 -lgdiplus -luser32 -lcomdlg32 -o $oldMarks
    Assert-ExitCode
    $legacyMarks = @(& $oldMarks)
    Assert-ExitCode
    if (($legacyMarks -join "`n") -cne ($currentMarks -join "`n")) {
        throw 'Rendered pixels differ from the C++ baseline.'
    }
    Write-Host 'PASS: annotations, selection chrome, toolbars, text editing and tooltip match the C++ baseline'
}

if ($ModelsDirectory) {
    $models = (Resolve-Path -LiteralPath $ModelsDirectory).Path
    New-Item -ItemType Junction -Path (Join-Path $bridgeDir 'ocr') -Target $models | Out-Null
    $fixture = Join-Path $PSScriptRoot 'ppocr_model_test.cpp'
    $modelTest = Join-Path $bridgeDir 'ppocr_rust.exe'
    & $Zig c++ -target x86_64-windows-gnu -std=c++20 -O2 -I $src $fixture (Join-Path $src 'ppocr.cpp') @native -o $modelTest
    Assert-ExitCode
    $observed = @(& $modelTest)
    Assert-ExitCode
    if ($Baseline) {
        $oldSrc = Join-Path $Baseline 'src'
        $oldModelTest = Join-Path $bridgeDir 'ppocr_baseline.exe'
        & $Zig c++ -target x86_64-windows-gnu -std=c++20 -O2 -I $oldSrc $fixture (Join-Path $oldSrc 'ppocr.cpp') -lgdi32 -o $oldModelTest
        Assert-ExitCode
        $expected = @(& $oldModelTest)
        Assert-ExitCode
        if (($expected -join "`n") -cne ($observed -join "`n")) {
            throw 'PP-OCR results differ from the C++ baseline.'
        }
        Write-Host 'PASS: PP-OCR matches the C++ baseline on the bilingual image'
    }
    Write-Host $observed[0]
}
