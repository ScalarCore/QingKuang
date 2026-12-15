use std::{
    ffi::c_void,
    mem::{size_of, zeroed},
    ptr,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Condvar, Mutex,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};
use windows::Win32::UI::Accessibility::*;
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, POINT, RECT, RPC_E_CHANGED_MODE},
    Graphics::{Dwm::*, Gdi::*},
    System::{Com::*, Threading::GetCurrentProcessId},
    UI::WindowsAndMessaging::*,
};

struct Entry {
    hwnd: HWND,
    rect: RECT,
    children: Vec<RECT>,
}

#[derive(Clone, Copy)]
struct Request {
    point: POINT,
    target: usize,
    notify: usize,
    rect: RECT,
    bounds: RECT,
    generation: u64,
}

struct Reply {
    request: Request,
    chain: Vec<RECT>,
}

#[derive(Default)]
struct Pending {
    request: Option<Request>,
    reply: Option<Reply>,
    shutdown: bool,
}

#[derive(Default)]
struct Work {
    state: Mutex<Pending>,
    ready: Condvar,
    generation: AtomicU64,
}

pub(crate) struct Detector {
    windows: Vec<Entry>,
    bounds: RECT,
    work: Arc<Work>,
    worker: Option<JoinHandle<()>>,
}

impl Detector {
    fn stop(&self) {
        let mut state = self.work.state.lock().unwrap();
        self.work.generation.fetch_add(1, Ordering::Relaxed);
        state.request = None;
        state.reply = None;
    }

    fn request(&self, point: POINT, notify: HWND) -> u64 {
        let Some(target) = self
            .windows
            .iter()
            .find(|entry| contains(entry.rect, point))
        else {
            return 0;
        };
        if self.worker.is_none() {
            return 0;
        }
        let mut state = self.work.state.lock().unwrap();
        let generation = self.work.generation.fetch_add(1, Ordering::Relaxed) + 1;
        state.request = Some(Request {
            point,
            target: target.hwnd as usize,
            notify: notify as usize,
            rect: target.rect,
            bounds: self.bounds,
            generation,
        });
        self.work.ready.notify_one();
        generation
    }
}

impl Drop for Detector {
    fn drop(&mut self) {
        {
            let mut state = self.work.state.lock().unwrap();
            state.shutdown = true;
            state.request = None;
            self.work.generation.fetch_add(1, Ordering::Relaxed);
            self.work.ready.notify_one();
        }
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn contains(rect: RECT, point: POINT) -> bool {
    rect.left <= point.x && point.x < rect.right && rect.top <= point.y && point.y < rect.bottom
}

fn intersect(a: RECT, b: RECT) -> RECT {
    RECT {
        left: a.left.max(b.left),
        top: a.top.max(b.top),
        right: a.right.min(b.right),
        bottom: a.bottom.min(b.bottom),
    }
}

fn dimensions(rect: RECT) -> (i64, i64) {
    (
        i64::from(rect.right) - i64::from(rect.left),
        i64::from(rect.bottom) - i64::from(rect.top),
    )
}

fn area(rect: RECT) -> i64 {
    let (width, height) = dimensions(rect);
    width.saturating_mul(height)
}

fn add(chain: &mut Vec<RECT>, rect: RECT, clip: RECT) {
    let rect = intersect(rect, clip);
    let (w, h) = dimensions(rect);
    if w < 8 || h < 8 {
        return;
    }
    if chain.iter().any(|prior| {
        prior.left.abs_diff(rect.left) <= 2
            && prior.top.abs_diff(rect.top) <= 2
            && prior.right.abs_diff(rect.right) <= 2
            && prior.bottom.abs_diff(rect.bottom) <= 2
    }) {
        return;
    }
    chain.push(rect);
}

fn add_monitor(chain: &mut Vec<RECT>, point: POINT, bounds: RECT) {
    unsafe {
        let monitor = MonitorFromPoint(point, MONITOR_DEFAULTTONEAREST);
        let mut info: MONITORINFO = zeroed();
        info.cbSize = size_of::<MONITORINFO>() as u32;
        if GetMonitorInfoW(monitor, &mut info) != 0 {
            add(chain, info.rcMonitor, bounds);
        }
    }
}

fn sync_chain(entries: &[Entry], bounds: RECT, point: POINT) -> Vec<RECT> {
    let mut chain = Vec::new();
    if let Some(top) = entries.iter().find(|entry| contains(entry.rect, point)) {
        chain.extend(
            top.children
                .iter()
                .copied()
                .filter(|&rect| contains(rect, point)),
        );
        chain.sort_by_key(|&rect| area(rect));
        // Snapshot already clipped and deduplicated the child rectangles.
        add(&mut chain, top.rect, bounds);
    }
    chain
}

unsafe extern "system" fn child(hwnd: HWND, data: LPARAM) -> i32 {
    unsafe {
        let entry = &mut *(data as *mut Entry);
        let mut rect: RECT = zeroed();
        if IsWindowVisible(hwnd) != 0 && GetWindowRect(hwnd, &mut rect) != 0 {
            add(&mut entry.children, rect, entry.rect);
        }
        i32::from(entry.children.len() < 96)
    }
}

struct Snapshot<'a> {
    pid: u32,
    bounds: RECT,
    entries: &'a mut Vec<Entry>,
}

unsafe extern "system" fn top_window(hwnd: HWND, data: LPARAM) -> i32 {
    unsafe {
        let snap = &mut *(data as *mut Snapshot<'_>);
        if IsWindowVisible(hwnd) == 0 || IsIconic(hwnd) != 0 {
            return 1;
        }
        let mut process = 0;
        GetWindowThreadProcessId(hwnd, &mut process);
        let mut name = [0u16; 128];
        let length = GetClassNameW(hwnd, name.as_mut_ptr(), name.len() as i32).max(0) as usize;
        let class = String::from_utf16_lossy(&name[..length]);
        if process == snap.pid && class != "QingKuang.Pin.V2" {
            return 1;
        }
        if matches!(
            class.as_str(),
            "Progman"
                | "WorkerW"
                | "Shell_SecondaryTrayWnd"
                | "tooltips_class32"
                | "QingKuang.Overlay.V2"
                | "QingKuang.Controller.V2"
                | "QingKuang.PinBar.V2"
        ) {
            return 1;
        }

        let mut cloaked = 0u32;
        if DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED as u32,
            (&mut cloaked as *mut u32).cast(),
            4,
        ) >= 0
            && cloaked != 0
        {
            return 1;
        }
        if GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_LAYERED != 0 {
            let (mut alpha, mut flags) = (255, 0);
            if GetLayeredWindowAttributes(hwnd, ptr::null_mut(), &mut alpha, &mut flags) != 0
                && flags & LWA_ALPHA != 0
                && alpha == 0
            {
                return 1;
            }
        }

        let mut rect: RECT = zeroed();
        let result = DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS as u32,
            (&mut rect as *mut RECT).cast(),
            size_of::<RECT>() as u32,
        );
        let (w, h) = dimensions(rect);
        if (result < 0 || w <= 0 || h <= 0) && GetWindowRect(hwnd, &mut rect) == 0 {
            return 1;
        }
        let rect = intersect(rect, snap.bounds);
        let (w, h) = dimensions(rect);
        if w < 12 || h < 12 {
            return 1;
        }

        let mut entry = Entry {
            hwnd,
            rect,
            children: Vec::new(),
        };
        EnumChildWindows(hwnd, Some(child), (&mut entry as *mut Entry) as isize);
        snap.entries.push(entry);
        1
    }
}

