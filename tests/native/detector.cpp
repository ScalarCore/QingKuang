#include "detector.h"

namespace qk {
namespace {
using Output = void (*)(void*, const RECT*, size_t);
extern "C" {
void* qk_detector_create();
void qk_detector_destroy(void* detector);
void qk_detector_snapshot(void* detector, RECT bounds);
void qk_detector_sync(const void* detector, POINT point, void* context, Output output);
std::uint64_t qk_detector_request(const void* detector, POINT point, HWND notify);
bool qk_detector_consume(const void* detector, std::uint64_t generation, POINT* point, void* context, Output output);
void qk_detector_stop(const void* detector);
}

void copyRects(void* context, const RECT* rects, size_t count) noexcept {
    auto& result = *static_cast<std::vector<RECT>*>(context);
    try {
        if (count) result.assign(rects, rects + count);
        else result.clear();
    } catch (const std::bad_alloc&) {
        result.clear();
    }
}
}

ElementDetector::ElementDetector() : detector_(qk_detector_create()) {}
ElementDetector::~ElementDetector() { qk_detector_destroy(detector_); }
void ElementDetector::snapshotWindows(RECT bounds) { qk_detector_snapshot(detector_, bounds); }
std::vector<RECT> ElementDetector::hitTestSync(POINT screenPt) const {
    std::vector<RECT> chain;
    qk_detector_sync(detector_, screenPt, &chain, copyRects);
    return chain;
}
std::uint64_t ElementDetector::requestUiaAsync(POINT screenPt, HWND notifyHwnd) {
    return qk_detector_request(detector_, screenPt, notifyHwnd);
}
bool ElementDetector::consumeUiaResult(std::uint64_t generation, POINT& outPt, std::vector<RECT>& outChain) {
    return qk_detector_consume(detector_, generation, &outPt, &outChain, copyRects) && !outChain.empty();
}
void ElementDetector::stopSession() { qk_detector_stop(detector_); }

} // namespace qk
