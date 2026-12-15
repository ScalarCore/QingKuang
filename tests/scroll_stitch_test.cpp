#ifdef NDEBUG
#undef NDEBUG
#endif
#include "scroll_stitch.h"
#include <algorithm>
#include <cassert>
#include <cstdio>
#include <vector>

using qk::ScrollStitch;
using Result = ScrollStitch::Result;

constexpr int width = 260, height = 220, header = 20, footer = 14;

uint32_t texturedPixel(int x, int y) {
    const uint32_t seed = uint32_t(y + 487) * 2654435761u ^ uint32_t(x) * 2246822519u;
    return 0xff000000u | ((seed ^ (seed >> 12)) & 0xffffffu);
}

uint32_t content(int x, int y) {
    // Mixed textured and blank lines, plus a repeated left margin.
    if (x < 14 || y % 22 > 15) return 0xffeeeeeeu;
    return texturedPixel(x, y);
}

std::vector<uint32_t> viewport(int offset, int noise = 0) {
    std::vector<uint32_t> pixels(static_cast<size_t>(width) * height);
    for (int y = 0; y < height; ++y) {
        for (int x = 0; x < width; ++x) {
            const int source = (y < header || y >= height - footer) ? y : (y + offset);
            uint32_t px = content(x, source);
            if (noise) {
                // Opposite-moving right-edge scrollbar (last 16px)
                if (x >= width - 16) {
                    const int thumbTop = 20 + (offset / 4) % 120;
                    px = (y >= thumbTop && y < thumbTop + 36) ? 0xff707070u : 0xfff4f4f4u;
                } else {
                    const int j = (x + y + offset) % (2 * noise + 1) - noise;
                    auto jitter = [&](uint32_t c) -> uint32_t {
                        return static_cast<uint32_t>(std::clamp(static_cast<int>(c) + j, 0, 255));
                    };
                    px = 0xff000000u | (jitter((px >> 16) & 0xffu) << 16) |
                         (jitter((px >> 8) & 0xffu) << 8) | jitter(px & 0xffu);
                }
            }
            pixels[static_cast<size_t>(y) * width + x] = px;
        }
    }
    return pixels;
}

void checkExact(const ScrollStitch& s, int offset) {
    assert(s.height() == height + offset);
    for (int y = 0; y < s.height(); ++y) {
        for (int x = 0; x < width; ++x) {
            const int source = (y >= s.height() - footer) ? (y - offset) : y;
            assert(s.row(y)[x] == content(x, source));
        }
    }
}

template <typename Pixel>
std::vector<uint32_t> makeFrame(int h, Pixel pixel) {
    std::vector<uint32_t> frame(static_cast<size_t>(width) * h);
    for (int y = 0; y < h; ++y) {
        for (int x = 0; x < width; ++x) frame[static_cast<size_t>(y) * width + x] = pixel(x, y);
    }
    return frame;
}

template <typename Pixel>
void checkImage(const ScrollStitch& stitch, int h, Pixel pixel) {
    assert(stitch.height() == h);
    for (int start = 0; start < h; start += ScrollStitch::blockRows) {
        const auto* block = stitch.row(start);
        for (int y = start; y < std::min(h, start + ScrollStitch::blockRows); ++y) {
            assert(stitch.row(y) == block + static_cast<size_t>(y - start) * width);
            for (int x = 0; x < width; ++x) assert(stitch.row(y)[x] == pixel(x, y));
        }
    }
}

void checkTallFrames() {
    for (int h : {255, 256, 257, 480, 599, 600, 601, 769, 1000}) {
        for (int offset : {11, 36, 37, 80, 81, 125, 126, 127, 128, 129}) {
            ScrollStitch stitch;
            auto shifted = makeFrame(h, [&](int x, int y) { return texturedPixel(x, y + offset); });
            assert(stitch.feed(makeFrame(h, texturedPixel).data(), width, h) == Result::Added);
            assert(stitch.feed(shifted.data(), width, h) == Result::Added);
            checkImage(stitch, h + offset, texturedPixel);
        }
    }
}

void checkRepeatedHeadingAcrossGap(int h, int count, int shift, int recovery) {
    const int heading = h / 2;
    auto unrelatedPixel = [](uint32_t value) {
        value ^= value >> 16;
        value *= 0x7feb352du;
        value ^= value >> 15;
        value *= 0x846ca68bu;
        return value ^ (value >> 16);
    };
    auto original = [&](int x, int y) {
        const int source = (y >= heading && y < heading + count) ? y : 1000 + y;
        return unrelatedPixel(source * width + x);
    };
    auto skipped = makeFrame(h, [&](int x, int y) {
        const int source = (y + shift >= heading && y + shift < heading + count) ? y + shift : 2000 + y;
        return unrelatedPixel(source * width + x);
    });
    ScrollStitch stitch;
    assert(stitch.feed(makeFrame(h, original).data(), width, h) == Result::Added);
    assert(stitch.feed(skipped.data(), width, h) == Result::Unmatched);
    checkImage(stitch, h, original);
    auto recovered = makeFrame(h, [&](int x, int y) { return original(x, y + recovery); });
    assert(stitch.feed(recovered.data(), width, h) == Result::Added);
    checkImage(stitch, h + recovery, original);
}