struct Uia {
    api: IUIAutomation,
    walker: IUIAutomationTreeWalker,
    cache: IUIAutomationCacheRequest,
}

impl Uia {
    fn new() -> windows::core::Result<Self> {
        unsafe {
            let api: IUIAutomation = windows::Win32::System::Com::CoCreateInstance(
                &CUIAutomation,
                None,
                windows::Win32::System::Com::CLSCTX_INPROC_SERVER,
            )?;
            let walker = api.ControlViewWalker()?;
            let cache = api.CreateCacheRequest()?;
            cache.AddProperty(UIA_BoundingRectanglePropertyId)?;
            cache.AddProperty(UIA_IsOffscreenPropertyId)?;
            cache.SetTreeScope(TreeScope_Element)?;
            Ok(Self { api, walker, cache })
        }
    }

    fn probe(&self, request: Request, obsolete: impl Fn() -> bool) -> Option<Vec<RECT>> {
        fn convert(rect: windows::Win32::Foundation::RECT) -> RECT {
            RECT {
                left: rect.left,
                top: rect.top,
                right: rect.right,
                bottom: rect.bottom,
            }
        }
        unsafe {
            let started = Instant::now();
            let hwnd = windows::Win32::Foundation::HWND(request.target as *mut c_void);
            let mut current = self
                .api
                .ElementFromHandleBuildCache(hwnd, &self.cache)
                .ok()?;
            let mut path = Vec::new();
            if let Ok(rect) = current.CachedBoundingRectangle() {
                add(&mut path, convert(rect), request.rect);
            }
            for _ in 0..12 {
                if obsolete() || started.elapsed() > Duration::from_millis(65) {
                    break;
                }
                let mut candidate = self
                    .walker
                    .GetFirstChildElementBuildCache(&current, &self.cache)
                    .ok();
                let mut best: Option<(IUIAutomationElement, RECT, i64)> = None;
                for _ in 0..80 {
                    let Some(child) = candidate else { break };
                    if obsolete() {
                        break;
                    }
                    if !child.CachedIsOffscreen().unwrap_or_default().as_bool() {
                        if let Ok(rect) = child.CachedBoundingRectangle() {
                            let rect = intersect(convert(rect), request.rect);
                            if contains(rect, request.point) {
                                let size = area(rect);
                                if size >= 64
                                    && best.as_ref().is_none_or(|(_, _, prior)| size < *prior)
                                {
                                    best = Some((child.clone(), rect, size));
                                }
                            }
                        }
                    }
                    candidate = self
                        .walker
                        .GetNextSiblingElementBuildCache(&child, &self.cache)
                        .ok();
                }
                let Some((element, rect, _)) = best else {
                    break;
                };
                add(&mut path, rect, request.rect);
                current = element;
            }
            let mut chain = Vec::new();
            for rect in path.into_iter().rev() {
                add(&mut chain, rect, request.rect);
            }
            add(&mut chain, request.rect, request.bounds);
            add_monitor(&mut chain, request.point, request.bounds);
            Some(chain)
        }
    }
}

