//! One operation type defines dispatch, CLI arguments, the GUI palette and MCP tools.
use crate::model::live::MidiInput;
pub use crate::model::parameters::ParameterValue;
use crate::model::{ExportFormat, default_export_bit_depth};
use schemars::{JsonSchema, generate::SchemaSettings};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Debug, Clone, Copy, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PluginHostAction {
    Start,
    SaveState,
    Restart,
    Stop,
}

#[derive(Debug, Clone, Copy, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum InputSource {
    Pointer,
    Keyboard,
    Client,
}

#[derive(Debug, Clone, Copy, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ActionInput {
    #[schemars(
        description = "Monotonic microseconds at input, on one clock per window. Never use delivery or worker completion time."
    )]
    pub time_us: u64,
    pub source: InputSource,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum ResourceInstance {
    Plugin(String),
    Curve(crate::model::curves::CurveInstance),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PluginEditorAction {
    Open,
    Close,
    Focus,
    EnableAutoSave,
    DisableAutoSave,
}

// Only omission means all tracks. A missing selection sent as null must not silence the mix.
fn sound_track_id<'de, D: serde::Deserializer<'de>>(input: D) -> Result<Option<String>, D::Error> {
    String::deserialize(input).map(Some)
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Command {
    #[schemars(
        description = "List all commands and their JSON input schemas. All clients share this catalog."
    )]
    Describe {},
    #[schemars(
        description = "Get the document, revision, cursor, status, build (engine id, commit and UTC built_at), midi_ports, media_generation, backup_error, settings, settings_version, settings_file, and settings_error. The document includes source text, diagnostics and the last valid project."
    )]
    Get {},
    #[schemars(
        description = "Get the latest UTF-8 source text, revision, and diagnostics. Use this revision for edits."
    )]
    Source {},
    #[schemars(
        description = "List project resources with stable IDs, versions, users, references, size_bytes, unused and protected. Media includes recording, recording_version, media_versions with declared bounds, and source frame ranges. Plugin presets include stream sizes and each instance's track, slot, position and bypass when placed. Optional exact filter, offset and limit (1 to 500, default 100). No raw data or paths."
    )]
    ListResources {
        filter: Option<Value>,
        offset: Option<usize>,
        limit: Option<usize>,
    },
    #[schemars(
        description = "Reuse id from list_resources and optionally a retained version in one undo step. Place a pattern with track and start (zero-based beats). Restore media or a curve source under its original ID. Optionally place media with track and start, or a curve with the full add_instance object in instance. For plugin state supply a fresh instance ID string. Never opens media or loads a plugin."
    )]
    ReuseResource {
        revision: u64,
        id: String,
        version: Option<String>,
        track: Option<String>,
        start: Option<f64>,
        instance: Option<ResourceInstance>,
    },
    #[schemars(
        description = "Set persistent protection for a resource ID. A change advances the project revision without editing source, changing user counts or moving undo and redo."
    )]
    ProtectResource {
        revision: u64,
        id: String,
        protected: bool,
    },
    #[schemars(
        description = "Preview Purge Unused Data without writing. Returns the latest preview_id, candidate IDs, resource users, reasons, dependencies, recovery references, reclaimable_bytes and affected_history. Set recursive for newly unused dependencies. Set include_history only to propose dropping affected undo/redo states. Both default to false."
    )]
    PreviewPurgeUnusedData {
        revision: u64,
        #[serde(default)]
        recursive: bool,
        #[serde(default)]
        include_history: bool,
    },
    #[schemars(
        description = "Irreversibly purge exactly the last preview for this project and revision. Supply preview_id and set confirm_history to true only after reviewing nonempty affected_history. Refuses stale inputs. Never deletes backups, external originals or shared blobs. Returns purged IDs, reclaimed_bytes, affected_history and revision."
    )]
    PurgeUnusedData {
        revision: u64,
        preview_id: String,
        #[serde(default)]
        confirm_history: bool,
    },
    #[schemars(
        description = "Get the playhead position, loop setting, selection, audio status, current revision, build and engine_pid."
    )]
    Status {},
    #[schemars(
        description = "Always return revision, cursor, status, build (engine id, commit and UTC built_at), midi_ports, media_generation, backup_error, settings, settings_version, settings_file, and settings_error. If since matches revision, document is null. Otherwise it contains the full document. Passing view adds automation."
    )]
    Sync {
        since: Option<u64>,
        view: Option<Value>,
        cursor: Option<u64>,
        catalog: Option<u64>,
    },
    #[schemars(description = "Validate Velto 1 source text without writing to disk.")]
    Validate { source: String },
    #[schemars(
        description = "Read-only Velto 1 assistance. initialize lists limits. For open, change or diagnostics supply a full source snapshot and a client version to receive the first parser diagnostic. completion and hover also require a zero-based UTF-8 byte offset. Stateless, no file access or undo."
    )]
    SourceLanguage {
        method: crate::model::source::Method,
        #[schemars(description = "Whole draft text, up to 4 MiB. Omit for initialize.")]
        source: Option<String>,
        #[schemars(
            description = "Client snapshot number echoed unchanged, independent of project revision."
        )]
        version: Option<u64>,
        #[schemars(
            description = "Byte offset at a UTF-8 boundary, including the BOM and original line endings."
        )]
        offset: Option<usize>,
    },
    #[schemars(
        description = "Replace the entire project with Velto 1 source text. Save only if the text is valid and the revision matches."
    )]
    Apply { revision: u64, source: String },
    #[schemars(
        description = "Replace an exact match in the source text. The 'from' string must be nonempty and occur exactly once."
    )]
    Replace {
        revision: u64,
        from: String,
        to: String,
    },
    #[schemars(
        description = "Set the initial tempo in quarter notes per minute (20 to 400 BPM). Keep later tempo points."
    )]
    SetTempo { revision: u64, tempo: f64 },
    #[schemars(
        description = "Replace the initial meter and/or edit tempo and meter points by stable ID in one undo step. Use one-based bar and beat_in_bar. Add requires bar and either tempo or meter. A linear curve arrives from the preceding tempo. Supply only changed fields on update and only action and id on delete. Beat and accent group lengths must each sum to the numerator."
    )]
    EditTimeMap {
        revision: u64,
        #[schemars(description = "Replace the header meter and its optional grouping at bar 1.")]
        initial_meter: Option<InitialMeter>,
        #[serde(default)]
        #[schemars(description = "Up to 16384 distinct point edits. Optional with initial_meter.")]
        changes: Vec<TimeChange>,
    },
    #[schemars(
        description = "Convert one position (zero-based beat, seconds, frame or one-based bar with optional beat_in_bar) to all units, quarter notes, active tempo and meter. Supply a media clip UID to convert to or from local_seconds, absolute source_seconds or source_frame through its warp map. Includes end boundaries. Read-only."
    )]
    ConvertTime(TimeQuery),
    #[schemars(
        description = "Replace a track's ordered MIDI processors before its instrument in one undo step. Use up to 16 unique IDs per track. Supply an empty array to clear the chain. Notes, recordings and physical MIDI output remain unchanged."
    )]
    SetMidiChain {
        revision: u64,
        track: String,
        #[schemars(length(max = 16))]
        processors: Vec<crate::model::midi_chain::Processor>,
    },
    #[schemars(
        description = "Replace piano key labels, RGB colors, comments and keyswitch flags in one undo step. Supply the track ID and optionally a placed instrument instance ID. Each MIDI number (0 to 127) can occur once. Pass an empty keys array to clear the scope. This leaves notes unchanged."
    )]
    SetKeyMap {
        revision: u64,
        track: String,
        instance: Option<String>,
        map: crate::model::key_map::KeyMap,
    },
    #[schemars(
        description = "Set mix parameters by track ID. Active group links apply gain and pan deltas and copy requested switches in one undo step. An out-of-range member rejects the edit. Enabling mute or solo clears the other on each affected track. Enabling both together is invalid. Gain is in dB and pan ranges from -1 to 1."
    )]
    SetTrack {
        revision: u64,
        track: String,
        mute: Option<bool>,
        solo: Option<bool>,
        gain: Option<f32>,
        pan: Option<f32>,
    },
    #[schemars(
        description = "Read a track, send, VCA, modulator, modulation connection, media clip, macro or bound plugin address from query entity parameters. Use macro:<id> without a beat for its normalized base value. Track, clip, VCA gain and hosted plugin automation accept a zero-based project beat. Standard hosted addresses without a beat report normalized startup values. Approved host adapter addresses read the current controller in mapped units without a beat. No audio or project changes."
    )]
    GetParameter { address: String, beat: Option<f64> },
    #[schemars(
        description = "Set a writable track, send, VCA, modulator, modulation connection, media clip, macro or plugin address from query entity parameters. Set macro:<id> to 0 through 1 without record_at to apply all targets in one undo step. Use a number, integer, Boolean, enum choice, string, ordered curve [{id,x,y}], permutation of existing item IDs clip envelope [{id,seconds,gain_db,curve}] or warp [{id,seconds,source_seconds}] per descriptor. Base track values follow active edit group links. Enabling mute or solo clears the other on each affected track. Automation points stay local. Only track gain (dB), pan (-1 to 1), VCA gain (dB) and clip gain (dB) accept record_at in project beats. Batch plugin writes for one bound instance separately. Use current generation addresses for mapped VST3 controls."
    )]
    SetParameter {
        revision: u64,
        address: String,
        value: ParameterValue,
        record_at: Option<f64>,
    },
    #[schemars(
        description = "Add, rename or delete a project macro, or bind, remap or unbind one target. Use increasing native endpoints and reverse for inverted control. Copy macro_binding_id into binding_id for a writable plug-in field. Mapping edits leave base values unchanged. Apply with set_parameter on macro:<id>. Preview or commit each macro operation separately."
    )]
    EditParameterMacro {
        revision: u64,
        change: crate::model::parameter_macros::MacroChange,
    },
    #[schemars(
        description = "Edit a bound offline parameter by stable ID. Copy version and binding_id from the parameter's edit descriptor. Insert or move a point with normalized x and y, remove a point, or move an item to a zero-based position. Preview during a gesture and commit once on release. Batch with set_parameter on the same instance for one undo step."
    )]
    EditPluginParameter {
        revision: u64,
        address: String,
        version: u32,
        binding_id: String,
        change: crate::model::parameters::ParameterChange,
    },
    #[schemars(
        description = "Add, update or delete a track gain, pan, VCA gain or media clip gain point. Add requires project beat and value. Update and delete require point_id. For clips, use a beat inside the placement including its end. The outgoing curve is linear (default) or hold."
    )]
    EditAutomation(AutomationEdit),
    #[schemars(
        description = "Edit shared curves in one undo step. Supply 1 to 128 ordered changes. Place normalized sources in project beats with native endpoints. Replace a local [start,end) interval including the final beat at source end. Use brush to combine input knots, set_chain to order or bypass stages, linked_copy to share, set_link to follow one input axis, bind_note for occurrence expression, detach to copy the input, bake to copy the result, or save_preset and apply_preset for project reuse."
    )]
    EditCurves {
        revision: u64,
        changes: Vec<crate::model::curves::CurveChange>,
    },
    #[schemars(
        description = "Read a native curve value and its domain at a project beat. Use track:ID:gain or pan, midi:ID:CHANNEL:cc:NUMBER, midi:ID:CHANNEL:pitch_bend or channel_pressure, plugin:INSTANCE:vst3_PARAMID, plugin:INSTANCE:vst2_INDEX (zero-based decimal), plugin:INSTANCE:clap_PARAMID, plugin:INSTANCE:auv2_PARAMID or plugin:INSTANCE:auv3_PARAMID (normalized, decimal IDs below 4294967295), or mock:ID:PARAMETER (%). For track:ID:velocity supply an occurrence note_id instead of beat. For note-specific MIDI or mock expression supply both note_id and beat. No playback."
    )]
    SampleCurve(CurveQuery),
    #[schemars(
        description = "Preview quantize, resample or staircase on {id,x,y} points in project beats and native units. Returns points, conflicts, generated IDs, interpolation and maximum value error at input beats. No edits."
    )]
    PreviewCurveTransform {
        transform: crate::model::curve_io::Transform,
    },
    #[schemars(
        description = "Preview SVG paths, static PNG contours (local file only, options.png controls alpha and color), CSV, TXT, JSON, a Velto brush preset or point pairs. Map paths to curve targets, inspect conflicts, then submit revision and changes to edit_curves for one undo step. No project writes."
    )]
    PreviewCurveImport(Box<crate::model::curve_io::Import>),
    #[schemars(
        description = "Export a curve source ID or inline shape as SVG, CSV, TXT, JSON or a reusable Velto preset. Omit path for clipboard text or choose a new file. No project edits."
    )]
    ExportCurve(crate::model::curve_io::Export),
    #[schemars(
        description = "Add, duplicate, delete or update a track. Use action group with only group and revision to edit a track group in one undo step with global structure access. Linked colors follow updates. Copies start ungrouped. Omit track for add. Changes can rename, set color (#RRGGBB), choose a sound, route output or reorder at a zero-based position."
    )]
    EditTrack(TrackEdit),
    #[schemars(
        description = "Create or duplicate and activate a named arrangement, or activate, rename or delete a version by ID. Requires edit access to the track. Keep one to 128 versions, with one active. Finish recording and thaw the track first. One undo step per change."
    )]
    EditTrackVersion(crate::model::track_versions::TrackVersionEdit),
    #[schemars(
        description = "Save, rename, recall or delete a named mix snapshot. Save captures base gain (-90 to +12 dB), pan (-1 to 1), mute and solo. Recall requires every saved track ID and mix UID to match. Requires global edit and structure access. One undo step for a changed mix or snapshot."
    )]
    EditMixSnapshot(crate::model::mix_snapshots::Edit),
    #[schemars(
        description = "Replace the modulation patch in one undo step. Use up to 16 LFO or envelope nodes and 48 connections to track gain, pan or modulator inputs. Depth uses the target unit. Feedback including bypassed links is invalid. Requires global edit and structure access."
    )]
    EditModulation {
        revision: u64,
        modulation: crate::model::modulation::Modulation,
    },
    #[schemars(
        description = "Create, update or delete a VCA in one undo step. Supply a name on creation. Tracks replaces all members. Gain (-90 to +12 dB, default 0) and mute affect post-fader output only. Paused bypasses both. Delete accepts only the ID. Requires global edit and structure access."
    )]
    EditVca(VcaRequest),
    #[schemars(
        description = "Add, update or delete a send or insert. Tap pre, post or insert:bus at -90 to +12 dB. Target a track or track:insert[:bus] sidechain. Auxiliary stereo buses require host support. Select positive auxiliary addresses independently. The host checks each selected address against the actual port layout and allocates transport buffers only for connected ports. VST2 pairs adjacent pins into buses, with a mono final bus for odd pin counts. No loading. Use stable IDs and zero-based insert positions. One undo step, also available in transactions."
    )]
    EditRouting(RoutingEdit),
    #[schemars(
        description = "Replace one mixer network atomically, with stable id, source track, target track or null for master, nodes, edges and groups. Use input and output for the boundary ports. Split fans out and merge sums paths. Empty nodes, edges and groups remove an existing network. Requires global structure and plug-in permissions. Never launches a processor. One undo step."
    )]
    EditNetwork {
        revision: u64,
        #[schemars(
            with = "crate::model::network::Network",
            description = "A complete network including pinned instrument or effect devices and stable node, edge and group IDs. Read the current network from its # velto-network line in document.source."
        )]
        network: Value,
    },
    #[schemars(
        description = "Add, relink or delete a media reference by ID. A direct add or relink can copy an authorized external WAV or AIFF into the package, prepare it and save pending edits. A transaction may reference only known package members. Relink preserves omitted bounds. Delete requires an unused ID."
    )]
    EditMedia(MediaEdit),
    #[schemars(
        description = "Check file metadata for one media ID or all project references. Returns available, missing, not_file or inaccessible per ID. No decoding, writes or history changes."
    )]
    CheckMedia { revision: u64, id: Option<String> },
    #[schemars(
        description = "Start a read-only missing media search under one absolute, authorized --media-dir folder. Keep this connection and revision. Returns preview_id and searching or ready. Expires after 120 seconds. Cannot be nested in a transaction."
    )]
    PreviewMediaRelink { revision: u64, directory: String },
    #[schemars(
        description = "Check this connection's missing media search. A ready result lists items, one-based candidate numbers, conflicts, skipped entries and limits. No project writes."
    )]
    PollMediaRelink { preview_id: String },
    #[schemars(
        description = "Cancel this connection's media search and discard its choices without editing the project."
    )]
    CancelMediaRelink { preview_id: String },
    #[schemars(
        description = "Recheck the ready preview and apply one batch as a single undo step. Map each selected media ID to a one-based candidate number. Omit skipped IDs and choose the same candidate for every ID sharing a package link. Link history is session-local. Cannot be nested in a transaction."
    )]
    ApplyMediaRelink {
        revision: u64,
        preview_id: String,
        choices: std::collections::BTreeMap<String, u32>,
    },
    #[schemars(
        description = "Verified desktop only. Inspect or prepare one current media clip, configure a local UVR6 executable and authorize one temporary copy of the clip or a range in project beats. Poll status, collect a single two- or four-stem WAV set, audition in seconds on existing output, then import explicitly selected stems in one undo step or cancel. UVR6 owns progress and Stop. A separation_ended error requires fresh inspection and consent."
    )]
    Separation(crate::model::separation::Request),
    #[schemars(
        description = "Load a read-only WAV or AIFF snapshot for this session or unload it. Supply the exact media path. External files require a startup --media-dir. Embedded freezes are verified against the open package. Optionally pin a lowercase SHA-256 fingerprint. Unload takes only revision, id and action. No project or history change. Existing exports retain their snapshots."
    )]
    PrepareMedia {
        revision: u64,
        id: String,
        action: PrepareAction,
        path: Option<String>,
        fingerprint: Option<String>,
    },
    #[schemars(
        description = "Read signed source [min,max] pairs across both channels of a media clip before gain and effects. Divide [start,end) in zero-based project beats within clip_uid into 1 to 65536 equal columns. Page by offset (default 0), limit (1 to 1024, default 1024) and next_offset. Pin media_generation from get, sync or the first page to reject changed loads. Returns prepared false and no peaks until prepare_media. No file access or history changes."
    )]
    ReadMediaPeaks(crate::model::media::PeakQuery),
    #[schemars(
        description = "Read onset markers from one prepared source clip before processing. Pin revision and media_generation from the same get or sync. Use threshold_dbfs from -72 to 0 and offset_frames from zero or the previous next_offset_frames until null. Each page covers at most 65536 native frames in the clip's static direction. Beats follow the static reverse, stretch and Warp map. When reverse_automation_ignored is true, they may differ from playback. No preparation, project edit or undo step."
    )]
    ReadMediaTransients(crate::model::media::TransientQuery),
    #[schemars(
        description = "Edit one clip by ID or UID. Omit clip for add. Supply media_id to place media. Trim [start,end) in project beats, extending media up to source bounds. Slip changes only the absolute source offset. Crossfade two overlapping media clips. Add, update or duplicate with independent media pitch, stretch and warp settings. Transpose only MIDI. Split at a beat or give the left length. One undo step, batchable with transaction."
    )]
    EditClip(ClipEdit),
    #[schemars(
        description = "Edit notes by note_id or note_ids (or zero-based index or indices). Add requires start and midi. Instance scope uses displayed clip positions and pitches. Split selected instances at range boundaries in project beats or at each interior grid line relative to the clip start. The first piece keeps its ID. Pattern scope edits shared, untransposed source notes relative to the pattern. Batch updates use offsets from the first note."
    )]
    EditNote(NoteEdit),
    #[schemars(
        description = "Undo the most recent project edit. Managed agents must supply transaction_id matching the stack top. Returns history with its original id, redo=false and edit summary. Positions are zero-based project beats."
    )]
    Undo {
        revision: u64,
        transaction_id: Option<u64>,
    },
    #[schemars(
        description = "Redo the last undone project edit. Managed agents must supply transaction_id matching the stack top. Returns history with its original id, redo=true and edit summary. Positions are zero-based project beats."
    )]
    Redo {
        revision: u64,
        transaction_id: Option<u64>,
    },
    #[schemars(
        description = "Select a track by ID. Include a clip ID to select a clip on that track."
    )]
    Select { track: String, clip: Option<String> },
    #[schemars(
        description = "Play from the current position. Resume from pause without retriggering earlier notes. At the end of the project, restart from the beginning."
    )]
    Play {},
    #[schemars(
        description = "Hold the playhead, arrangement, automation, metronome and clip reads. Active notes finish their remaining duration in audio frames. Effect tails and live MIDI continue."
    )]
    Pause {},
    #[schemars(description = "Stop playback, return to the start and silence all sounds.")]
    Stop {},
    #[schemars(
        description = "Quickly fade out current sounds, including sustained notes, releases, effect tails and feedback. Omit track for all tracks. Playback state, position, parameters and undo history stay unchanged. New notes play normally. Requires global transport access in managed sessions."
    )]
    StopSounds {
        #[serde(
            default,
            deserialize_with = "sound_track_id",
            skip_serializing_if = "Option::is_none"
        )]
        #[schemars(
            with = "String",
            description = "Stable track ID. Omit to silence all tracks."
        )]
        track: Option<String>,
    },
    #[schemars(
        description = "Seek to a zero-based beat position. The time signature's denominator defines the beat unit."
    )]
    Seek { beat: f64 },
    #[schemars(description = "Enable or disable the loop region configured by set_transport.")]
    Loop { enabled: bool },
    #[schemars(
        description = "Set the metronome, loop region in zero-based beats or master gain (-90 to 12 dB). A loop end of zero follows the project end."
    )]
    SetTransport {
        metronome: Option<bool>,
        loop_start: Option<f64>,
        loop_end: Option<f64>,
        master_gain: Option<f32>,
    },
    #[schemars(
        description = "Reset sample peak, true peak, incomplete flag and clipped frames in status.levels for one stable track ID or the master (omit track). Requires the current project ID and transport access. Preserves live RMS and peak hold. Returns revision and status without a project edit or undo step."
    )]
    ResetLevels {
        project: String,
        track: Option<String>,
    },
    #[schemars(
        description = "Queue the whole mix as a new stereo 48 kHz 16-bit WAV. Follow the returned job ID in status.exports. Required plugin devices need queue_exports with a separate local prompt."
    )]
    ExportWav { path: String },
    #[schemars(
        description = "Queue aligned stereo outputs from one snapshot. Realtime export requires a direct foreground GUI or CLI connection and an active output at the same rate. Keep the connection open until completion. Choose WAV (PCM 16/24 or float 32), AIFF or FLAC (PCM 16/24), MP3, Ogg Vorbis or AAC-LC (ADTS) per batch. Optional loudness and true peak settings apply independently to each file. Returns job IDs in request order. Read status.exports for progress and subscribe to export for completion. No undo or overwrite.",
        extend(
            "allOf" = [
                {"if":{"required":["format"],"properties":{"format":{"enum":["aiff","flac"]}}},
                 "then":{"properties":{"bit_depth":{"enum":ExportFormat::Aiff.bit_depths()}}}},
                {"if":{"required":["format"],"properties":{"format":{"enum":["mp3","ogg_vorbis","aac"]}}},
                 "then":{"properties":{"bit_depth":{"enum":ExportFormat::Mp3.bit_depths()}}}},
                {"if":{"required":["format"],"properties":{"format":{"const":"mp3"}}},
                 "then":{"properties":{"sample_rate":{"enum":ExportFormat::Mp3.sample_rates()}}}}
            ]
        )
    )]
    QueueExports(ExportBatch),
    #[schemars(
        description = "Consolidate prepared media clips by UID on one track. Supply the enclosing [start,end) in project beats and an unused WAV path. Queue a 32-bit float file before track processing (default 48000 Hz). After publication replace the selected placements in one undo step only if the revision still matches. Follow status.exports[].consolidation for the new IDs or a commit error. Original files are retained."
    )]
    Consolidate {
        revision: u64,
        clips: Vec<String>,
        start: f64,
        end: f64,
        path: String,
        sample_rate: Option<u32>,
    },
    #[schemars(
        description = "Freeze a built-in instrument or a track with plug-ins by stable ID in the open package. Embed a pre-fader stereo 32-bit float WAV for the whole project. Active plug-ins require fresh local approval. Direct sessions save pending edits too. Commit managed drafts separately. Follow status.exports[].consolidation for the prepared media and single undoable replacement."
    )]
    FreezeTrack {
        revision: u64,
        track: String,
        #[schemars(description = "44100, 48000 (default) or 96000 Hz.")]
        sample_rate: Option<u32>,
        #[serde(default)]
        #[schemars(
            description = "Request separate local approval for each required offline plug-in chain, including sidechains. Direct GUI or CLI only. Defaults to false. Never grants permission."
        )]
        request_plugin_hosts: bool,
    },
    #[schemars(
        description = "Thaw a frozen track by stable ID in one undo step. Restore the original note and media placements and stored plug-in bypass switches. Keep the WAV, media resource and current track settings. Requires no media access."
    )]
    ThawTrack { revision: u64, track: String },
    #[schemars(
        description = "Cancel one queued or running audio export before publication. No undo."
    )]
    CancelExport { job: u64 },
    #[schemars(
        description = "Requeue a failed or cancelled export with its original ID, snapshot, format and bit depth. Optionally change its path (relative to the original project, same format) or priority. Exports that use plugins require fresh approval from the local GUI or CLI. Realtime retries require a direct GUI or CLI request, the same revision, an active output and fresh input authorization when monitoring. Consolidation and freeze require a fresh request. No undo."
    )]
    RetryExport {
        job: u64,
        path: Option<String>,
        priority: Option<i8>,
    },
    #[schemars(
        description = "Replace the arrangement with MIDI notes, channel controls and tempo and meter changes (metrical format 0 or 1, up to 4 MiB). Requires notes. Undo restores the original. Use import_midi_controls to keep the arrangement."
    )]
    ImportMidi { revision: u64, path: String },
    #[schemars(
        description = "Add only MIDI CC, pitch bend and channel pressure to one existing track in one undo step. Keep notes and the project time map. Reject overlapping instances. Relative paths use the project directory."
    )]
    ImportMidiControls {
        revision: u64,
        path: String,
        track: String,
        #[schemars(description = "Destination project beat, default zero.")]
        beat: Option<f64>,
        #[schemars(
            description = "Start at this beat of the MIDI file with prior controller state. Default zero."
        )]
        from_beat: Option<f64>,
        #[schemars(
            description = "Import only this channel, or omit for all.",
            range(min = 1, max = 16)
        )]
        channel: Option<u8>,
    },
    #[schemars(
        description = "Export notes with onset velocity, MIDI control curves, names, tempo and meter to a new format 1 MIDI file at 480 PPQ. Relative paths use the project directory. Existing files are never overwritten."
    )]
    ExportMidi { path: String },
    #[schemars(
        description = "Check a local uncompressed UTF-8 partwise MusicXML file (up to 4 MiB) against the current revision and undo limits. Return a summary and SHA-256 fingerprint without editing. Relative paths use the project directory."
    )]
    PreviewMusicXml { revision: u64, path: String },
    #[schemars(
        description = "Replace the entire arrangement with the previewed MusicXML notes, initial tempo and meters in one undo step. Reject a changed file, stale revision or insufficient runtime history."
    )]
    ImportMusicXml {
        revision: u64,
        path: String,
        #[schemars(description = "Exact SHA-256 fingerprint returned by preview_music_xml.")]
        fingerprint: String,
    },
    #[schemars(
        description = "Write all MIDI parts, initial tempo and meters at this revision to a new local .musicxml or .xml file. Relative paths use the project directory. Never overwrite an existing file."
    )]
    ExportMusicXml { revision: u64, path: String },
    #[schemars(
        description = "Save printable sheet music at this revision to a new local HTML file. Never overwrite, open or print it. Relative paths use the project directory."
    )]
    ExportScorePrint {
        revision: u64,
        path: String,
        #[schemars(description = "MIDI track ID. Omit for all MIDI parts.")]
        track: Option<String>,
    },
    #[schemars(
        description = "Send live notes or controls without editing the project. Supply source, window, trigger_id, channel and either target or targets. Use note_on with note or chord with notes, both with velocity. Use cc with controller, value and optional release_value, program_change with program, pitch_bend or aftertouch with value, or sustain. Release with note_off using the original source, window and trigger_id. Panic takes source and an optional window."
    )]
    MidiInput(MidiInput),
    #[schemars(
        description = "Record MIDI notes, CC, pitch bend and channel pressure. Start with project_id, revision, targets and either beat or follow_transport on a persistent connection. Optional input_port and count_in_beats. Status includes count_in_remaining, waiting, ready and current_beat. Stop with take_id, project_id and revision to commit once, or cancel with take_id. Commit accepts up to 16384 timestamped messages, duration time_us, count_in_beats and loop_range."
    )]
    MidiRecording(crate::model::live::MidiRecording),
    #[schemars(
        description = "Read status, clear, recover or prepend private MIDI from an approved performance input on this direct connection. Managed sessions and delegated actions cannot access the buffer. Recover and prepend each commit one undoable edit and return clip_uid."
    )]
    RetrospectiveMidi(crate::model::retrospective::Request),
    #[schemars(
        description = "Replace local retrospective MIDI settings on the verified direct desktop. Disabling discards all buffered input. Does not edit the project or history."
    )]
    SetRetrospectiveMidi {
        settings: crate::model::retrospective::Settings,
    },
    #[schemars(
        description = "Refresh MIDI ports, connection status and input routes. The verified desktop sees all ports. Other clients see only IDs approved with --allow-midi. Does not open ports."
    )]
    ListMidiPorts {},
    #[schemars(
        description = "Connect an approved MIDI port for this session. For inputs, set or replace the routes. An empty list monitors only. Connect outputs first."
    )]
    ConnectMidiPort {
        port: String,
        #[serde(default)]
        #[schemars(
            description = "Verified desktop only. Recheck foreground ownership and avoid changing an existing route when restoring an input."
        )]
        automatic: bool,
        #[schemars(
            description = "Input only. Distinct track IDs, selected_track or connected output IDs.",
            length(max = 64)
        )]
        targets: Option<Vec<String>>,
    },
    #[schemars(
        description = "Remember a uniquely named MIDI input and its current route for the verified desktop. Disabling reconnect retains the route. This preference never grants access to other clients."
    )]
    RememberMidiInput {
        port: String,
        #[schemars(length(max = 64))]
        targets: Vec<String>,
        reconnect: bool,
    },
    #[schemars(
        description = "Release held messages and close one approved MIDI port. Removes this output from input routes."
    )]
    DisconnectMidiPort { port: String },
    #[schemars(
        description = "Connect or disconnect a dedicated MIDI console pair for this session. Supply action connect or disconnect, exact input and output IDs and protocol mackie_control. Connecting can move motor faders. Requires both approved ports or the verified desktop. Managed sessions require the desktop with global devices and edit access."
    )]
    MidiConsole {
        action: String,
        input: String,
        output: String,
        protocol: String,
    },
    #[schemars(
        description = "Read approved MIDI input before routing. Resume at cursor. To learn only new events, start at head and match each port to its current stream in streams. Timestamps are microseconds within each stream."
    )]
    ReadMidiEvents {
        since: u64,
        #[schemars(range(min = 1, max = 256))]
        limit: Option<usize>,
    },
    #[schemars(
        description = "Read the VST3, VST2, CLAP, AUv2 and AUv3 catalog without accessing files or the registry. For Audio Units, module_info identifies a registration only. A successful scan is required to run it. Poll until busy is false. Each native scan reports its outcome, last known stage, elapsed_ms, limit_ms and declared_io in channels where known. Classes with a module error are for display only. The verified desktop also receives search_paths, paths_version, audio_unit_registry and can_discover, plus check_on_startup on Windows x64."
    )]
    ListPlugins {
        #[serde(default)]
        #[cfg_attr(not(all(windows, target_arch = "x86_64")), schemars(skip))]
        #[schemars(
            description = "On Windows x64 request the cached, read-only rows while startup checks are busy. Omit when polling after receiving them. The final reply always includes the current catalog."
        )]
        include_preview: bool,
    },
    #[schemars(
        description = "List local plug-in trust records for the current settings file. Requires a direct, verified Windows desktop request. Does not change the project."
    )]
    ListPluginTrust {},
    #[schemars(
        description = "Revoke one local plug-in trust record by its opaque list ID. Requires the verified Windows desktop. Invalidates pending approvals, leaves running instances open and does not change project history."
    )]
    RevokePluginTrust { id: String },
    #[schemars(
        description = "Replace the verified desktop's local plug-in folders using paths_version from list_plugins. Use only VST3, VST2 and CLAP folders. An empty list disables every folder. The macOS Audio Unit registry is independent of folders. Use reset with an empty list to restore defaults. Optionally start static discovery. No project history or permission grant to other clients."
    )]
    SetPluginPaths {
        paths_version: String,
        #[schemars(length(max = 256))]
        paths: Vec<crate::plugins::folders::Folder>,
        #[serde(default)]
        reset: bool,
        #[serde(default)]
        discover: bool,
        #[cfg_attr(not(all(windows, target_arch = "x86_64")), schemars(skip))]
        #[schemars(
            description = "Windows x64 only. Check for plug-in changes at startup. Defaults to off. Omit to preserve the preference. Send the current paths and discover=false to change only this preference."
        )]
        check_on_startup: Option<bool>,
    },
    #[schemars(
        description = "List ordered offline VST3, VST2, CLAP, AUv2 and AUv3 devices and unplaced states with preset and preset_version, plus retained preset resource rows with current users, slot references and protection. Audio Units report macos_only outside macOS arm64 and scan_required for unvalidated registrations. Never scans, grants access or runs plugin code."
    )]
    ListPluginDevices {},
    #[schemars(
        description = "List immutable presets in this settings file's local chain library. Returns summaries and a count of skipped manifests. No project changes or plug-in loading."
    )]
    ListChainPresets {},
    #[schemars(
        description = "Save a linear insert chain, committed state, parameter curves and routing in the local library. Returns the preset summary without changing the project or its history. Never saves loading permissions."
    )]
    SaveChainPreset {
        #[schemars(description = "Current source project revision.")]
        revision: u64,
        #[schemars(description = "Source track ID outside a mixer network.")]
        track: String,
        #[schemars(description = "Chain name, 1 to 64 printable characters.")]
        name: String,
    },
    #[schemars(
        description = "Preview appending a local preset without writing files. Review selection, missing processors, required references and resolved routing. Only a valid selection returns a confirmation."
    )]
    PreviewChainPreset(crate::model::chain_presets::ChainLoad),
    #[schemars(
        description = "Append a chain in one undo step. Supply the unchanged selection and confirmation from preview_chain_preset. Rechecks identity and mappings and returns fresh instance and slot IDs. No plug-in starts."
    )]
    ApplyChainPreset(crate::model::chain_presets::ChainLoad),
    #[schemars(
        description = "Read current plug-in editor states, project identity, revision and host busy status without loading plug-ins or enumerating presets. Use list_plugin_hosts for the authoritative running generation."
    )]
    ListPluginEditors {},
    #[schemars(
        description = "List ARA editor candidates and the current clip editor state without loading modules or granting native access. A candidate requires verification before it can edit a clip."
    )]
    ListAraEditors {},
    #[schemars(
        description = "Request an ARA editor for one audio clip at the current revision. Use open or open_embedded with a module and class for a new binding. Reopen an existing binding without changing its processor. Other actions are focus, save, bypass, enable, remove and close. Loading requires local approval. Saving a document or changing a binding edits the project."
    )]
    EditAraClip {
        revision: u64,
        #[schemars(description = "Stable clip UID in origin_track:origin_clip form.")]
        clip_uid: String,
        action: String,
        #[serde(default)]
        module_id: Option<String>,
        #[serde(default)]
        class_id: Option<String>,
    },
    #[schemars(
        description = "Replace the complete logical instrument track map for one first-slot instrument instance. Specify the owner on output 1 and distinct tracks, MIDI channels (1..16) and positive output numbers supported by the instrument. Each secondary output creates a managed send. An empty list detaches all parts. Mixer insert is a manual routing annotation. No plugin is loaded or reconfigured."
    )]
    SetInstrumentParts {
        revision: u64,
        instance: String,
        parts: Vec<velto_protocol::plugins::InstrumentPart>,
    },
    #[schemars(
        description = "Read availability for VST3, VST2, CLAP, AUv2 and AUv3 formats, audio_inputs and audio_outputs in buses (including main), declared_io in channels for VST2, editor_supported, state_history, can_save_state, state_version, can_auto_save, auto_save and auto_save_error, native and pipeline latency, tail_frames (4294967295 means infinite), parameter IDs and startup values, misses and failed generations. VST3 diagnostics include instance, track, generation, class_id, fingerprint, stage, reason, raw flags and message. A diagnostic does not authorize a restart. Each running instrument's signal shows selected_track routing, transport, nominal note spans in project beats, mixer paths and peaks. Compare queued_arrangement_note_ons, queued_live_note_ons, misses and late_output_frames within one host generation. Queue totals do not confirm plug-in output. No loading, file scan or editor access."
    )]
    ListPluginHosts {},
    #[schemars(
        description = "Check whether work or running plug-ins need attention before this managed desktop closes. Only the verified desktop may ask. Returns revision, other_clients, blocker and blocker_kind. Both blocker fields are null when clear or when other clients remain. Otherwise blocker explains the reason and blocker_kind is work, verification or plugin_state. With other clients no state is sampled. Plug-in discovery and scanning can finish after the desktop closes. This read-only check grants no release permission. After the last client leaves, the engine waits for any scan or discovery job to finish and rechecks state before releasing idle MIDI connections."
    )]
    CheckPluginExit { revision: u64 },
    #[schemars(
        description = "Start a VST3, VST2 or CLAP chain on Windows x64 or macOS arm64, or a successfully scanned AUv2 or AUv3 on macOS arm64. Restart a failed generation with its original devices and verified state, or stop a group. Direct verified desktop requests retain default trust. Other eligible local starts and restarts require native consent or, on Windows, matching remembered trust. Poll list_plugin_hosts until busy is false. Only save_state edits the project. VST2, CLAP and Audio Units require explicit capture. Audio Units use version 1 component state only. Supply the current generation of a running instance with can_save_state to store its verified state in one undo step if changed. Local GUI and CLI requests only."
    )]
    ControlPluginHost {
        revision: u64,
        action: PluginHostAction,
        #[schemars(description = "Placed, enabled instance ID from list_plugin_devices.")]
        instance: String,
        #[serde(default)]
        #[schemars(description = "Start only this instance instead of its contiguous chain.")]
        isolated: bool,
        #[schemars(
            description = "Required failed generation for restart or current generation for save_state. Optional guard for stop."
        )]
        generation: Option<u64>,
    },
    #[schemars(
        description = "Local GUI or CLI only. Request open, focus or close on a running VST3, VST2 or CLAP instance with editor_supported using its current revision and generation. Cocoa editors require separate local confirmation on every open, including on the authenticated desktop. On Windows, direct verified desktop opens retain default trust. Other eligible local opens require native consent or matching remembered trust. VST3 enable_auto_save always requires separate local confirmation. Automatic saving is off by default and requires an approved open view with can_auto_save. On observed focus loss or before explicit close, a verified change adds one project undo step. Use disable_auto_save to cancel or turn it off. Closing ends consent."
    )]
    ControlPluginEditor {
        revision: u64,
        instance: String,
        generation: u64,
        action: PluginEditorAction,
        #[schemars(
            description = "A unique nonzero desktop ticket for an initially hidden embedded open. Use the same ticket to cancel that open before placement."
        )]
        #[schemars(range(min = 1))]
        embed_ticket: Option<u64>,
        #[schemars(
            range(min = 1),
            description = "Unique nonzero ticket for an external open or its cancellation on the same connection before placement. Mutually exclusive with embed_ticket. Does not authorize opening."
        )]
        external_ticket: Option<u64>,
    },
    #[schemars(
        description = "Only the verified desktop can place an approved open editor. For a visible texture supply a fresh desktop-owned stream per editor size and lifetime. Supply a client rectangle in physical pixels, visibility, scale and at most eight optional input exclusions in physical client pixels (left/top inclusive, right/bottom exclusive), or null to restore the separate window. A pending result acknowledges queuing only. No project edit."
    )]
    PlacePluginEditor {
        revision: u64,
        instance: String,
        generation: u64,
        surface: Option<velto_protocol::editor_surface::EditorSurface>,
    },
    #[schemars(
        description = "Edit one offline device in a single undo step. Creating or placing an AUv2 or AUv3 device requires macOS arm64. Other systems preserve existing Audio Units offline. Add, place, move, copy, replace, delete, bypass, recall a preset or annotate. New placements and replacements include a display comment when the catalog matches the pinned class. Use annotate to add or refresh that comment on an existing instance. No loading or GUI approval. Use a separate transaction for this operation."
    )]
    EditPluginDevice(PluginDeviceEdit),
    #[schemars(
        description = "Refresh Windows x64 or macOS arm64 VST3, VST2 and CLAP metadata and unchanged cache entries asynchronously without loading code. On macOS arm64, default discovery also reads AUv2 and AUv3 registration metadata. Explicit launch directories exclude Audio Units. The verified desktop can discover directly. Other clients need local approval for the default scope."
    )]
    DiscoverPlugins {
        #[schemars(
            description = "Version from the verified desktop's list_plugins. Required for startup. Reject changed folders or startup preference before discovery."
        )]
        paths_version: Option<String>,
        #[serde(default)]
        #[cfg_attr(not(all(windows, target_arch = "x86_64")), schemars(skip))]
        #[schemars(
            description = "Verified Windows x64 desktop only. Restore the local catalog and prioritize project references. Check for other changes only when check_on_startup is enabled. Omit or use false for a full refresh. Neither mode runs plug-in code."
        )]
        startup: bool,
    },
    #[schemars(
        description = "Inspect one discovered module in a separate process. AUv2 and AUv3 require macOS arm64. Scanning executes code. An Audio Unit fingerprint covers registration metadata only. The verified desktop can scan directly. Other local requests require fresh confirmation. The limit is 30 seconds, or 60 for an explicit retry after timeout. Keep scan_id for cancellation and poll list_plugins for results."
    )]
    ScanPlugin {
        #[schemars(description = "Module ID from list_plugins.")]
        id: String,
        #[schemars(
            description = "Exact fingerprint from list_plugins. For Audio Units this is the SHA-256 of registration metadata."
        )]
        fingerprint: String,
    },
    #[schemars(
        description = "On the initiating connection, cancel the active native plug-in scan before it commits. Poll list_plugins until idle. Cancellation keeps previous results and does not edit the project."
    )]
    CancelPluginScan {
        #[schemars(description = "Scan ID returned by the accepted scan_plugin request.")]
        scan_id: String,
    },
    #[schemars(description = "Get the current app settings.")]
    GetSettings {},
    #[schemars(
        description = "List keyboard and mouse presets. Preview both active lists or a named or supplied preset, including sources, conflicts and unavailable commands. Filter by binding ID, key, gesture or command. Returns settings_version for writes."
    )]
    GetKeymaps(KeymapQuery),
    #[schemars(
        description = "Save, clone, rename, edit, switch or reset local keyboard and mouse presets at settings_version. Returns active, active_mouse and settings_version. Requires keyboard.write for scripts. Leaves project history and script permissions unchanged."
    )]
    SetKeymap(KeymapWrite),
    #[schemars(
        description = "Scan CPAL input and output devices and their format ranges without starting streams. Device IDs are opaque."
    )]
    ListAudioDevices {},
    #[schemars(
        description = "Record an explicitly armed input to a new stereo float WAV. Requires a direct verified desktop request or --allow-audio-recording. Start on the arming connection with project_id, revision, input, track, beat and optional count_in_beats and punch. Status reads progress including count_in_remaining. Stop with take_id and the original revision to add one media source and clip in one undo step and return resource_id, resource_version, frames and sample_rate. Cancel with take_id or disconnect to discard."
    )]
    AudioRecording(crate::model::devices::AudioRecording),
    #[schemars(
        description = "Validate and replace local audio device preferences, including up to 64 post-fader bus outputs per project on a named device. Each physical output is exclusive within a project. Changing preferences stops streams and disarms input. Does not open streams or affect undo."
    )]
    ConfigureAudio {
        settings: crate::model::devices::AudioSettings,
    },
    #[schemars(
        description = "Arm one track for the selected input, optionally enabling monitoring through its mixer strip. Supply the selected input ID and track ID. Returns armed_track, monitoring and source (device and ordered channels, or null). Requires a direct verified desktop request, --allow-audio-input or --allow-audio-recording. Send armed=false alone to release input. No recording or project edit."
    )]
    SetAudioInput {
        armed: bool,
        input: Option<String>,
        track: Option<String>,
        monitor: Option<bool>,
        #[schemars(
            description = "When arming, require the selected one-based mono channel or ordered L/R pair to match exactly. Automatic input uses [1]. Omit to use the current selection."
        )]
        channels: Option<Vec<u16>>,
    },
    #[schemars(
        description = "Update the interface language (en or zh), replace desktop preferences including desktop.midi_bindings, or replace local backup settings (enabled, interval_seconds, keep). Read first to preserve other fields. Bindings never approve or connect MIDI ports."
    )]
    SetSettings {
        #[schemars(
            description = "Opaque token from get_settings. Required when writing a desktop with saved keymaps."
        )]
        settings_version: Option<String>,
        language: Option<crate::i18n::Lang>,
        desktop: Option<Value>,
        backups: Option<crate::model::BackupSettings>,
    },
    #[schemars(
        description = "Choose media_mode copy (default) or symlink. Preview a portable copy in a new local folder (relative to the project or absolute). Check all current and retained WAV/AIFF files under --media-dir and return files, media_bytes and preview_id without writing. Repeat with the same revision, path and preview_id to create project.velto with a fresh ID, Media and the resource pool. Never overwrite, switch projects or change undo history."
    )]
    CollectProject {
        media_mode: Option<String>,
        revision: u64,
        path: String,
        preview_id: Option<String>,
    },
    #[schemars(
        description = "List local automatic backups across projects, newest first, including the original file, project ID, revision and creation time in Unix milliseconds. No project changes."
    )]
    ListBackups {},
    #[schemars(description = "Private authenticated manager lifecycle request.")]
    ManageSession {
        session_id: String,
        token: String,
        action: String,
    },
    #[schemars(
        description = "Bind one client to this session. Supply a private actor credential to reconnect, or omit it to register a new viewer. Direct editors use the shared workspace by default. Specify independent to resume a separate workspace. A display name grants no rights."
    )]
    BindSession {
        session_id: String,
        actor: String,
        credential: Option<String>,
        workspace: Option<String>,
    },
    #[schemars(
        description = "List session clients, their actor identities, effective capabilities, track scope and selection targets."
    )]
    ListParticipants {},
    #[schemars(
        description = "Manage a project actor. Roles are owner, editor, contributor, reviewer, viewer or revoked. Only owners have save by default. Explicitly grant save to allow an editor to publish a whole workspace. Omit capabilities for role defaults. Empty capabilities remove all grants. A contributor requires explicit track IDs."
    )]
    SetParticipant {
        actor_id: String,
        role: String,
        #[serde(default)]
        tracks: Vec<String>,
        capabilities: Option<Vec<String>>,
    },
    #[schemars(
        description = "Follow another connected client by client_id, defaulting to the verified desktop. Set follow to false to resume independent selection."
    )]
    FollowSelection {
        follow: bool,
        client_id: Option<String>,
    },
    #[schemars(
        description = "Preview a transaction with a dependency token. Commit the same edits with the original revision and base to allow unrelated changes. Conflicts leave the project unchanged."
    )]
    MergeTransaction {
        revision: u64,
        edits: Vec<Value>,
        base: Option<String>,
        #[serde(default)]
        preview: bool,
    },
    #[schemars(
        description = "Preview and retain a scoped editing proposal with its author, source and revision. No project edit."
    )]
    ProposeTransaction {
        revision: u64,
        edits: Vec<Value>,
        title: String,
    },
    #[schemars(
        description = "Read pending proposals for this project, including their differences and stale status."
    )]
    ListProposals {},
    #[schemars(
        description = "Review within the authorized track scope, or use a verified desktop outside managed sessions. Acceptance rechecks the author, source, revision and preview before a single commit."
    )]
    ResolveProposal {
        revision: u64,
        proposal_id: String,
        accept: bool,
        version: Option<u64>,
    },
    #[schemars(
        description = "List recent transaction IDs, actors, revisions, dependencies and selective undo availability."
    )]
    ListChanges {},
    #[schemars(
        description = "Selectively undo an independent change at the current revision. Defaults to the current actor. Dependent changes are refused. Returns history describing the original edit."
    )]
    UndoChange {
        revision: u64,
        transaction_id: Option<String>,
        actor: Option<String>,
    },
    #[schemars(
        description = "Set foreground, background, realtime or sleeping mode. Active work or another owner can block the change."
    )]
    SetRealtimeMode { mode: String },
    #[schemars(description = "Inspect the current real-time mode without opening a device.")]
    RealtimeStatus {},
    #[schemars(
        description = "Preview collection into a new .veltopack with media_mode copy (default) or symlink. Repeat with preview_id to create it. Does not switch projects."
    )]
    PackProject {
        revision: u64,
        path: String,
        preview_id: Option<String>,
        media_mode: Option<String>,
    },
    #[schemars(
        description = "Read the current workspace revision, pending changes, base revision and latest published revision."
    )]
    DraftStatus {},
    #[schemars(
        description = "Read the last committed document without switching views or exposing another actor's draft."
    )]
    SharedSnapshot {},
    #[schemars(
        description = "Retain this workspace locally without publishing it. Without a saved project ID only the shared workspace on this exact package can be resumed."
    )]
    KeepDraft { revision: u64 },
    #[schemars(
        description = "Discard this workspace at its exact revision. Only managers can discard the shared workspace. Set only_mine to require exclusive use and no other author's edits or history in a shared workspace."
    )]
    DiscardDraft {
        revision: u64,
        #[serde(default)]
        only_mine: bool,
    },
    #[schemars(
        description = "Send an immutable preview of the current private draft for review. Does not modify the package."
    )]
    SubmitDraft { revision: u64, title: String },
    #[schemars(
        description = "Verified desktop only. Resolve a pending interrupted workspace using its current ticket. Restore into an isolated draft or preserve the recovery copy and open the saved project."
    )]
    ResolveWorkspaceRecovery {
        revision: u64,
        id: String,
        action: String,
    },
    #[schemars(
        description = "Commit this entire workspace with an optional Git message. Requires save and edit. Recheck current authority, merge independent changes and refuse conflicting edits or an externally replaced package."
    )]
    SavePackage {
        revision: u64,
        message: Option<String>,
    },
    #[schemars(
        description = "Preview or merge the latest saved version into the workspace at revision. Preserve unrelated edits and refuse conflicts."
    )]
    SyncWorkspace { revision: u64, preview: bool },
    #[schemars(
        description = "Read retained transactions in workspace order, with stable IDs, actors, names and current undo state."
    )]
    ListTransactions {},
    #[schemars(description = "Read local Git versions and snapshot tags for this project.")]
    ListCommits {},
    #[schemars(
        description = "Preview or apply an inverse transaction to this workspace. Resolve conflicts by ID with current, original or an object containing manual text. No publication."
    )]
    RevertTransaction {
        revision: u64,
        transaction_id: u64,
        preview: bool,
        resolutions: Option<Value>,
    },
    #[schemars(
        description = "Reverse a saved commit into the draft. Preview first and resolve conflicts by ID with current, original or an object containing manual text."
    )]
    RevertCommit {
        revision: u64,
        commit: String,
        preview: bool,
        resolutions: Option<Value>,
    },
    #[schemars(
        description = "Create a snapshot tag at a full commit ID. Pass null explicitly to delete a tag. Requires management access."
    )]
    SetSnapshotTag {
        name: String,
        #[schemars(extend("anyOf" = [{"type":"string"}, {"type":"null"}]))]
        commit: Value,
    },
    #[schemars(
        description = "Preview or restore a tagged or committed snapshot as a new commit. Finish unsaved edits first."
    )]
    RestoreSnapshot {
        revision: u64,
        commit: String,
        preview: bool,
    },
    #[schemars(
        description = "Replace your pending review with an immutable version of this workspace. Supply the currently reviewed version."
    )]
    UpdateDraftProposal {
        revision: u64,
        proposal_id: String,
        version: u64,
        title: String,
    },
    #[schemars(
        description = "Withdraw your pending proposal at this version. Keep all workspace edits."
    )]
    WithdrawDraftProposal {
        revision: u64,
        proposal_id: String,
        version: u64,
    },
    #[schemars(
        description = "Repair a managed Media link using a permitted absolute source with identical bytes. Leaves the project and original media unchanged."
    )]
    RelinkMediaLink {
        revision: u64,
        path: String,
        source: String,
    },

    #[schemars(
        description = "Recover a backup from list_backups to an unused .veltopack path with a fresh project ID. Supply the current session revision. Relative paths start in the current project folder. Keeps the current project and history open."
    )]
    RecoverBackup {
        revision: u64,
        id: String,
        path: String,
    },
    #[schemars(
        description = "Write the current temporary project ID into the version line in one undoable edit. An existing project ID is unchanged. Read project.id and project.id_persisted with get_context."
    )]
    PersistProjectId { revision: u64 },
    #[schemars(description = "List the sorted user template IDs in templates. No project changes.")]
    ListTemplates {},
    #[schemars(
        description = "Save the current validated source under a new template ID without switching or changing history. Use letters, numbers, spaces, hyphens or underscores (1-120 UTF-8 bytes, no outer spaces)."
    )]
    SaveTemplate { revision: u64, id: String },
    #[schemars(
        description = "Copy a template from list_templates to an unused .veltopack path with a fresh project ID. Return the new package path without switching sessions. Relative paths start beside the current package."
    )]
    NewFromTemplate {
        revision: u64,
        id: String,
        path: String,
    },
    #[schemars(
        description = "Read a consistent snapshot. Optional fields: project, transport, selection, graph, ui, keyboard, midi, trigger, capabilities, events. The graph includes channel_levels grouped by enabled dependencies and a stable order for mixing. Keyboard state follows the specified or focused window. MIDI time_us uses the engine monotonic clock. Explicit selection accepts note_ids across clips, tracks, clip_uids and range {start,end} in project beats. Omit note_ids to select overlapping notes by range."
    )]
    GetContext {
        fields: Option<Vec<String>>,
        window: Option<String>,
        #[schemars(with = "Option<Selection>")]
        selection: Option<Value>,
    },
    #[schemars(
        description = "Page through tracks, media, clips, patterns, resources, notes, nodes, actions, parameters, automation, curve_sources, curve_instances, curve_presets or curve_points. Filter tracks by track_group to list group members in project order. Filter parameters by instance_id or address, automation by address, instances by target and points by source. Filter matches exact fields. For clips and notes use filter.tracks, filter.clip_uids and filter.range {start,end} for overlap in project beats. Choose columns with fields. Limit is 1 to 500."
    )]
    Query {
        entity: String,
        filter: Option<Value>,
        fields: Option<Vec<String>>,
        offset: Option<usize>,
        limit: Option<usize>,
    },
    #[schemars(description = "Discover available features, permissions, limits and event topics.")]
    ListCapabilities {},
    #[schemars(
        description = "Discover stable Action IDs, conditions, permissions, handlers, undo policy and argument schemas."
    )]
    ListActions { origin: Option<String> },
    #[schemars(description = "Describe one registered Action by stable ID.")]
    DescribeAction { id: String, origin: Option<String> },
    #[schemars(
        description = "Invoke an installed Action. Scripts return a job number. For headless edits supply revision and the same selection as get_context. Set preview to validate a script's proposed edits without applying them. Read edits from the completed job. For velto.tap_tempo specify a window and input {time_us,source} per tap. Use arguments.mode reset, status or apply (requires revision) for the same window."
    )]
    ExecuteAction {
        id: String,
        preview: Option<bool>,
        input: Option<ActionInput>,
        arguments: Option<Value>,
        revision: Option<u64>,
        #[schemars(with = "Option<Selection>")]
        selection: Option<Value>,
        window: Option<String>,
        ui: Option<Value>,
        origin: Option<String>,
    },
    #[schemars(description = "Read bounded task history, errors and logs. Filter by job number.")]
    GetActionsStatus {
        job: Option<u64>,
        origin: Option<String>,
    },
    #[schemars(description = "Cancel a pending script. Discard all uncommitted edits.")]
    CancelAction { job: u64, origin: Option<String> },
    #[schemars(
        description = "Validate an ordered array of edit commands without writing. The outer revision covers every operation."
    )]
    PreviewTransaction { revision: u64, edits: Vec<Value> },
    #[schemars(
        description = "Commit ordered edit_track, edit_track_version, edit_mix_snapshot, edit_modulation, edit_vca, edit_routing, edit_media, edit_clip, edit_note, edit_time_map, set_track, set_midi_chain, set_key_map, set_instrument_parts, set_tempo, set_parameter, edit_automation, edit_curves and persist_project_id commands in one undo step. Submit edit_parameter_macro or set_parameter on a macro as the only edit. A separate batch accepts one edit_plugin_device or set_parameter and edit_plugin_parameter edits for one bound instance. Supply op in each edit and revision once at the top level."
    )]
    Transaction {
        revision: u64,
        edits: Vec<Value>,
        name: Option<String>,
    },
    #[schemars(
        description = "Read 1 to 500 events after since or poll a subscription. Optional topics narrow the result. Resume at cursor. On truncated, refresh with get and use its cursor."
    )]
    GetChanges {
        since: Option<u64>,
        topics: Option<Vec<String>>,
        subscription: Option<u64>,
        limit: Option<usize>,
    },
    #[schemars(
        description = "Subscribe from the current cursor. Filter topics, exclude an origin such as an Action ID, and set a minimum poll interval in milliseconds (up to 60000). Poll get_changes and release with unsubscribe_events."
    )]
    SubscribeEvents {
        topics: Option<Vec<String>>,
        exclude_origin: Option<String>,
        min_interval_ms: Option<u64>,
    },
    #[schemars(description = "Release a change subscription.")]
    UnsubscribeEvents { subscription: u64 },
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Selection {
    #[schemars(description = "Focused track ID. Restricts single-track selections.")]
    pub track: Option<String>,
    #[schemars(description = "Focused clip ID or UID on track. Restricts single-clip selections.")]
    pub clip: Option<String>,
    #[schemars(description = "Distinct track IDs in the selection, independent of focus.")]
    pub tracks: Option<Vec<String>>,
    #[schemars(description = "Distinct project-wide clip UIDs, independent of focus.")]
    pub clip_uids: Option<Vec<String>>,
    #[schemars(
        description = "Exact occurrence IDs. Omit to select all notes overlapping range. An empty array selects none."
    )]
    pub note_ids: Option<Vec<String>>,
    #[schemars(
        with = "Option<std::ops::Range<f64>>",
        description = "Half-open [start,end) in zero-based project beats."
    )]
    pub range: Option<crate::model::BeatRange>,
}

