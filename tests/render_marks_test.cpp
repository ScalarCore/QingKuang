#ifdef NDEBUG
#undef NDEBUG
#endif
#include "renderer.h"
#include <cassert>
#include <cstdio>

static unsigned long long hash(const qk::DibBitmap& image) {
    auto result = 1469598103934665603ull;
    for (int i = 0; i < image.width * image.height; ++i) {
        result ^= image.pixels[i];
        result *= 1099511628211ull;
    }
    return result;
}

int main() {
    Gdiplus::GdiplusStartupInput startup;
    ULONG_PTR cookie{};
    assert(Gdiplus::GdiplusStartup(&cookie, &startup, nullptr) == Gdiplus::Ok);
    {
        qk::DibBitmap pixels;
        assert(pixels.create(360, 270));
        for (int y = 0; y < pixels.height; ++y) {
            for (int x = 0; x < pixels.width; ++x) {
                pixels.pixels[y * pixels.width + x] = 0xff000000 | ((x*73 + y*97) ^ (y*753 + x*193));
            }
        }
        const RECT crop{8, 15, 342, 250};
        for (qk::Tool tool : {qk::Tool::Rect, qk::Tool::Ellipse, qk::Tool::Arrow, qk::Tool::Pen, qk::Tool::Mosaic, qk::Tool::Text}) {
            qk::Mark m;
            m.tool = tool;
            m.color = RGB(233, 71, 25);
            m.points = {{25, 23}, {70, 35}, {152, 137}};
            m.text = L"Rust 测试";
            m.textPos = {22, 35};
            auto composed = qk::composeAnnotatedBitmap(pixels, crop, {m});
            assert(composed.width == 334 && composed.height == 235);
            std::printf("%d %016llx\n", static_cast<int>(tool), hash(composed));
#ifdef QK_RUST_MARK_STORE
            qk::MarkStore store;
            store.push_back(m);
            assert(store.size() == 1 && store[0].points.size() == m.points.size());
            assert(store[0].tool == m.tool && store[0].text == m.text);
            const auto stored = qk::composeStoredBitmap(pixels, crop, store);
            assert(hash(stored) == hash(composed));
            m.color = RGB(22, 119, 255);
            store.set(0, m);
            assert(store[0].color == m.color);
            store.erase(0);
            assert(store.empty());
            m.color = RGB(233, 71, 25);
#endif
            auto draft = qk::composeAnnotatedBitmap(pixels, crop, {}, &m);
            std::printf("draft %d %016llx\n", static_cast<int>(tool), hash(draft));
        }
        for (UINT dpi : {96u, 120u, 144u, 192u}) {
            const auto original = qk::composeAnnotatedBitmap(pixels, {0, 0,360,270}, {});
            qk::drawSelectionChrome(original.dc, crop, true, false, dpi);
            qk::drawSizeBadge(original.dc, crop, {0, 0,360,270}, nullptr, dpi);
            GdiFlush();
            std::printf("chrome %u %016llx\n", dpi, hash(original));
        }
        const std::vector<qk::BarButtonDef> buttons = {
            {qk::BarAction::ToolRect}, {qk::BarAction::ToolEllipse}, {qk::BarAction::ToolArrow},
            {qk::BarAction::ToolPen}, {qk::BarAction::ToolMosaic}, {qk::BarAction::ToolText},
            {qk::BarAction::None, true}, {qk::BarAction::Undo}, {qk::BarAction::Save},
            {qk::BarAction::Pin}, {qk::BarAction::Cancel}, {qk::BarAction::Copy},
            {qk::BarAction::CopyClip}, {qk::BarAction::Scroll}, {qk::BarAction::Ocr},
            {qk::BarAction::Edit}, {qk::BarAction::Done}, {qk::BarAction::Translate}
        };
        qk::DibBitmap toolbars;
        assert(toolbars.create(1200, 130));
        for (UINT dpi : {96u, 120u, 144u, 192u}) {
            std::fill_n(toolbars.pixels, toolbars.width * toolbars.height, 0xffeeeeee);
            qk::drawMainToolbar(toolbars.dc, {5,5,1195,70}, buttons, 10, qk::Tool::Arrow, false, dpi);
            qk::drawSubToolbar(toolbars.dc, {5,75,650,128}, qk::Tool::Arrow, 1, 2, 14, dpi);
            GdiFlush();
            std::printf("toolbar %u %016llx\n", dpi, hash(toolbars));
        }
        for (const auto& composing : {L"", L"输入", L"kana"}) {
            std::fill_n(toolbars.pixels, toolbars.width * toolbars.height, 0xffeeeeee);
            RECT frame{}, remove{};
            qk::drawActiveTextEditor(toolbars.dc, L"测试 Rust ", composing, 1, 4, {40,20},
                                     RGB(22,119,255), 0, 0, true, 120, &frame, &remove);
            qk::drawTooltipPill(toolbars.dc, {500,10,532,42}, {0,0,1200,130}, L"保存 (Ctrl+S)", 120);
            GdiFlush();
            std::printf("text %ld,%ld,%ld,%ld %ld,%ld,%ld,%ld %016llx\n",
                frame.left,frame.top,frame.right,frame.bottom,
                remove.left,remove.top,remove.right,remove.bottom,hash(toolbars));
        }
    }
    Gdiplus::GdiplusShutdown(cookie);
}
