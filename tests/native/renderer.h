#pragma once

#include "common.h"

namespace qk {

struct BarButtonDef {
    BarAction action;
    bool isSeparator;
    const wchar_t* tooltip;
};

enum class MarkPressAction { None, MoveHandle, EditMark, StartText, StartDrawing };
struct MarkPress { MarkPressAction action; int index; RECT dirty; };
extern "C" POINT qk_drag_text_point(POINT, POINT, POINT, double, RECT);

class MarkStore {
public:
    MarkStore();
    ~MarkStore();
    MarkStore(const MarkStore&) = delete;
    MarkStore& operator=(const MarkStore&) = delete;
    size_t size() const;
    bool empty() const { return size() == 0; }
    void clear();
    void erase(size_t index);
    void pop_back() { if (!empty()) erase(size() - 1); }
    void push_back(const Mark& mark);
    void set(size_t index, const Mark& mark);
    Mark operator[](size_t index) const;
    int find(POINT pt, int tolerance = 7, bool textOnly = false) const;
    RECT begin(Tool tool, COLORREF color, int size, POINT start);
    RECT step(POINT point, const RECT* limits, bool shift);
    int commit();
    void cancel();
    void edit(size_t index, POINT anchor, int handle);
    bool editing() const;
    MarkPress press(POINT, int selected, int handle, Tool, COLORREF, int size, int tolerance, bool inside);

    bool moveEdit(POINT point, RECT limits, int threshold);
    bool endEdit();
    void paint(HDC dc, const DibBitmap& source, bool draft, POINT origin = {},
               float zoom = 1.0f, const RECT* clip = nullptr, HRGN region = nullptr, bool preview = true) const;
    DibBitmap crop(const DibBitmap& source, RECT region) const;
private:
    void* store_;
};

DibBitmap composeStoredBitmap(const DibBitmap& source, RECT region, const MarkStore& marks);

void drawAnnotations(HDC dc, const DibBitmap& source, const std::vector<Mark>& marks,
                     const Mark* draft, POINT origin = {}, float zoom = 1.0f,
                     const RECT* clip = nullptr, HRGN region = nullptr, bool preview = true);

// Render all marks onto a DIB bitmap (for clipboard / pin creation)
DibBitmap composeAnnotatedBitmap(const DibBitmap& sourceImage, RECT region,
                                 const std::vector<Mark>& marks, const Mark* draft = nullptr);

// Draw sleek rounded floating toolbar with pure vector icons
struct ToolbarTarget { HDC dc{}; uint32_t* pixels{}; int width{}, height{}; };
void drawMainToolbarTarget(const ToolbarTarget& target, RECT barRect,
                         const std::vector<BarButtonDef>& buttons, int hoverIndex, Tool activeTool,
                         bool canUndo, UINT dpi);
void drawMainToolbar(HDC dc, RECT barRect, const std::vector<BarButtonDef>& buttons,
                     int hoverIndex, Tool activeTool, bool canUndo, UINT dpi);

int hitMainToolbar(RECT rect, POINT pt, const std::vector<BarButtonDef>& buttons, UINT dpi, RECT* out = nullptr);
RECT mainToolbarCell(RECT rect, const std::vector<BarButtonDef>& buttons, int index, UINT dpi);

// Draw compact sub-toolbar (3 stroke/size dots + optional 6 color swatches)
void drawSubToolbarTarget(const ToolbarTarget& target, RECT subRect, Tool activeTool, int sizeIndex,
                        int colorIndex, int hoverSubIdx, UINT dpi);
void drawSubToolbar(HDC dc, RECT subRect, Tool activeTool, int sizeIndex, int colorIndex,
                    int hoverSubIdx, UINT dpi);

// Hit-test sub-toolbar: returns 0..2 for sizes, 10..15 for colors, -1=miss
int hitTestSubToolbar(RECT subRect, POINT pt, Tool activeTool, UINT dpi);

// Draw tiny tooltip pill above/below hovered button
void drawTooltipPill(HDC dc, RECT anchorBtn, RECT bounds, const wchar_t* text, UINT dpi);

// Draw selection dimension pill ("820 × 460") using fast pure GDI (0.02ms at 4K)
void drawSizeBadge(HDC dc, RECT selection, RECT bounds, HFONT font, UINT dpi);

// Compute exact bounding rect of the size badge for precise dirty-rect invalidation
RECT calcSizeBadgeRect(RECT selection, RECT bounds, UINT dpi);

// Draw crisp 2px selection border & 8 resize handles using fast pure GDI
void drawSelectionChrome(HDC dc, RECT selection, bool showHandles, bool isHoverPreview, UINT dpi);

// Measure exact tight bounds of a text annotation (matches drawMarkGdip pixel-for-pixel)
RECT measureTextBounds(HDC dc, const std::wstring& text, POINT pos, int sizeIndex,
                       float customFontPx = 0.0f);

// Draw live auto-sizing minimal text editor (dashed tight frame, 3 scale corner dots,
// top-right delete 'x', text, selection, blinking caret).
void drawActiveTextEditor(HDC dc, const std::wstring& text, const std::wstring& imeComp,
                          int selStart, int selEnd, POINT pos, COLORREF color, int sizeIndex,
                          float customFontPx, bool caretVisible, UINT dpi, RECT* outFrameRect,
                          RECT* outDeleteRect);

// Draw subtle hover frame around an existing text mark to hint click-to-edit
void drawTextHoverFrame(HDC dc, RECT textBounds, UINT dpi);

// Hit-test character index inside text for click-to-place-caret
int hitTestTextCaretIndex(HDC dc, const std::wstring& text, POINT textPos, int sizeIndex,
                          float customFontPx, POINT clickPt);

// Hit-test the 3 scale corner dots on active text frame (0=TL, 2=BR, 3=BL, -1=none)
int hitTestTextScaleCorner(RECT frameRect, POINT pt, int radius = 8);

// Unified mark hit-testing & minimal handle editing
// Body hit rules: Mosaic & Text => inside rect; Rect & Ellipse => on stroke line; Arrow/Pen => on path
bool hitTestMarkBody(const Mark& m, POINT pt, int tol = 7);
std::vector<POINT> getMarkHandles(const Mark& m);
int hitTestMarkHandle(const Mark& m, POINT pt, int radius = 9);
LPCWSTR cursorForMarkHandle(const Mark& m, int handleIdx);
void drawMarkSelectionHandles(HDC dc, const Mark& m, UINT dpi);

// Draw crisp vector icon inside box
void drawVectorIcon(Gdiplus::Graphics& g, BarAction action, Gdiplus::RectF box,
                    Gdiplus::Color color, float strokeWidth);

// Create crisp modern tray icon (caller owns HICON)
HICON createAppTrayIcon(int sizePx);

} // namespace qk
