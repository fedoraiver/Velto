#pragma once
#include "ara.h"
#include "ARAVST3.h"
#include "public.sdk/source/vst/hosting/module.h"
#include "pluginterfaces/vst/ivstcomponent.h"
#include <atomic>
#include <memory>
#include <string>
#include <vector>

namespace velto_ara {
using Bytes = std::vector<uint8_t>;
using VST3::Hosting::ClassInfo;
using VST3::Hosting::PluginFactory;

bool validClip(const AraClip& clip);
const ClassInfo* matchingMain(const PluginFactory::ClassInfos& classes, const ClassInfo& target);
int32_t validateFactory(const ARA::ARAFactory* factory, const std::string& name,
                        ARA::ARAAPIGeneration& generation);

// Shared by documents in one worker, including the detached state verifier.
// The owner releases this after the document and VST3 component, before the DLL.
struct Factory final {
    Steinberg::IPtr<ARA::IMainFactory> main;
    const ARA::ARAFactory* api{};
    bool active{};
    ~Factory();

    static int32_t find(const PluginFactory& factory, const ClassInfo& target, bool probe,
                        std::shared_ptr<Factory>& result);
    int32_t entry(Steinberg::FUnknown* component,
                  Steinberg::IPtr<ARA::IPlugInEntryPoint2>& result) const;
};

struct Audio final {
    explicit Audio(AraClip clip) : clip(clip) {}
    ~Audio();
    struct Reader;
    Reader* readers{};
    AraClip clip;
    std::atomic<bool> failed{}, enabled{};
    void attach(ARA::ARADocumentControllerHostInstance& host);
    ARA::ARAAudioSourceHostRef sourceRef();
};

// Both archive handles are valid only for their synchronous SDK calls.
struct Archive final {
    void attach(ARA::ARADocumentControllerHostInstance& host);
    bool decode(State input, const ARA::ARAFactory& factory, const AraClip& clip);
    bool restore(const ARA::ARADocumentControllerInterface& api, ARA::ARADocumentControllerRef doc,
                 const ARA::ARARestoreObjectsFilter* filter);
    bool store(const ARA::ARADocumentControllerInterface& api, ARA::ARADocumentControllerRef doc,
               const ARA::ARAFactory& factory, const AraClip& clip, Bytes& output);

    const char* id{};
    const char* modificationId{};
    State payload{};
    Bytes* bytes{};
    size_t header{};
    bool reading{}, failed{};
};

class Document final {
public:
    Document(const ARA::ARAFactory& factory, AraClip clip);
    Document(const Document&) = delete;
    Document& operator=(const Document&) = delete;
    ~Document();

    int32_t open(ARA::IPlugInEntryPoint2& entry, bool offline, State archive);
    int32_t save(Bytes& output);
    void select();
    void poll();
    bool failed() const { return audio.failed.load(); }
    const AraClip& clip() const { return audio.clip; }

private:
    int32_t build(ARA::ARAPlaybackTransformationFlags flags, bool restoring);
    bool bind(ARA::IPlugInEntryPoint2& entry, bool offline);
    const ARA::ARAFactory& factory;
    const std::string sourceId, modificationId, name;
    Audio audio;
    Archive archive;
    ARA::ARADocumentControllerHostInstance host{};
    const ARA::ARADocumentControllerInterface* api{};
    ARA::ARADocumentControllerRef doc{};
    ARA::ARAMusicalContextRef context{};
    ARA::ARARegionSequenceRef sequence{};
    ARA::ARAAudioSourceRef source{};
    ARA::ARAAudioModificationRef modification{};
    ARA::ARAPlaybackRegionRef region{};
    const ARA::ARAPlugInExtensionInstance* roles{};
    bool editing{}, playing{}, preview{};
};
}
