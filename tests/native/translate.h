#pragma once
#include "common.h"

#include <atomic>

// Translation through the DeepSeek chat API. Text is only sent when the user
// asks for a translation. The API key comes from QingKuang.ini next to the exe
// (api_key=...) or the DEEPSEEK_API_KEY environment variable.
namespace qk::translate {

enum class Status { Ok, NoKey, Network, Auth, Balance, Server };

struct Result {
    Status status = Status::Server;
    std::wstring text;
    std::wstring detail;
    bool localCache = false;   // answered from this process's cache, nothing sent
    int cacheHitTokens = -1;   // DeepSeek prompt cache hits reported by the server
};

bool hasKey();
// Lines in `text` are separated by '\n'; the model is asked to keep one
// output line per input line. Recent results are kept in memory, so the same
// text in the same direction is answered without a request.
Result run(const std::wstring& text, bool toEnglish);

} // namespace qk::translate