void checkSparseSlowScroll() {
    constexpr int h = 480;
    for (int textHeight : {10, 12, 16, 20, 25, 30, 36}) {
        auto document = [&](int x, int y) {
            return x >= 25 && x < 120 && y >= 220 && y < 220 + textHeight
                ? texturedPixel(x, y) : 0xffffffffu;
        };
        auto frameAt = [&](int offset) {
            return makeFrame(h, [&](int x, int y) {
                if (y < header || y >= h - footer) return texturedPixel(x, y);
                return document(x, y + offset);
            });
        };
        ScrollStitch stitch;
        assert(stitch.feed(frameAt(0).data(), width, h) == Result::Added);
        for (int offset : {1, 5, 9}) {
            auto shifted = frameAt(offset);
            assert(stitch.feed(shifted.data(), width, h) == Result::Added);
            assert(stitch.feed(shifted.data(), width, h) == Result::Unchanged);
            checkImage(stitch, h + offset, [&](int x, int y) {
                if (y < header) return texturedPixel(x, y);
                if (y >= h + offset - footer) return texturedPixel(x, y - offset);
                return document(x, y);
            });
        }
    }
}

void checkFixedSidebar(int h, int fixedWidth) {
    constexpr uint32_t sidebarBackground = 0xffe0e5eau;
    for (bool left : {true, false}) {
        auto isFixed = [&](int x) { return left ? x < fixedWidth : x >= width - fixedWidth; };
        auto sidebar = [&](int x, int y) {
            return x % 32 < 17 && y % 29 < 9 ? texturedPixel(x, y) : sidebarBackground;
        };
        auto frameAt = [&](int offset, bool animate) {
            return makeFrame(h, [&](int x, int y) {
                if (isFixed(x)) {
                    if (animate && y == 111 && x == (left ? 20 : width - 20)) return 0xff151515u;
                    return sidebar(x, y);
                }
                if (y < header || y >= h - footer) return texturedPixel(x, y);
                return texturedPixel(x, y + offset);
            });
        };
        ScrollStitch stitch;
        for (int offset : {0, 17, 59, 148}) {
            auto frame = frameAt(offset, offset != 0);
            assert(stitch.feed(frame.data(), width, h) == Result::Added);
            checkImage(stitch, h + offset, [&](int x, int y) {
                if (isFixed(x)) return y < h ? sidebar(x, y) : sidebarBackground;
                return texturedPixel(x, y >= h + offset - footer ? y - offset : y);
            });
        }
        auto earlier = frameAt(107, true);
        assert(stitch.feed(earlier.data(), width, h) == Result::Backward);
        assert(stitch.height() == h + 148);
        auto stationary = frameAt(148, false);
        assert(stitch.feed(stationary.data(), width, h) == Result::Unchanged);
    }
}

void checkStationaryAndGap(int first) {
    // 1. Exact pixel seams, sticky header/footer, backward, unchanged, gap recovery
    ScrollStitch s;
    auto feed = [&](int offset) { return s.feed(viewport(offset).data(), width, height); };
    for (int offset : {0, first, 49, 125, 158}) {
        assert(feed(offset) == Result::Added);
        checkExact(s, offset);
    }
    assert(feed(158) == Result::Unchanged);
    assert(feed(121) == Result::Backward);
    checkExact(s, 158);
    assert(feed(1000) == Result::Unmatched);
    checkExact(s, 158);
    assert(feed(158) == Result::Unchanged);
    assert(feed(184) == Result::Added);
    checkExact(s, 184);
}

void checkNoise(int amplitude, int first) {
    ScrollStitch noisy;
    for (int offset : {0, first, 79, 140, 210}) {
        assert(noisy.feed(viewport(offset, amplitude).data(), width, height) == Result::Added);
        assert(noisy.height() == height + offset);
    }
    assert(noisy.feed(viewport(210, amplitude).data(), width, height) == Result::Unchanged);
    assert(noisy.feed(viewport(165, amplitude).data(), width, height) == Result::Backward);
    assert(noisy.height() == height + 210);

}

