#include "ara_host.h"
#include <algorithm>
#include <cmath>
#include <new>

namespace velto_ara {
using namespace ARA;
static_assert(std::atomic<bool>::is_always_lock_free);

bool validClip(const AraClip& c) {
    if (!c.source_id || !*c.source_id || !c.modification_id || !*c.modification_id ||
        !c.read || c.reserved || (c.channels != 1 && c.channels != 2) ||
        !(c.source_rate > 0 && std::isfinite(c.source_rate)) ||
        c.source_frames <= 0 || c.start_frame < 0 || c.frame_count <= 0 ||
        c.frame_count > c.source_frames - c.start_frame) return false;
    const double end = c.playback_start + c.playback_duration;
    return c.playback_start >= 0 && end > c.playback_start && std::isfinite(end) &&
        c.frame_count / c.source_rate > 0 && std::isfinite(c.source_frames / c.source_rate);
}

// The SDK serializes calls per reader. Distinct readers may run concurrently.
// Only create/destroy touch the list, always on the document thread.
struct Audio::Reader {
    Audio* owner;
    Reader* next;
    bool wide;
    float scratch[readLimit * 2];

    template<class Sample>
    bool read(int64_t position, int64_t count, void* const buffers[]) {
        const auto& c = owner->clip;
        if (count < 0 || uint64_t(count) > PTRDIFF_MAX / sizeof(Sample)) return false;
        if (!count) return true;
        if (!buffers || !buffers[0] || (c.channels == 2 && !buffers[1])) return false;
        auto silence = [&] {
            for (uint32_t ch = 0; ch < c.channels; ++ch)
                std::fill_n(static_cast<Sample*>(buffers[ch]), count, Sample{});
        };
        silence();
        if (!owner->enabled || owner->failed.load()) return false;
        // Avoid negating INT64_MIN and never form position + count.
        if (position <= -count || position >= c.source_frames) return true;
        int64_t offset = position < 0 ? -position : 0;
        int64_t first = position < 0 ? 0 : position;
        while (offset < count && first < c.source_frames) {
            const auto frames = uint32_t(std::min<int64_t>({count - offset,
                c.source_frames - first, readLimit}));
            try {
                if (c.read(c.context, first, frames, scratch) != 0) {
                    silence();
                    return false;
                }
            } catch (...) {
                silence();
                return false;
            }
            for (uint32_t ch = 0; ch < c.channels; ++ch) {
                auto* dst = static_cast<Sample*>(buffers[ch]) + offset;
                for (uint32_t i = 0; i < frames; ++i) {
                    const auto value = scratch[i * c.channels + ch];
                    if (!std::isfinite(value)) {
                        silence();
                        return false;
                    }
                    dst[i] = value;
                }
            }
            offset += frames;
            first += frames;
        }
        return true;
    }
};

Audio::~Audio() {
    while (readers) {
        auto* reader = readers;
        readers = reader->next;
        delete reader;
    }
}

ARAAudioSourceHostRef Audio::sourceRef() {
    return reinterpret_cast<ARAAudioSourceHostRef>(this);
}

static ARAAudioReaderHostRef ARA_CALL createReader(ARAAudioAccessControllerHostRef ref,
                                                    ARAAudioSourceHostRef source, ARABool wide) {
    auto& audio = *reinterpret_cast<Audio*>(ref);
    if (audio.enabled && source == audio.sourceRef()) {
        if (auto* reader = new (std::nothrow) Audio::Reader) {
            reader->owner = &audio;
            reader->wide = wide != kARAFalse;
            reader->next = audio.readers;
            audio.readers = reader;
            return reinterpret_cast<ARAAudioReaderHostRef>(reader);
        }
    }
    audio.failed.store(true);
    return nullptr;
}

static ARABool ARA_CALL readSamples(ARAAudioAccessControllerHostRef ref, ARAAudioReaderHostRef handle,
                                     ARASamplePosition position, ARASampleCount count, void* const buffers[]) {
    auto& audio = *reinterpret_cast<Audio*>(ref);
    auto* reader = reinterpret_cast<Audio::Reader*>(handle);
    if (reader && reader->owner == &audio &&
        (reader->wide ? reader->read<double>(position, count, buffers)
                      : reader->read<float>(position, count, buffers))) return kARATrue;
    audio.failed.store(true);
    return kARAFalse;
}

static void ARA_CALL destroyReader(ARAAudioAccessControllerHostRef ref, ARAAudioReaderHostRef handle) {
    auto& audio = *reinterpret_cast<Audio*>(ref);
    for (auto** link = &audio.readers; *link; link = &(*link)->next) {
        auto* reader = *link;
        if (reader != reinterpret_cast<Audio::Reader*>(handle)) continue;
        *link = reader->next;
        delete reader;
        return;
    }
    audio.failed.store(true);
}

void Audio::attach(ARADocumentControllerHostInstance& host) {
    static const ARAAudioAccessControllerInterface callbacks{
        kARAAudioAccessControllerInterfaceMinSize, createReader, readSamples, destroyReader};
    host.audioAccessControllerHostRef = reinterpret_cast<ARAAudioAccessControllerHostRef>(this);
    host.audioAccessControllerInterface = &callbacks;
}
}
