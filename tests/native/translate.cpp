#include "translate.h"
#include "rust_ffi.h"

namespace qk::translate {
namespace {
struct RustResult {
    rust::Wide text;
    Status status;
    int tokens;
    bool localCache;
};
extern "C" bool qk_translation_has_key();
extern "C" RustResult qk_translate(rust::Wide text, bool toEnglish);
} // namespace

bool hasKey() { return qk_translation_has_key(); }

Result run(const std::wstring& text, bool toEnglish) {
    const auto result = qk_translate(rust::input(text), toEnglish);
    const rust::OwnedWide output(result.text);
    Result translated;
    translated.status = result.status;
    translated.localCache = result.localCache;
    translated.cacheHitTokens = result.tokens;
    if (result.status == Status::Ok) translated.text = output.copy();
    else translated.detail = output.copy();
    return translated;
}

} // namespace qk::translate
