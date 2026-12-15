#pragma once

#include <cstddef>
#include <string>
#include <string_view>

namespace qk::rust {

struct Wide {
    const wchar_t* data;
    std::size_t length;
};
extern "C" void qk_free_wide(Wide text);

inline Wide input(std::wstring_view text) { return {text.data(), text.size()}; }

class OwnedWide {
public:
    explicit OwnedWide(Wide text) : text_(text) {}
    ~OwnedWide() { qk_free_wide(text_); }
    OwnedWide(const OwnedWide&) = delete;
    OwnedWide& operator=(const OwnedWide&) = delete;

    std::wstring copy() const { return text_.data ? std::wstring(text_.data, text_.length) : std::wstring{}; }

private:
    Wide text_;
};

} // namespace qk::rust
