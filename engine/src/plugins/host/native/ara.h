#pragma once
#include "bridge.h"

// Optional exports alongside API 8. Only the owner may call these, under the
// same gate as inspect. The returned handle uses Api::release and Api::process
// with no auxiliary buses. Process a single clip and replace its dry signal.
namespace velto_ara {
enum Result : int32_t {
    InvalidClip = 40, FactoryMismatch, Unsupported, DocumentFailed,
    BindingFailed, ArchiveFailed, SourceFailed
};
constexpr uint32_t archiveLimit = 64u * 1024 * 1024;
constexpr uint32_t readLimit = 4096;
}

// All strings are UTF-8 and borrowed during create. The reader and its context
// stay valid until release returns (or create fails). Independent non-realtime
// readers may call it concurrently. Fill frames * channels interleaved floats
// at an absolute in-bounds source frame, return zero on success. Never unwind.
struct AraClip {
    const char* source_id;
    const char* modification_id;
    const char* name; // Optional clip label.
    double source_rate;
    int64_t source_frames;
    int64_t start_frame;
    int64_t frame_count;
    double playback_start; // Seconds on the Block.contexts[stage].project timeline.
    double playback_duration; // Seconds. A changed duration requires linear stretch.
    uint32_t channels; // Mono or stereo.
    uint32_t reserved; // Zero.
    void* context;
    int32_t (*read)(void*, int64_t first, uint32_t frames, float* interleaved);
};
static_assert(sizeof(AraClip) == 96 && offsetof(AraClip, source_rate) == 24 &&
              offsetof(AraClip, playback_start) == 56 && offsetof(AraClip, channels) == 72 &&
              offsetof(AraClip, context) == 80 && offsetof(AraClip, read) == 88);

// A null, zero-length archive starts a new document. The synchronous sink
// must copy the opaque document archive before returning zero. Keep it
// separate from the component/controller streams for the same clip. Copies
// and splits can reuse it with the same source and a new modification_id.
using AraSink = int32_t (*)(void*, State);
// Only the bridge exports these functions. The metadata test shares the
// document implementation without linking the bridge entry points.
#ifdef VELTO_ENABLE_ARA
#define VELTO_ARA_EXPORT __declspec(dllexport)
#else
#define VELTO_ARA_EXPORT
#endif
extern "C" {
VELTO_ARA_EXPORT int32_t velto_vst3_ara_probe_v1(const char* path, const char* cid);
VELTO_ARA_EXPORT int32_t velto_vst3_ara_create_v1(
    const char* path, const char* cid, uint32_t rate, uint32_t stage, uint32_t offline,
    State main, State ui, const AraClip* clip, State archive, void** result);
VELTO_ARA_EXPORT int32_t velto_vst3_ara_archive_v1(void* handle, void* context, AraSink sink);
}
#undef VELTO_ARA_EXPORT
