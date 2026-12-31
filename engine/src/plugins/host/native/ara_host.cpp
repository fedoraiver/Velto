#include "ara_host.h"
#include "pluginterfaces/vst/ivstaudioprocessor.h"
#include <algorithm>
#include <cstring>

DEF_CLASS_IID(ARA::IMainFactory)
DEF_CLASS_IID(ARA::IPlugInEntryPoint)
DEF_CLASS_IID(ARA::IPlugInEntryPoint2)

namespace velto_ara {
using namespace ARA;
using Steinberg::FUnknownPtr;

const ClassInfo* matchingMain(const PluginFactory::ClassInfos& classes, const ClassInfo& target) {
    if (target.category() != kVstAudioEffectClass || target.name().empty()) return nullptr;
    size_t processors = 0, matches = 0, names = 0;
    for (const auto& info : classes) {
        if (info.ID() == target.ID()) {
            if (info.category() != target.category() || info.name() != target.name()) return nullptr;
            ++matches;
        }
        if (info.category() != kVstAudioEffectClass) continue;
        ++processors;
        if (info.name() == target.name()) ++names;
    }
    if (matches != 1 || names != 1) return nullptr;
    // A single processor has a unique partner. Shells must pair by name.
    const ClassInfo* main = nullptr;
    for (const auto& info : classes) {
        if (info.category() != kARAMainFactoryClass) continue;
        if (processors > 1 && info.name() != target.name()) continue;
        if (main) return nullptr;
        main = &info;
    }
    if (main && std::count_if(classes.begin(), classes.end(), [&](const auto& info) {
            return info.ID() == main->ID();
        }) != 1) return nullptr;
    return main;
}

static bool persistentId(const char* id) {
    if (!id || !*id) return false;
    for (; *id; ++id)
        if (static_cast<unsigned char>(*id) > 127) return false;
    return true;
}

int32_t validateFactory(const ARAFactory* f, const std::string& name, ARAAPIGeneration& generation) {
    if (!f || f->structSize < kARAFactoryMinSize || !persistentId(f->factoryID) ||
        !persistentId(f->documentArchiveID) || !f->plugInName || name != f->plugInName ||
        !f->initializeARAWithConfiguration || !f->uninitializeARA || !f->createDocumentControllerWithDocument)
        return FactoryMismatch;
    if ((f->compatibleDocumentArchiveIDsCount && !f->compatibleDocumentArchiveIDs) ||
        (f->analyzeableContentTypesCount && !f->analyzeableContentTypes) ||
        f->compatibleDocumentArchiveIDsCount > 4096 || f->analyzeableContentTypesCount > 4096)
        return Unsupported;
    for (ARASize i = 0; i < f->compatibleDocumentArchiveIDsCount; ++i)
        if (!persistentId(f->compatibleDocumentArchiveIDs[i])) return Unsupported;
    for (auto version : {kARAAPIGeneration_2_3_Final, kARAAPIGeneration_2_0_Final}) {
        if (f->lowestSupportedApiGeneration <= version && version <= f->highestSupportedApiGeneration) {
            generation = version;
            return 0;
        }
    }
    return Unsupported;
}

static bool sameFactory(const ARAFactory& expected, const ARAFactory* actual) {
    if (&expected == actual) return true;
    // A companion wrapper may expose a second copy of the same static descriptor.
    ARAAPIGeneration generation{};
    return validateFactory(actual, expected.plugInName, generation) == 0 &&
        !std::strcmp(expected.factoryID, actual->factoryID) &&
        !std::strcmp(expected.documentArchiveID, actual->documentArchiveID) &&
        expected.lowestSupportedApiGeneration == actual->lowestSupportedApiGeneration &&
        expected.highestSupportedApiGeneration == actual->highestSupportedApiGeneration &&
        expected.supportedPlaybackTransformationFlags == actual->supportedPlaybackTransformationFlags;
}

Factory::~Factory() {
    try { if (active) api->uninitializeARA(); } catch (...) {}
}

int32_t Factory::find(const PluginFactory& factory, const ClassInfo& target, bool probe,
                      std::shared_ptr<Factory>& result) {
    const auto classes = factory.classInfos();
    const auto* partner = matchingMain(classes, target);
    if (!partner) return FactoryMismatch;
    auto candidate = std::make_shared<Factory>();
    candidate->main = factory.createInstance<IMainFactory>(partner->ID());
    if (!candidate->main) return FactoryMismatch;
    candidate->api = candidate->main->getFactory();
    ARAAPIGeneration generation{};
    if (auto error = validateFactory(candidate->api, target.name(), generation)) return error;
    if (!probe) {
        // All devices in a worker share one model thread. Never keep a DLL
        // alive just because an earlier document used its factory.
        static thread_local std::vector<std::weak_ptr<Factory>> running;
        running.erase(std::remove_if(running.begin(), running.end(),
            [](const auto& weak) { return weak.expired(); }), running.end());
        for (const auto& weak : running) {
            auto existing = weak.lock();
            if (existing && existing->api->initializeARAWithConfiguration ==
                                candidate->api->initializeARAWithConfiguration &&
                sameFactory(*existing->api, candidate->api)) {
                result = std::move(existing);
                return 0;
            }
        }
        static ARAAssertFunction assertion{};
        const ARAInterfaceConfiguration config{kARAInterfaceConfigurationMinSize, generation, &assertion};
        candidate->api->initializeARAWithConfiguration(&config);
        candidate->active = true;
        running.push_back(candidate);
    }
    result = std::move(candidate);
    return 0;
}

int32_t Factory::entry(Steinberg::FUnknown* component,
                       Steinberg::IPtr<IPlugInEntryPoint2>& result) const {
    result.reset();
    FUnknownPtr<IPlugInEntryPoint> entry(component);
    if (!entry || !sameFactory(*api, entry->getFactory())) return FactoryMismatch;
    result = FUnknownPtr<IPlugInEntryPoint2>(component);
    return result ? 0 : Unsupported;
}

// Velto IDs are UTF-8. ARA persistent IDs must be US-ASCII.
static std::string encodeId(const char* id) {
    static constexpr char hex[] = "0123456789abcdef";
    std::string value;
    for (; *id; ++id) {
        const auto byte = static_cast<unsigned char>(*id);
        value += hex[byte >> 4];
        value += hex[byte & 15];
    }
    return value;
}

Document::Document(const ARAFactory& factory, AraClip clip)
    : factory(factory), sourceId(clip.source_id), modificationId(clip.modification_id),
      name(clip.name ? clip.name : ""), audio(clip) {
    audio.clip.source_id = sourceId.c_str();
    audio.clip.modification_id = modificationId.c_str();
    audio.clip.name = name.empty() ? nullptr : name.c_str();
    host.structSize = kARADocumentControllerHostInstanceMinSize;
    audio.attach(host);
    archive.attach(host);
}

static bool supportsGraph(const ARADocumentControllerInterface& api) {
    return api.structSize >= ARA_IMPLEMENTED_STRUCT_SIZE(ARADocumentControllerInterface, storeObjectsToArchive) &&
        api.getFactory && api.beginEditing && api.endEditing && api.notifyModelUpdates &&
        api.createMusicalContext && api.destroyMusicalContext &&
        api.createRegionSequence && api.destroyRegionSequence &&
        api.createAudioSource && api.enableAudioSourceSamplesAccess && api.destroyAudioSource &&
        api.createAudioModification && api.destroyAudioModification &&
        api.createPlaybackRegion && api.destroyPlaybackRegion &&
        api.restoreObjectsFromArchive && api.storeObjectsToArchive;
}

int32_t Document::open(IPlugInEntryPoint2& entry, bool offline, State input) {
    if (doc) return BindingFailed;
    if (!input.data && input.size) return ArchiveFailed;
    if (input.data && !archive.decode(input, factory, clip())) return ArchiveFailed;
    const auto flags = clip().playback_duration == clip().frame_count / clip().source_rate
        ? kARAPlaybackTransformationNoChanges : kARAPlaybackTransformationTimestretch;
    if ((factory.supportedPlaybackTransformationFlags & flags) != flags) return Unsupported;
    const ARADocumentProperties properties{kARADocumentPropertiesMinSize, nullptr};
    const auto* instance = factory.createDocumentControllerWithDocument(&host, &properties);
    if (!instance || instance->structSize < kARADocumentControllerInstanceMinSize ||
        !instance->documentControllerRef || !instance->documentControllerInterface) return DocumentFailed;
    api = instance->documentControllerInterface;
    if (api->structSize < ARA_IMPLEMENTED_STRUCT_SIZE(ARADocumentControllerInterface, destroyDocumentController) ||
        !api->destroyDocumentController) return DocumentFailed;
    doc = instance->documentControllerRef;
    if (!supportsGraph(*api)) return Unsupported;
    if (!sameFactory(factory, api->getFactory(doc))) return FactoryMismatch;
    if (api->structSize >= ARA_IMPLEMENTED_STRUCT_SIZE(ARADocumentControllerInterface, isLicensedForCapabilities) &&
        api->isLicensedForCapabilities &&
        !api->isLicensedForCapabilities(doc, kARAFalse, 0, nullptr, flags)) return Unsupported;
    if (auto error = build(flags, input.data != nullptr)) return error;
    if (!bind(entry, offline)) return BindingFailed;
    poll();
    return failed() ? SourceFailed : 0;
}

int32_t Document::build(ARAPlaybackTransformationFlags flags, bool restoring) {
    const auto& c = clip();
    const auto sourceKey = encodeId(c.source_id);
    const auto modificationKey = encodeId(c.modification_id);
    api->beginEditing(doc);
    editing = true;
    ARAMusicalContextProperties music{};
    music.structSize = ARA_IMPLEMENTED_STRUCT_SIZE(ARAMusicalContextProperties, color);
    context = api->createMusicalContext(doc, reinterpret_cast<ARAMusicalContextHostRef>(&context), &music);
    if (!context) return DocumentFailed;
    ARARegionSequenceProperties track{};
    track.structSize = ARA_IMPLEMENTED_STRUCT_SIZE(ARARegionSequenceProperties, color);
    track.musicalContextRef = context;
    sequence = api->createRegionSequence(doc, reinterpret_cast<ARARegionSequenceHostRef>(&sequence), &track);
    if (!sequence) return DocumentFailed;

    ARAAudioSourceProperties samples{};
    samples.structSize = ARA_IMPLEMENTED_STRUCT_SIZE(ARAAudioSourceProperties, channelArrangement);
    samples.persistentID = sourceKey.c_str();
    samples.sampleCount = c.source_frames;
    samples.sampleRate = c.source_rate;
    samples.channelCount = ARAChannelCount(c.channels);
    source = api->createAudioSource(doc, audio.sourceRef(), &samples);
    if (!source) return DocumentFailed;
    const ARAAudioModificationProperties edit{kARAAudioModificationPropertiesMinSize, nullptr,
                                               modificationKey.c_str()};
    modification = api->createAudioModification(doc, source,
        reinterpret_cast<ARAAudioModificationHostRef>(&modification), &edit);
    if (!modification) return DocumentFailed;

    ARAPlaybackRegionProperties placement{};
    placement.structSize = ARA_IMPLEMENTED_STRUCT_SIZE(ARAPlaybackRegionProperties, color);
    placement.transformationFlags = flags;
    placement.startInModificationTime = c.start_frame / c.source_rate;
    placement.durationInModificationTime = c.frame_count / c.source_rate;
    placement.startInPlaybackTime = c.playback_start;
    placement.durationInPlaybackTime = c.playback_duration;
    placement.regionSequenceRef = sequence;
    placement.name = c.name;
    region = api->createPlaybackRegion(doc, modification,
        reinterpret_cast<ARAPlaybackRegionHostRef>(&region), &placement);
    if (!region) return DocumentFailed;

    // Inject persistent source and modification data into the complete graph
    // in this same edit cycle, before any fresh analysis can start.
    if (restoring) {
        // A duplicate or the right half of a split can share its parent's
        // archive until first saved. Each clip still owns the entire document.
        const auto previousKey = encodeId(archive.modificationId);
        const ARAPersistentID sameSource = sourceKey.c_str();
        const ARAPersistentID previous = previousKey.c_str(), current = modificationKey.c_str();
        const ARARestoreObjectsFilter remap{kARARestoreObjectsFilterMinSize, kARATrue,
            1, &sameSource, nullptr, 1, &previous, &current};
        if (!archive.restore(*api, doc, previousKey == modificationKey ? nullptr : &remap))
            return ArchiveFailed;
    }
    audio.enabled = true;
    api->enableAudioSourceSamplesAccess(doc, source, kARATrue);
    editing = false;
    api->endEditing(doc);
    return failed() ? SourceFailed : 0;
}

bool Document::bind(IPlugInEntryPoint2& entry, bool offline) {
    constexpr ARAPlugInInstanceRoleFlags known =
        kARAPlaybackRendererRole | kARAEditorRendererRole | kARAEditorViewRole;
    roles = entry.bindToDocumentControllerWithRoles(doc, known, offline ? kARAPlaybackRendererRole : known);
    if (!roles || roles->structSize < ARA_IMPLEMENTED_STRUCT_SIZE(ARAPlugInExtensionInstance, editorViewInterface))
        return false;
    const auto* playback = roles->playbackRendererInterface;
    const auto* editor = roles->editorRendererInterface;
    const auto* view = roles->editorViewInterface;
    if (!roles->playbackRendererRef || !playback || playback->structSize < kARAPlaybackRendererInterfaceMinSize ||
        !playback->addPlaybackRegion || !playback->removePlaybackRegion) return false;
    if (offline) {
        if (editor || view || roles->editorRendererRef || roles->editorViewRef) return false;
    } else if (!roles->editorRendererRef || !editor || editor->structSize < kARAEditorRendererInterfaceMinSize ||
               !editor->addRegionSequence || !editor->removeRegionSequence ||
               !roles->editorViewRef || !view || view->structSize < kARAEditorViewInterfaceMinSize ||
               !view->notifySelection) return false;
    playback->addPlaybackRegion(roles->playbackRendererRef, region);
    playing = true;
    if (editor) {
        editor->addRegionSequence(roles->editorRendererRef, sequence);
        preview = true;
    }
    return true;
}

void Document::select() {
    if (!preview) return;
    const ARAViewSelection selection{kARAViewSelectionMinSize, 1, &region, 1, &sequence, nullptr};
    roles->editorViewInterface->notifySelection(roles->editorViewRef, &selection);
}

void Document::poll() {
    api->notifyModelUpdates(doc);
}

int32_t Document::save(Bytes& output) {
    poll();
    if (failed()) return SourceFailed;
    if (!archive.store(*api, doc, factory, clip(), output)) return ArchiveFailed;
    return failed() ? SourceFailed : 0;
}

Document::~Document() {
    if (!doc) return;
    // The owner has closed the view and deactivated the processor. Keep the
    // extension and all host callbacks alive through each partial unwind.
    auto attempt = [](auto fn) { try { fn(); } catch (...) {} };
    if (preview) attempt([&] {
        roles->editorRendererInterface->removeRegionSequence(roles->editorRendererRef, sequence);
    });
    if (playing) attempt([&] {
        roles->playbackRendererInterface->removePlaybackRegion(roles->playbackRendererRef, region);
    });
    if (audio.enabled) {
        // Synchronous barrier for every background read, including offline reads.
        attempt([&] { api->enableAudioSourceSamplesAccess(doc, source, kARAFalse); });
        audio.enabled = false;
    }
    if (!editing && context) attempt([&] { api->beginEditing(doc); editing = true; });
    if (editing) {
        if (region) attempt([&] { api->destroyPlaybackRegion(doc, region); });
        if (modification) attempt([&] { api->destroyAudioModification(doc, modification); });
        if (source) attempt([&] { api->destroyAudioSource(doc, source); });
        if (sequence) attempt([&] { api->destroyRegionSequence(doc, sequence); });
        if (context) attempt([&] { api->destroyMusicalContext(doc, context); });
        attempt([&] { api->endEditing(doc); });
    }
    attempt([&] { api->destroyDocumentController(doc); });
}
}
