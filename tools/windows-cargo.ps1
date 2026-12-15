function Invoke-QingKuangWindowsCargo {
    param([string]$Zig, [string[]]$CargoArguments)

    # Newer raw-dylib dependencies need dlltool for the GNU Windows target. Zig
    # provides it, so the build also works without a separate MinGW installation.
    $previousZig = $env:QINGKUANG_ZIG_DLLTOOL
    $previousFlags = $env:CARGO_ENCODED_RUSTFLAGS
    try {
        if (-not (Get-Command dlltool.exe -ErrorAction SilentlyContinue)) {
            $env:QINGKUANG_ZIG_DLLTOOL = (Get-Command $Zig -ErrorAction Stop).Source
            $separator = [string][char]31
            $flags = @()
            if ($previousFlags) {
                $flags = $previousFlags -split $separator
            } elseif ($env:RUSTFLAGS) {
                $flags = $env:RUSTFLAGS -split '\s+'
            } elseif ($env:CARGO_TARGET_X86_64_PC_WINDOWS_GNU_RUSTFLAGS) {
                $flags = $env:CARGO_TARGET_X86_64_PC_WINDOWS_GNU_RUSTFLAGS -split '\s+'
            }
            if (-not ($flags -match 'dlltool=')) {
                $dlltool = Join-Path $PSScriptRoot 'zig-dlltool.cmd'
                $env:CARGO_ENCODED_RUSTFLAGS = (@($flags) + @('-C', "dlltool=$dlltool")) -join $separator
            }
        }
        & cargo @CargoArguments
    } finally {
        $env:QINGKUANG_ZIG_DLLTOOL = $previousZig
        $env:CARGO_ENCODED_RUSTFLAGS = $previousFlags
    }
}
