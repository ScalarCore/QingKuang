#ifdef NDEBUG
#undef NDEBUG
#endif
#include "common.h"
#include "rust_ffi.h"
#include <cassert>

struct OcrWord { RECT bounds; int line; int start[2]; int end[2]; };
struct OcrLine { int first, end; RECT bounds; };
struct Payload {
    int state;
    bool model;
    const OcrWord* words;
    size_t wordCount;
    const OcrLine* lines;
    size_t lineCount;
    qk::rust::Wide text[2];
};
using Receive = void (*)(void*, const Payload*);
struct JobHooks { bool (*poll)(void*, void*, Receive); void (*cancel)(void*); };
struct Input { const uint32_t* pixels; int w, h; RECT selection; void* job; JobHooks hooks; };
extern "C" bool qk_open_ocr_window(HINSTANCE, HWND, const Input*);
extern "C" void qk_close_ocr_window();

int main() {
    std::vector<uint32_t> image(320 * 200, 0xffffffff);
    bool canceled = false;
    const Input input{image.data(), 320, 200, {40, 40, 360, 240}, &canceled, {
        [](void*, void* ctx, Receive receive) {
            const OcrWord words[]{{{14,10,74,31},0,{0,0},{5,5}}, {{15,40,77,62},1,{6,7},{11,12}}};
            const OcrLine lines[]{{0,1,words[0].bounds}, {1,2,words[1].bounds}};
            const Payload data{3, true, words, 2, lines, 2,
                {qk::rust::input(L"first words"), qk::rust::input(L"first\r\nwords")}};
            receive(ctx, &data);
            return true;
        },
        [](void* ctx) { *static_cast<bool*>(ctx) = true; },
    }};
    assert(qk_open_ocr_window(GetModuleHandleW(nullptr), nullptr, &input));
    HWND window{};
    EnumThreadWindows(GetCurrentThreadId(), [](HWND hwnd, LPARAM param) -> BOOL {
        if (!GetDlgItem(hwnd, 103) || !GetDlgItem(hwnd, 101)) return TRUE;
        *reinterpret_cast<HWND*>(param) = hwnd;
        return FALSE;
    }, reinterpret_cast<LPARAM>(&window));
    assert(window);
    SendMessageW(window, WM_TIMER, 1, 0);
    const HWND edit = GetDlgItem(window, 101);
    wchar_t buffer[48]{};
    GetWindowTextW(edit, buffer, ARRAYSIZE(buffer));
    assert(std::wstring_view(buffer) == L"first words");
    assert((GetWindowLongPtrW(edit,GWL_STYLE) & ES_READONLY) == 0);
    CheckDlgButton(window,103,BST_CHECKED);
    SendMessageW(window,WM_COMMAND,MAKEWPARAM(103, BN_CLICKED),0);
    GetWindowTextW(edit,buffer,ARRAYSIZE(buffer));
    assert(std::wstring_view(buffer) == L"first\r\nwords");
    SetWindowTextW(edit,L"edited");
    GetWindowTextW(edit,buffer,ARRAYSIZE(buffer));
    assert(std::wstring_view(buffer) == L"edited");
    qk_close_ocr_window();
    assert(canceled && !IsWindow(window));
}
