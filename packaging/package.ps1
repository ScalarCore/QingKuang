param(
    [string]$MakeNsis = 'makensis.exe',
    [string]$SevenZip = '7z.exe',
    [string]$Zig,
    [string]$OutputDir = (Join-Path $PSScriptRoot '../../Release/NerionX/QingKuang'),
    [string]$Binary
)
$ErrorActionPreference='Stop'
$root = Split-Path $PSScriptRoot
$version = (Select-String '^version = "([^"]+)"' "$root/Cargo.toml").Matches[0].Groups[1].Value
$name = "QingKuang-$version"
$dest = [IO.Directory]::CreateDirectory([IO.Path]::GetFullPath($OutputDir, $PWD.Path)).FullName
$work = [IO.Directory]::CreateTempSubdirectory('qk-pack-').FullName
$stage = [IO.Directory]::CreateDirectory("$work\files").FullName
if ($Binary) {
    Copy-Item -LiteralPath $Binary -Destination "$stage\QingKuang.exe"
} else {
    & "$root/build.ps1" -Zig $Zig -OutputPath "$stage\QingKuang.exe"
}
$info = (Get-Item "$stage\QingKuang.exe").VersionInfo
$pe = [IO.File]::ReadAllBytes("$stage\QingKuang.exe")
if ($info.CompanyName -ne 'NerionX' -or $info.ProductVersion -ne $version -or
   [BitConverter]::ToUInt16($pe, [BitConverter]::ToInt32($pe,60)+4) -ne 0x8664) {
    throw 'Expected a matching NerionX AMD64 build.'
}
Copy-Item -LiteralPath "$root\LICENSE","$root\docs\third-party\NOTICES.txt" -Destination $stage
Get-Content "$PSScriptRoot\使用说明.txt" | Set-Content "$stage\使用说明.txt" -Encoding utf8BOM
$installer = "$name-Setup-x64.exe"
$portable = "$name-win-x64.zip"
& $MakeNsis /V3 /INPUTCHARSET UTF8 "/DVERSION=$version" "/DSTAGE=$stage" "/DOUTPUT=$work\$installer" "$PSScriptRoot\Setup.nsi"
if ($LASTEXITCODE) { throw 'NSIS failed' }
Push-Location $stage
try {
    & $SevenZip a -tzip -mm=Deflate -mx=9 -mcu=on "$work\$portable" 'QingKuang.exe' 'LICENSE' 'NOTICES.txt' '使用说明.txt'
    if ($LASTEXITCODE) { throw 'ZIP failed' }
} finally { Pop-Location }
$artifacts = @($installer, $portable, 'portable\QingKuang.exe', 'portable\LICENSE', 'portable\NOTICES.txt', 'portable\使用说明.txt')
[IO.Directory]::CreateDirectory("$dest\portable") | Out-Null
Copy-Item -LiteralPath "$work\$installer","$work\$portable" -Destination $dest
$lines = foreach ($file in $artifacts) {
    if ($file.StartsWith('portable\')) {
        Copy-Item -LiteralPath (Join-Path $stage (Split-Path $file -Leaf)) -Destination "$dest\$file"
    }
    "$((Get-FileHash -LiteralPath "$dest\$file").Hash)  $($file.Replace('\','/'))"
}
$lines | Set-Content "$dest\SHA256SUMS.txt" -Encoding utf8
$artifacts | ForEach-Object { Get-Item -LiteralPath "$dest\$_" | Select-Object Name, Length }
# The staging directory was created by this invocation and contains only release files.
if ((Split-Path $work) -eq [IO.Path]::GetTempPath().TrimEnd('\') -and (Split-Path $work -Leaf) -like 'qk-pack-*') {
    Remove-Item -LiteralPath $work -Recurse -Force
}
