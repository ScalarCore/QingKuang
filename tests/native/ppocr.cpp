#include "ppocr.h"

namespace qk::ppocr {
namespace {

using Canceled = bool (*)(const void*);
using Output = bool (*)(void*, RECT, const Char*, size_t, float);

extern "C" int qk_ppocr_recognize(const uint32_t* bgra, int width, int height,
                                  Canceled canceled, const void* flag, Output output, void* context);
extern "C" void qk_ppocr_prewarm();

bool isCanceled(const void* context) noexcept {
    return static_cast<const std::atomic<bool>*>(context)->load(std::memory_order_relaxed);
}

bool append(void* context, RECT box, const Char* chars, size_t count, float score) noexcept {
    try {
        auto& lines = *static_cast<std::vector<TextLine>*>(context);
        lines.push_back({box, {chars, chars + count}, score});
        return true;
    } catch (const std::bad_alloc&) {
        return false;
    }
}

} // namespace

Result recognize(const uint32_t* bgra, int width, int height, std::vector<TextLine>& out,
                 const std::atomic<bool>& canceled) {
    std::vector<TextLine> lines;
    const auto result = static_cast<Result>(
        qk_ppocr_recognize(bgra, width, height, isCanceled, &canceled, append, &lines));
    if (result == Result::Ok) {
        out.insert(out.end(), std::make_move_iterator(lines.begin()), std::make_move_iterator(lines.end()));
    }
    return result;
}

void prewarm() { qk_ppocr_prewarm(); }

} // namespace qk::ppocr
