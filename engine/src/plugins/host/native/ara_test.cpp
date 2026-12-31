// Exercise the host against in-memory SDK interfaces. No module loader, view,
// audio files, device, processing callback or worker is linked into the test.
#include "ara_host.h"
#include "pluginterfaces/base/funknownimpl.h"
#include "pluginterfaces/vst/ivstaudioprocessor.h"
#include <algorithm>
#include <array>
#include <cstring>
#include <limits>
#undef NDEBUG
#include <cassert>

namespace {
using namespace ARA;
using namespace Steinberg;
using namespace velto_ara;

struct Source {
    int calls{}, failAt{};
    static int32_t read(void* ptr, int64_t first, uint32_t frames, float* dst) {
        auto& self = *static_cast<Source*>(ptr);
        assert(first >= 0 && frames && frames <= readLimit && first + frames <= 48000);
        if (++self.calls == self.failAt) return -1;
        // Index markers let the test distinguish planes and clipping.
        for (uint32_t i = 0; i < frames; ++i) {
            dst[2 * i] = float(first + i + 1);
            dst[2 * i + 1] = -dst[2 * i];
        }
        return 0;
    }
    AraClip clip() {
        return {"source", "take", "Clip", 48000., 48000, 12000, 24000,
                3., .5, 2, 0, this, read};
    }
};

void sourceRanges() {
    Source source;
    auto clip = source.clip();
    assert(validClip(clip));
    clip.start_frame = INT64_MAX;
    assert(!validClip(clip));
    clip = source.clip();
    clip.playback_duration = std::numeric_limits<double>::infinity();
    assert(!validClip(clip));
    Audio audio(source.clip());
    ARADocumentControllerHostInstance host{};
    audio.attach(host);
    auto* api = host.audioAccessControllerInterface;
    const auto ref = host.audioAccessControllerHostRef;
    audio.enabled = true;
    const auto narrow = api->createAudioReaderForSource(ref, audio.sourceRef(), kARAFalse);
    const auto wide = api->createAudioReaderForSource(ref, audio.sourceRef(), kARATrue);
    assert(narrow && wide && narrow != wide);
    float left[4]{}, right[4]{};
    void* channels[]{left, right};
    assert(api->readAudioSamples(ref, narrow, -2, 4, channels));
    assert(left[0] == 0 && right[1] == 0 && left[2] == 1 && right[3] == -2);
    double l[4]{}, r[4]{};
    void* doubles[]{l, r};
    assert(api->readAudioSamples(ref, wide, 47998, 4, doubles));
    assert(l[0] == 47999 && r[1] == -48000 && l[2] == 0 && r[3] == 0);
    assert(api->readAudioSamples(ref, narrow, INT64_MIN, 4, channels));
    assert(api->readAudioSamples(ref, wide, INT64_MAX, 4, doubles));
    assert(!left[2] && !r[1] && source.calls == 2);
    source.failAt = 4;
    std::array<float, readLimit + 1> a{}, b{};
    void* large[]{a.data(), b.data()};
    assert(!api->readAudioSamples(ref, narrow, 0, a.size(), large));
    assert(audio.failed && source.calls == 4);
    for (size_t i = 0; i < a.size(); ++i) assert(!a[i] && !b[i]);
    api->destroyAudioReader(ref, narrow);
    api->destroyAudioReader(ref, wide);
    assert(!audio.readers);
}

struct Model {
    int starts{}, stops{}, created{}, destroyed{}, objects{}, binds{}, polls{}, selections{}, restores{};
    bool editing{}, enabled{}, playing{}, preview{}, badRead{}, badWrite{}, failModification{};
    bool licensed{true}, throwOnRestore{}, stretched{};
    bool split{}, expectRemap{};
    ARAFactory factory{};
    ARADocumentControllerHostInstance host{};
    ARADocumentControllerInterface api{};
    ARADocumentControllerInstance controller{};
    ARAPlaybackRendererInterface playback{};
    ARAEditorRendererInterface editor{};
    ARAEditorViewInterface view{};
    ARAPlugInExtensionInstance roles{};
    ARAAudioSourceHostRef audio{};
    ARAAudioReaderHostRef reader{};
    ARAPlaybackRegionRef region{};
    ARARegionSequenceRef sequence{};

