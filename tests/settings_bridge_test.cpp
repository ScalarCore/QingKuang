#ifdef NDEBUG
#undef NDEBUG
#endif
#include "settings.h"
#include "translate.h"
#include <cassert>

int main() {
    using namespace qk::settings;
    const auto hotkey = parseHotkey(L"CTRL+Shift+F24");
    assert(hotkey.mods == (MOD_CONTROL | MOD_SHIFT) && hotkey.vk == VK_F24);
    assert(hotkeyText(hotkey) == L"Ctrl+Shift+F24");
    assert(hotkeyText(parseHotkey(L"none")) == L"none");
    assert(set({{L"model", L"测试"}, {L"pin_hotkey", L"none"}}));
    assert(get(L"MODEL") == L"测试");
    assert(set({{L"model", L"second"}}));
    assert(get(L"model") == L"second" && get(L"PIN_HOTKEY") == L"none");
    using namespace qk::translate;
    SetEnvironmentVariableW(L"DEEPSEEK_API_KEY", nullptr);
    if (hasKey()) return 1;
    const auto result = run(L"测试", true);
    assert(result.status == Status::NoKey && result.cacheHitTokens == -1 && !result.localCache);
}
