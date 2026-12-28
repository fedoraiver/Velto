// Standalone matcher checks. No SDK, window, plug-in, device or message pump.
#include "shortcuts.h"
#undef NDEBUG
#include <cassert>

int main() {
    Shortcuts keys;
    Status status{};
    constexpr uint64_t epoch = 0x123456789abcdef0;
    constexpr Shortcut map[] = {{{10, 20}}, {{10, 30}}, {{40}}, {{0x21e}}};
    assert(!keys.press(40, 0, 0));
    keys.install(epoch, map, 4, 100);
    assert(!keys.press(50, 0, 101));
    assert(keys.press(10, 0, 102));
    assert(!keys.press(40, 0, 103)); // No retry on a failed continuation.
    keys.inspect(status, 104);
    assert(!status.count);
    assert(keys.press(10, 0, 105));
    assert(!keys.press(0, 0, 106)); // Cancel.
    assert(!keys.press(20, 0, 107));
    assert(keys.press(10, 0, 108));
    keys.install(epoch, map, 4, 150);
    assert(keys.press(30, 0, 175));
    assert(!keys.press(30, 0, 176));
    keys.inspect(status, 200);
    assert(status.count == 1 && status.keys[0].index == 1);
    assert(status.keys[0].epoch_low == 0x9abcdef0 && status.keys[0].epoch_high == 0x12345678);
    keys.install(epoch, map, 4, 201);
    assert(!keys.press(40, 0, 202));
    keys.inspect(status, 203);
    assert(!status.count);

    keys.install(2, map, 4, 300);
    assert(keys.press(10, 0, 301));
    keys.install(3, map, 4, 310);
    assert(!keys.press(20, 0, 311));
    assert(keys.press(10, 0, 320));
    for (int i = 1; i <= 10; ++i) keys.install(3, map, 4, 320 + i * 200);
    assert(!keys.press(20, 0, 2321)); // Inter-step timeout, map still valid.
    assert(keys.press(99, 0x21e, 2322));
    keys.clear(); // Focus, popup, text, composition or close.
    keys.inspect(status, 2330);
    assert(!status.count && !keys.press(40, 0, 2340));
    keys.install(4, map, 4, 2400);
    assert(!keys.press(40, 0, 2800));
    keys.install(5, nullptr, 0, 3000);
    assert(!keys.press(40, 0, 3001));
    keys.install(6, map, 4, 3100);
    assert(keys.press(40, 0, 3101));
    keys.inspect(status, 3102);
    assert(status.count == 1 && status.keys[0].index == 2);
}
