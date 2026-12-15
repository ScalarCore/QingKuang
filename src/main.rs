//! QingKuang is maintained by ScalarCore.
//! Repository: https://github.com/ScalarCore/QingKuang

#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
fn main() -> std::process::ExitCode {
    std::process::ExitCode::from(qingkuang_stitch::run() as u8)
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn main() -> std::process::ExitCode {
    match qingkuang_stitch::portable::run() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("QingKuang: {err}");
            std::process::ExitCode::FAILURE
        }
    }
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
compile_error!("QingKuang supports Windows, Linux and macOS.");
