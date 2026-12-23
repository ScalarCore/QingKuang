use super::*;
use windows_sys::Win32::System::{LibraryLoader::GetModuleHandleW, StationsAndDesktops::*};

thread_local! {
    static COPIED: RefCell<Option<Vec<u16>>> = const { RefCell::new(None) };
    static FAIL: Cell<bool> = const { Cell::new(false) };
}

fn publish(_: HWND, text: &[u16]) -> bool {
    if FAIL.get() {
        return false;
    }
    COPIED.with(|s| *s.borrow_mut() = Some(text.to_owned()));
    true
}

const SAMPLE: &str = "取词🦊\r\n第二行";

extern "C" fn synthetic_result(_: *mut c_void, ctx: *mut c_void, receive: Receive) -> bool {
    let text: Vec<_> = SAMPLE.encode_utf16().collect();
    let word = Word {
        box_: rect(5, 5, 45, 25),
        line: 0,
        start: [0, 0],
        end: [2, 2],
    };
    let line = Line {
        first: 0,
        end: 1,
        box_: word.box_,
    };
    receive(
        ctx,
        &Payload {
            state: 3,
            model: false,
            words: &word,
            word_count: 1,
            lines: &line,
            line_count: 1,
            text: [Wide::borrowed(&text), Wide::borrowed(&text)],
            summary: Wide::borrowed(&text),
        },
    );
    true
}
extern "C" fn cancel(_: *mut c_void) {}

unsafe fn open() -> HWND {
    let pixels = [0xff808080; 100 * 50];
    let input = Input {
        pixels: pixels.as_ptr(),
        w: 100,
        h: 50,
        selection: rect(0, 0, 100, 50),
        job: ptr::null_mut(),
        hooks: Hooks {
            poll: synthetic_result,
            cancel,
        },
    };
    assert!(qk_open_ocr_window(
        GetModuleHandleW(ptr::null()),
        ptr::null_mut(),
        &input
    ));
    WINDOW.get()
}

unsafe fn key(target: HWND, key: u8) -> bool {
    let mut state = [0; 256];
    state[VK_CONTROL as usize] = 0x80;
    assert_ne!(SetKeyboardState(state.as_ptr()), 0);
    let mut msg: MSG = zeroed();
    msg.hwnd = target;
    msg.message = WM_KEYDOWN;
    msg.wParam = key as usize;
    handle_ocr_message(&msg, publish)
}

// Ordinary desktops share a clipboard, so use a test publisher, not the OS clipboard.
unsafe fn isolate() {
    let name = format!("QingKuangOcrTest-{}", std::process::id());
    let wide: Vec<_> = name.encode_utf16().chain([0]).collect();
    let desktop = CreateDesktopW(
        wide.as_ptr(),
        ptr::null(),
        ptr::null(),
        0,
        DESKTOP_CREATEWINDOW | DESKTOP_CREATEMENU | DESKTOP_READOBJECTS | DESKTOP_WRITEOBJECTS,
        ptr::null(),
    );
    assert!(!desktop.is_null(), "{}", std::io::Error::last_os_error());
    assert_ne!(SetThreadDesktop(desktop), 0);
}

#[test]
fn windows_ocr_copy_shortcuts() {
    const CHILD: &str = "QK_OCR_SHORTCUT_ISOLATED_CHILD";
    if std::env::var_os(CHILD).is_none() {
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "ocr_window::shortcut_tests::windows_ocr_copy_shortcuts",
                "--nocapture",
            ])
            .env(CHILD, "1")
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}\n{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        return;
    }
    unsafe {
        isolate();
        let full: Vec<_> = SAMPLE.encode_utf16().collect();
        for case in [
            "initial",
            "all",
            "keyboard",
            "surrogate",
            "preview",
            "caret",
            "edited",
            "failure",
            "empty",
        ] {
            COPIED.with(|s| *s.borrow_mut() = None);
            let h = open();
            let e = edit(h);
            assert!(key(e, b'C') && IsWindow(h) != 0, "pending OCR");
            assert!(COPIED.with(|s| s.borrow().is_none()));
            SendMessageW(h, WM_TIMER, RESULT_TIMER, 0);
            assert_eq!(read_edit(h), full);
            let mut target = e;
            let expected = match case {
                "all" => {
                    target = GetDlgItem(h, KEEP);
                    SetFocus(target);
                    assert!(key(target, b'A'));
                    assert_eq!(edit_selection(h), (0, full.len()));
                    target = e;
                    full.clone()
                }
                "keyboard" => {
                    let mut state = [0; 256];
                    state[VK_SHIFT as usize] = 0x80;
                    assert_ne!(SetKeyboardState(state.as_ptr()), 0);
                    SendMessageW(e, WM_KEYDOWN, VK_RIGHT as usize, 1);
                    assert_eq!(edit_selection(h), (0, 1));
                    "取".encode_utf16().collect()
                }
                "surrogate" => {
                    SendMessageW(e, EM_SETSEL, 4, 2);
                    "🦊".encode_utf16().collect()
                }
                "preview" => {
                    let state = GetWindowLongPtrW(h, USER) as *const RefCell<Dialog>;
                    let r = (*state).borrow().view.client(rect(5, 5, 45, 25));
                    let xy = (((r.top + r.bottom) / 2) << 16) | ((r.left + r.right) / 2);
                    SendMessageW(h, WM_LBUTTONDOWN, 0, xy as isize);
                    SendMessageW(h, WM_LBUTTONUP, 0, xy as isize);
                    assert_eq!(edit_selection(h), (0, 2));
                    "取词".encode_utf16().collect()
                }
                "caret" => {
                    SendMessageW(e, EM_SETSEL, 2, 2);
                    target = GetDlgItem(h, COPY);
                    SetFocus(target);
                    full.clone()
                }
                "edited" => {
                    SetWindowTextW(e, w!("修改\r\nOK"));
                    "修改\r\nOK".encode_utf16().collect()
                }
                "failure" => {
                    FAIL.set(true);
                    assert!(key(e, b'C') && IsWindow(h) != 0);
                    assert!(COPIED.with(|s| s.borrow().is_none()));
                    FAIL.set(false);
                    full.clone() // retry succeeds
                }
                "empty" => {
                    SetWindowTextW(e, w!(""));
                    assert!(key(e, b'C') && IsWindow(h) != 0);
                    assert!(COPIED.with(|s| s.borrow().is_none()));
                    qk_close_ocr_window();
                    continue;
                }
                _ => full.clone(),
            };
            assert!(key(target, b'C'), "{case}");
            assert_eq!(IsWindow(h), 0, "{case}");
            assert_eq!(
                COPIED.with(|s| s.borrow_mut().take()),
                Some(expected),
                "{case}"
            );
        }
    }
}