fn worker(work: Arc<Work>) {
    let com = unsafe { CoInitializeEx(ptr::null(), COINIT_MULTITHREADED as u32) };
    {
        let uia = if com >= 0 || com == RPC_E_CHANGED_MODE {
            Uia::new().ok()
        } else {
            None
        };
        while let Some(request) = next_request(&work) {
            let obsolete = || work.generation.load(Ordering::Relaxed) != request.generation;
            if obsolete() || request.notify == 0 {
                continue;
            }
            let Some(chain) = uia.as_ref().and_then(|uia| uia.probe(request, obsolete)) else {
                continue;
            };
            if chain.is_empty() {
                continue;
            }

            let mut state = work.state.lock().unwrap();
            if obsolete() {
                continue;
            }
            state.reply = Some(Reply { request, chain });
            let notify = request.notify as HWND;
            // The receiving window also checks the generation before consuming.
            unsafe {
                if IsWindow(notify) != 0 {
                    PostMessageW(
                        notify,
                        WM_APP + 2,
                        (request.generation & 0xffffffff) as usize,
                        (request.generation >> 32) as isize,
                    );
                }
            }
        }
    }
    if com >= 0 {
        unsafe {
            CoUninitialize();
        }
    }
}

fn next_request(work: &Work) -> Option<Request> {
    let state = work.state.lock().unwrap();
    let mut state = work
        .ready
        .wait_while(state, |state| !state.shutdown && state.request.is_none())
        .unwrap();
    if state.shutdown {
        None
    } else {
        state.request.take()
    }
}

type Output = extern "C" fn(*mut c_void, *const RECT, usize);

#[no_mangle]
pub(crate) extern "C" fn qk_detector_create() -> *mut Detector {
    let work = Arc::new(Work::default());
    let worker = {
        let work = Arc::clone(&work);
        thread::Builder::new()
            .name("UI Automation".into())
            .spawn(move || worker(work))
            .ok()
    };
    Box::into_raw(Box::new(Detector {
        windows: Vec::new(),
        bounds: unsafe { zeroed() },
        work,
        worker,
    }))
}

#[no_mangle]
pub(crate) unsafe extern "C" fn qk_detector_destroy(detector: *mut Detector) {
    unsafe { drop(Box::from_raw(detector)) };
}

#[no_mangle]
pub(crate) extern "C" fn qk_detector_snapshot(detector: &mut Detector, bounds: RECT) {
    detector.stop();
    detector.bounds = bounds;
    detector.windows.clear();
    unsafe {
        let mut data = Snapshot {
            pid: GetCurrentProcessId(),
            bounds,
            entries: &mut detector.windows,
        };
        EnumWindows(Some(top_window), (&mut data as *mut Snapshot<'_>) as isize);
    }
}

#[no_mangle]
pub(crate) extern "C" fn qk_detector_sync(
    detector: &Detector,
    point: POINT,
    context: *mut c_void,
    output: Output,
) {
    let mut chain = sync_chain(&detector.windows, detector.bounds, point);
    add_monitor(&mut chain, point, detector.bounds);
    output(context, chain.as_ptr(), chain.len());
}

#[no_mangle]
pub(crate) extern "C" fn qk_detector_request(
    detector: &Detector,
    point: POINT,
    notify: HWND,
) -> u64 {
    detector.request(point, notify)
}

#[no_mangle]
pub(crate) extern "C" fn qk_detector_consume(
    detector: &Detector,
    generation: u64,
    point: &mut POINT,
    context: *mut c_void,
    output: Output,
) -> bool {
    let state = detector.work.state.lock().unwrap();
    let Some(reply) = state
        .reply
        .as_ref()
        .filter(|reply| reply.request.generation == generation)
    else {
        return false;
    };
    if detector.work.generation.load(Ordering::Relaxed) != generation {
        return false;
    }
    *point = reply.request.point;
    output(context, reply.chain.as_ptr(), reply.chain.len());
    true
}

#[no_mangle]
pub(crate) extern "C" fn qk_detector_stop(detector: &Detector) {
    detector.stop();
}

#[cfg(test)]
#[path = "../tests/rust/detector_cases.rs"]
mod tests;
