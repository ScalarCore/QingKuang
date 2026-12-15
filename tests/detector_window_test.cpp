#ifdef NDEBUG
#undef NDEBUG
#endif
#include "detector.h"

#include <cassert>

int main() {
    const HINSTANCE instance = GetModuleHandleW(nullptr);
    WNDCLASSW wc{};
    wc.hInstance = instance;
    wc.lpszClassName = qk::kPinClass;
    wc.lpfnWndProc = DefWindowProcW;
    assert(RegisterClassW(&wc));
    const int x = GetSystemMetrics(SM_XVIRTUALSCREEN) + 24;
    const int y = GetSystemMetrics(SM_YVIRTUALSCREEN) + 24;
    const HWND frame = CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_TOPMOST, qk::kPinClass,
        L"QingKuang detector test", WS_POPUP, x, y, 190, 120, nullptr, nullptr, instance, nullptr);
    assert(frame);
    const HWND edit = CreateWindowExW(0, L"EDIT", L"Test control", WS_CHILD | WS_VISIBLE,
        12, 16, 120, 40, frame, nullptr, instance, nullptr);
    assert(edit);
    assert(SetWindowPos(frame, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW));
    RECT child{};
    assert(GetWindowRect(edit, &child));
    const POINT point{child.left + 30, child.top + 10};
    const RECT bounds{x - 24, y - 24, x + GetSystemMetrics(SM_CXVIRTUALSCREEN), y + GetSystemMetrics(SM_CYVIRTUALSCREEN)};
    qk::ElementDetector detector;
    detector.snapshotWindows(bounds);
    const auto chain = detector.hitTestSync(point);
    const auto same = [&](const RECT& rect) { return EqualRect(&rect, &child) != FALSE; };
    assert(!chain.empty() && same(chain.front()));

    const auto generation = detector.requestUiaAsync(point, frame);
    assert(generation != 0);
    std::vector<RECT> resolved;
    POINT resolvedPoint{};
    const ULONGLONG deadline = GetTickCount64() + 5000;
    while (!detector.consumeUiaResult(generation, resolvedPoint, resolved) && GetTickCount64() < deadline) {
        MSG message{};
        while (PeekMessageW(&message, nullptr, 0, 0, PM_REMOVE)) {
            TranslateMessage(&message);
            DispatchMessageW(&message);
        }
        Sleep(10);
    }
    assert(resolvedPoint.x == point.x && resolvedPoint.y == point.y);
    assert(std::any_of(resolved.begin(), resolved.end(),
        [&](const RECT& rect) { return PtInRect(&rect, point) != FALSE; }));
    detector.stopSession();
    assert(!detector.consumeUiaResult(generation, resolvedPoint, resolved));
    DestroyWindow(frame);
}
