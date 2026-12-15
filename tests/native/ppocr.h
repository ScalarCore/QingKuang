#pragma once
#include "common.h"

#include <atomic>

// PP-OCRv5 text detection + recognition through ONNX Runtime. The runtime and
// models live in an optional "ocr" folder next to the exe and are loaded on
// demand, so the exe itself stays standalone.
namespace qk::ppocr {

struct Char {
    wchar_t ch = 0;
    RECT box{};
};

struct TextLine {
    RECT box{};
    std::vector<Char> chars;
    float score = 0;
};

enum class Result { Unavailable, Failed, Ok };

Result recognize(const uint32_t* bgra, int width, int height, std::vector<TextLine>& out,
                 const std::atomic<bool>& canceled);

// Loads the models in the background so the next recognition starts at once.
// Models stay loaded for a few minutes after the last use.
void prewarm();

} // namespace qk::ppocr
