//! Optional background release check. Only open the fixed project URL.
use crate::{
    http::Request,
    settings::{self, tr},
};
use std::{
    io::Read,
    ptr,
    sync::atomic::{AtomicBool, Ordering},
};
use windows_sys::{
    core::w,
    Win32::{
        Foundation::HWND,
        System::Threading::GetCurrentThreadId,
        UI::{Shell::ShellExecuteW, WindowsAndMessaging::*},
    },
};
const KEY: &str = "check_updates";
const CURRENT: &str = env!("CARGO_PKG_VERSION");
static BUSY: AtomicBool = AtomicBool::new(false);
pub(crate) const READY: u32 = WM_APP + 77;
pub(crate) fn enabled() -> bool {
    settings::lookup(&settings::read(), KEY) == "1"
}
pub(crate) fn toggle() -> bool {
    settings::save(&[(KEY.into(), if enabled() { "0" } else { "1" }.into())])
}
fn version(tag: &str) -> Option<[u32; 3]> {
    let mut digits = tag.strip_prefix('v').unwrap_or(tag).split('.');
    let mut result = [0; 3];
    for part in &mut result {
        let n = digits.next()?;
        if !n.bytes().all(|c| c.is_ascii_digit()) {
            return None;
        }
        *part = n.parse().ok()?;
    }
    digits.next().is_none().then_some(result)
}
fn check() -> Option<usize> {
    let resp = Request {
        agent: "QingKuang",
        method: "GET",
        host: "api.github.com",
        path: "/repos/ScalarCore/QingKuang/releases/latest",
        header: "Accept: application/vnd.github+json\r\n",
        body: &[],
        timeouts_ms: [3000, 4000, 4000, 6000],
    }
    .send_https(443, false)
    .ok()?;
    if resp.status == 404 {
        return Some(3);
    }
    if resp.status != 200 {
        return None;
    }
    let json: serde_json::Value = serde_json::from_reader(resp.take(512 * 1024)).ok()?;
    let latest = version(json["tag_name"].as_str()?)?;
    Some(if latest > version(CURRENT)? { 2 } else { 1 })
}
pub(crate) fn start(hwnd: HWND, automatic: bool) {
    if BUSY.swap(true, Ordering::AcqRel) {
        return;
    }
    let owner = hwnd as usize;
    if std::thread::Builder::new()
        .name("release-check".into())
        .spawn(move || {
            let status = check().unwrap_or(0);
            BUSY.store(false, Ordering::Release);
            if !automatic || status == 2 {
                unsafe {
                    PostMessageW(owner as HWND, READY, status, automatic as isize);
                }
            }
        })
        .is_err()
    {
        BUSY.store(false, Ordering::Release);
    }
}
pub(crate) const HOME_URL: &str = "https://nerionx.com/";
/// Only open fixed links on an explicit user action.
pub(crate) unsafe fn browse(hwnd: HWND, page: &'static str) {
    let url: Vec<_> = page.encode_utf16().chain([0]).collect();
    let result = ShellExecuteW(
        hwnd,
        w!("open"),
        url.as_ptr(),
        ptr::null(),
        ptr::null(),
        SW_SHOWNORMAL,
    );
    if (result as isize) <= 32 {
        let message = format!(
            "{}\n{page}",
            tr("无法打开浏览器，请访问", "Open this link in a browser")
        );
        let message: Vec<_> = message.encode_utf16().chain([0]).collect();
        MessageBoxW(hwnd, message.as_ptr(), w!("NerionX"), MB_ICONWARNING);
    }
}
pub(crate) unsafe fn report(hwnd: HWND, status: usize) {
    let msg = match status {
        1 => tr("已是最新稳定版。", "You have the latest stable release."),
        2 => tr(
            "发现新版，打开 GitHub 发布页下载？",
            "A new version is available. Open GitHub Releases?",
        ),
        3 => tr(
            "暂未找到公开的稳定版，请确认仓库已发布。",
            "No public stable release was found.",
        ),
        _ => tr(
            "检查失败，请稍后重试。",
            "Could not check for updates. Try again later.",
        ),
    };
    let label: Vec<_> = format!("QingKuang  v{CURRENT}\n\n{msg}")
        .encode_utf16()
        .chain([0])
        .collect();
    // In front of the settings window if the check was started there.
    let front = GetLastActivePopup(GetForegroundWindow());
    let own = GetWindowThreadProcessId(front, ptr::null_mut()) == GetCurrentThreadId();
    if MessageBoxW(
        if own { front } else { hwnd },
        label.as_ptr(),
        w!("QingKuang"),
        MB_ICONINFORMATION | if status == 2 { MB_YESNO } else { MB_OK },
    ) == IDYES
    {
        browse(
            hwnd,
            "https://github.com/ScalarCore/QingKuang/releases/latest",
        );
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stable_versions_only() {
        assert!(version("v1.10.0") > version("1.9.9"));
        assert!(version(CURRENT).is_some());
        for bad in ["1.1.0-beta", "v1.2", "1.2.3.4", "+1.0.0", "1..0"] {
            assert_eq!(version(bad), None);
        }
    }
}
