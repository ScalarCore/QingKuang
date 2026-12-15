#pragma once
#include <cstdint>

namespace qk {

class ScrollStitch;

namespace detail {
extern "C" {
void* qk_stitch_create();
void qk_stitch_destroy(void* state);
int qk_stitch_width(const void* state);
int qk_stitch_height(const void* state);
const uint32_t* qk_stitch_row(const void* state, int y);
int qk_stitch_feed(void* state, const uint32_t* pixels, int w, int h);
}
} // namespace detail

class ScrollStitch {
public:
    enum class Result : int { Added, Unchanged, Backward, Unmatched, Limit };
    static constexpr int blockRows = 128;
    static constexpr int maxPixels = 28 * 1024 * 1024;

    ScrollStitch() = default;
    ~ScrollStitch() { detail::qk_stitch_destroy(state_); }
    ScrollStitch(const ScrollStitch&) = delete;
    ScrollStitch& operator=(const ScrollStitch&) = delete;

    int width() const { return detail::qk_stitch_width(state_); }
    int height() const { return detail::qk_stitch_height(state_); }
    const uint32_t* row(int y) const { return detail::qk_stitch_row(state_, y); }

    Result feed(const uint32_t* pixels, int w, int h) {
        if (!state_) state_ = detail::qk_stitch_create();
        return static_cast<Result>(detail::qk_stitch_feed(state_, pixels, w, h));
    }

private:
    void* state_ = nullptr;
};

} // namespace qk
