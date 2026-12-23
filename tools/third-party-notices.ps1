# Writes docs/third-party/NOTICES.txt for everything that is linked into QingKuang.exe.
# Run it again after changing Cargo.lock or the toolchain. -Check only compares.
param(
    # mingw-w64 license text. Zig ships it as lib/libc/mingw/COPYING.
    [Parameter(Mandatory = $true)][string]$MingwLicense,
    [switch]$Check
)
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
$output = Join-Path $root 'docs\third-party\NOTICES.txt'
$manifest = Join-Path $root 'Cargo.toml'
$target = 'x86_64-pc-windows-gnu'
$utf8 = New-Object System.Text.UTF8Encoding $false

function Read-Text([string]$Path) {
    $text = [IO.File]::ReadAllText($Path, $utf8).TrimStart([char]0xfeff) -replace "`r`n?", "`n"
    ($text -replace '(?m)[ \t]+$', '').Trim("`n")
}
function Get-Tree([string]$Edges) {
    $lines = cargo tree --locked --manifest-path $manifest --target $target -e $Edges --prefix none --format '{p}'
    if ($LASTEXITCODE -ne 0) { throw 'cargo tree failed' }
    @($lines | Where-Object { $_ } | ForEach-Object { ($_ -split ' ')[0..1] -join ' ' } | Sort-Object -Unique)
}

# One license text can cover several components.
$notices = [ordered]@{}
function Add-Notice([string]$Component, [string]$Text) {
    # The same license is often only wrapped differently.
    $key = ($Text -replace '\s+', ' ').Trim()
    if (-not $notices.Contains($key)) {
        $notices[$key] = [pscustomobject]@{ Number = $notices.Count + 1; Text = $Text; Used = @() }
    }
    if ($notices[$key].Used -notcontains $Component) { $notices[$key].Used += $Component }
    $notices[$key].Number
}

# Crates from Cargo.lock
$json = cargo metadata --locked --manifest-path $manifest --format-version 1 --filter-platform $target
if ($LASTEXITCODE -ne 0) { throw 'cargo metadata failed' }
$packages = @{}
foreach ($package in ($json | ConvertFrom-Json).packages) {
    if ($package.source) { $packages["$($package.name) v$($package.version)"] = $package }
}
$linked = @(Get-Tree 'normal,no-proc-macro' | Where-Object { $packages.ContainsKey($_) })
$buildOnly = @(Get-Tree 'normal,build' | Where-Object { $packages.ContainsKey($_) -and $linked -notcontains $_ })
$crates = foreach ($id in $linked) {
    $package = $packages[$id]
    $files = @(Get-ChildItem (Split-Path $package.manifest_path) -File |
        Where-Object { $_.Name -match '^(LICEN[SC]E|COPYING|NOTICE|COPYRIGHT)' } | Sort-Object Name)
    # MIT where a crate offers a choice, otherwise its own license file.
    $chosen = @($files | Where-Object { $_.Name -match 'MIT' })
    if (-not $chosen) { $chosen = @($files | Where-Object { $_.Name -match '^(LICEN[SC]E|COPYING)(\.\w+)?$' }) }
    if (-not $chosen) { throw "No license text found for $id" }
    $chosen = @($chosen | Select-Object -First 1) + @($files | Where-Object { $_.Name -match '^NOTICE' })
    $name = $id -replace ' v', ' '
    $numbers = $chosen | ForEach-Object { Add-Notice $name (Read-Text $_.FullName) }
    "$name | $($package.license) | $($numbers -join ', ')"
}

