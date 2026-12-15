#include "scroll_stitch.h"
#include <algorithm>
#include <array>
#include <chrono>
#include <cstdio>
#include <cstdlib>
#include <vector>

using qk::ScrollStitch;
using Result = ScrollStitch::Result;
using Clock = std::chrono::steady_clock;

constexpr int width = 1920, height = 1080, step = 37, steps = 6, repeats = 60;

int main() {
    // One document supplies all input frames, so preparation stays outside timing.
    std::vector<uint32_t> document(static_cast<size_t>(width) * (height + steps * step));
    for (int y = 0; y < height + steps * step; ++y) {
        for (int x = 0; x < width; ++x) {
            const uint32_t seed = uint32_t(y + 487) * 2654435761u ^ uint32_t(x) * 2246822519u;
            document[static_cast<size_t>(y) * width + x] = 0xff000000u | ((seed ^ (seed >> 12)) & 0xffffffu);
        }
    }
    std::array<std::array<double, 7>, 5> samples{};
    for (size_t run = 0; run <= samples.front().size(); ++run) {
        std::array<double, 5> times{};
        for (int n = 0; n < repeats; ++n) {
            ScrollStitch stitch;
            auto feed = [&](int offset, size_t metric, Result expected) {
                const auto start = Clock::now();
                const auto result = stitch.feed(document.data() + size_t(offset) * width, width, height);
                times[metric] += std::chrono::duration<double, std::micro>(Clock::now() - start).count();
                if (result != expected || stitch.height() != height + offset) std::abort();
            };
            feed(0, 0, Result::Added);
            for (int i = 0; i < 4; ++i) feed(0, 1, Result::Unchanged);
            feed(step, 2, Result::Added);
            for (int i = 2; i <= steps; ++i) feed(i * step, 3, Result::Added);
            for (int i = 0; i < 4; ++i) feed(steps * step, 4, Result::Unchanged);
        }
        if (run == 0) continue;
        constexpr std::array counts{1, 4, 1, steps - 1, 4};
        for (size_t i = 0; i < samples.size(); ++i) samples[i][run - 1] = times[i] / (counts[i] * repeats);
    }
    constexpr std::array names{"initial frame", "stationary before scroll", "first stitch",
                               "continued scroll", "stationary after scroll"};
    for (size_t i = 0; i < names.size(); ++i) {
        std::sort(samples[i].begin(), samples[i].end());
        std::printf("%-25s %8.2f us/frame\n", names[i], samples[i][samples[i].size() / 2]);
    }
}
