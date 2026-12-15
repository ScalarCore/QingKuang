#include "settings.h"
#include "rust_ffi.h"

namespace qk::settings {
namespace {
struct SettingPair { rust::Wide name; rust::Wide value; };
struct RustHotkey { UINT mods; UINT vk; };
extern "C" {
rust::Wide qk_settings_path();
rust::Wide qk_settings_get(rust::Wide name);
bool qk_settings_set(const SettingPair* values, size_t length);
RustHotkey qk_parse_hotkey(rust::Wide text);
rust::Wide qk_hotkey_text(RustHotkey key);
bool qk_autostart();
void qk_set_autostart(bool enable);
}
} // namespace

std::wstring path() { return rust::OwnedWide(qk_settings_path()).copy(); }
std::wstring get(const wchar_t* name) { return rust::OwnedWide(qk_settings_get(rust::input(name))).copy(); }

bool set(const std::vector<std::pair<std::wstring, std::wstring>>& values) {
    std::vector<SettingPair> borrowed;
    borrowed.reserve(values.size());
    for (const auto& [name, value] : values) borrowed.push_back({rust::input(name), rust::input(value)});
    return qk_settings_set(borrowed.data(), borrowed.size());
}

Hotkey parseHotkey(const std::wstring& text) {
    const auto key = qk_parse_hotkey(rust::input(text));
    return {key.mods, key.vk};
}
std::wstring hotkeyText(Hotkey key) { return rust::OwnedWide(qk_hotkey_text({key.mods, key.vk})).copy(); }
bool autostart() { return qk_autostart(); }
void setAutostart(bool enable) { qk_set_autostart(enable); }

} // namespace qk::settings
