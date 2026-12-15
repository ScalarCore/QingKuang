#pragma once

#include "common.h"
#include <vector>

namespace qk {

// Native window and background UI Automation detection are owned by Rust.
class ElementDetector {
public:
    ElementDetector();
    ~ElementDetector();
    ElementDetector(const ElementDetector&) = delete;
    ElementDetector& operator=(const ElementDetector&) = delete;

    void snapshotWindows(RECT virtualBounds);
    std::vector<RECT> hitTestSync(POINT screenPt) const;
    std::uint64_t requestUiaAsync(POINT screenPt, HWND notifyHwnd);
    bool consumeUiaResult(std::uint64_t generation, POINT& outPt, std::vector<RECT>& outChain);
    void stopSession();

private:
    void* detector_;
};

} // namespace qk