#[derive(Debug, Deserialize, JsonSchema, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum TrackAction {
    Add,
    Update,
    Duplicate,
    Delete,
    Group,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TrackEdit {
    pub revision: u64,
    pub action: TrackAction,
    #[schemars(
        description = "Required only for action group. Supply a stable group ID and a create, update or delete operation."
    )]
    pub group: Option<crate::model::track_groups::GroupEdit>,
    pub track: Option<String>,
    pub name: Option<String>,
    pub color: Option<String>,
    #[schemars(description = "sine, triangle, saw, square or noise")]
    pub sound: Option<String>,
    pub position: Option<usize>,
    #[schemars(description = "Destination track ID or @master. Routing must remain acyclic.")]
    pub output: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum RouteKind {
    Send,
    Insert,
}

#[derive(Debug, Deserialize, JsonSchema, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum MediaAction {
    Add,
    Relink,
    Delete,
}

#[derive(Debug, Deserialize, JsonSchema, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum PrepareAction {
    Load,
    Unload,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RoutingEdit {
    pub revision: u64,
    pub track: String,
    pub action: PointAction,
    pub kind: RouteKind,
    #[schemars(description = "Stable ID within this track and kind. Optional only on add.")]
    pub id: Option<String>,
    #[schemars(
        description = "Destination track or track:insert[:bus]. Sidechain defaults to bus 1 and requires an available auxiliary input. Required on send add."
    )]
    pub target: Option<String>,
    #[schemars(
        description = "Send tap, pre, post (default) or insert:bus for a positive auxiliary output number. The worker verifies that the selected bus is available."
    )]
    pub tap: Option<String>,
    #[schemars(description = "Send level in dB, -90 to +12. Default 0.")]
    pub gain_db: Option<f64>,
    #[schemars(description = "Zero-based insert position. Append by default.")]
    pub position: Option<usize>,
    #[schemars(description = "Insert latency in frames, 0 to 16384. Default 0.")]
    pub latency_frames: Option<usize>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MediaPlacement {
    pub track: String,
    #[schemars(description = "Start beat, measured from zero.")]
    pub start: f64,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MediaEdit {
    #[schemars(
        description = "Only on direct add of an external file. Place the imported source from the beginning, trimmed to the project end, in the same undo step."
    )]
    pub placement: Option<MediaPlacement>,
    pub revision: u64,
    pub action: MediaAction,
    pub id: String,
    pub path: Option<String>,
    pub duration_seconds: Option<f64>,
    #[schemars(
        description = "Declared frames per second, 1 to 768000. Supply with frames instead of duration_seconds."
    )]
    pub sample_rate: Option<u32>,
    #[schemars(description = "Declared source frame count. Source interval is [0, frames).")]
    pub frames: Option<u64>,
}

