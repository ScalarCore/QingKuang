#ifdef NDEBUG
#undef NDEBUG
#endif
#include "common.h"
#include <cassert>

struct ScrollHooks {
    void (*bar)(uint32_t*, int, int, RECT, int, UINT);
    bool (*output)(HWND, int, const void*, int, int, POINT);
    bool (*pin)(const uint32_t*, int, int, POINT);
};
extern "C" {
bool qk_start_scroll(HINSTANCE, HWND, ScrollHooks, RECT, HDC, RECT);
bool qk_scroll_review();
void qk_close_scroll();
const uint32_t* qk_scroll_row(const void*, size_t);
}

int main() {
    const auto instance = GetModuleHandleW(nullptr);
    const int x = GetSystemMetrics(SM_XVIRTUALSCREEN) + 48;
    const int y = GetSystemMetrics(SM_YVIRTUALSCREEN) + 48;
    const HWND frame = CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_TOPMOST, L"STATIC", L"Scroll test", WS_POPUP,
        x, y, 160, 120, nullptr, nullptr, instance, nullptr);
    assert(frame);
    SetWindowPos(frame, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW);
    qk::DibBitmap input;
    assert(input.create(96, 64));
    PatBlt(input.dc, 0, 0, input.width, input.height, WHITENESS);
    GdiFlush();
    static int exported = 0;
    static POINT done{};
    const ScrollHooks hooks{
        [](uint32_t*, int, int, RECT content, int, UINT dpi) {
            done = {content.left + qk::scaleDpi(5, dpi) + 3 * qk::scaleDpi(32, dpi) + 1, content.top + 3};
        },
        [](HWND, int action, const void* image, int w, int h, POINT) {
            assert(action == 3 && w == 96 && h == 64);
            assert((qk_scroll_row(image, 0)[0] & 0xffffff) == 0xffffff);
            ++exported;
            return true;
        },
        nullptr,
    };
    const RECT region{x + 8, y + 8, x + 104, y + 72};
    const RECT selection{0, 0, 96, 64};
    assert(qk_start_scroll(instance, frame, hooks, region, input.dc, selection));
    const HWND bar = FindWindowW(L"QingKuang.Scroll.V2", L"长截图");
    DWORD owner = 0;
    GetWindowThreadProcessId(bar, &owner);
    assert(bar && owner == GetCurrentProcessId());
    assert(qk_scroll_review());
    SendMessageW(bar, WM_LBUTTONDOWN, 0, MAKELPARAM(done.x, done.y));
    assert(exported == 1 && !IsWindow(bar) && !qk_scroll_review());
    DestroyWindow(frame);
}