    Model();
    template<class Ref> Ref ref() { return reinterpret_cast<Ref>(this); }
    void checkClosed() const {
        assert(!editing && !enabled && !playing && !preview && !reader && !objects);
        assert(created == destroyed);
    }
};
Model* model;

Model::Model() {
    model = this;
    factory.structSize = kARAFactoryMinSize;
    factory.factoryID = "test.factory.v1";
    factory.plugInName = "Test";
    factory.documentArchiveID = "test.archive.v1";
    factory.lowestSupportedApiGeneration = kARAAPIGeneration_2_0_Final;
    factory.highestSupportedApiGeneration = kARAAPIGeneration_2_3_Final;
    factory.initializeARAWithConfiguration = [](const ARAInterfaceConfiguration* config) {
        assert(config->desiredApiGeneration == kARAAPIGeneration_2_3_Final && config->assertFunctionAddress);
        ++model->starts;
    };
    factory.uninitializeARA = [] { ++model->stops; };
    factory.createDocumentControllerWithDocument = [](const ARADocumentControllerHostInstance* host,
        const ARADocumentProperties*) -> const ARADocumentControllerInstance* {
        model->checkClosed();
        model->host = *host;
        ++model->created;
        return &model->controller;
    };
    controller = {kARADocumentControllerInstanceMinSize, ref<ARADocumentControllerRef>(), &api};
    api.structSize = ARA_IMPLEMENTED_STRUCT_SIZE(ARADocumentControllerInterface, isLicensedForCapabilities);
    api.getFactory = [](ARADocumentControllerRef) -> const ARAFactory* { return &model->factory; };
    api.destroyDocumentController = [](ARADocumentControllerRef) {
        ++model->destroyed;
        model->checkClosed();
    };
    api.isLicensedForCapabilities = [](ARADocumentControllerRef, ARABool modal, ARASize count,
        const ARAContentType*, ARAPlaybackTransformationFlags flags) {
        assert(!modal && !count);
        assert(flags == (model->stretched ? kARAPlaybackTransformationTimestretch : 0));
        return model->licensed ? kARATrue : kARAFalse;
    };
    api.beginEditing = [](ARADocumentControllerRef) {
        assert(!model->editing);
        model->editing = true;
    };
    api.endEditing = [](ARADocumentControllerRef) {
        assert(model->editing);
        model->editing = false;
    };
    api.notifyModelUpdates = [](ARADocumentControllerRef) {
        assert(!model->editing);
        ++model->polls;
    };
    api.createMusicalContext = [](ARADocumentControllerRef, ARAMusicalContextHostRef hostRef,
                                   const ARAMusicalContextProperties*) {
        assert(model->editing && hostRef && ++model->objects == 1);
        return model->ref<ARAMusicalContextRef>();
    };
    api.createRegionSequence = [](ARADocumentControllerRef, ARARegionSequenceHostRef hostRef,
                                   const ARARegionSequenceProperties* props) {
        assert(model->editing && hostRef && ++model->objects == 2);
        assert(props->musicalContextRef == model->ref<ARAMusicalContextRef>());
        return model->sequence = model->ref<ARARegionSequenceRef>();
    };
    api.createAudioSource = [](ARADocumentControllerRef, ARAAudioSourceHostRef hostRef,
                                const ARAAudioSourceProperties* props) {
        assert(model->editing && hostRef && ++model->objects == 3);
        assert(props->sampleRate == 48000 && props->sampleCount == 48000 && props->channelCount == 2);
        assert(!std::strcmp(props->persistentID, "736f75726365"));
        model->audio = hostRef;
        return model->ref<ARAAudioSourceRef>();
    };
    api.createAudioModification = [](ARADocumentControllerRef, ARAAudioSourceRef source,
        ARAAudioModificationHostRef hostRef, const ARAAudioModificationProperties* props) -> ARAAudioModificationRef {
        assert(model->editing && hostRef && source == model->ref<ARAAudioSourceRef>());
        assert(!std::strcmp(props->persistentID, model->split ? "7269676874" : "74616b65"));
        if (model->failModification) return nullptr;
        assert(++model->objects == 4);
        return model->ref<ARAAudioModificationRef>();
    };
    api.createPlaybackRegion = [](ARADocumentControllerRef, ARAAudioModificationRef modification,
        ARAPlaybackRegionHostRef hostRef, const ARAPlaybackRegionProperties* props) {
        assert(model->editing && hostRef && modification == model->ref<ARAAudioModificationRef>());
        assert(++model->objects == 5 && props->regionSequenceRef == model->sequence);
        assert(props->startInModificationTime == (model->split ? .5 : .25));
        assert(props->durationInModificationTime == (model->split ? .25 : .5));
        assert(props->startInPlaybackTime == (model->split ? 3.25 : 3.));
        assert(props->durationInPlaybackTime == (model->split ? .25 : model->stretched ? .75 : .5));
        assert(props->transformationFlags == (model->stretched ? kARAPlaybackTransformationTimestretch : 0));
        assert(!std::strcmp(props->name, "Clip"));
        return model->region = model->ref<ARAPlaybackRegionRef>();
    };
    api.enableAudioSourceSamplesAccess = [](ARADocumentControllerRef, ARAAudioSourceRef, ARABool enable) {
        auto& h = model->host;
        auto* callbacks = h.audioAccessControllerInterface;
        auto owner = h.audioAccessControllerHostRef;
        assert(model->enabled != bool(enable));
        model->enabled = bool(enable);
        if (enable) {
            model->reader = callbacks->createAudioReaderForSource(owner, model->audio, kARATrue);
            assert(model->reader);
        } else {
            assert(!model->playing && !model->preview);
            callbacks->destroyAudioReader(owner, model->reader);
            model->reader = nullptr;
        }
    };
    api.destroyPlaybackRegion = [](ARADocumentControllerRef, ARAPlaybackRegionRef) {
        assert(model->editing && !model->enabled && model->objects-- == 5);
    };
    api.destroyAudioModification = [](ARADocumentControllerRef, ARAAudioModificationRef) {
        assert(model->editing && model->objects-- == 4);
    };
    api.destroyAudioSource = [](ARADocumentControllerRef, ARAAudioSourceRef) {
        assert(model->editing && model->objects-- == 3);
    };
    api.destroyRegionSequence = [](ARADocumentControllerRef, ARARegionSequenceRef) {
        assert(model->editing && model->objects-- == 2);
    };
    api.destroyMusicalContext = [](ARADocumentControllerRef, ARAMusicalContextRef) {
        assert(model->editing && model->objects-- == 1);
    };
    api.storeObjectsToArchive = [](ARADocumentControllerRef, ARAArchiveWriterHostRef writer,
                                    const ARAStoreObjectsFilter* filter) {
        assert(!model->editing && !filter && model->objects == 5 && model->polls);
        auto& h = model->host;
        const auto write = h.archivingControllerInterface->writeBytesToArchive;
        const auto owner = h.archivingControllerHostRef;
        const ARAByte data[]{3, 4};
        if (model->badWrite) {
            assert(!write(owner, writer, SIZE_MAX, 2, data));
        } else {
            assert(write(owner, writer, 2, 2, data));
            assert(write(owner, writer, 0, 1, data + 1));
        }
        return kARATrue; // A failed host write must override vendor success.
    };
    api.restoreObjectsFromArchive = [](ARADocumentControllerRef, ARAArchiveReaderHostRef reader,
                                        const ARARestoreObjectsFilter* filter) {
        assert(model->editing && model->objects == 5 && !model->enabled);
        assert(bool(filter) == model->expectRemap);
        if (filter) {
            assert(filter->structSize == kARARestoreObjectsFilterMinSize && filter->documentData);
            assert(filter->audioSourceIDsCount == 1 && !filter->audioSourceCurrentIDs);
            assert(!std::strcmp(*filter->audioSourceArchiveIDs, "736f75726365"));
            assert(filter->audioModificationIDsCount == 1);
            assert(!std::strcmp(*filter->audioModificationArchiveIDs, "74616b65"));
            assert(!std::strcmp(*filter->audioModificationCurrentIDs, "7269676874"));
        }
        if (model->throwOnRestore) throw 1;
        auto& h = model->host;
        const auto* callbacks = h.archivingControllerInterface;
        const auto owner = h.archivingControllerHostRef;
        assert(!std::strcmp(callbacks->getDocumentArchiveID(owner, reader), "test.archive.v1"));
        assert(callbacks->getArchiveSize(owner, reader) == 4);
        ARAByte restored[4]{};
        assert(callbacks->readBytesFromArchive(owner, reader, 0, 4, restored));
        assert(restored[0] == 4 && !restored[1] && restored[2] == 3 && restored[3] == 4);
        if (model->badRead) assert(!callbacks->readBytesFromArchive(owner, reader, 3, 2, restored));
        ++model->restores;
        return kARATrue;
    };
    playback.structSize = kARAPlaybackRendererInterfaceMinSize;
    playback.addPlaybackRegion = [](ARAPlaybackRendererRef, ARAPlaybackRegionRef region) {
        assert(!model->playing && region == model->region);
        model->playing = true;
    };
    playback.removePlaybackRegion = [](ARAPlaybackRendererRef, ARAPlaybackRegionRef region) {
        assert(model->playing && region == model->region);
        model->playing = false;
    };
    editor.structSize = kARAEditorRendererInterfaceMinSize;
    editor.addRegionSequence = [](ARAEditorRendererRef, ARARegionSequenceRef sequence) {
        assert(!model->preview && sequence == model->sequence);
        model->preview = true;
    };
    editor.removeRegionSequence = [](ARAEditorRendererRef, ARARegionSequenceRef sequence) {
        assert(model->preview && sequence == model->sequence);
        model->preview = false;
    };
    view.structSize = kARAEditorViewInterfaceMinSize;
    view.notifySelection = [](ARAEditorViewRef, const ARAViewSelection* selection) {
        assert(model->playing && model->preview && !selection->timeRange);
        assert(selection->playbackRegionRefsCount == 1 && *selection->playbackRegionRefs == model->region);
        assert(selection->regionSequenceRefsCount == 1 && *selection->regionSequenceRefs == model->sequence);
        ++model->selections;
    };
    roles.structSize = ARA_IMPLEMENTED_STRUCT_SIZE(ARAPlugInExtensionInstance, editorViewInterface);
    roles.playbackRendererRef = ref<ARAPlaybackRendererRef>();
    roles.playbackRendererInterface = &playback;
}

struct Companion final : U::Implements<U::Directly<IPlugInEntryPoint, IPlugInEntryPoint2>> {
    ARAFactory descriptor = model->factory;
    bool bound{};
    const ARAFactory* PLUGIN_API getFactory() override { return &descriptor; }
    const ARAPlugInExtensionInstance* PLUGIN_API bindToDocumentController(ARADocumentControllerRef) override {
        assert(false);
        return nullptr;
    }
    const ARAPlugInExtensionInstance* PLUGIN_API bindToDocumentControllerWithRoles(
        ARADocumentControllerRef doc, ARAPlugInInstanceRoleFlags known, ARAPlugInInstanceRoleFlags assigned) override {
        assert(!bound && doc == model->controller.documentControllerRef);
        assert(known == (kARAPlaybackRendererRole | kARAEditorRendererRole | kARAEditorViewRole));
        assert(assigned == known || assigned == kARAPlaybackRendererRole);
        assert(!model->editing && model->enabled && model->objects == 5);
        bound = true;
        ++model->binds;
        auto& roles = model->roles;
        roles.editorRendererRef = assigned == known ? model->ref<ARAEditorRendererRef>() : nullptr;
        roles.editorRendererInterface = assigned == known ? &model->editor : nullptr;
        roles.editorViewRef = assigned == known ? model->ref<ARAEditorViewRef>() : nullptr;
        roles.editorViewInterface = assigned == known ? &model->view : nullptr;
        return &roles;
    }
};

struct ModuleStub final : U::Implements<U::Directly<IPluginFactory, IMainFactory>> {
    const ARAFactory* PLUGIN_API getFactory() override { return &model->factory; }
    tresult PLUGIN_API getFactoryInfo(PFactoryInfo* info) override {
        *info = PFactoryInfo("Test", "", "", 0);
        return kResultOk;
    }
    int32 PLUGIN_API countClasses() override { return 2; }
    tresult PLUGIN_API getClassInfo(int32 index, PClassInfo* info) override {
        const VST3::UID id(1, 2, 3, index + 1);
        *info = PClassInfo(id.data(), 1, index ? kARAMainFactoryClass : kVstAudioEffectClass,
                           index ? "Main" : "Test");
        return kResultOk;
    }
    tresult PLUGIN_API createInstance(FIDString cid, FIDString iid, void** obj) override {
        const VST3::UID mainId(1, 2, 3, 2);
        assert(!std::memcmp(cid, mainId.data(), sizeof(TUID)));
        return queryInterface(iid, obj);
    }
};

void factories() {
    Model m;
    IPtr<IPluginFactory> stub = owned(new ModuleStub);
    PluginFactory factory(stub);
    auto classes = factory.classInfos();
    assert(matchingMain(classes, classes[0]) == &classes[1]);
    classes.emplace_back();
    classes[2].get().name = "Other";
    classes[2].get().category = kVstAudioEffectClass;
    assert(!matchingMain(classes, classes[0]));
    classes[1].get().name = "Test";
    assert(matchingMain(classes, classes[0]) == &classes[1]);
    auto stale = classes[0];
    stale.get().name = "Other";
    assert(!matchingMain(classes, stale));
    assert(!matchingMain(classes, classes[2]));
    classes.push_back(classes[1]);
    assert(!matchingMain(classes, classes[0]));

    ARAAPIGeneration version{};
    auto malformed = m.factory;
    malformed.structSize = kARAFactoryMinSize - 1;
    assert(validateFactory(&malformed, "Test", version) == FactoryMismatch);
    malformed = m.factory;
    malformed.highestSupportedApiGeneration = kARAAPIGeneration_2_0_Draft;
    assert(validateFactory(&malformed, "Test", version) == Unsupported);
    malformed.highestSupportedApiGeneration = kARAAPIGeneration_2_X_Draft;
    assert(!validateFactory(&malformed, "Test", version) && version == kARAAPIGeneration_2_0_Final);
    malformed.analyzeableContentTypesCount = 1;
    assert(validateFactory(&malformed, "Test", version) == Unsupported);

    std::shared_ptr<Factory> probe, first, second;
    assert(!Factory::find(factory, classes[0], true, probe) && !m.starts && !m.created);
    auto component = owned(new Companion);
    auto* unknown = static_cast<IPlugInEntryPoint*>(component.get());
    IPtr<IPlugInEntryPoint2> entry;
    assert(!probe->entry(unknown, entry) && entry && !m.binds);
    component->descriptor.factoryID = "test.unrelated";
    assert(probe->entry(unknown, entry) == FactoryMismatch && !entry);
    assert(!Factory::find(factory, classes[0], false, first));
    assert(!Factory::find(factory, classes[0], false, second));
    assert(first == second && m.starts == 1);
    first.reset();
    assert(!m.stops);
    second.reset();
    assert(m.stops == 1);
}

void lifecycle() {
    Model m;
    Source source;
    Bytes saved;
    {
        auto companion = owned(new Companion);
        Document document(m.factory, source.clip());
        assert(document.open(*companion, false, {}) == 0);
        assert(document.open(*companion, false, {}) == BindingFailed);
        assert(m.binds == 1 && m.playing && m.preview && !m.restores);
        document.select();
        document.select();
        assert(m.selections == 2 && m.binds == 1);
        assert(!document.save(saved) && saved.size() > 4);
        m.badWrite = true;
        Bytes unused;
        assert(document.save(unused) == ArchiveFailed);
    }
    m.checkClosed();
    const State input{saved.data(), uint32_t(saved.size())};
    const ARAPersistentID compatible[]{"test.archive.v1"};
    m.factory.documentArchiveID = "test.archive.v2";
    m.factory.compatibleDocumentArchiveIDsCount = 1;
    m.factory.compatibleDocumentArchiveIDs = compatible;
    {
        auto companion = owned(new Companion);
        Document restored(m.factory, source.clip());
        assert(!restored.open(*companion, false, input));
        restored.select();
        assert(m.selections == 3 && m.binds == 2 && m.restores == 1);
    }
    {
        auto companion = owned(new Companion);
        Document offline(m.factory, source.clip());
        assert(!offline.open(*companion, true, input));
        assert(m.playing && !m.preview && m.restores == 2);
    }
    auto attempt = [&](AraClip clip, State state) {
        auto companion = owned(new Companion);
        Document document(m.factory, clip);
        return document.open(*companion, false, state);
    };
    auto clip = source.clip();
    clip.source_id = "different";
    assert(attempt(clip, input) == ArchiveFailed);
    assert(attempt(source.clip(), {input.data, input.size - 1}) == ArchiveFailed);
    assert(m.created == 3);
    m.badRead = true;
    assert(attempt(source.clip(), input) == ArchiveFailed && m.binds == 3);
    m.throwOnRestore = true;
    try {
        attempt(source.clip(), input);
        assert(false);
    } catch (int error) { assert(error == 1); }
    m.checkClosed();
    m.factory.compatibleDocumentArchiveIDsCount = 0;
    assert(attempt(source.clip(), input) == ArchiveFailed && m.restores == 3);
    clip = source.clip();
    clip.playback_duration = .75;
    assert(attempt(clip, {}) == Unsupported);
    m.factory.supportedPlaybackTransformationFlags = kARAPlaybackTransformationTimestretch;
    m.stretched = true;
    m.licensed = false;
    assert(attempt(clip, {}) == Unsupported);
    m.licensed = true;
    assert(!attempt(clip, {}));
    m.stretched = false;
    m.failModification = true;
    assert(attempt(source.clip(), {}) == DocumentFailed);
    m.failModification = false;
    m.roles.structSize = kARAPlugInExtensionInstanceMinSize;
    assert(attempt(source.clip(), {}) == BindingFailed);
    m.api.structSize = kARADocumentControllerInterfaceMinSize;
    assert(attempt(source.clip(), {}) == Unsupported);
    m.checkClosed();
}

void splitArchive() {
    Model m;
    Source source;
    Bytes original, independent;
    {
        auto companion = owned(new Companion);
        Document parent(m.factory, source.clip());
        assert(!parent.open(*companion, false, {}));
        assert(!parent.save(original));
    }
    auto clip = source.clip();
    clip.modification_id = "right";
    clip.start_frame = 24000;
    clip.frame_count = 12000;
    clip.playback_start = 3.25;
    clip.playback_duration = .25;
    m.split = m.expectRemap = true;
    {
        auto companion = owned(new Companion);
        Document right(m.factory, clip);
        assert(!right.open(*companion, false, {original.data(), uint32_t(original.size())}));
        assert(!right.save(independent) && independent != original);
    }
    m.expectRemap = false;
    {
        auto companion = owned(new Companion);
        Document reopened(m.factory, clip);
        assert(!reopened.open(*companion, false, {independent.data(), uint32_t(independent.size())}));
    }
    m.split = false;
    {
        auto companion = owned(new Companion);
        Document unchanged(m.factory, source.clip());
        assert(!unchanged.open(*companion, false, {original.data(), uint32_t(original.size())}));
    }
    assert(m.restores == 3);
    m.checkClosed();
}
}

int main() {
    factories();
    sourceRanges();
    lifecycle();
    splitArchive();
}