#[derive(Debug, Deserialize, JsonSchema, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum ClipAction {
    Add,
    Update,
    Duplicate,
    Delete,
    Split,
    Trim,
    Slip,
    Crossfade,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WarpEdit {
    pub action: PointAction,
    #[schemars(description = "Stable point ID within this placement. Delete takes only the ID.")]
    pub id: String,
    #[schemars(description = "Output seconds from the placement start, instead of beat.")]
    pub seconds: Option<f64>,
    #[schemars(description = "Absolute project beat instead of seconds.")]
    pub beat: Option<f64>,
    #[schemars(description = "Source seconds travelled from the playback start, even in reverse.")]
    pub source_seconds: Option<f64>,
    #[schemars(description = "Absolute declared source frame boundary instead of source_seconds.")]
    pub source_frame: Option<u64>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ClipEdit {
    pub revision: u64,
    pub action: ClipAction,
    pub track: String,
    pub clip: Option<String>,
    #[schemars(description = "Existing project media ID. Only for add. Omit for a MIDI clip.")]
    pub media_id: Option<String>,
    #[schemars(
        description = "Absolute nonnegative source offset in seconds for media add, update, duplicate or slip."
    )]
    pub offset_seconds: Option<f64>,
    #[schemars(
        description = "Native media duration in seconds for add, update or duplicate instead of length or bars. Add defaults to the remaining declared source duration or one bar if unknown."
    )]
    pub duration_seconds: Option<f64>,
    #[schemars(
        description = "Absolute inclusive source frame instead of offset_seconds. Requires declared sample_rate and frames."
    )]
    pub offset_frames: Option<u64>,
    #[schemars(
        description = "Positive source frame count instead of duration_seconds, length or bars."
    )]
    pub duration_frames: Option<u64>,
    #[schemars(description = "Base clip gain in dB, -90 to 12. Default 0.")]
    pub gain_db: Option<f64>,
    #[schemars(description = "Fade length in seconds from the left edge.")]
    pub fade_in_seconds: Option<f64>,
    #[schemars(description = "Fade length in seconds to the right edge.")]
    pub fade_out_seconds: Option<f64>,
    pub fade_in_shape: Option<crate::model::media::FadeShape>,
    pub fade_out_shape: Option<crate::model::media::FadeShape>,
    #[schemars(description = "Read the same interval backwards. Keep timeline bounds.")]
    pub reverse: Option<bool>,
    #[schemars(
        description = "Silence this media placement only. Retain its source, edits and ARA binding. Default false."
    )]
    pub muted: Option<bool>,
    #[schemars(
        description = "Independent pitch shift from -48 to 48 semitones, default 0. Keeps duration."
    )]
    pub pitch_semitones: Option<f64>,
    #[schemars(
        description = "Output seconds per native second from 1/16 to 16, default 1. Keeps pitch. Rescales existing warp times. Length or bars specify the resulting output span."
    )]
    pub stretch_ratio: Option<f64>,
    #[schemars(
        description = "Replace local warp points in strictly increasing output and source seconds. Each segment must stretch by 1/16 to 16. Empty clears."
    )]
    pub warp: Option<Vec<crate::model::media::WarpPoint>>,
    #[schemars(
        description = "On update only, edit one point by ID instead of replacing warp. Add requires both axes. Update accepts either or both."
    )]
    pub warp_edit: Option<WarpEdit>,
    #[schemars(
        description = "Replace local gain points in increasing seconds from the clip start. Empty clears."
    )]
    pub envelope: Option<Vec<crate::model::media::EnvelopePoint>>,
    #[schemars(description = "Right placement ID or UID on the same track for crossfade.")]
    pub other_clip: Option<String>,
    #[schemars(description = "Shape of both crossfade edges, default equal_power.")]
    pub shape: Option<crate::model::media::FadeShape>,
    #[schemars(description = "Zero-based project beat. For trim, the inclusive start.")]
    pub start: Option<f64>,
    #[schemars(description = "Exclusive project beat for trim.")]
    pub end: Option<f64>,
    #[schemars(description = "Project beat strictly inside the clip for split.")]
    pub at: Option<f64>,
    #[schemars(description = "Length in beats, including fractions. For split, the left length.")]
    pub length: Option<f64>,
    #[schemars(
        description = "Whole bars instead of length. Resizing truncates notes beyond the new end."
    )]
    pub bars: Option<u32>,
    #[schemars(description = "Destination track for update or duplicate.")]
    pub target_track: Option<String>,
    #[schemars(description = "Relative pitch change in semitones.")]
    pub transpose: Option<i16>,
}

