// Exercise the production handoff without the SDK, a plug-in or an audio device.
#include "editor_queue.h"
#include <initializer_list>
#include <thread>
#undef NDEBUG
#include <cassert>

namespace {
using velto_vst3::EditorQueue;
struct Point { uint32_t id; double value; };

void expect(EditorQueue& queue, std::initializer_list<Point> expected) {
    auto next = expected.begin();
    assert(queue.drain([&](uint32_t id, double value) {
        assert(next != expected.end() && next->id == id && next->value == value);
        ++next;
        return true;
    }));
    assert(next == expected.end());
}

void whileStopped() {
    EditorQueue queue;
    for (unsigned i = 0; i < 4096; ++i) assert(queue.publish(12345, i / 4096.0));
    assert(queue.publish(0, 0.25));
    assert(queue.publish(12345, 0.37));
    expect(queue, {{12345, 0.37}, {0, 0.25}});
    expect(queue, {});
}

void capacity() {
    EditorQueue queue;
    static_assert(EditorQueue::capacity == 128);
    for (unsigned i = 0; i < 128; ++i) assert(queue.publish(i, 0.0));
    assert(!queue.publish(128, 0.5));
    for (unsigned i = 128; i; --i) assert(queue.publish(i - 1, i / 128.0));
    assert(!queue.publish(128, 1.0));
    unsigned seen = 0;
    assert(queue.drain([&](uint32_t id, double value) {
        assert(id == seen && value == (seen + 1) / 128.0);
        ++seen;
        return true;
    }));
    assert(seen == 128);
    assert(queue.publish(128, 0.5));
    expect(queue, {{128, 0.5}});
}

void handoff() {
    EditorQueue queue;
    assert(queue.publish(1, 0.25));
    assert(queue.publish(2, 0.5));
    unsigned seen = 0;
    assert(queue.drain([&](uint32_t id, double value) {
        if (seen++ == 0) {
            assert(id == 1 && value == 0.25);
            // Publish repeatedly while the processor still owns the old page.
            for (unsigned i = 0; i < 512; ++i) assert(queue.publish(2, i / 512.0));
            assert(queue.publish(3, 0.75));
        } else {
            assert(id == 2 && value == 0.5);
        }
        return true;
    }));
    assert(seen == 2);
    // ID 1 was also in the publication but has since been acknowledged.
    expect(queue, {{2, 511 / 512.0}, {3, 0.75}});
    expect(queue, {});
}

void interruptedAndRestored() {
    EditorQueue queue;
    assert(queue.publish(7, 0.25));
    assert(queue.publish(8, 0.5));
    assert(!queue.drain([](uint32_t id, double) { return id != 8; }));
    expect(queue, {{7, 0.25}, {8, 0.5}});
    assert(queue.publish(7, 0.75));
    assert(!queue.drain([](uint32_t, double) { return false; }));
    assert(queue.publish(9, 0.5));
    expect(queue, {{7, 0.75}, {9, 0.5}});

    assert(queue.publish(7, 0.25));
    assert(!queue.drain([](uint32_t, double) { return false; }));
    assert(queue.publish(8, 0.5));
    queue.clear();
    expect(queue, {});
    assert(queue.publish(8, 1.0));
    expect(queue, {{8, 1.0}});
}

void concurrentHandoff() {
    EditorQueue queue;
    constexpr unsigned rounds = 8192;
    std::atomic<bool> finished{false};
    std::thread processor([&] {
        double last[4]{};
        auto drain = [&] {
            bool seen[4]{};
            assert(queue.drain([&](uint32_t id, double value) {
                assert(id < 4 && !seen[id] && value > last[id]);
                seen[id] = true;
                last[id] = value;
                return true;
            }));
        };
        while (!finished.load()) drain();
        drain();
        for (double value : last) assert(value == 1.0);
    });
    for (unsigned i = 1; i <= rounds; ++i)
        for (unsigned id = 0; id < 4; ++id)
            assert(queue.publish(id, double(i) / rounds));
    finished.store(true);
    processor.join();
}
}

int main() {
    whileStopped();
    capacity();
    handoff();
    interruptedAndRestored();
    concurrentHandoff();
}
