#pragma once
#include "common.h"

#include <utility>

// QingKuang.ini next to the exe: plain UTF-8 "name=value" lines, ';' or '#'
// starts a comment. Edited from the tray menu's settings window; read on
// demand, so changes apply without a restart.
namespace qk::settings {

std::wstring path();
// Value of `name`, trimmed; empty when the file or the line is missing.
std::wstring get(const wchar_t* name);
// Updates (or appends) the given lines, keeping everything else in the file.
bool set(const std::vector<std::pair<std::wstring, std::wstring>>& values);

// Global hotkeys are stored as text such as "Ctrl+Shift+A" or "F3";
// "none" (or an empty value) means no hotkey.
struct Hotkey {
    UINT mods = 0; // MOD_CONTROL | MOD_SHIFT | MOD_ALT | MOD_WIN
    UINT vk = 0;
    bool empty() const { return vk == 0; }
};
Hotkey parseHotkey(const std::wstring& text);
std::wstring hotkeyText(Hotkey key); // "none" when empty

bool autostart();
void setAutostart(bool enable);

} // namespace qk::settings