#[derive(Debug, Deserialize, JsonSchema, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum NoteAction {
    Add,
    Update,
    Duplicate,
    Delete,
    Quantize,
    Split,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NoteEdit {
    pub revision: u64,
    pub action: NoteAction,
    pub track: String,
    pub clip: String,
    pub index: Option<usize>,
    pub indices: Option<Vec<usize>>,
    pub note_id: Option<String>,
    pub note_ids: Option<Vec<String>>,
    #[schemars(
        description = "instance (default) or pattern. Pattern edits also accept source_id values."
    )]
    pub scope: Option<String>,
    pub start: Option<f64>,
    pub midi: Option<u8>,
    pub length: Option<f64>,
    pub velocity: Option<u8>,
    #[schemars(
        description = "Positive beat interval for quantize or split. For split, omit range."
    )]
    pub grid: Option<f64>,
    #[schemars(description = "Split only. Cut at both project beat boundaries instead of grid.")]
    pub range: Option<crate::model::BeatRange>,
}

#[derive(Debug, Deserialize, JsonSchema, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum PointAction {
    Add,
    Update,
    Delete,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AutomationEdit {
    pub revision: u64,
    pub address: String,
    pub action: PointAction,
    #[schemars(description = "Identifier within this address. Omit on add to allocate one.")]
    pub point_id: Option<String>,
    pub beat: Option<f64>,
    pub value: Option<f64>,
    #[schemars(
        with = "Option<String>",
        description = "Outgoing curve, linear or hold."
    )]
    pub curve: Option<crate::model::parameters::Curve>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ExportBatch {
    pub revision: u64,
    #[serde(default)]
    #[schemars(
        description = "Use the active output clock for one mix or stem at a time. Never opens a device. Defaults to false. Routes requiring ARA are offline only."
    )]
    pub realtime: bool,
    #[serde(default)]
    #[schemars(
        description = "For realtime export only. Explicit ID of the track already monitored by this connection. Requires input and recording permission, matching sample rates and an audible route to every output."
    )]
    pub realtime_input: Option<String>,
    #[serde(default)]
    #[schemars(
        description = "Request fresh local plugin approval for each required chain and output. GUI or CLI only. Defaults to false. Never reuses live workers or grants permission."
    )]
    pub request_plugin_hosts: bool,
    #[serde(default)]
    #[schemars(
        description = "Additional frames to drain after the exclusive end for every output, up to 30 seconds at the batch sample rate. Defaults to zero, including for infinite tails."
    )]
    pub tail_frames: u32,
    #[schemars(
        description = "Omit to bypass. Set target_lufs, true_peak_dbtp or both. The peak ceiling takes priority. Each output including its tail may use up to 1073741824 frames (8 GiB of temporary stereo floats)."
    )]
    pub loudness: Option<crate::model::loudness::ExportLoudness>,
    #[schemars(description = "One job per output, up to 128. Every path must be distinct.")]
    pub outputs: Vec<ExportOutput>,
    #[schemars(description = "Inclusive start in zero-based project beats, default 0.")]
    pub start: Option<f64>,
    #[schemars(description = "Exclusive end in project beats, default project end.")]
    pub end: Option<f64>,
    #[schemars(
        description = "44100, 48000 or 96000 Hz. MP3 supports only 44100 or 48000 Hz. Defaults to the active output rate for realtime export and 48000 Hz for offline export."
    )]
    pub sample_rate: Option<u32>,
    #[serde(default)]
    #[schemars(with = "String", description = "Container for all outputs. Defaults to wav. Use wav (.wav), aiff (.aiff or .aif), mp3 (.mp3), flac (.flac), ogg_vorbis (.ogg) or aac (.aac, ADTS).", extend("enum" = ExportFormat::ALL))]
    pub format: ExportFormat,
    #[serde(default = "default_export_bit_depth")]
    #[schemars(description = "WAV, AIFF and FLAC support signed PCM 16 (default) or 24. WAV also supports IEEE float 32. For lossy formats omit this field or use 16. It does not select a bitrate.", extend("enum" = ExportFormat::Wav.bit_depths()))]
    pub bit_depth: u8,
    #[schemars(description = "Higher priorities run first. Equal priorities use FIFO. Default 0.")]
    pub priority: Option<i8>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ExportOutput {
    #[schemars(
        description = "Unused path relative to the project directory or absolute. Extension must match format (.wav, .aiff, .aif, .mp3, .flac, .ogg or .aac)."
    )]
    pub path: String,
    #[schemars(
        description = "Track or bus ID including its audible inputs. Omit for the full mix."
    )]
    pub source: Option<String>,
    #[schemars(
        description = "Include downstream bus gain, pan and master gain. Defaults to false for stems and is required to be true for the full mix. Both paths honor the original mute and solo routing."
    )]
    pub through_master: Option<bool>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CurveQuery {
    pub address: String,
    pub beat: Option<f64>,
    pub note_id: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TimeQuery {
    #[schemars(
        description = "Media placement UID. Restricts conversions to the clip including both boundaries."
    )]
    pub clip: Option<String>,
    #[schemars(description = "Output seconds from clip start instead of a project position.")]
    pub local_seconds: Option<f64>,
    #[schemars(
        description = "Absolute source seconds instead of a project position. Requires clip."
    )]
    pub source_seconds: Option<f64>,
    #[schemars(
        description = "Absolute source frame boundary. Requires clip and declared source frames and rate."
    )]
    pub source_frame: Option<u64>,
    pub beat: Option<f64>,
    pub seconds: Option<f64>,
    pub frame: Option<u64>,
    pub bar: Option<u32>,
    pub beat_in_bar: Option<f64>,
    #[schemars(description = "Frames per second, 1 to 768000. Defaults to 48000.")]
    pub sample_rate: Option<u32>,
}

