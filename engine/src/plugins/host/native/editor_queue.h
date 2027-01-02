#pragma once
#include <algorithm>
#include <atomic>
#include <stdint.h>

namespace velto_vst3 {
// Editor changes all land at offset zero. Keep one value per ID until the
// processor has accepted the whole batch, even if processing is stopped.
class EditorQueue {
public:
    static constexpr uint32_t capacity = 128;

private:
    struct Entry {
        uint32_t id;
        double value;
        uint64_t revision;
    };
    struct Batch {
        Entry entries[capacity]{};
        uint32_t count{};
        uint64_t revision{};
    };

    // The producer edits only its private pending table and write page.
    // Each exchange gives up one page and acquires exclusive use of another.
    // A slow reader can keep its page through any number of publications.
    Batch pending, pages[3];
    uint32_t writer = 0, reader = 1;
    static constexpr uint32_t ready = 4;
    std::atomic<uint32_t> middle{2};
    std::atomic<uint64_t> consumed{0};
    static_assert(std::atomic<uint32_t>::is_always_lock_free &&
                  std::atomic<uint64_t>::is_always_lock_free);

public:
    // Controller owner only. Preserve first-seen order within a batch.
    bool publish(uint32_t id, double value) noexcept {
        const auto done = consumed.load(std::memory_order_acquire);
        if (pending.revision == UINT64_MAX) return false;
        uint32_t count = 0, index = capacity;
        for (uint32_t i = 0; i < pending.count; ++i) {
            const auto& entry = pending.entries[i];
            if (entry.revision <= done) continue;
            if (entry.id == id) index = count;
            pending.entries[count++] = entry;
        }
        if (index == capacity) {
            if (count == capacity) return false;
            index = count++;
        }
        pending.count = count;
        pending.entries[index] = {id, value, ++pending.revision};
        auto& page = pages[writer];
        page.count = count;
        page.revision = pending.revision;
        std::copy_n(pending.entries, count, page.entries);
        writer = middle.exchange(writer | ready, std::memory_order_acq_rel) & ~ready;
        return true;
    }

    // Processor only. An interrupted fill is retried from scratch after the
    // SDK queues are cleared. Publications during a fill can still include
    // entries from that batch, so skip revisions already delivered.
    template<class Put>
    bool drain(Put put) {
        if (middle.load(std::memory_order_acquire) & ready)
            reader = middle.exchange(reader, std::memory_order_acq_rel) & ~ready;
        const auto& page = pages[reader];
        const auto done = consumed.load(std::memory_order_relaxed);
        if (page.revision <= done) return true;
        for (uint32_t i = 0; i < page.count; ++i) {
            const auto& entry = page.entries[i];
            if (entry.revision > done && !put(entry.id, entry.value)) return false;
        }
        consumed.store(page.revision, std::memory_order_release);
        return true;
    }

    // The worker excludes processing while restoring the live device.
    void clear() noexcept {
        pending.count = 0;
        consumed.store(pending.revision, std::memory_order_release);
    }
};
}
