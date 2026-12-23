//! QingKuang is maintained by ScalarCore.
//! Repository: https://github.com/ScalarCore/QingKuang

#![windows_subsystem = "windows"]

#[cfg(not(windows))]
compile_error!("QingKuang supports Windows only.");

fn main() -> std::process::ExitCode {
    std::process::ExitCode::from(qingkuang_stitch::run() as u8)
}