#[derive(Debug, Deserialize, JsonSchema, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum TimeAction {
    Add,
    Update,
    Delete,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct InitialMeter {
    #[schemars(description = "Numerator 1 to 32 and denominator 1, 2, 4, 8 or 16.")]
    pub meter: (u32, u32),
    #[serde(default)]
    #[schemars(
        description = "Positive beat group lengths such as [2,2,3] in 7/8. Defaults to no groups."
    )]
    pub groups: Vec<u8>,
    #[serde(default)]
    #[schemars(description = "Positive accent group lengths. Empty or omitted follows groups.")]
    pub accents: Vec<u8>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TimeChange {
    pub action: TimeAction,
    #[schemars(description = "Project identifier shared across tempo and meter points.")]
    pub id: String,
    #[schemars(description = "One-based target bar. Meter changes begin at bar 2 or later.")]
    pub bar: Option<u32>,
    #[schemars(
        description = "One-based, fractional beat within the bar. Tempo points only. Default 1."
    )]
    pub beat_in_bar: Option<f64>,
    #[schemars(description = "Target tempo in quarter notes per minute, 20 to 400.")]
    pub tempo: Option<f64>,
    #[schemars(description = "Incoming curve, step (default) or linear in quarter notes.")]
    pub curve: Option<String>,
    #[schemars(description = "Numerator 1 to 32 and denominator 1, 2, 4, 8 or 16.")]
    pub meter: Option<(u32, u32)>,
    #[schemars(
        description = "Meter only. Positive beat group lengths such as [2,2,3] in 7/8. Use [] to clear."
    )]
    pub groups: Option<Vec<u8>>,
    #[schemars(
        description = "Meter only. Positive accent group lengths. Use [] to follow groups."
    )]
    pub accents: Option<Vec<u8>>,
}