# The Rust standard library and the crates built into it
$sysroot = (rustc --print sysroot).Trim()
$documents = Join-Path $sysroot 'share\doc\rust'
$licenses = Join-Path $documents 'licenses'
# Some of these crates are only listed in the notices of the whole toolchain.
$entries = @{}
$mark = [char]::ConvertFromUtf32(0x1f4e6)
foreach ($document in 'COPYRIGHT.html', 'COPYRIGHT-library.html') {
    $html = [IO.File]::ReadAllText((Join-Path $documents $document), $utf8)
    $html = $html -replace '(?s)<(style|script).*?</\1>', ''
    $plain = [Net.WebUtility]::HtmlDecode(($html -replace '<[^>]+>', '')) -replace "`r`n?", "`n"
    foreach ($part in ($plain -split [regex]::Escape($mark) | Select-Object -Skip 1)) {
        $entries[($part.Trim() -split "`n")[0].Trim()] = $part
    }
}
# The paths compiled into the libraries tell their versions.
$rlibs = @(Get-ChildItem (Join-Path $sysroot "lib\rustlib\$target\lib\*.rlib") | Sort-Object Name)
$latin = [Text.Encoding]::GetEncoding(28591)
$compiled = ($rlibs | ForEach-Object { $latin.GetString([IO.File]::ReadAllBytes($_.FullName)) }) -join "`n"
$skip = '^(core|alloc|std|std_detect|sysroot|test|getopts|proc_macro|panic_\w+|unwind|compiler_builtins|rustc_std_\w+|rustc_literal_escaper)$'
$library = foreach ($file in $rlibs) {
    $name = $file.Name -replace '^lib', '' -replace '-[0-9a-f]+\.rlib$', ''
    if ($name -match $skip) { continue }
    $candidates = @($entries.Keys | Where-Object { ($_ -replace '-\d+\.\d+\.\d+.*$', '').Replace('-', '_') -eq $name } |
        Sort-Object { [version]([regex]::Match($_, '\d+\.\d+\.\d+').Value) })
    if (-not $candidates) { throw "No notice for the standard library crate $name" }
    $pattern = '[\\/]' + $name.Replace('_', '[_-]') + '-(\d+\.\d+\.\d+)[\\/]'
    $found = [regex]::Match($compiled, $pattern)
    # Without the exact version, the text of the newest one applies.
    $id = $candidates[-1]
    if ($found.Success) {
        $id = @($candidates | Where-Object { $_.EndsWith("-$($found.Groups[1].Value)") }) + $id | Select-Object -First 1
        $label = "$($id -replace '-\d+\.\d+\.\d+.*$', '') $($found.Groups[1].Value)"
    } else {
        $label = $id -replace '-(\d+\.\d+\.\d+.*)$', ' $1'
    }
    $entry = $entries[$id]
    $license = [regex]::Match($entry, 'License: *(.+)').Groups[1].Value.Trim()
    $heading = '(?:LICEN[SC]E(?:[-_.][\w.-]+)?|COPYING|COPYRIGHT|UNLICENSE)'
    $texts = [regex]::Matches($entry, "(?msi)^[ \t]*($heading)[ \t]*`$(.*?)(?=^[ \t]*$heading[ \t]*`$|\z)")
    $text = $texts | Where-Object { $_.Groups[1].Value -match 'MIT' } | Select-Object -First 1
    if (-not $text) { $text = $texts | Select-Object -First 1 }
    if (-not $text) { throw "No license text for the standard library crate $id" }
    $body = (($text.Groups[2].Value -replace '(?m)[ \t]+$', '') -replace "`n{3,}", "`n`n").Trim("`n")
    "$label | $license | $(Add-Notice "$label (standard library)" $body)"
}$version = ((rustc --version) -split ' ')[1]
$rust = "Rust standard library $version"
$apache = Add-Notice $rust (Read-Text (Join-Path $licenses 'Apache-2.0.txt'))
$exception = Add-Notice "$rust (compiler_builtins, parts from LLVM)" (Read-Text (Join-Path $licenses 'LLVM-exception.txt'))
$unicode = Add-Notice "$rust (Unicode tables in core)" (Read-Text (Join-Path $licenses 'Unicode-3.0.txt'))

# Start-up code of the GNU toolchain
$mingw = Add-Notice 'mingw-w64 runtime' (Read-Text $MingwLicense)
$gcc = Add-Notice 'libgcc' (Read-Text (Join-Path $licenses 'GCC-exception-3.1.txt'))

$sha = [Security.Cryptography.SHA256]::Create()
$lock = [IO.File]::ReadAllText((Join-Path $root 'Cargo.lock'), $utf8) -replace "`r`n", "`n"
$digest = -join ($sha.ComputeHash($utf8.GetBytes($lock)) | ForEach-Object { $_.ToString('x2') })

$text = @"
QingKuang | Third-party notices
Generated by tools/third-party-notices.ps1. Do not edit by hand.
Target: $target
Cargo.lock (SHA-256 of the text with LF line ends): $digest

This file covers the third-party code linked into QingKuang.exe. QingKuang itself
is licensed under the MIT license in LICENSE. Where a component offers several
licenses, the expression is kept and the text of one of them is reproduced.
The number after each component refers to the texts at the end.

== Rust crates ==
Component | Declared license | Text
$($crates -join "`n")

== Rust standard library ==
$rust | MIT OR Apache-2.0 | $apache
  Copyright: The Rust Project Developers (see https://thanks.rust-lang.org)
  compiler_builtins contains code from LLVM, Copyright 2003-2019 University of
  Illinois at Urbana-Champaign | Apache-2.0 WITH LLVM-exception | $apache, $exception
  Unicode tables in core, Copyright 1991-2024 Unicode, Inc | Unicode-3.0 | $unicode
$($library -join "`n")

== GNU toolchain runtime ==
mingw-w64 runtime (start-up code and C library glue) | $mingw
libgcc (exception handling support) | GPL-3.0-or-later WITH GCC-exception-3.1 | $gcc
  Copyright Free Software Foundation, Inc. The exception allows distributing the
  compiled program under terms of our choice.

== Not included in the program ==
These are downloaded only when the user asks for them in the settings:
  ONNX Runtime 1.22.0, Copyright (c) Microsoft Corporation, MIT
    https://github.com/microsoft/onnxruntime
  PP-OCRv5 mobile models and dictionary, PaddlePaddle Authors, Apache-2.0
    https://github.com/PaddlePaddle/PaddleOCR
    converted to ONNX by RapidOCR, https://github.com/RapidAI/RapidOCR
Fonts and all other DLLs are the ones installed with Windows.
Used only while building: $(($buildOnly -replace ' v', ' ') -join ', ')

"@ -replace "`r`n", "`n"
foreach ($notice in $notices.Values) {
    $text += "===== $($notice.Number) =====`n$($notice.Used -join "`n")`n`n$($notice.Text)`n`n"
}
$text = $text.TrimEnd("`n") + "`n"

if ($Check) {
    if (-not (Test-Path $output) -or [IO.File]::ReadAllText($output, $utf8) -ne $text) {
        throw 'docs/third-party/NOTICES.txt is out of date. Run this script without -Check.'
    }
    "Up to date: $($linked.Count) crates, $($notices.Count) texts"
} else {
    [IO.File]::WriteAllText($output, $text, $utf8)
    "Wrote $output`: $($linked.Count) crates, $($notices.Count) texts"
}