void checkDynamic(int videoEnd, int shade) {
    ScrollStitch dynamicWeb;
    int frameNum = 0;
    auto makeDynamicFrame = [&](int offset) {
        auto buf = viewport(offset, 2);
        ++frameNum;
        for (int y = header; y < height - footer; ++y) {
            for (int x = 0; x < width - 16; ++x) {
                uint32_t& px = buf[static_cast<size_t>(y) * width + x];
                if (y >= height / 2 && y < (height * videoEnd) / 100) {
                    // Simulated auto-playing video.
                    uint32_t v = uint32_t(x * 31 + y * 17 + frameNum * 997) * 2654435761u;
                    px = 0xff000000u | (v & 0xffffffu);
                } else if (frameNum % 2 == 0) {
                    // Simulated X/Twitter hover highlight (#FFFFFF -> #F7F9F9, -8 luma)
                    auto dim8 = [shade](uint32_t c) -> uint32_t { return c > uint32_t(shade) ? c - shade : 0; };
                    px = 0xff000000u | (dim8((px >> 16) & 0xffu) << 16) |
                         (dim8((px >> 8) & 0xffu) << 8) | dim8(px & 0xffu);
                }
            }
        }
        return buf;
    };
    for (int offset : {0, 28, 65, 110}) {
        assert(dynamicWeb.feed(makeDynamicFrame(offset).data(), width, height) == Result::Added);
        assert(dynamicWeb.height() == height + offset);
    }
}

void checkPeriodic(int period, int shift) {
    ScrollStitch periodic;
    auto repeated = viewport(0);
    assert(height % period == 0);
    for (int y = period; y < height; ++y) {
        std::copy_n(repeated.data() + static_cast<size_t>(y % period) * width, width,
                    repeated.data() + static_cast<size_t>(y) * width);
    }
    assert(periodic.feed(repeated.data(), width, height) == Result::Added);
    assert(periodic.feed(repeated.data(), width, height) == Result::Unchanged);
    std::rotate(repeated.begin(), repeated.begin() + static_cast<size_t>(width) * shift, repeated.end());
    assert(periodic.feed(repeated.data(), width, height) == Result::Unmatched);
    assert(periodic.height() == height);
    assert(periodic.feed(nullptr, width, height) == Result::Unmatched);
}

void checkRejectedDimensions() {
    // Only calls guaranteed to reject on dimensions may use a one-pixel sentinel.
    const uint32_t sentinel = 0;
    for (int w : {16, 128, 1024, 6400, 12000}) {
        ScrollStitch stitch;
        const int h = ScrollStitch::maxPixels / w + 1;
        assert(stitch.feed(&sentinel, w, h) == Result::Limit);
        assert(stitch.feed(nullptr, w, h) == Result::Unmatched);
        assert(stitch.feed(&sentinel, 15, h) == Result::Unmatched);
        assert(stitch.width() == 0 && stitch.height() == 0);
    }
    for (int h : {32, 96, 127, 128, 129, 512}) {
        ScrollStitch stitch;
        const auto frame = makeFrame(h, texturedPixel);
        assert(stitch.feed(frame.data(), width, h) == Result::Added);
        for (int delta : {-1, 1, 17}) {
            assert(stitch.feed(&sentinel, width + delta, h) == Result::Unmatched);
            assert(stitch.feed(&sentinel, width, h + delta) == Result::Unmatched);
            checkImage(stitch, h, texturedPixel);
        }
    }
}

void checkInitialHeightLimitCounterexample() {
    ScrollStitch stitch;
    constexpr int narrow = 16, tall = 65501;
    const std::vector<uint32_t> frame(narrow * tall, 0xffeeeeee);
    assert(stitch.feed(frame.data(), narrow, tall) == Result::Added);
    assert(stitch.height() == tall);
}

int main() {
    for (int first : {9, 11, 13, 17, 21}) {
        checkStationaryAndGap(first);
        for (int amplitude : {1, 2, 3}) checkNoise(amplitude, first);
    }
    checkNoise(2, 32);
    for (int videoEnd : {58, 65, 75, 85}) {
        for (int shade : {2, 6, 8}) checkDynamic(videoEnd, shade);
    }
    for (int period : {5, 10, 11, 20, 22}) {
        for (int shift = 1; shift < period; ++shift) checkPeriodic(period, shift);
    }
    checkRejectedDimensions();
    checkInitialHeightLimitCounterexample();
    checkTallFrames();
    for (int h : {220, 240, 320}) {
        for (int count : {8, 13, 18}) checkRepeatedHeadingAcrossGap(h, count, 80, 28);
    }
    checkSparseSlowScroll();
    for (int h : {470, 480, 490}) {
        for (int sidebar : {65, 97, 127}) checkFixedSidebar(h, sidebar);
    }
    std::puts("PASS: exact seams, fixed chrome and sidebars, noisy and dynamic content, gap recovery, periodic guard, limits, tall frames and sparse scrolling");
}
