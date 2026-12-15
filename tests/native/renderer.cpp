#include "renderer.h"
#include "rust_ffi.h"

#include <commdlg.h>

namespace qk {

namespace {
struct MarkView {
    int tool;
    uint32_t color;
    int size;
    float fontPx;
    const POINT* points;
    size_t count;
    rust::Wide text;
    POINT textPos;
    RECT bounds;
};
struct SourcePixels { const uint32_t* pixels; int width; int height; };
struct Drawing {
    HDC dc;
    SourcePixels source;
    POINT origin;
    const RECT* clip;
    HRGN region;
    float zoom;
    bool preview;
};

extern "C" {
void qk_paint_marks(const Drawing*, const MarkView*, size_t, const MarkView*);
bool qk_mark_hit(const MarkView*, POINT, int tolerance);
size_t qk_mark_handles(const MarkView*, POINT* output);
}

MarkView view(const Mark& mark) {
    return {static_cast<int>(mark.tool), mark.color, mark.sizeIndex, mark.customFontPx,
            mark.points.data(), mark.points.size(), rust::input(mark.text), mark.textPos, mark.bounds};
}
}

namespace {
extern "C" {
void* qk_mark_store_new();
void qk_mark_store_free(void*);
size_t qk_mark_store_len(const void*);
void qk_mark_store_clear(void*);
void qk_mark_store_erase(void*, size_t);
void qk_mark_store_push(void*, const MarkView*);
void qk_mark_store_set(void*, size_t, const MarkView*);
void qk_mark_store_get(const void*, size_t, void*, void (*)(void*, const MarkView*));
int qk_mark_store_find(const void*, POINT, int, bool);
void qk_mark_store_paint(const void*, const Drawing*, bool);
bool qk_mark_store_crop(const void*, HDC, SourcePixels, HDC, uint32_t*, RECT);
RECT qk_mark_store_begin(void*, int, COLORREF, int, POINT);
RECT qk_mark_store_step(void*, POINT, const RECT*, bool);
int qk_mark_store_commit(void*);
void qk_mark_store_cancel(void*);
void qk_mark_edit_begin(void*, size_t, POINT, int);
MarkPress qk_mark_store_press(void*, POINT, int, int, int, COLORREF, int, int, bool);
bool qk_mark_edit_active(const void*);
bool qk_mark_edit_move(void*, POINT, RECT, int);
bool qk_mark_edit_end(void*);
}

void readMark(void* output, const MarkView* input) noexcept {
    try {
        auto& mark = *static_cast<Mark*>(output);
        mark.tool = static_cast<Tool>(input->tool);
        mark.color = input->color;
        mark.sizeIndex = input->size;
        mark.customFontPx = input->fontPx;
        if (input->count) mark.points.assign(input->points, input->points + input->count);
        if (input->text.length) mark.text.assign(input->text.data, input->text.length);
        mark.textPos = input->textPos;
        mark.bounds = input->bounds;
    } catch (const std::bad_alloc&) {
    }
}
}

MarkStore::MarkStore() : store_(qk_mark_store_new()) {}
MarkStore::~MarkStore() { qk_mark_store_free(store_); }
size_t MarkStore::size() const { return qk_mark_store_len(store_); }
void MarkStore::clear() { qk_mark_store_clear(store_); }
void MarkStore::erase(size_t index) { qk_mark_store_erase(store_, index); }
void MarkStore::push_back(const Mark& mark) {
    const auto input = view(mark);
    qk_mark_store_push(store_, &input);
}
void MarkStore::set(size_t index, const Mark& mark) {
    const auto input = view(mark);
    qk_mark_store_set(store_, index, &input);
}
Mark MarkStore::operator[](size_t index) const {
    Mark output;
    qk_mark_store_get(store_, index, &output, readMark);
    return output;
}
int MarkStore::find(POINT pt, int tolerance, bool textOnly) const {
    return qk_mark_store_find(store_, pt, tolerance, textOnly);
}
RECT MarkStore::begin(Tool tool, COLORREF color, int size, POINT start) {
    return qk_mark_store_begin(store_, static_cast<int>(tool), color, size, start);
}
RECT MarkStore::step(POINT point, const RECT* limits, bool shift) {
    return qk_mark_store_step(store_, point, limits, shift);
}
int MarkStore::commit() { return qk_mark_store_commit(store_); }
void MarkStore::cancel() { qk_mark_store_cancel(store_); }
void MarkStore::edit(size_t index, POINT anchor, int handle) { qk_mark_edit_begin(store_, index, anchor, handle); }
MarkPress MarkStore::press(POINT pt, int selected, int handle, Tool tool, COLORREF color, int size, int tolerance, bool inside) {
    return qk_mark_store_press(store_, pt, selected, handle, static_cast<int>(tool), color, size, tolerance, inside);
}
bool MarkStore::editing() const { return qk_mark_edit_active(store_); }
bool MarkStore::moveEdit(POINT point, RECT limits, int threshold) { return qk_mark_edit_move(store_, point, limits, threshold); }
bool MarkStore::endEdit() { return qk_mark_edit_end(store_); }
void MarkStore::paint(HDC dc, const DibBitmap& source, bool draft, POINT origin,
                      float zoom, const RECT* clip, HRGN region, bool preview) const {
    if (empty() && !draft) return;
    const Drawing draw{dc, {source.pixels, source.width, source.height}, origin, clip, region, zoom, preview};
    qk_mark_store_paint(store_, &draw, draft);
}
DibBitmap MarkStore::crop(const DibBitmap& source, RECT region) const {
    DibBitmap out;
    if (!out.create(rectW(region), rectH(region))) return {};
    if (!qk_mark_store_crop(store_, source.dc, {source.pixels, source.width, source.height},
                           out.dc, out.pixels, region)) return {};
    return out;
}

DibBitmap composeStoredBitmap(const DibBitmap& source, RECT region, const MarkStore& marks) {
    return marks.crop(source, region);
}

void drawAnnotations(HDC dc, const DibBitmap& source, const std::vector<Mark>& marks,
                     const Mark* draft, POINT origin, float zoom, const RECT* clip, HRGN region, bool preview) {
    if (marks.empty() && !draft) return;
    std::vector<MarkView> borrowed;
    borrowed.reserve(marks.size());
    for (const auto& mark : marks) borrowed.push_back(view(mark));
    const auto pending = draft ? view(*draft) : MarkView{};
    const Drawing draw{dc, {source.pixels, source.width, source.height}, origin, clip, region, zoom, preview};
    qk_paint_marks(&draw, borrowed.data(), borrowed.size(), draft ? &pending : nullptr);
}

DibBitmap composeAnnotatedBitmap(const DibBitmap& sourceImage, RECT region,
                                 const std::vector<Mark>& marks, const Mark* draft) {
    DibBitmap out;
    if (!out.copyFrom(sourceImage, region)) return {};
    out.fillOpaqueAlpha();

    if (!marks.empty() || draft) {
        drawAnnotations(out.dc, sourceImage, marks, draft, {region.left, region.top}, 1.0f, nullptr, nullptr, false);
        GdiFlush();
        out.fillOpaqueAlpha();
    }
    return out;
}

namespace {
struct ToolbarButton { UINT action; bool separator; };
extern "C" void qk_main_toolbar(const ToolbarTarget*, RECT, const ToolbarButton*, size_t, int, int, bool, UINT);
extern "C" void qk_sub_toolbar(const ToolbarTarget*, RECT, int, int, int, int, UINT);
extern "C" int qk_toolbar_hit(RECT, POINT, int, UINT);
extern "C" int qk_main_hit(RECT, UINT, size_t, uint64_t, POINT, RECT*);
extern "C" RECT qk_main_cell(RECT, UINT, size_t, uint64_t, size_t);
uint64_t separatorMask(const std::vector<BarButtonDef>& buttons) {
    uint64_t mask = 0;
    for (size_t i = 0; i < std::min<size_t>(64, buttons.size()); ++i) {
        if (buttons[i].isSeparator) mask |= uint64_t{1} << i;
    }
    return mask;
}

}

void drawMainToolbarTarget(const ToolbarTarget& target, RECT rect, const std::vector<BarButtonDef>& buttons,
                           int hover, Tool tool, bool undo, UINT dpi) {
    std::vector<ToolbarButton> items;
    items.reserve(buttons.size());
    for (const auto& btn : buttons) items.push_back({static_cast<UINT>(btn.action), btn.isSeparator});
    qk_main_toolbar(&target, rect, items.data(), items.size(), hover, static_cast<int>(tool), undo, dpi);
}

void drawMainToolbar(HDC dc, RECT rect, const std::vector<BarButtonDef>& buttons,
                     int hover, Tool tool, bool undo, UINT dpi) {
    drawMainToolbarTarget({dc}, rect, buttons, hover, tool, undo, dpi);
}

int hitMainToolbar(RECT rect, POINT pt, const std::vector<BarButtonDef>& buttons, UINT dpi, RECT* out) {
    return qk_main_hit(rect, dpi, buttons.size(), separatorMask(buttons), pt, out);
}

RECT mainToolbarCell(RECT rect, const std::vector<BarButtonDef>& buttons, int index, UINT dpi) {
    if (index < 0) return {};
    return qk_main_cell(rect, dpi, buttons.size(), separatorMask(buttons), index);
}

void drawSubToolbarTarget(const ToolbarTarget& target, RECT rect, Tool tool, int size,
                          int color, int hover, UINT dpi) {
    qk_sub_toolbar(&target, rect, static_cast<int>(tool), size, color, hover, dpi);
}

void drawSubToolbar(HDC dc, RECT rect, Tool tool, int size, int color, int hover, UINT dpi) {
    drawSubToolbarTarget({dc}, rect, tool, size, color, hover, dpi);
}

int hitTestSubToolbar(RECT rect, POINT pt, Tool tool, UINT dpi) {
    return qk_toolbar_hit(rect, pt, static_cast<int>(tool), dpi);
}

extern "C" void qk_draw_tooltip(HDC, RECT, RECT, rust::Wide, UINT);
void drawTooltipPill(HDC dc, RECT anchorBtn, RECT bounds, const wchar_t* text, UINT dpi) {
    if (text) qk_draw_tooltip(dc, anchorBtn, bounds, rust::input(text), dpi);
}

extern "C" RECT qk_badge_bounds(RECT, RECT, UINT);

RECT calcSizeBadgeRect(RECT selection, RECT bounds, UINT dpi) {
    return qk_badge_bounds(selection, bounds, dpi);
}

extern "C" void qk_selection_badge(HDC, RECT, RECT, HFONT, UINT);
extern "C" void qk_selection_chrome(HDC, RECT, bool, bool, UINT);

void drawSizeBadge(HDC dc, RECT selection, RECT bounds, HFONT font, UINT dpi) {
    qk_selection_badge(dc, selection, bounds, font, dpi);
}

void drawSelectionChrome(HDC dc, RECT selection, bool showHandles, bool isHoverPreview, UINT dpi) {
    qk_selection_chrome(dc, selection, showHandles, isHoverPreview, dpi);
}

namespace {
struct EditorView {
    rust::Wide text, composing;
    int start, end;
    POINT pos;
    COLORREF color;
    float pixels;
    bool caret;
    UINT dpi;
};
extern "C" RECT qk_measure_mark_text(HDC, rust::Wide, POINT, float);
extern "C" void qk_draw_mark_text_editor(HDC, const EditorView*, RECT*, RECT*);
extern "C" void qk_draw_text_hover(HDC, RECT, UINT);
extern "C" int qk_mark_text_cursor(HDC, rust::Wide, POINT, float, POINT);
extern "C" int qk_text_corner(RECT, POINT, int);
extern "C" void qk_draw_mark_handles(HDC, const POINT*, size_t, const RECT*, UINT);
}

RECT measureTextBounds(HDC dc, const std::wstring& text, POINT pos, int sizeIndex, float customFontPx) {
    return qk_measure_mark_text(dc, rust::input(text), pos, effectiveTextFontPx(sizeIndex, customFontPx));
}

void drawActiveTextEditor(HDC dc, const std::wstring& text, const std::wstring& imeComp,
                          int start, int end, POINT pos, COLORREF color, int sizeIndex,
                          float customFontPx, bool caret, UINT dpi, RECT* frame, RECT* remove) {
    const EditorView state{rust::input(text), rust::input(imeComp), start, end, pos, color,
                           effectiveTextFontPx(sizeIndex, customFontPx), caret, dpi};
    qk_draw_mark_text_editor(dc, &state, frame, remove);
}

void drawTextHoverFrame(HDC dc, RECT bounds, UINT dpi) { qk_draw_text_hover(dc, bounds, dpi); }

int hitTestTextCaretIndex(HDC dc, const std::wstring& text, POINT pos, int sizeIndex,
                          float customFontPx, POINT click) {
    return qk_mark_text_cursor(dc, rust::input(text), pos, effectiveTextFontPx(sizeIndex, customFontPx), click);
}

int hitTestTextScaleCorner(RECT frame, POINT pt, int radius) { return qk_text_corner(frame, pt, radius); }

bool hitTestMarkBody(const Mark& mark, POINT pt, int tolerance) {
    const auto borrowed = view(mark);
    return qk_mark_hit(&borrowed, pt, tolerance);
}

std::vector<POINT> getMarkHandles(const Mark& mark) {
    const auto borrowed = view(mark);
    std::array<POINT, 8> positions{};
    const size_t count = qk_mark_handles(&borrowed, positions.data());
    return {positions.begin(), positions.begin() + count};
}


int hitTestMarkHandle(const Mark& m, POINT pt, int radius) {
    const auto handles = getMarkHandles(m);
    const int r2 = radius * radius;
    for (size_t i = 0; i < handles.size(); ++i) {
        const int dx = pt.x - handles[i].x;
        const int dy = pt.y - handles[i].y;
        if (dx * dx + dy * dy <= r2) return static_cast<int>(i);
    }
    return -1;
}

LPCWSTR cursorForMarkHandle(const Mark& m, int handleIdx) {
    if (m.tool == Tool::Arrow) return IDC_SIZEALL;
    switch (handleIdx) {
    case 0: case 4: return IDC_SIZENWSE;
    case 2: case 6: return IDC_SIZENESW;
    case 1: case 5: return IDC_SIZENS;
    case 3: case 7: return IDC_SIZEWE;
    default: return IDC_SIZEALL;
    }
}

void drawMarkSelectionHandles(HDC dc, const Mark& m, UINT dpi) {
    const auto handles = getMarkHandles(m);
    if (handles.empty()) return;
    const bool guide = m.tool == Tool::Mosaic || m.tool == Tool::Ellipse;
    const RECT shape = guide ? rectFromPoints(m.points.front(), m.points.back()) : RECT{};
    qk_draw_mark_handles(dc, handles.data(), handles.size(), guide ? &shape : nullptr, dpi);
}

extern "C" HICON qk_tray_icon(int);
HICON createAppTrayIcon(int sizePx) { return qk_tray_icon(sizePx); }

namespace {
struct BitmapDestination { HDC dc; uint32_t* pixels; };
using ClipboardOutput = BitmapDestination (*)(void*, int, int);
extern "C" {
bool qk_copy_bitmap(HWND owner, const uint32_t* pixels, int width, int height);
bool qk_load_bitmap(HWND owner, void* context, ClipboardOutput output);
bool qk_save_bitmap(HWND owner, const uint32_t* pixels, int width, int height);
}

BitmapDestination allocateClipboardBitmap(void* context, int width, int height) {
    auto& output = *static_cast<DibBitmap*>(context);
    if (!output.create(width, height)) return {};
    return {output.dc, output.pixels};
}
}

bool copyBitmapToClipboard(HWND owner, const DibBitmap& bitmap) {
    return qk_copy_bitmap(owner, bitmap.pixels, bitmap.width, bitmap.height);
}

bool loadBitmapFromClipboard(HWND owner, DibBitmap& output) {
    return qk_load_bitmap(owner, &output, allocateClipboardBitmap);
}

bool saveBitmapWithDialog(HWND owner, const DibBitmap& bitmap) {
    return qk_save_bitmap(owner, bitmap.pixels, bitmap.width, bitmap.height);
}

} // namespace qk
