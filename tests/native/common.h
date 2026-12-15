#pragma once

#define WIN32_LEAN_AND_MEAN
#define NOMINMAX
#include <windows.h>
#include <windowsx.h>
#include <dwmapi.h>
#include <shellapi.h>
#include <objbase.h>
#include <gdiplus.h>

#include <algorithm>
#include <array>
#include <cmath>
#include <cstdint>
#include <cstring>
#include <memory>
#include <string>
#include <utility>
#include <vector>

namespace qk {

constexpr wchar_t kAppName[] = L"轻框截图";
constexpr wchar_t kControllerClass[] = L"QingKuang.Controller.V2";
constexpr wchar_t kOverlayClass[] = L"QingKuang.Overlay.V2";
constexpr wchar_t kPinClass[] = L"QingKuang.Pin.V2";
constexpr wchar_t kPinBarClass[] = L"QingKuang.PinBar.V2";

constexpr UINT kMsgTray = WM_APP + 1;
constexpr UINT kMsgUiaResult = WM_APP + 2;
constexpr UINT kMsgPinBarAction = WM_APP + 3;
constexpr UINT kMsgPinTranslation = WM_APP + 4; // lParam: PinTranslation* (receiver deletes)
constexpr UINT kMsgSettingsChanged = WM_APP + 5;

constexpr int kHotkeyCapture = 1;
constexpr int kHotkeyPinClip = 2;

// 6 high-contrast curated annotation colors (RGB)
constexpr std::array<COLORREF, 6> kPalette = {
    RGB(245, 63, 63),   // Red
    RGB(255, 170, 0),   // Amber
    RGB(0, 180, 42),    // Green
    RGB(22, 119, 255),  // Blue
    RGB(255, 255, 255), // White
    RGB(29, 33, 41),    // Dark
};

constexpr std::array<int, 3> kStrokeSizes = {2, 4, 7};
constexpr int kMosaicBlockSize = 14;
constexpr std::array<int, 3> kFontSizes = {36, 54, 78};

enum class Tool {
    None = 0,
    Rect,
    Ellipse,
    Arrow,
    Pen,
    Mosaic,
    Text,
};

enum class BarAction : UINT {
    None = 0,
    ToolRect,
    ToolEllipse,
    ToolArrow,
    ToolPen,
    ToolMosaic,
    ToolText,
    Undo,
    Save,
    Pin,
    Cancel,
    Copy,
    CopyClip,
    Scroll,
    Ocr,
    Edit,
    Done,
    Translate,
};

struct Mark {
    Tool tool = Tool::None;
    COLORREF color = kPalette[0];
    int sizeIndex = 1; // 0=S, 1=M, 2=L
    float customFontPx = 0.0f; // >0 when text was manually resized by corner handles
    std::vector<POINT> points;
    std::wstring text;
    POINT textPos{};
    RECT bounds{};
};

inline float effectiveTextFontPx(int sizeIndex, float customFontPx) {
    if (customFontPx >= 10.0f) return customFontPx;
    return static_cast<float>(kFontSizes[std::clamp(sizeIndex, 0, 2)]);
}

inline LONG rectW(RECT r) { return r.right - r.left; }
inline LONG rectH(RECT r) { return r.bottom - r.top; }
inline bool rectEmpty(RECT r) { return r.right <= r.left || r.bottom <= r.top; }

inline RECT rectUnion(RECT a, RECT b) {
    RECT out{};
    UnionRect(&out, &a, &b);
    return out;
}

inline RECT rectIntersect(RECT a, RECT b) {
    RECT out{};
    IntersectRect(&out, &a, &b);
    return out;
}

inline RECT rectInflate(RECT r, int d) {
    InflateRect(&r, d, d);
    return r;
}

inline RECT rectFromPoints(POINT a, POINT b) {
    return {std::min(a.x, b.x), std::min(a.y, b.y), std::max(a.x, b.x), std::max(a.y, b.y)};
}

inline POINT clampPt(POINT p, RECT r) {
    if (rectEmpty(r)) return p;
    return {std::clamp(p.x, r.left, r.right - 1), std::clamp(p.y, r.top, r.bottom - 1)};
}

inline int scaleDpi(int px, UINT dpi) {
    return MulDiv(px, static_cast<int>(dpi ? dpi : 96), 96);
}

inline Gdiplus::Color toGdipColor(COLORREF c, BYTE alpha = 255) {
    return Gdiplus::Color(alpha, GetRValue(c), GetGValue(c), GetBValue(c));
}

struct BitmapView { void* owner; HDC dc; HBITMAP handle; std::uint32_t* pixels; };
extern "C" BitmapView qk_bitmap_create(int, int);
extern "C" void qk_bitmap_destroy(void*);
extern "C" void qk_bitmap_opaque(void*);
extern "C" bool qk_bitmap_copy(void*, const void*, RECT);

// Top-down 32-bit BGRA DIB section wrapped in RAII
class DibBitmap {
public:
    DibBitmap() = default;
    DibBitmap(const DibBitmap&) = delete;
    DibBitmap& operator=(const DibBitmap&) = delete;
    DibBitmap(DibBitmap&& o) noexcept { swap(o); }
    DibBitmap& operator=(DibBitmap&& o) noexcept {
        if (this != &o) {
            DibBitmap tmp(std::move(o));
            swap(tmp);
        }
        return *this;
    }

