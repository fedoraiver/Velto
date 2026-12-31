#include "ara_host.h"
#include <cstring>
#include <string_view>

namespace velto_ara {
using namespace ARA;

static Archive& archiveFor(ARAArchivingControllerHostRef ref) {
    return *reinterpret_cast<Archive*>(ref);
}

static bool validReader(Archive& a, ARAArchiveReaderHostRef reader) {
    if (!a.reading || reader != reinterpret_cast<ARAArchiveReaderHostRef>(&a)) a.failed = true;
    return !a.failed;
}

static ARASize ARA_CALL getSize(ARAArchivingControllerHostRef ref, ARAArchiveReaderHostRef reader) {
    auto& a = archiveFor(ref);
    return validReader(a, reader) ? a.payload.size : 0;
}

static ARAPersistentID ARA_CALL getId(ARAArchivingControllerHostRef ref, ARAArchiveReaderHostRef reader) {
    auto& a = archiveFor(ref);
    return validReader(a, reader) ? a.id : nullptr;
}

static ARABool ARA_CALL readBytes(ARAArchivingControllerHostRef ref, ARAArchiveReaderHostRef reader,
                                  ARASize pos, ARASize size, ARAByte* out) {
    auto& a = archiveFor(ref);
    if (!validReader(a, reader) || pos > a.payload.size || size > a.payload.size - pos || (!out && size)) {
        a.failed = true;
        return kARAFalse;
    }
    if (size) std::memcpy(out, a.payload.data + pos, size);
    return kARATrue;
}

static ARABool ARA_CALL writeBytes(ARAArchivingControllerHostRef ref, ARAArchiveWriterHostRef writer,
                                   ARASize pos, ARASize size, const ARAByte* data) {
    auto& a = archiveFor(ref);
    if (!a.bytes || writer != reinterpret_cast<ARAArchiveWriterHostRef>(&a) || a.failed ||
        pos > archiveLimit - a.header || size > archiveLimit - a.header - pos || (!data && size)) {
        a.failed = true;
        return kARAFalse;
    }
    if (!size) return kARATrue;
    try {
        auto& dst = *a.bytes;
        // Reserve holes with zeros and allow patching a previous chunk header.
        if (dst.size() < a.header + pos + size) dst.resize(a.header + pos + size);
        std::memcpy(dst.data() + a.header + pos, data, size);
        return kARATrue;
    } catch (...) {
        a.failed = true;
        return kARAFalse;
    }
}

static void ARA_CALL progress(ARAArchivingControllerHostRef, float) {}

void Archive::attach(ARADocumentControllerHostInstance& host) {
    static const ARAArchivingControllerInterface callbacks{
        ARA_IMPLEMENTED_STRUCT_SIZE(ARAArchivingControllerInterface, getDocumentArchiveID),
        getSize, readBytes, writeBytes, progress, progress, getId};
    host.archivingControllerHostRef = reinterpret_cast<ARAArchivingControllerHostRef>(this);
    host.archivingControllerInterface = &callbacks;
}

// VTA1 on Windows x64. The vendor sees only the trailing payload. Preserve
// its original archive ID across upgrades and keep the display metadata for
// diagnostics. A full restore silently ignores missing IDs, so first verify
// the exact source and retain the archived modification ID for remapping.
static constexpr uint8_t magic[] = {'V', 'T', 'A', '1'};

bool Archive::decode(State input, const ARAFactory& factory, const AraClip& clip) {
    if (!input.data || input.size > archiveLimit || input.size < sizeof(magic) ||
        std::memcmp(input.data, magic, sizeof(magic))) return false;
    const auto* cursor = input.data + sizeof(magic);
    const auto* end = input.data + input.size;
    auto number = [&](auto& value) {
        if (size_t(end - cursor) < sizeof(value)) return false;
        std::memcpy(&value, cursor, sizeof(value));
        cursor += sizeof(value);
        return true;
    };
    auto string = [&]() -> const char* {
        const auto* start = cursor;
        const auto* zero = static_cast<const uint8_t*>(std::memchr(start, 0, size_t(end - cursor)));
        if (!zero) return nullptr;
        cursor = zero + 1;
        return reinterpret_cast<const char*>(start);
    };
    uint32_t size, channels;
    int64_t frames;
    double rate;
    if (!number(size) || !number(channels) || !number(frames) || !number(rate) ||
        channels != clip.channels || frames != clip.source_frames || rate != clip.source_rate) return false;
    const auto* archiveId = string();
    if (!archiveId || !*archiveId) return false;
    bool compatible = !std::strcmp(archiveId, factory.documentArchiveID);
    for (ARASize i = 0; !compatible && i < factory.compatibleDocumentArchiveIDsCount; ++i)
        compatible = !std::strcmp(archiveId, factory.compatibleDocumentArchiveIDs[i]);
    if (!compatible) return false;
    // The factory version can change while the document archive stays compatible.
    for (unsigned i = 0; i < 5; ++i)
        if (!string()) return false;
    const auto* source = string();
    const auto* modification = string();
    if (!source || std::strcmp(source, clip.source_id) || !modification || !*modification ||
        size_t(end - cursor) != size) return false;
    id = archiveId;
    modificationId = modification;
    payload = {cursor, size};
    return true;
}

bool Archive::restore(const ARADocumentControllerInterface& api, ARADocumentControllerRef doc,
                      const ARARestoreObjectsFilter* filter) {
    struct CloseReader {
        Archive& archive;
        ~CloseReader() {
            archive.reading = false;
            archive.id = nullptr;
            archive.modificationId = nullptr;
            archive.payload = {};
        }
    } close{*this};
    reading = true;
    return api.restoreObjectsFromArchive(doc, reinterpret_cast<ARAArchiveReaderHostRef>(this), filter)
        != kARAFalse && !failed;
}

bool Archive::store(const ARADocumentControllerInterface& api, ARADocumentControllerRef doc,
                    const ARAFactory& factory, const AraClip& clip, Bytes& output) {
    output.assign(magic, magic + sizeof(magic));
    auto append = [&](const void* data, size_t size) {
        if (size > archiveLimit - output.size()) return false;
        auto* p = static_cast<const uint8_t*>(data);
        output.insert(output.end(), p, p + size);
        return true;
    };
    uint32_t size = 0;
    append(&size, sizeof(size));
    append(&clip.channels, sizeof(clip.channels));
    append(&clip.source_frames, sizeof(clip.source_frames));
    append(&clip.source_rate, sizeof(clip.source_rate));
    for (auto* field : {factory.documentArchiveID, factory.factoryID, factory.plugInName,
                        factory.manufacturerName, factory.informationURL, factory.version,
                        clip.source_id, clip.modification_id}) {
        const std::string_view value(field ? field : "");
        if (!append(value.data(), value.size() + 1)) return false;
    }
    header = output.size();
    bytes = &output;
    failed = false;
    ARABool stored{};
    try {
        stored = api.storeObjectsToArchive(doc, reinterpret_cast<ARAArchiveWriterHostRef>(this), nullptr);
    } catch (...) {
        bytes = nullptr;
        throw;
    }
    bytes = nullptr;
    if (failed || stored == kARAFalse) return false;
    size = uint32_t(output.size() - header);
    std::memcpy(output.data() + sizeof(magic), &size, sizeof(size));
    return true;
}
}
