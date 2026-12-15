#ifdef NDEBUG
#undef NDEBUG
#endif
#include "common.h"
#include <cassert>
#include <cstdio>
#include <cwchar>

using Cancel = bool (*)(const void*);
using Output = bool (*)(void*, bool, RECT, const wchar_t*, size_t);
extern "C" int qk_windows_ocr(const uint32_t*, int, int, Cancel, const void*, Output, void*);

int main() {
    qk::DibBitmap image;
    assert(image.create(580, 120));
    PatBlt(image.dc, 0, 0, image.width, image.height, WHITENESS);
    const HFONT font = CreateFontW(-40, 0, 0, 0, FW_NORMAL, FALSE, FALSE, FALSE, DEFAULT_CHARSET,
        OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, ANTIALIASED_QUALITY, DEFAULT_PITCH, L"Segoe UI");
    const auto original = SelectObject(image.dc, font);
    SetTextColor(image.dc, RGB(0, 0, 0));
    SetBkMode(image.dc, TRANSPARENT);
    constexpr wchar_t text[] = L"Windows OCR Test 572";
    TextOutW(image.dc, 30, 35, text, static_cast<int>(std::wcslen(text)));
    GdiFlush();
    SelectObject(image.dc, original);
    DeleteObject(font);
    std::wstring recognized;
    const auto result = qk_windows_ocr(image.pixels, image.width, image.height, [](const void*) { return false; },
        nullptr, [](void* context, bool, RECT bounds, const wchar_t* word, size_t len) {
            assert(bounds.left >= 0 && bounds.top >= 0 && bounds.right > bounds.left && bounds.bottom > bounds.top);
            static_cast<std::wstring*>(context)->append(word, len);
            return true;
        }, &recognized);
    if (result == 1) {
        std::puts("Windows OCR skipped: no recognition language installed");
        return 0;
    }
    assert(result == 3 && recognized.find(L"572") != std::wstring::npos);
    std::puts("PASS: native Windows OCR recognized the synthetic image");
}
