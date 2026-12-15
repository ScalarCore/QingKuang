#ifdef NDEBUG
#undef NDEBUG
#endif
#include "settings.h"
#include "rust_ffi.h"

#include <cassert>
#include <cstdio>

namespace {
enum class State { Idle, Running, Done, Failed };
State current = State::Idle;
bool installed() { return current == State::Done; }
bool startDownload() { current = State::Running; return true; }
int state() { return static_cast<int>(current); }
int progressPermille() { return 620; }
qk::rust::Wide lastError() { return qk::rust::input(L"模拟错误"); }

struct ModelCallbacks {
    bool (*installed)();
    bool (*start)();
    int (*state)();
    int (*progress)();
    qk::rust::Wide (*error)();
};
extern "C" void qk_open_settings_with(HINSTANCE, HWND, ModelCallbacks);
extern "C" void qk_close_settings();

HWND settingsWindow() {
    return FindWindowW(L"QingKuang.Settings.Egui", nullptr);
}

void click(HWND window, int x, int y) {
    // Coordinates are in logical pixels relative to the settings form.
    const UINT dpi = GetDpiForWindow(window);
    const LPARAM location = MAKELPARAM(qk::scaleDpi(x, dpi), qk::scaleDpi(y, dpi));
    SendMessageW(window, WM_MOUSEMOVE, 0, location);
    SendMessageW(window, WM_LBUTTONDOWN, MK_LBUTTON, location);
    SendMessageW(window, WM_LBUTTONUP, 0, location);
}

void key(HWND window, WPARAM vk) {
    SendMessageW(window, WM_KEYDOWN, vk, 0);
    SendMessageW(window, WM_KEYUP, vk, 0);
    UpdateWindow(window);
}

uint64_t snapshot(HWND window) {
    RECT rect{};
    assert(GetClientRect(window, &rect));
    qk::DibBitmap frame;
    assert(frame.create(rect.right, rect.bottom));
    SendMessageW(window, WM_PRINTCLIENT, reinterpret_cast<WPARAM>(frame.dc), PRF_CLIENT);
    GdiFlush();
    uint64_t hash = 1469598103934665603ull;
    bool hasInk = false;
    for (int i = 0; i < frame.width * frame.height; ++i) {
        const auto pixel = frame.pixels[i] & 0xffffff;
        hash = (hash ^ pixel) * 1099511628211ull;
        hasInk |= pixel < 0x888888;
    }
    assert(hasInk);
    return hash;
}
} // namespace

int main() {
    using namespace qk;
    const auto desktopName = L"QingKuang-settings-" + std::to_wstring(GetCurrentProcessId());
    HDESK desktop = CreateDesktopW(desktopName.c_str(), nullptr, nullptr, 0, GENERIC_ALL, nullptr);
    assert(desktop && SetThreadDesktop(desktop));
    const auto instance = GetModuleHandleW(nullptr);
    const auto controller = CreateWindowExW(0, L"STATIC", L"Settings test", WS_POPUP, 0, 0, 0, 0,
                                    nullptr, nullptr, instance, nullptr);
    assert(controller);
    assert(settings::set({{L"capture_hotkey", L"none"}, {L"pin_hotkey", L"none"}, {L"model", L""}}));
    const auto open = [&] { qk_open_settings_with(instance, controller, {installed, startDownload, state, progressPermille, lastError}); };
    open();
    const HWND dialog = settingsWindow();
    assert(dialog);
    open();
    assert(settingsWindow() == dialog);
    const auto idle = snapshot(dialog);

    click(dialog, 60, 251);
    assert(current == State::Running);
    const auto downloading = snapshot(dialog);
    assert(downloading != idle);
    current = State::Failed;
    SendMessageW(dialog, WM_TIMER, 1, 0);
    assert(snapshot(dialog) != downloading);
    click(dialog, 36, 251);
    assert(current == State::Running);
    current = State::Done;
    SendMessageW(dialog, WM_TIMER, 1, 0);
    assert(snapshot(dialog) != downloading);
    // Start a new draft in the default missing-model layout.
    key(dialog, VK_ESCAPE);
    assert(!IsWindow(dialog));
    current = State::Idle;
    open();
    const HWND draft = settingsWindow();
    assert(draft);
    snapshot(draft);
    click(draft, 180, 63);
    key(draft, VK_F6);
    snapshot(draft);
    click(draft, 180, 100);
    key(draft, VK_F6);
    snapshot(draft);
    click(draft, 460, 500);
    assert(IsWindow(draft) && settings::get(L"capture_hotkey") == L"none");
    // Cancel the duplicate shortcut draft. The next save must use fresh values.
    key(draft, VK_ESCAPE);
    assert(!IsWindow(draft));
    open();
    const HWND reopened = settingsWindow();
    assert(reopened);
    snapshot(reopened);
    click(reopened, 195, 355);
    key(reopened, VK_END);
    SendMessageW(reopened, WM_CHAR, L'x', 0);
    UpdateWindow(reopened);
    key(reopened, VK_RETURN);
    assert(!IsWindow(reopened) && settings::get(L"model") == L"deepseek-chatx");

    open();
    const HWND last = settingsWindow();
    assert(last);
    snapshot(last);
    click(last, 195, 355);
    key(last, VK_END);
    SendMessageW(last, WM_CHAR, L'y', 0);
    UpdateWindow(last);
    qk_close_settings();
    assert(!IsWindow(last) && settings::get(L"model") == L"deepseek-chatx");
    open();
    const HWND shortcuts = settingsWindow();
    assert(shortcuts);
    snapshot(shortcuts);
    click(shortcuts, 180, 63);
    key(shortcuts, VK_F23);
    snapshot(shortcuts);
    click(shortcuts, 180, 100);
    key(shortcuts, VK_F24);
    snapshot(shortcuts);
    click(shortcuts, 460, 500);
    assert(!IsWindow(shortcuts));
    assert(settings::get(L"capture_hotkey") == L"F23" && settings::get(L"pin_hotkey") == L"F24");

    open();
    const HWND reset = settingsWindow();
    assert(reset);
    snapshot(reset);
    click(reset, 180, 63);
    key(reset, VK_BACK);
    snapshot(reset);
    click(reset, 180, 100);
    key(reset, VK_BACK);
    snapshot(reset);
    click(reset, 460, 500);
    assert(!IsWindow(reset));
    assert(settings::get(L"capture_hotkey") == L"none" && settings::get(L"pin_hotkey") == L"none");
    DestroyWindow(controller);
    std::puts("PASS: egui settings open, OCR download and retry states, shortcut capture and reset, duplicate rejection, save and cancel");
}
