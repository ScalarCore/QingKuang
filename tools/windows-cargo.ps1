function Invoke-QingKuangWindowsCargo {
    param([string]$Zig, [string[]]$CargoArguments)

    $previousZig = $env:QINGKUANG_ZIG_DLLTOOL
    $previousFlags = $env:CARGO_ENCODED_RUSTFLAGS
    try {
        $separator = [string][char]31
        $flags = @()
        if ($previousFlags) {
            $flags = $previousFlags -split $separator
        } elseif ($env:RUSTFLAGS) {
            $flags = $env:RUSTFLAGS -split '\s+'
        } elseif ($env:CARGO_TARGET_X86_64_PC_WINDOWS_GNU_RUSTFLAGS) {
            $flags = $env:CARGO_TARGET_X86_64_PC_WINDOWS_GNU_RUSTFLAGS -split '\s+'
        }
        # Panic messages would otherwise carry the folders of the build machine.
        $cargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $HOME '.cargo' }
        $flags = @($flags) + "--remap-path-prefix=$cargoHome=cargo"
        # Newer raw-dylib dependencies need dlltool for the GNU Windows target. Zig
        # provides it, so the build also works without a separate MinGW installation.
        if (-not (Get-Command dlltool.exe -ErrorAction SilentlyContinue)) {
            $env:QINGKUANG_ZIG_DLLTOOL = (Get-Command $Zig -ErrorAction Stop).Source
            if (-not ($flags -match 'dlltool=')) {
                $flags += '-C', "dlltool=$(Join-Path $PSScriptRoot 'zig-dlltool.cmd')"
            }
        }
        $env:CARGO_ENCODED_RUSTFLAGS = $flags -join $separator
        & cargo @CargoArguments
    } finally {
        $env:QINGKUANG_ZIG_DLLTOOL = $previousZig
        $env:CARGO_ENCODED_RUSTFLAGS = $previousFlags
    }
}
