#ifdef NDEBUG
#undef NDEBUG
#endif
#include "ppocr.h"

#include <cassert>
#include <cstdio>
#include <cwchar>

int main() {
    qk::DibBitmap image;
    assert(image.create(800, 190));
    PatBlt(image.dc, 0, 0, image.width, image.height, WHITENESS);
    const HFONT font = CreateFontW(-36, 0, 0, 0, FW_NORMAL, FALSE, FALSE, FALSE, DEFAULT_CHARSET,
        OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, ANTIALIASED_QUALITY, DEFAULT_PITCH, L"Microsoft YaHei");
    assert(font);
    const auto original = SelectObject(image.dc, font);
    SetTextColor(image.dc, RGB(13, 21, 29));
    SetBkMode(image.dc, TRANSPARENT);
    const wchar_t first[] = L"QingKuang OCR test 123";
    const wchar_t second[] = L"轻框截图 测试 256";
    TextOutW(image.dc, 35, 30, first, static_cast<int>(std::wcslen(first)));
    TextOutW(image.dc, 35, 105, second, static_cast<int>(std::wcslen(second)));
    GdiFlush();
    SelectObject(image.dc, original);
    DeleteObject(font);
    std::vector<qk::ppocr::TextLine> lines;
    const std::atomic<bool> active{false};
    const auto result = qk::ppocr::recognize(image.pixels, image.width, image.height, lines, active);
    std::printf("OCR result %d, lines %zu\n", static_cast<int>(result), lines.size());
    assert(result == qk::ppocr::Result::Ok && lines.size() >= 2);
    for (const auto& line : lines) {
        std::printf("line %ld %ld %ld %ld %.5f\n", line.box.left, line.box.top,
            line.box.right, line.box.bottom, static_cast<double>(line.score));
        for (const auto& mark : line.chars) {
            std::printf("%04x %ld %ld %ld %ld\n", static_cast<unsigned>(mark.ch),
                mark.box.left, mark.box.top, mark.box.right, mark.box.bottom);
        }
    }
    std::vector<qk::ppocr::TextLine> canceled;
    const std::atomic<bool> stop{true};
    assert(qk::ppocr::recognize(image.pixels, image.width, image.height, canceled, stop)
        == qk::ppocr::Result::Failed);
    assert(canceled.empty());
}