#[derive(Debug, Deserialize, JsonSchema, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum PluginDeviceAction {
    Add,
    Place,
    Delete,
    Replace,
    Move,
    Copy,
    Bypass,
    Preset,
    Annotate,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PluginDeviceEdit {
    pub revision: u64,
    #[schemars(
        description = "Use annotate with only instance to refresh display metadata. Requires an exact format, class ID and module fingerprint match in the current catalog."
    )]
    pub action: PluginDeviceAction,
    #[schemars(description = "Existing instance ID. Omit for add.")]
    pub instance: Option<String>,
    #[schemars(
        description = "Optional fresh ID for add, copy or replace. Generated when omitted."
    )]
    pub new_instance: Option<String>,
    #[schemars(
        description = "Destination track. Required for add and place, optional for move and copy."
    )]
    pub track: Option<String>,
    #[schemars(description = "Zero-based destination among all inserts. Defaults to the end.")]
    pub position: Option<usize>,
    #[schemars(
        description = "Processor format for add, place or replace. Choose vst3 (default), vst2 or clap. Only macOS arm64 accepts auv2 and auv3."
    )]
    pub format: Option<crate::model::plugins::PluginFormat>,
    #[schemars(
        description = "Processor ID for add, place or replace. Use the VST3 class ID (32 hex digits), nonzero VST2 uniqueID (8 hex digits), exact case-sensitive CLAP descriptor ID or Audio Unit type, subtype and manufacturer (three nonzero 8-digit hex fields, 24 digits total) from list_plugins."
    )]
    pub class_id: Option<String>,
    #[schemars(
        description = "Optional SHA-256 module fingerprint for add, place or replace. For Audio Units the digest covers registration metadata only. An unpinned device remains offline. A new pin cannot select a VST2 layout known to be unsupported."
    )]
    pub fingerprint: Option<String>,
    #[schemars(description = "Required Boolean for bypass.")]
    pub bypassed: Option<bool>,
    #[schemars(
        description = "Immutable plugin_state resource ID for preset, or initial snapshot for add or replace."
    )]
    pub preset: Option<String>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct KeymapQuery {
    pub id: Option<String>,
    #[schemars(description = "Schema 1 preset object to validate and preview instead of id.")]
    pub preset: Option<Value>,
    pub keep_switches: Option<bool>,
    #[schemars(description = "Export a stand-alone preset, including inherited bindings.")]
    pub flatten: Option<bool>,
    pub binding: Option<String>,
    pub command: Option<String>,
    #[schemars(
        description = "A keyboard shortcut, full chord or mouse gesture. Filters each list independently."
    )]
    pub key: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct KeymapWrite {
    pub settings_version: String,
    pub change: KeymapChange,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum KeymapScope {
    Both,
    Keyboard,
    Mouse,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum KeymapChange {
    #[schemars(
        description = "Create or replace a user definition. The preset object uses schema 1. Existing personal edits survive updates."
    )]
    Save {
        preset: Value,
    },
    Clone {
        id: String,
        new_id: String,
        name: String,
        inherit: Option<bool>,
    },
    Rename {
        id: String,
        name: String,
    },
    #[schemars(
        description = "Switch both inputs by default. A keyboard-only preset without a mouse base leaves mouse bindings unchanged."
    )]
    Switch {
        id: String,
        scope: Option<KeymapScope>,
        keep_switches: Option<bool>,
    },
    #[schemars(
        description = "Replace the active ordered base bindings. An empty list explicitly clears all defaults."
    )]
    Replace {
        keys: Vec<Value>,
    },
    #[schemars(
        description = "Replace the active mouse bindings by ID. An empty array explicitly clears gestures across restarts."
    )]
    ReplaceMouse {
        mouse: Vec<Value>,
    },
    #[schemars(
        description = "Revert one binding ID or all edits for the selected inputs. Defaults to keyboard."
    )]
    Reset {
        binding: Option<String>,
        scope: Option<KeymapScope>,
    },
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum VcaAction {
    Create,
    Update,
    Delete,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct VcaRequest {
    pub revision: u64,
    pub action: VcaAction,
    pub id: String,
    pub name: Option<String>,
    pub tracks: Option<Vec<String>>,
    #[schemars(range(min = -90, max = 12))]
    pub gain_db: Option<f64>,
    pub mute: Option<bool>,
    pub paused: Option<bool>,
}

// The outer command uses "op" and each separation request uses "action".
// Declare all branch keys on the closed outer object. Once "op" is gone,
// close each branch again to reject fields belonging to another action.
fn separation_schema(args: &mut Value) {
    let mut fields = serde_json::Map::new();
    let mut actions = Vec::new();
    for branch in args["oneOf"].as_array_mut().unwrap() {
        branch["additionalProperties"] = json!(false);
        let props = branch["properties"].as_object().unwrap();
        actions.push(props["action"]["const"].clone());
        for (key, value) in props {
            if key != "action" {
                fields.entry(key.as_str()).or_insert_with(|| value.clone());
            }
        }
    }
    fields.insert("action".into(), json!({"type":"string","enum":actions}));
    args["type"] = json!("object");
    args["properties"] = Value::Object(fields);
    args["required"] = json!(["action"]);
    args["additionalProperties"] = json!(false);
}

pub fn describe() -> Value {
    // Each tool is exported on its own, so it cannot reference the root schema's $defs.
    let schema = SchemaSettings::default()
        .with(|s| s.inline_subschemas = true)
        .into_generator()
        .into_root_schema_for::<Command>()
        .to_value();
    let tools = schema["oneOf"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|variant| variant["properties"]["op"]["const"] != "manage_session")
        .map(|variant| {
            let mut args = variant.clone();
            let desc = args
                .as_object_mut()
                .unwrap()
                .remove("description")
                .unwrap_or_default();
            let op = args["properties"]
                .as_object_mut()
                .unwrap()
                .remove("op")
                .unwrap();
            args["required"]
                .as_array_mut()
                .unwrap()
                .retain(|key| key != "op");
            if op["const"] == "separation" {
                separation_schema(&mut args);
            }
            json!({"name":op["const"],"description":desc,"inputSchema":args})
        })
        .collect::<Vec<_>>();
    json!({"version":1, "tools":tools})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plugin_startup_options_are_optional_and_windows_only_in_describe() {
        let manifest = describe();
        for (name, field) in [
            ("list_plugins", "include_preview"),
            ("discover_plugins", "startup"),
            ("set_plugin_paths", "check_on_startup"),
        ] {
            let tools = manifest["tools"].as_array().unwrap();
            let schema = &tools.iter().find(|tool| tool["name"] == name).unwrap()["inputSchema"];
            assert_eq!(
                schema["properties"].get(field).is_some(),
                cfg!(all(windows, target_arch = "x86_64"))
            );
            assert!(
                !schema["required"]
                    .as_array()
                    .unwrap()
                    .contains(&json!(field))
            );
        }
        assert!(matches!(
            serde_json::from_value::<Command>(json!({"op":"discover_plugins"})).unwrap(),
            Command::DiscoverPlugins {
                startup: false,
                paths_version: None
            }
        ));
        assert!(matches!(
            serde_json::from_value::<Command>(json!({
                "op":"set_plugin_paths","paths_version":"v","paths":[]
            }))
            .unwrap(),
            Command::SetPluginPaths {
                check_on_startup: None,
                discover: false,
                ..
            }
        ));
    }

    #[test]
    fn audio_unit_placement_schema_follows_platform_and_folder_schema_never_offers_it() {
        let manifest = describe();
        let schema = |name: &str| {
            manifest["tools"]
                .as_array()
                .unwrap()
                .iter()
                .find(|t| t["name"] == name)
                .unwrap()["inputSchema"]["properties"]
                .clone()
        };
        let folders =
            schema("set_plugin_paths")["paths"]["items"]["properties"]["format"]["enum"].clone();
        assert_eq!(folders, json!(["vst3", "clap", "vst2"]));
        let formats = schema("edit_plugin_device")["format"].to_string();
        for key in ["auv2", "auv3"] {
            assert_eq!(
                formats.contains(&format!("\"{key}\"")),
                cfg!(all(target_os = "macos", target_arch = "aarch64"))
            );
        }
    }

    #[test]
    fn realtime_export_schema_and_request_types() {
        let manifest = describe();
        let tool = manifest["tools"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["name"] == "queue_exports")
            .unwrap();
        let schema = &tool["inputSchema"];
        let props = &schema["properties"];
        assert_eq!(props["realtime"]["default"], false);
        assert_eq!(props["realtime"]["type"], "boolean");
        assert!(
            props["realtime_input"]["description"]
                .as_str()
                .unwrap()
                .contains("recording permission")
        );
        assert!(
            !schema["required"]
                .as_array()
                .unwrap()
                .iter()
                .any(|k| k == "realtime" || k == "realtime_input")
        );
        let mut request = json!({"op":"queue_exports","revision":4,"outputs":[{"path":"mix.wav"}]});
        let parse = |value| match serde_json::from_value::<Command>(value).unwrap() {
            Command::QueueExports(batch) => (batch.realtime, batch.realtime_input),
            _ => unreachable!(),
        };
        assert_eq!(parse(request.clone()), (false, None));
        request["realtime"] = json!(true);
        request["realtime_input"] = json!("line");
        assert_eq!(parse(request.clone()), (true, Some("line".into())));
        for (key, value) in [
            ("realtime", json!(1)),
            ("realtime_input", json!(true)),
            ("recording_ticket", json!("take")),
        ] {
            let mut invalid = request.clone();
            invalid[key] = value;
            assert!(serde_json::from_value::<Command>(invalid).is_err());
        }
    }

    #[test]
    fn hosted_freeze_catalog_requires_an_explicit_boolean_request() {
        let manifest = describe();
        let tool = manifest["tools"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["name"] == "freeze_track")
            .unwrap();
        let field = &tool["inputSchema"]["properties"]["request_plugin_hosts"];
        assert_eq!(field["type"], "boolean");
        assert_eq!(field["default"], false);
        assert!(
            field["description"]
                .as_str()
                .unwrap()
                .contains("Direct GUI or CLI")
        );
        let mut request = json!({"op":"freeze_track","revision":1,"track":"keys"});
        assert!(matches!(
            serde_json::from_value::<Command>(request.clone()).unwrap(),
            Command::FreezeTrack {
                request_plugin_hosts: false,
                ..
            }
        ));
        for wrong in [json!(1), json!("true"), Value::Null] {
            request["request_plugin_hosts"] = wrong;
            assert!(serde_json::from_value::<Command>(request.clone()).is_err());
        }
    }

    #[test]
    fn loudness_catalog_and_requests_keep_settings_on_the_batch_only() {
        let manifest = describe();
        let tool = manifest["tools"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["name"] == "queue_exports")
            .unwrap();
        let schema = &tool["inputSchema"];
        assert!(
            !schema["required"]
                .as_array()
                .unwrap()
                .contains(&json!("loudness"))
        );
        // The optional object and its two independent controls each use anyOf.
        let choices = schema["properties"]["loudness"]["anyOf"]
            .as_array()
            .unwrap();
        assert!(choices.iter().any(|choice| choice["type"] == "null"));
        let loudness = choices
            .iter()
            .find(|choice| choice["type"] == "object")
            .unwrap();
        assert_eq!(loudness["additionalProperties"], false);
        let controls = loudness["anyOf"].as_array().unwrap();
        assert_eq!(controls.len(), 2);
        for (key, min) in [("target_lufs", -70.), ("true_peak_dbtp", -20.)] {
            assert!(controls.iter().any(|control| {
                control["required"] == json!([key])
                    && control["properties"][key]["type"] == "number"
            }));
            let field = &loudness["properties"][key];
            assert_eq!(field["minimum"].as_f64(), Some(min));
            assert_eq!(field["maximum"].as_f64(), Some(0.));
        }
        let mut request = json!({"op":"queue_exports","revision":7,"outputs":[{"path":"mix.wav"}]});
        let parse = |value| match serde_json::from_value::<Command>(value).unwrap() {
            Command::QueueExports(batch) => batch.loudness,
            _ => unreachable!(),
        };
        assert_eq!(parse(request.clone()), None);
        let settings = json!({"target_lufs":-14.5, "true_peak_dbtp":-1.0});
        request["loudness"] = settings.clone();
        assert_eq!(json!(parse(request.clone())), settings);
        request["outputs"][0]["loudness"] = settings.clone();
        assert!(serde_json::from_value::<Command>(request).is_err());
        for mut other in [
            json!({"op":"export_wav","path":"mix.wav"}),
            json!({"op":"freeze_track","revision":7,"track":"keys"}),
            json!({"op":"consolidate","revision":7,"clips":["c"],"start":0,"end":1,"path":"c.wav"}),
            json!({"op":"retry_export","job":1}),
        ] {
            assert!(serde_json::from_value::<Command>(other.clone()).is_ok());
            other["loudness"] = settings.clone();
            assert!(serde_json::from_value::<Command>(other).is_err());
        }
    }

    #[test]
    fn export_catalog_exposes_defaults_and_format_limits() {
        let manifest = describe();
        let tool = manifest["tools"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["name"] == "queue_exports")
            .unwrap();
        let schema = &tool["inputSchema"];
        let props = &schema["properties"];
        assert_eq!(
            props["format"]["enum"],
            json!(["wav", "aiff", "mp3", "flac", "ogg_vorbis", "aac"])
        );
        assert_eq!(props["format"]["default"], "wav");
        assert_eq!(props["bit_depth"]["enum"], json!([16, 24, 32]));
        assert_eq!(props["bit_depth"]["default"], 16);
        let rules = &schema["allOf"];
        assert_eq!(
            rules[0]["if"]["properties"]["format"]["enum"],
            json!(["aiff", "flac"])
        );
        assert_eq!(
            rules[0]["then"]["properties"]["bit_depth"]["enum"],
            json!([16, 24])
        );
        assert_eq!(
            rules[1]["if"]["properties"]["format"]["enum"],
            json!(["mp3", "ogg_vorbis", "aac"])
        );
        assert_eq!(
            rules[1]["then"]["properties"]["bit_depth"]["enum"],
            json!([16])
        );
        assert_eq!(rules[2]["if"]["properties"]["format"]["const"], "mp3");
        assert_eq!(
            rules[2]["then"]["properties"]["sample_rate"]["enum"],
            json!([44100, 48000])
        );
        for format in ExportFormat::ALL {
            let path = format!("mix.{}", format.extensions()[0]);
            let cmd = serde_json::from_value::<Command>(json!({"op":"queue_exports","revision":1,"format":format,"outputs":[{"path":path}]})).unwrap();
            let Command::QueueExports(batch) = cmd else {
                panic!("unexpected export command")
            };
            assert_eq!(batch.format, format);
            assert_eq!(batch.bit_depth, 16);
        }
        for option in [
            json!({"format":"mp4"}),
            json!({"bit_depth":"24"}),
            json!({"encoding":"float"}),
        ] {
            let mut request =
                json!({"op":"queue_exports","revision":1,"outputs":[{"path":"mix.wav"}]});
            request
                .as_object_mut()
                .unwrap()
                .extend(option.as_object().unwrap().clone());
            assert!(serde_json::from_value::<Command>(request).is_err());
        }
    }

    #[test]
    fn catalog_describes_network_edits_and_requires_explicit_tag_deletion() {
        let manifest = describe();
        let schema = |name: &str| {
            let tool = manifest["tools"]
                .as_array()
                .unwrap()
                .iter()
                .find(|t| t["name"] == name)
                .unwrap();
            &tool["inputSchema"]
        };
        let edit = schema("edit_network");
        assert!(
            edit["required"]
                .as_array()
                .unwrap()
                .contains(&json!("network"))
        );
        let network = &edit["properties"]["network"];
        assert_eq!(network["type"], "object");
        assert_eq!(network["additionalProperties"], false);
        let node = &network["properties"]["nodes"]["items"];
        assert_eq!(node["additionalProperties"], false);
        assert_eq!(
            node["properties"]["kind"]["enum"],
            json!(["instrument", "effect", "split", "merge"])
        );
        let device = &node["properties"]["device"];
        let device = device.pointer("/anyOf/0").unwrap_or(device);
        assert_eq!(device["additionalProperties"], false);
        assert_eq!(device["properties"]["bypassed"]["type"], "boolean");
        assert!(!network.to_string().contains("$ref"));

        let tag = schema("set_snapshot_tag");
        assert!(
            tag["required"]
                .as_array()
                .unwrap()
                .contains(&json!("commit"))
        );
        assert_eq!(
            tag["properties"]["commit"]["anyOf"],
            json!([{"type":"string"},{"type":"null"}])
        );
        let mut request = json!({"op":"set_snapshot_tag","name":"mix"});
        assert!(serde_json::from_value::<Command>(request.clone()).is_err());
        for id in [json!("a".repeat(40)), Value::Null] {
            request["commit"] = id;
            assert!(serde_json::from_value::<Command>(request.clone()).is_ok());
        }
    }

    #[test]
    fn separation_schema_describes_and_decodes_each_closed_action() {
        let catalog = describe();
        let tool = catalog["tools"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["name"] == "separation")
            .unwrap();
        let schema = &tool["inputSchema"];
        let fields = schema["properties"].as_object().unwrap();
        let actions = fields["action"]["enum"].as_array().unwrap();
        let branches = schema["oneOf"].as_array().unwrap();
        assert_eq!(schema["type"], "object");
        assert_eq!(schema["additionalProperties"], false);
        assert_eq!(schema["required"], json!(["action"]));
        assert!(!fields.contains_key("op"));
        assert!(!schema.to_string().contains("\"$ref\""));
        assert_eq!(actions.len(), 8);
        assert_eq!(branches.len(), 8);
        for mut input in [
            json!({"action":"inspect","revision":1,"clip_uid":"t:c"}),
            json!({"action":"configure","executable":"fixture"}),
            json!({"action":"start","revision":1,"clip_uid":"t:c","media_generation":2,
                "fingerprint":"fixture","executable":"fixture","authorized":true}),
            json!({"action":"status","job":"one"}),
            json!({"action":"collect","job":"one"}),
            json!({"action":"audition","job":"one"}),
            json!({"action":"import","job":"one","revision":1,"stems":["vocals"]}),
            json!({"action":"cancel","job":"one"}),
        ] {
            let action = &input["action"];
            assert!(actions.contains(action));
            let branch = branches
                .iter()
                .find(|b| b["properties"]["action"]["const"] == *action)
                .unwrap();
            assert_eq!(branch["additionalProperties"], false);
            let props = branch["properties"].as_object().unwrap();
            for (key, property) in props {
                if key != "action" {
                    assert_eq!(&fields[key], property, "{action}.{key}");
                }
            }
            let required = branch["required"].as_array().unwrap();
            assert_eq!(required.len(), input.as_object().unwrap().len(), "{action}");
            for key in required {
                let name = key.as_str().unwrap();
                assert!(props.contains_key(name) && input.get(name).is_some());
            }
            let extra = if action == "start" {
                "job"
            } else {
                "authorized"
            };
            assert!(fields.contains_key(extra) && !props.contains_key(extra));
            input["op"] = json!("separation");
            assert!(matches!(
                serde_json::from_value::<Command>(input.clone()).unwrap(),
                Command::Separation(_)
            ));
            for key in required {
                let mut missing = input.clone();
                missing
                    .as_object_mut()
                    .unwrap()
                    .remove(key.as_str().unwrap());
                assert!(serde_json::from_value::<Command>(missing).is_err());
            }
            input[extra] = if extra == "job" {
                json!("one")
            } else {
                json!(true)
            };
            assert!(serde_json::from_value::<Command>(input).is_err());
        }
    }

    #[test]
    fn every_schema_dispatches() {
        let manifest = describe();
        let tools = manifest["tools"].as_array().unwrap();
        let mut names = std::collections::HashSet::new();
        for tool in tools {
            let name = tool["name"].as_str().unwrap();
            assert!(names.insert(name));
            let description = tool["description"].as_str().unwrap();
            assert!(!description.is_empty());
            let args = &tool["inputSchema"];
            assert_eq!(args["additionalProperties"], false);
            assert!(args["properties"].get("op").is_none());
            let mut request = json!({"op":name});
            for key in args["required"].as_array().unwrap() {
                let k = key.as_str().unwrap();
                let property = &args["properties"][k];
                assert!(property.is_object(), "Missing {name}.{k} schema");
                // Structured inputs need a valid variant even in a minimal request.
                match (name, k) {
                    ("edit_network", "network") => {
                        request[k] = json!({"id":"net","source":"guitar","target":null,
                            "nodes":[],"edges":[],"groups":[]});
                        serde_json::from_value::<crate::model::network::Network>(
                            request[k].clone(),
                        )
                        .unwrap()
                        .validate()
                        .unwrap();
                        continue;
                    }
                    ("separation", "action") => {
                        request[k] = json!("status");
                        request["job"] = json!("one");
                        continue;
                    }
                    ("edit_modulation", "modulation") => {
                        request[k] = json!({"nodes":[], "connections":[]});
                        continue;
                    }
                    ("set_retrospective_midi", "settings") => {
                        request[k] = json!(crate::model::retrospective::Settings::default());
                        continue;
                    }
                    ("set_key_map", "map") => {
                        request[k] = json!({"keys":[]});
                        continue;
                    }
                    ("set_keymap", "change") => {
                        request[k] = json!({"action":"reset"});
                        continue;
                    }
                    ("edit_parameter_macro", "change") => {
                        request[k] = json!({"action":"add","id":"space","name":"Space"});
                        continue;
                    }
                    ("edit_track_version", "track") => {
                        request[k] = json!("keys");
                        continue;
                    }
                    ("edit_track_version", "action") => {
                        request[k] = json!("create");
                        request["name"] = json!("Alternate");
                        continue;
                    }
                    ("edit_plugin_parameter", "change") => {
                        request[k] = json!({"action":"move_item","id":"a","position":0});
                        continue;
                    }
                    ("preview_curve_import", "input") => {
                        request[k] = json!({"format":"points","points":[]});
                        continue;
                    }
                    ("preview_curve_transform", "transform") => {
                        request[k] = json!({"kind":"staircase","points":[]});
                        continue;
                    }
                    ("export_curve", "source") => {
                        request[k] = json!("shape");
                        continue;
                    }
                    _ => {}
                }
                request[k] = match property["type"]
                    .as_str()
                    .or_else(|| property["anyOf"][0]["type"].as_str())
                    .or_else(|| property["oneOf"][0]["type"].as_str())
                    .unwrap_or_else(|| panic!("Missing type for {name}.{k}: {property}"))
                {
                    "string" => property["enum"]
                        .get(0)
                        .cloned()
                        .unwrap_or_else(|| json!("value")),
                    "array" => json!([]),
                    "object" => json!({}),
                    "boolean" => json!(true),
                    _ => json!(1),
                };
            }
            serde_json::from_value::<Command>(request)
                .unwrap_or_else(|error| panic!("Invalid minimal request for {name}: {error}"));
        }
        assert!(names.contains("set_tempo") && names.contains("describe"));
        assert!(names.contains("get_settings") && names.contains("set_settings"));
    }
}