    ~DibBitmap() { reset(); }

    void reset() {
        qk_bitmap_destroy(owner);
        owner = nullptr;
        dc = nullptr;
        hbmp = nullptr;
        pixels = nullptr;
        width = height = 0;
    }

    bool create(int w, int h) {
        if (w <= 0 || h <= 0) return false;
        if (owner && w == width && h == height) return true;
        const BitmapView bitmap = qk_bitmap_create(w, h);
        if (!bitmap.owner) return false;
        reset();
        owner = bitmap.owner;
        dc = bitmap.dc;
        hbmp = bitmap.handle;
        pixels = bitmap.pixels;
        width = w;
        height = h;
        return true;
    }

    void fillOpaqueAlpha() { qk_bitmap_opaque(owner); }

    bool copyFrom(const DibBitmap& src, RECT region) {
        if (!src.owner || !create(rectW(region), rectH(region))) return false;
        return qk_bitmap_copy(owner, src.owner, region);
    }

    HDC dc = nullptr;
    HBITMAP hbmp = nullptr;
    std::uint32_t* pixels = nullptr;
    int width = 0;
    int height = 0;

private:
    void* owner = nullptr;

    void swap(DibBitmap& o) noexcept {
        std::swap(dc, o.dc);
        std::swap(hbmp, o.hbmp);
        std::swap(owner, o.owner);
        std::swap(pixels, o.pixels);
        std::swap(width, o.width);
        std::swap(height, o.height);
    }
};

// Shared clipboard & save helpers (defined in renderer.cpp)
bool copyBitmapToClipboard(HWND owner, const DibBitmap& bmp);
bool loadBitmapFromClipboard(HWND owner, DibBitmap& out);
bool saveBitmapWithDialog(HWND owner, const DibBitmap& bmp);

// Global app instance, controller handle & per-tool size memory (defined in main.cpp)
extern HINSTANCE g_instance;
extern HWND g_controllerHwnd;
extern std::array<int, 7> g_toolSizes;

inline int getToolSizeIndex(Tool t) {
    const size_t idx = static_cast<size_t>(t);
    return idx < g_toolSizes.size() ? std::clamp(g_toolSizes[idx], 0, 2) : 1;
}

inline void setToolSizeIndex(Tool t, int sizeIdx) {
    const size_t idx = static_cast<size_t>(t);
    if (idx < g_toolSizes.size()) g_toolSizes[idx] = std::clamp(sizeIdx, 0, 2);
}

} // namespace qk
