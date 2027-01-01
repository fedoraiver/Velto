export type Json = null | boolean | number | string | readonly Json[] | { [key: string]: Json };
type Fields = Record<string, Json>;
type Sound = "sine" | "triangle" | "saw" | "square" | "noise";

export class VeltoError extends Error {
  constructor(code: string, message: string, revision?: number);
  readonly code: string;
  readonly revision?: number;
}

export type MediaMode = "copy" | "symlink";

export interface CollectionOptions {
  /** A new .veltopack for packProject or an archive directory for collectProject. */
  path: string;
  /** Defaults to copy. Repeat the same mode when confirming the preview. */
  media_mode?: MediaMode;
  /** Omit to preview. Supply the returned ID to publish that exact plan. */
  preview_id?: string;
}

export interface CollectionFile {
  source: string;
  path: string;
  bytes: number;
  fingerprint: string;
}

export type CollectionResult = {
  revision: number;
  path: string;
  /** Package path for packProject. A directory export reports its internal project.velto. */
  project: string;
  preview_id: string;
  media_mode: MediaMode;
  media_bytes: number;
  files: CollectionFile[];
} & ({ created: false } | { created: true; project_id: string });

export interface ConsolidateOptions {
  /** Distinct media placement UIDs on one track, fully inside [start, end) in beats. */
  clips: readonly string[];
  start: number;
  end: number;
  path: string;
  sample_rate?: 44100 | 48000 | 96000;
}

export interface ExportJob {
  id: number;
  attempt: number;
  state: "queued" | "running" | "cancelling" | "cancelled" | "failed" | "completed";
  priority: number;
  project: string;
  revision: number;
  source: string | null;
  through_master: boolean;
  master_gain: number;
  start: number;
  end: number;
  sample_rate: number;
  format: "wav" | "aiff";
  bit_depth: 16 | 24 | 32;
  first_frame: number;
  tail_frames: number;
  frames: number;
  written: number;
  path: string;
  error: string | null;
  consolidation?: {
    freeze_track?: string;
    clips: string[];
    media_id: string;
    media_path: string;
    clip_uid: string | null;
    committed_revision: number | null;
    error: string | null;
  };
}

export interface AudioTake {
  take_id: string;
  revision: number;
  track: string;
  start: number;
  end: number;
  beat: number;
  sample_rate: number;
  frames: number;
  count_in_beats: number;
  count_in_remaining: number;
  waiting: boolean;
  ready: boolean;
}

export type AudioRecording =
  | { action: "start"; project_id: string; revision: number; input: string; track: string;
      beat: number; count_in_beats?: number; punch?: { start: number; end: number } }
  | { action: "status" }
  | { action: "stop"; take_id: string; revision: number }
  | { action: "cancel"; take_id: string };

interface AudioRecordingReply {
  start: AudioTake;
  status: { take: AudioTake | null; error: string | null; allowed: boolean; owns_input: boolean };
  stop: Commit & { media_id: string; resource_id: string; resource_version: string;
    sample_rate: number; path: string; frames: number };
  cancel: { cancelled: true; take_id: string };
}

type MidiPress = { channel: number } &
  ({ target: string; targets?: never } | { targets: readonly string[]; target?: never }) & (
    | { action: "note_on"; note: number; velocity: number }
    | { action: "chord"; notes: readonly number[]; velocity: number }
    | { action: "cc"; controller: number; value: number; release_value?: number }
    | { action: "program_change"; program: number }
    | { action: "pitch_bend" | "aftertouch"; value: number }
    | { action: "sustain" }
  );
export type MidiMessage = { source: string; time_us?: number } & (
  | { action: "panic"; window?: string; trigger_id?: never }
  | ({ window: string; trigger_id: string } & (
      | { action: "note_off"; channel?: never; target?: never; targets?: never }
      | MidiPress
    ))
);

export interface MidiTake {
  active: true;
  take_id: number;
  project_id: string;
  revision: number;
  beat: number;
  targets: { track: string; clip_uid: string }[];
  overlap: "merge" | "replace";
  count_in_beats: number;
  count_in_remaining: number;
  current_beat: number;
  waiting: boolean;
  ready: boolean;
  follow_transport: boolean;
  input_port: string | null;
  stream: number | null;
  started_us: number;
  notes: number;
  controls: number;
  messages: number;
  error: string | null;
}

interface MidiDestinations {
  project_id: string;
  revision: number;
  targets: readonly { track: string; clip_uid: string }[];
  overlap?: MidiTake["overlap"];
  count_in_beats?: number;
}
export type MidiRecording =
  | (MidiDestinations & { action: "start"; input_port?: string } & (
      | { follow_transport: true; beat?: never; time_us?: never }
      | { follow_transport?: false; beat: number; time_us?: number }
    ))
  | { action: "status" }
  | { action: "cancel"; take_id: number }
  | { action: "stop"; project_id: string; revision: number; take_id: number; time_us?: number }
  | (MidiDestinations & { action: "commit"; beat: number; time_us: number;
      loop_range?: { start: number; end: number };
      events: readonly (MidiMessage & { time_us: number })[] });

type MidiCommit = { active: false; recorded: number; controls: number } &
  (Commit | { revision: number; changed: false; count: 0 });
interface MidiRecordingReply {
  start: MidiTake;
  status: MidiTake | { active: false };
  stop: MidiCommit;
  commit: MidiCommit;
  cancel: { active: false; cancelled: true; take_id: number };
}

export interface Status {
  devices: {
    settings: { input: string | null; output: string | null };
    armed_track: string | null; monitoring: boolean; input_allowed: boolean; owns_input: boolean;
    recording_allowed: boolean; recording: AudioTake | null; recording_error: string | null;
  };
  exports: ExportJob[];
  beat: number;
  playing: boolean;
  looping: boolean;
  loop_start: number;
  loop_end: number;
  metronome: boolean;
  master_gain: number;
  peaks: [number, number];
  track_peaks: [number, number][];
  track: string | null;
  clip: string | null;
  can_undo: boolean;
  can_redo: boolean;
  undo_id: number | null;
  redo_id: number | null;
  audio_error: string | null;
  export: { path: string; frames: number; written: number; done: boolean; error: string | null } | null;
}

export interface Note {
  id: string;
  source_id: string;
  start: number;
  length: number;
  midi: number;
  velocity: number;
}

export interface MediaSource {
  id: string;
  path: string;
  duration_seconds: number | null;
  line: number;
  /** Declared by the project, never inferred from the time conversion rate. */
  sample_rate?: number;
  frames?: number;
}

/** One page of equal-width columns over [start, end) in project beats. */
export interface MediaPeaksRequest {
  clip_uid: string;
  start: number;
  end: number;
  columns: number;
  offset?: number;
  limit?: number;
  media_generation?: number;
}

export interface MediaPeaksPage extends Omit<MediaPeaksRequest, "limit"> {
  revision: number;
  media_generation: number;
  id: string;
  prepared: boolean;
  offset: number;
  next_offset: number | null;
  peaks: [number, number][];
}

export type MediaPreparation =
  | { action: "load"; id: string; path: string; fingerprint?: string }
  | { action: "unload"; id: string; path?: never; fingerprint?: never };

export type MediaPreparationResult = { revision: number; id: string } & (
  | { prepared: true; frames: number; sample_rate: number; fingerprint: string }
  | { prepared: false; frames?: never; sample_rate?: never; fingerprint?: never }
);

export type ProcessingCapability = "pitch_shift" | "time_stretch" | "warp";

export type FadeShape = "linear" | "equal_power" | "s_curve";

export interface EnvelopePoint {
  id: string;
  seconds: number;
  gain_db: number;
  curve?: "linear" | "hold";
}

export interface WarpPoint {
  id: string;
  /** Local output seconds from the playback start. */
  seconds: number;
  /** Native distance travelled in seconds. Increases even in reverse. */
  source_seconds: number;
}

type WarpTime = { seconds: number; beat?: never } | { beat: number; seconds?: never };
type WarpSource = { source_seconds: number; source_frame?: never }
  | { source_frame: number; source_seconds?: never };

/** Beat and source frame are absolute. Both seconds fields are clip-local. */
export type WarpEdit = { id: string } & (
  | ({ action: "add" } & WarpTime & WarpSource)
  | ({ action: "update" } & ((WarpTime & Partial<WarpSource>) | (Partial<WarpTime> & WarpSource)))
  | { action: "delete"; seconds?: never; beat?: never; source_frame?: never; source_seconds?: never }
);

export interface MediaProcessing {
  gain_db?: number;
  fade_in_seconds?: number;
  fade_out_seconds?: number;
  fade_in_shape?: FadeShape;
  fade_out_shape?: FadeShape;
  reverse?: boolean;
  /** Fractional semitones, -48 to 48. Keeps output duration. */
  pitch_semitones?: number;
  /** Output duration divided by native duration, 1/16 to 16. Keeps pitch. */
  stretch_ratio?: number;
  warp?: readonly WarpPoint[];
  envelope?: readonly EnvelopePoint[];
}

export interface MediaRegion extends MediaProcessing {
  source: string;
  offset_seconds: number;
  duration_seconds: number;
  extensions?: Record<string, string>;
}

export interface MediaCheck {
  revision: number;
  items: { id: string; state: "available" | "missing" | "not_file" | "inaccessible" }[];
}

interface Placement {
  id: string;
  uid: string;
  start: number;
  length: number;
}

export type Clip = Placement & { line: number; notes: Note[] } & (
  | { media: MediaRegion; pattern?: never; pattern_line?: never }
  | { media?: never; pattern: string; pattern_line: number }
);

export type PluginAddress = `plugin:${string}:${string}`;
export interface PluginCurvePoint { id: string; x: number; y: number }

export type PluginParameterChange =
  | { action: "insert_point" | "move_point"; point: PluginCurvePoint }
  | { action: "remove_point"; id: string }
  | { action: "move_item"; id: string; position: number };
export interface PluginParameterEdit {
  address: string;
  version: 1;
  binding_id: string;
  change: PluginParameterChange;
}
export type PluginParameter = {
  edit: { version: 1; binding_id: string; actions: PluginParameterChange["action"][] } | null;
  write_source?: { provider: string; source: Json; id?: string };
  address: PluginAddress;
  version: number; instance_id: string; plugin_id: string; state_version: number;
  format: PluginFormat; class_id: string; plugin_version: string;
  module_id: string | null; fingerprint: string | null; param_id: number | null;
  adapter_id: string | null; adapter_version: string | null; sha256: string | null;
  /** Mapped controller values belong to one approved worker generation. */
  generation?: number;
  part_id?: string;
  midi_channel?: number;
  output?: number;
  native_address?: PluginAddress;
  value_source?: "host_controller" | "editor_range";
  normalized_value?: number;
  fallback: string | null;
  provider: PluginFormat | "vendor_api" | "midi_cc" | "macro" | "plugin_state" | "preset_file" | "window";
  editor_generation?: number | null;
  source: Json; key: string; unit: string | null; choices: string[];
  min: number | null; max: number | null; step: number | null;
  readable: boolean; writable: boolean; undoable: boolean; realtime: boolean;
  declared_automatable: boolean; automatable: boolean;
} & (
  | { type: "number" | "integer"; value: number }
  | { type: "boolean"; value: boolean }
  | { type: "enum"; value: string }
  | { type: "string"; value: string; max_bytes: number }
  | { type: "array"; value: readonly string[]; constraints: {
      min_items: number; max_items: number; unique_ids: boolean; permutation_only: boolean;
    } }
  | { type: "curve"; value: readonly PluginCurvePoint[]; constraints: {
      min_points: number; max_points: number; x: [number, number]; y: [number, number];
      strictly_increasing: boolean; endpoints_required: boolean; unique_ids: boolean;
    } }
);

export type Parameter = BuiltinParameter | PluginParameter;
export type ParameterValue = Parameter["value"];
type ParameterAt<A extends string> = string extends A ? Parameter :
  A extends PluginAddress ? PluginParameter : BuiltinParameter;

export interface BuiltinParameter {
  address: string;
  track: string;
  send?: string;
  clip?: string;
  media_id?: string;
  key: "gain" | "pan" | "mute" | "solo" | "gain_db" | "reverse"
    | "fade_in_seconds" | "fade_out_seconds" | "fade_in_shape" | "fade_out_shape"
    | "offset_seconds" | "duration_seconds" | "envelope" | "pitch_semitones" | "stretch_ratio" | "warp";
  unit: "dB" | "normalized" | "boolean" | "seconds" | "index" | "seconds,dB"
    | "semitones" | "ratio" | "seconds,source_seconds";
  type: "number" | "boolean" | "enum" | "array";
  choices?: FadeShape[];
  min: number | null;
  max: number | null;
  value: number | boolean | FadeShape | readonly EnvelopePoint[] | readonly WarpPoint[];
  writable: boolean;
  automatable: boolean;
}

export interface AutomationPoint {
  parameter: "gain" | "pan";
  id: string;
  beat: number;
  value: number;
  curve: "linear" | "hold";
}

export type CurveEffect =
  | { op: "loop"; cycles: number }
  | { op: "invert" }
  | { op: "offset" | "smooth"; amount: number }
  | { op: "strength"; factor: number }
  | { op: "quantize_time"; beats: number }
  | { op: "quantize_value"; step: number };
export interface CurveStage { id: string; enabled: boolean; effect: CurveEffect }
export interface CurvePreset { id: string; chain: CurveStage[] }
export interface AxisLink { driver: string; axis: "time" | "value" }
export type CurveFormat = "svg" | "csv" | "json" | "txt" | "preset";
export type CurveInput =
  | { format: CurveFormat; text: string; path?: never }
  | { format: CurveFormat | "png"; path: string; text?: never }
  | { format: "points"; points: [number, number][] };
export type CurveMerge = "last" | "average" | "minimum" | "maximum";
export type CurveInterval =
  | { kind: "note"; denominator: number; modifier?: "straight" | "triplet" | "dotted" }
  | { kind: "beats" | "milliseconds"; step: number };
export type CurveFeel =
  | { kind: "straight" }
  | { kind: "swing"; amount: number }
  | { kind: "groove"; offsets: number[] };
export interface CurveAxes {
  x?: {
    grid: { kind: "regular"; interval: CurveInterval; feel?: CurveFeel } | { kind: "anchors"; beats: number[] };
    strength?: number; offset?: number; threshold?: number;
    direction?: "nearest" | "earlier" | "later"; preserve_endpoints?: boolean;
  };
  y?: {
    grid: { kind: "step"; min: number; max: number; step: number }
      | { kind: "levels"; min: number; max: number; count: number }
      | { kind: "allowed"; values: number[] }
      | { kind: "pitch_bend"; range_semitones: number; step_semitones: number };
    strength?: number;
  };
  merge?: CurveMerge;
}
export interface CurveSample { id: string; x: number; y: number }
export interface CurveConflict { kept_id: string; candidates: CurveSample[] }
export type CurveTransform = { points: CurveSample[]; merge?: CurveMerge } & (
  | ({ kind: "quantize" } & CurveAxes)
  | { kind: "resample"; interval: CurveInterval; offset?: number; interpolation?: "linear" | "hold" }
  | { kind: "staircase" }
);
export interface CurveImport {
  input: CurveInput;
  options?: CurveAxes & {
    /** PNG files only. Channels and tolerance use the 0..255 scale, min_alpha starts at 1. */
    png?: { min_alpha?: number; color?: [number, number, number]; tolerance?: number; largest_only?: boolean };
    fold?: "split" | "upper" | "lower" | "progress"; unit?: "beats" | "seconds" | "milliseconds";
    sample_step?: number; start?: number; length?: number; repeat?: number; crop?: [number, number];
    flip_x?: boolean; flip_y?: boolean; input_range?: [number, number]; range?: [number, number];
    smooth?: number; simplify?: number; blend?: { source: string; amount: number };
  };
  targets?: { path?: number; target: string; from?: number; to?: number }[];
}
export interface CurvePreview {
  input_count: number; max_error: number; max_shift: number; conflicts: CurveConflict[];
}
export interface CurveExport {
  source: string | CurveSource;
  format: CurveFormat;
  interval?: number;
  path?: string;
}
export interface CurvePoint {
  id: string;
  beat: number;
  value: number;
  curve?: "linear" | "hold" | "bezier";
  handles?: [[number, number], [number, number]];
  incoming?: number;
  step_value?: number;
  midi?: { order: number; before?: [number, number][] };
}
export interface CurveSource { id: string; length: number; points: CurvePoint[] }
export interface CurveInstance {
  link?: AxisLink;
  note_id?: string;
  chain?: CurveStage[];
  id: string;
  source: string;
  target: string;
  start: number;
  length: number;
  transform: { id: string; from: number; to: number };
}
export interface CurveDomain {
  unit: string; min: number; max: number; step: number; stepped: boolean;
}
export type CurveChange =
  | { action: "brush"; id: string; points: CurvePoint[]; amount: number;
      mode: "replace" | "add" | "subtract" | "multiply" | "minimum" | "maximum" | "mix" | "smooth" }
  | { action: "set_link"; id: string; link: AxisLink | null }
  | { action: "bind_note"; id: string; note_id: string | null }
  | { action: "set_chain"; id: string; chain: CurveStage[] }
  | { action: "linked_copy"; id: string; instance: string; transform: string; start: number }
  | { action: "bake"; id: string; source: string }
  | { action: "save_preset" | "apply_preset"; id: string; preset: string }
  | { action: "delete_preset"; preset: string }
  | { action: "add_source"; source: CurveSource }
  | { action: "add_instance"; instance: CurveInstance }
  | { action: "replace_range"; source: string; start: number; end: number; points: CurvePoint[] }
  | { action: "update_instance"; id: string; target?: string; start?: number; length?: number;
      from?: number; to?: number }
  | { action: "detach"; id: string; source: string }
  | { action: "delete_instance" | "delete_source"; id: string };
export interface SendRoute {
  id: string;
  target: string;
  tap: "pre" | "post" | `${string}:${1 | 2 | 3 | 4 | 5 | 6 | 7 | 8 | 9 | 10 | 11 | 12 | 13 | 14 | 15}`;
  gain_db: number;
}

export type PluginFormat = "vst3" | "clap" | "vst2";
export interface PluginDevice {
  format: PluginFormat;
  instance_id: string;
  class_id: string;
  fingerprint: string | null;
  bypassed: boolean;
}

export interface Insert {
  device?: PluginDevice;
  id: string;
  latency_frames: number;
}

export interface PianoKeyMap {
  /** Original MIDI numbers are unique within one track or instance map. */
  keys: readonly {
    midi: number;
    name?: string;
    color?: readonly [number, number, number];
    comment?: string;
    keyswitch?: boolean;
  }[];
}

interface Track {
  key_maps?: { track: PianoKeyMap; instances: Record<string, PianoKeyMap> };
  id: string;
  name: string;
  color: [number, number, number];
  sound: Sound;
  gain_db: number;
  pan: number;
  solo: boolean;
  mute: boolean;
  output: string | null;
  sends?: SendRoute[];
  inserts?: Insert[];
}

type ProjectPosition =
  | { beat: number; seconds?: never; frame?: never; bar?: never; beat_in_bar?: never }
  | { seconds: number; beat?: never; frame?: never; bar?: never; beat_in_bar?: never }
  | { frame: number; beat?: never; seconds?: never; bar?: never; beat_in_bar?: never }
  | { bar: number; beat_in_bar?: number; beat?: never; seconds?: never; frame?: never };

/** In convertTime, source_seconds is absolute and sample_rate only controls project frames. */
export type TimePosition = { sample_rate?: number } & (
  | (ProjectPosition & { clip?: string; local_seconds?: never; source_seconds?: never; source_frame?: never })
  | ({ clip: string; bar?: never; beat_in_bar?: never; beat?: never; seconds?: never; frame?: never } & (
      | { local_seconds: number; source_seconds?: never; source_frame?: never }
      | ({ local_seconds?: never } & WarpSource)
    ))
);

export interface MeterGrouping {
  groups: number[];
  accents: number[];
}

export interface TimeMap {
  initial_grouping: MeterGrouping;
  meters: (MeterGrouping & { id: string; bar: number; meter: [number, number]; beat: number; quarter: number })[];
  tempos: { id: string; beat: number; tempo: number; curve: "step" | "linear";
            quarter: number; seconds: number }[];
}

export interface MeterOptions {
  meter: readonly [number, number];
  groups?: readonly number[];
  accents?: readonly number[];
}

export interface TimeChange extends Partial<MeterOptions> {
  id: string;
  action: "add" | "update" | "delete";
  bar?: number;
  beat_in_bar?: number;
  tempo?: number;
  curve?: "step" | "linear";
}

export type TimeMapEdit =
  | { initial_meter: MeterOptions; changes?: readonly TimeChange[] }
  | { initial_meter?: MeterOptions; changes: readonly TimeChange[] };

interface Arrangement {
  time_map: TimeMap;
  id: string;
  id_persisted: boolean;
  title: string;
  tempo: number;
  meter: [number, number];
  bars: number;
  sections: [number, string][];
}

export interface Project extends Arrangement {
  instrument_parts?: InstrumentPart[];
  curves: { sources: CurveSource[]; instances: CurveInstance[]; presets?: CurvePreset[] };
  media?: MediaSource[];
  tracks: (Track & {
    automation?: AutomationPoint[];
    line: number;
    clips: Clip[];
    frozen_clips?: Clip[];
  })[];
}

export interface Tool {
  name: string;
  description: string;
  inputSchema: Fields & { properties?: Record<string, Json> };
}

export interface Action {
  id: string;
  name: string;
  description: string;
  category: string;
  kind: "builtin" | "macro" | "script";
  handler: string;
  inputSchema: Fields;
  permissions: string[];
  when: string;
  undo: "none" | "session" | "single" | "history" | "external" | "single_on_apply";
  apply_permissions?: string[];
  expose_to_mcp: boolean;
  shortcut?: string | null;
  panel?: Json;
}

type QueryPage<T, K extends keyof T> = {
  revision: number; offset: number; total: number;
  items: ([K] extends [never] ? T : T extends unknown ? Pick<T, K> : never)[];
};

export interface Rows {
  /** Preparation belongs to the session and is absent from project declarations. */
  media: MediaSource & { prepared: boolean };
  resources: {
    id: string; kind: string; name: string; version: string; versions: string[];
    size_bytes: number; protected: boolean; unused: boolean; users: number;
    references: Fields[]; in_source: boolean;
    recording?: boolean;
    recording_version?: string | null;
    media_versions?: {
      version: string; duration_seconds: number | null; sample_rate: number | null; frames: number | null;
    }[];
    plugin_id?: string;
    state_version?: number;
    component_bytes?: number;
    controller_bytes?: number | null;
  };
  curve_presets: CurvePreset;
  curve_sources: { id: string; length: number; points: number };
  curve_instances: CurveInstance & { track: string; domain: CurveDomain };
  curve_points: CurvePoint & { source: string };
  parameters: Parameter;
  automation: Omit<AutomationPoint, "beat" | "parameter"> & {
    address: string; track: string; parameter: "gain" | "pan" | "gain_db";
    clip?: string; seconds?: number; beat: number | null;
  };
  tracks: Track & { clips: number; frozen: boolean };
  clips: Placement & {
    track: string; notes: number; pattern: string | null;
    media_id: string | null; media: MediaRegion | null;
    /** Half-open source frame interval, null without source frame bounds. */
    source_frames: { start: number; end: number } | null;
    output_seconds: number | null;
    /** Empty for supported media, null for MIDI. */
    unsupported_processing: ProcessingCapability[] | null;
  };
  patterns: { id: string; line: number };
  notes: Note & { track: string; clip: string; clip_uid: string; pattern: string; project_start: number };
  nodes: {
    id: string; kind: "master" | "source" | "channel" | "insert"; track?: string;
    sound?: Sound; gain_db?: number; pan?: number; output?: string;
    enabled?: boolean; audible?: boolean; position?: number;
    latency_frames?: number; arrival_frames?: number; main_delay_frames?: number;
  };
  actions: Action;
}

export type Topic = "project" | "track" | "note" | "media" | "clip" | "selection" | "transport"
  | "focus" | "action" | "settings" | "export" | "registry" | "ui";

interface PluginAutomation {
  address: string; operation: "edit_curves"; unit: "normalized"; base: "host_start";
}
type PluginFormatMap<T> = Record<PluginFormat, T>;
export type SnapMode = "grid" | "relative" | "magnetic" | "continuous";

export interface Capabilities {
  time_snap: {
    settings: "desktop.snap_mode"; modes: SnapMode[]; context: string[];
    unit: "beats"; read: "ui.read"; magnet_points: number;
  };
  plugin_discovery: {
    formats: PluginFormat[]; supported: boolean; operations: string[]; native_scan: "local_confirmation";
    trusted_desktop: ("discover_plugins" | "scan_plugin" | "set_plugin_paths")[]; desktop_only: "set_plugin_paths"[];
  };
  plugin_devices: {
    formats: PluginFormat[]; operations: string[]; read: string[]; write: string[];
    instrument_parts: { channels: number; outputs: number; owner_output: 1; mixer_insert: "annotation"; external_audio_input: false };
    native_load: false; native_gui: false;
  };
  plugin_hosts: {
    formats: PluginFormatMap<{ editor: boolean; auxiliary_buses: number; requires_bridge: boolean }> & {
      vst3: { auxiliary_inputs: number; auxiliary_outputs: number };
      clap: { api: string; editor_api: "win32_embedded" | "cocoa_embedded" | "unavailable"; main: string; notes: string; offline: string; state: string; event_output: boolean };
      vst2: { editor_api: "win32_embedded" | "cocoa_embedded" | "unavailable"; auxiliary_inputs: number; auxiliary_outputs: number; requires_bridge: false };
    };
    routing: { operation: "edit_routing"; auxiliary_buses: number; auxiliary_inputs: number; auxiliary_outputs: number;
      input: string; output: string; write: string[] };
    operations: string[]; actions: string[]; native_load: "local_confirmation"; trusted_desktop: ("start" | "restart")[]; script_control: false;
  };
  plugin_editor: {
    trusted_desktop: "open"[];
    operation: "control_plugin_editor"; formats: PluginFormat[];
    clients: ("gui" | "cli")[]; requires: string[];
    actions: ("open" | "focus" | "close" | "enable_auto_save" | "disable_auto_save")[];
    auto_save: {
      formats: "vst3"[]; default: false; approval: "local_confirmation"; scope: "open_view";
      requires: string[]; triggers: ("focus_loss" | "explicit_close")[];
    };
  };
  plugin_parameters: {
    native_window: {
      provider: "window"; permission: "windows.control"; scope: "approved_vst3_editor";
      binding: "--adapter-access"; selector: "AutomationId"; pattern: "RangeValue";
      max_fields: 1; writable: false; realtime: false;
    };
    clap_automation: PluginAutomation; vst3_automation: PluginAutomation; vst2_automation: PluginAutomation;
    version: number; binding: string; address: string; types: string[]; max_edits: number;
    read: string[]; write: string[];
    edit: { operation: "edit_plugin_parameter"; version: 1 };
  };
  version: number;
  permissions: string[];
  topics: Topic[];
  conditions: string[];
  query: (keyof Rows)[];
  scopes: string[];
  limits: { page: number; edits: number; events: number; event_reads: number; script_event_page: number; concurrent_jobs: number; live_voices: number; export_jobs: number; concurrent_exports: number };
  workers: string[];
  selection: (keyof Selection)[];
  script_preview: boolean;
  piano_overlay: { action: string; permission: string; max_marks: number };
}

export interface BeatRange { start: number; end: number }

interface Region {
  tracks?: readonly string[];
  clip_uids?: readonly string[];
  range?: BeatRange | null;
}

export interface Selection extends Region {
  track?: string | null;
  clip?: string | null;
  note_ids?: readonly string[];
}

export interface Context {
  revision: number;
  project: Arrangement | null;
  transport: Status;
  selection: Required<Selection> & { notes: Rows["notes"][] };
  graph: {
    nodes: Rows["nodes"][];
    edges: {
      from: string; to: string; kind: "source" | "insert" | "output" | "send" | "sidechain";
      id?: string; tap?: SendRoute["tap"]; gain_db?: number; delay_frames?: number; enabled?: boolean;
      input_bus?: number; output_bus?: number;
    }[];
    order: string[];
    /** Independent channel node IDs per dependency level. */
    channel_levels: string[][];
    latency_frames: number;
  } | null;
  ui: (Fields & { grid?: number; snap_mode?: SnapMode; snap?: boolean; snap_bypassed?: boolean }) | null;
  trigger: { origin: string; window: Json; panel: Json };
  capabilities: Capabilities;
  events: { cursor: number };
}

export interface ActionOptions {
  preview?: boolean;
  input?: { time_us: number; source: "client" | "keyboard" | "pointer" };
  arguments?: Fields;
  revision?: number;
  selection?: Selection;
  window?: string;
  origin?: "node" | "cli" | "gui" | "client" | "mcp";
}

interface Job {
  base_revision: number;
  preview: boolean;
  edits?: Edit[];
  media?: MediaCheck | MediaPeaksPage;
  collection?: CollectionResult;
  export_jobs?: number[];
  tap_tempo?: Fields;
  change_id: number;
  id: string;
  job: number;
  revision: number;
}

export type RunningJob = Job & { state: "running" };
export type CancelledJob = Job & { state: "cancelled" };
export type FinishedJob = CancelledJob
  | (Job & { state: "completed"; logs: string[]; result: Json })
  | (Job & { state: "failed"; logs?: string[]; code: string; error: string });

type Change = "add" | "update" | "duplicate" | "delete";
export type MediaEdit =
  | ({ action: "add" | "relink"; id: string; path: string } & (
      | { duration_seconds?: number; sample_rate?: never; frames?: never }
      | { duration_seconds?: never; sample_rate: number; frames: number }
    ))
  | { action: "delete"; id: string };

type BeatLength = { length?: number; bars?: never } | { bars: number; length?: never };
type SourceOffset =
  | { offset_seconds: number; offset_frames?: never }
  | { offset_frames: number; offset_seconds?: never };
type MediaPlacement = MediaProcessing & Partial<SourceOffset> & (
  | (BeatLength & { duration_seconds?: never; duration_frames?: never })
  | { length?: never; bars?: never; duration_seconds: number; duration_frames?: never }
  | { length?: never; bars?: never; duration_frames: number; duration_seconds?: never }
);

/** Project positions are zero-based beats. Source positions use seconds or declared frames. */
export type ClipEdit = { track: string } & (
  | ({ action: "add"; start?: number; clip?: never } & (
      | ({ media_id: string } & MediaPlacement)
      | ({ media_id?: never } & BeatLength)
    ))
  | ({ clip: string } & (
      | ({ start?: number; target_track?: string } & (
          | (MediaPlacement & { transpose?: never } & (
              | { action: "update" | "duplicate"; warp_edit?: never }
              | { action: "update"; warp_edit: WarpEdit; warp?: never }
            ))
          | (BeatLength & { action: "update" | "duplicate"; transpose: number; warp_edit?: never; warp?: never;
              pitch_semitones?: never; stretch_ratio?: never })
        ))
      | { action: "delete" }
      | { action: "trim"; start: number; end: number }
      | ({ action: "split" } & (
          | { at: number; length?: never; bars?: never }
          | { length: number; at?: never; bars?: never }
          | { bars: number; at?: never; length?: never }
        ))
      | ({ action: "slip" } & SourceOffset)
      | { action: "crossfade"; other_clip: string; shape?: FadeShape }
    ))
);

type RoutingEdit = { op: "edit_routing"; track: string } & (
  | { kind: "send" | "insert"; action: "delete"; id: string }
  | ({ kind: "send"; tap?: SendRoute["tap"]; gain_db?: number } & (
    | { action: "add"; id?: string; target: string }
    | { action: "update"; id: string; target?: string }
  ))
  | ({ kind: "insert"; position?: number; latency_frames?: number } & (
    | { action: "add"; id?: string }
    | { action: "update"; id: string }
  ))
);
type Processor = { format?: PluginFormat; class_id: string; fingerprint?: string };
type DevicePlacement = { track: string; position?: number };
export interface EditorMetrics {
  width: number; height: number; dpi: number; scale: number;
  scale_status: "unrequested" | "applied" | "unsupported" | "error";
}
interface EditorStatus {
  editor_metrics: EditorMetrics | null;
  editor_open: boolean; editor_focused: boolean; text_input: boolean;
  can_auto_save: boolean; auto_save: boolean; auto_save_error: string | null;
}
interface HostGroup {
  generation: number; track: string; latency_frames: number;
}
export interface PluginCatalog {
  busy: boolean; discovered: boolean; error: string | null;
  modules: {
    format: PluginFormat; id: string; path: string; fingerprint: string | null;
    source: "file" | "module_info" | "factory" | "cache";
    scan?: {
      outcome: "success" | "timeout" | "crash" | "unsupported_layout" | "failed";
      stage: "starting" | "verifying" | "loading" | "initializing" | "factory" | "enumerating" | "checking_layout" | "unloading" | "complete" | null;
      elapsed_ms: number | null; limit_ms: number | null;
      declared_io: { inputs: number; outputs: number } | null;
    };
    classes: { cid: string; plugin_id: string; name: string; vendor: string; role: "instrument" | "effect" | "unknown" }[];
    duplicates: string[]; error: string | null;
  }[];
}
/** A control-thread snapshot. Queue counters do not establish audibility. */
export interface InstrumentSignal {
  selected_track: string | null; selected_target: boolean;
  beat: number; playing: boolean; looping: boolean; loop_start: number; loop_end: number;
  insert_enabled: boolean; any_solo: boolean;
  master_gain_db: number; master_peaks: [number, number];
  output_channels: number[] | null; audio_error: string | null;
  sources: {
    track: string; midi_channel: number; live_channel_override: number | null; output_pair: number;
    source_enabled: boolean; audible: boolean; mute: boolean; solo: boolean;
    gain_db: number; pan: number; output: string; main_enabled: boolean;
    sends: { id: string; tap: string; target: string; gain_db: number; enabled: boolean }[];
    track_peaks: [number, number] | null;
    note_count: number; notes_at_beat: number; notes_in_loop: number | null;
    first_note_beat: number | null; previous_note_end_beat: number | null;
    next_note_beat: number | null; last_note_end_beat: number | null;
  }[];
}
export interface PluginHosts {
  routing_error?: string;
  revision: number; available: boolean; busy: boolean; error: string | null;
  formats: PluginFormatMap<boolean>;
  format_diagnostics: PluginFormatMap<string | null>;
  diagnostics: Array<{
    instance: string; generation: number; retry_of: number | null; track: string; class_id: string; fingerprint: string;
    stage: "create" | "inspect" | "process" | "capture" | "restore";
    reason: string; flags: number; message: string;
  }>;
  error_kind: "approval_denied" | "startup_failed" | "host" | null;
  retired_misses: number;
  inactive: { instance: string; format: PluginFormat; track: string; diagnostic: string }[];
  hosts: (HostGroup & {
    sample_rate: number; pipeline_frames: number; misses: number;
    queued_arrangement_note_ons: number; queued_live_note_ons: number; late_output_frames: number;
    instances: (EditorStatus & {
      format: PluginFormat; plugin_id: string; editor_supported: boolean;
      plugin_version: string | null;
      declared_io: { inputs: number; outputs: number } | null;
      audio_inputs: number; audio_outputs: number;
      instance: string; class_id: string; module_id: string; fingerprint: string;
      latency_frames: number; instrument: boolean; signal?: InstrumentSignal;
      /** The infinite tail marker is 4294967295. */
      tail_frames: number;
      parameters: { id: number; title: string; steps: number; value: number; automatable: boolean; declared_automatable: boolean }[];
      state_history: "notified_gestures" | "explicit_capture" | "unavailable"; state_version: number | null;
      can_save_state: boolean;
    })[];
  })[];
  failed: (HostGroup & { restartable: boolean; instances: string[]; fallback: "dry" | "silence" })[];
}
/** One linear track routed to an existing multitimbral instrument. */
export interface InstrumentPart {
  id: string;
  instance: string;
  track: string;
  name: string;
  /** One-based, independent of the stereo output. */
  midi_channel: number;
  /** VST2 uses 1..17 and VST3 uses 1..16. The device track owns output 1. */
  output: number;
  /** Optional manual mixer assignment. */
  mixer_insert?: number;
}
export interface PluginDevices {
  parts: InstrumentPart[];
  project_id: string;
  revision: number;
  editors: Record<string, EditorStatus & {
    placement_pending: boolean; placement_error: string | null;
    generation: number; pending: boolean; auto_save_pending: boolean; error: string | null;
  }>;
  devices: (PluginDevice & {
    track: string; slot: string; position: number; plugin_id: string;
    state_version: number | null; preset: string | null; preset_version: string | null; bound: boolean;
    status: "unknown" | "missing" | "unauthorized" | "unpinned" | "fingerprint_mismatch";
    load_authorized: boolean; gui_authorized: boolean;
  })[];
  unplaced: {
    format: PluginFormat; instance_id: string; plugin_id: string; state_version: number; bound: boolean;
    preset: string; preset_version: string;
    class_id: string | null; fingerprint: string | null;
  }[];
  presets: {
    id: string; version: string; plugin_id: string; state_version: number;
    protected: boolean; size_bytes: number;
  }[];
}
export type PluginDeviceEdit = { op: "edit_plugin_device" } & PluginDeviceChange;
export type PluginDeviceChange = (
  | ({ action: "add"; new_instance?: string; preset?: string } & Processor & DevicePlacement)
  | ({ action: "place"; instance: string } & Processor & DevicePlacement)
  | ({ action: "replace"; instance: string; new_instance?: string; preset?: string } & Processor)
  | { action: "move"; instance: string; track?: string; position?: number }
  | { action: "copy"; instance: string; new_instance?: string; track?: string; position?: number }
  | { action: "delete" | "annotate"; instance: string }
  | { action: "preset"; instance: string; preset: string }
  | { action: "bypass"; instance: string; bypassed: boolean }
);
/** Compile a complete, acyclic network on one track. input and output are the boundary IDs. */
export interface MixerNetwork {
  id: string;
  source: string;
  target: string | null;
  nodes: readonly {
    id: string; name: string; kind: "instrument" | "effect" | "split" | "merge";
    device: PluginDevice | null;
  }[];
  edges: readonly { id: string; from: string; to: string }[];
  groups: readonly { id: string; name: string; nodes: readonly string[] }[];
}
export type Edit =
  | { op: "edit_network"; network: MixerNetwork }
  | ({ op: "edit_media" } & MediaEdit)
  | ({ op: "edit_clip" } & ClipEdit)
  | PluginDeviceEdit
  | { op: "set_instrument_parts"; instance: string; parts: readonly InstrumentPart[] }
  | ({ op: "edit_plugin_parameter" } & PluginParameterEdit)
  | { op: "edit_curves"; changes: CurveChange[] }
  | RoutingEdit
  | { op: "set_tempo"; tempo: number }
  | { op: "set_parameter"; address: string; value: ParameterValue; record_at?: number }
  | { op: "edit_automation"; address: string; action: "add" | "update" | "delete";
      point_id?: string; beat?: number; value?: number; curve?: "linear" | "hold" }
  | ({ op: "edit_time_map" } & TimeMapEdit)
  | { op: "persist_project_id" }
  | { op: "set_track"; track: string; mute?: boolean; solo?: boolean; gain?: number; pan?: number }
  | { op: "set_key_map"; track: string; instance?: string; map: PianoKeyMap }
  | {
      op: "edit_track"; action: Change; track?: string; name?: string; color?: string;
      sound?: Sound; position?: number; output?: string;
    }
  | {
      op: "edit_note"; action: Change | "quantize"; track: string; clip: string;
      note_id?: string; note_ids?: readonly string[]; index?: number; indices?: readonly number[];
      scope?: "instance" | "pattern"; start?: number; midi?: number;
      length?: number; velocity?: number; grid?: number;
    };

export interface HistoryReceipt {
  id: number;
  redo: boolean;
  edit: {
    operation: string; targets: string[]; count?: number; operations?: string[];
    start?: number; end?: number; tempo?: number;
  };
}
interface SourceDraft { source: string; version: number }
interface SourceRange { start: number; end: number }
export interface Session {
  revision: number;
  status: Status;
}

export interface BuildInfo {
  /** Opaque build identity shared by matching binaries. */
  id: string;
  commit: string;
  /** UTC build time. */
  built_at: string;
}

export interface ManagedSession {
  /** Present on the result of open_session. */
  reused?: boolean;
  session_id: string;
  /** Absolute path of the open .veltopack. */
  project: string;
  port: number;
  pid: number;
  build: BuildInfo;
  desktop: boolean;
  idle?: boolean;
  participants?: number;
  active?: boolean;
}

interface OpenOptions {
  /** Absolute .veltopack path. Use create: true for a new file, never to overwrite. */
  project: string;
  settings?: string;
  /** Optional external media directories. Package-owned media needs no extra grant. */
  media_dirs?: readonly string[];
}

export interface SessionManager {
  listSessions(): Promise<{ sessions: ManagedSession[] }>;
  /** Only for exclusive creation. Pass the non-enumerable credential explicitly to connect. */
  openSession(options: OpenOptions & { desktop: false; create: true; claim_owner: true }):
    Promise<ManagedSession & { desktop: false; reused: false; readonly credential: string }>;
  /** All paths must be absolute. Creation fails if the package already exists. */
  openSession(options: OpenOptions & { desktop: boolean; create: true; claim_owner?: false }):
    Promise<ManagedSession & { reused: false }>;
  openSession(options: OpenOptions & { desktop: boolean; create?: boolean; claim_owner?: false }): Promise<ManagedSession>;
  showSession(sessionId: string): Promise<ManagedSession>;
  closeSession(sessionId: string): Promise<{ session_id: string; closing: true }>;
}

/** Supply the absolute path of the trusted installation's velto-manager (macOS) or velto-manager.exe (Windows). */
export function createManager(options: { managerPath: string }): SessionManager;

export type Workspace = "shared" | "independent";
export type ParticipantRole = "owner" | "editor" | "contributor" | "reviewer" | "viewer" | "revoked";
export type ParticipantCapability = "edit" | "structure" | "propose" | "review" | "manage"
  | "files" | "plugins" | "devices" | "transport" | "undo" | "save";

export interface ParticipantGrant {
  actor_id: string;
  role: ParticipantRole;
  tracks: readonly string[];
  capabilities: readonly ParticipantCapability[];
}

export interface Participant extends ParticipantGrant {
  /** Display name only. */
  actor: string;
  client_id: string;
  workspace?: Workspace;
  following: boolean;
  following_client_id?: string | null;
  session_id?: string;
  project?: string;
}

/** Initial grant only. Locate client_id in listParticipants() for current permissions. */
export type SessionBinding = Readonly<Participant & {
  session_id: string;
  project: string;
  role: Exclude<ParticipantRole, "revoked">;
  following: false;
  /** Non-enumerable. Only issued for a fresh identity. Keep it private. */
  credential?: string;
}>;

interface ProposalInfo {
  proposal_id: string;
  revision: number;
  project_id: string;
  actor: string;
  title: string;
  count: number;
  edits: Edit[];
  preview: true;
  changed: true;
  diff: string;
  stale: boolean;
  can_accept: boolean;
  /** Managed sessions check dismissal separately, including for stale proposals. */
  can_reject?: boolean;
}

export interface DraftProposalVersion {
  version: number;
  title: string;
  shared_revision: number;
  diff: string;
}

export interface DraftProposal extends ProposalInfo, DraftProposalVersion {
  kind: "draft";
  versions: DraftProposalVersion[];
}

export type Proposal = DraftProposal | (ProposalInfo & {
  kind?: "transaction"; shared_revision?: number; version?: never; versions?: never;
});

export type DraftProposalReceipt = Pick<DraftProposal,
  "revision" | "shared_revision" | "proposal_id" | "version" | "versions"
>;

/** A workspace history entry. Its numeric ID is distinct from the string IDs in listChanges(). */
export interface WorkspaceTransaction {
  id: number;
  actor_id: string;
  name: string;
  applied: boolean;
}

export interface SnapshotCommit {
  id: string;
  message: string;
  author: string;
  committer: string;
  tags: string[];
}

export interface WorkspaceDiff {
  revision: number;
  diff: string;
  changed: boolean;
}

export type ConflictResolutions = Readonly<Record<string, "current" | "original" | { manual: string }>>;
export interface RevertResult extends WorkspaceDiff {
  conflicts: { id: string; current: string; original: string }[];
}

export interface TransactionChange {
  transaction_id: string;
  actor: string;
  revision: number;
  parameters: string[];
  objects: string[];
  dependencies: string[];
  blocked_by: string[];
  blocked_reason: string | null;
  can_undo: boolean;
}

export type RealtimeMode = "foreground" | "background" | "realtime" | "sleeping";
export interface RealtimeStatus {
  mode: RealtimeMode;
  owns_devices: boolean;
  active: boolean;
  recording: boolean;
  can_sleep: boolean;
  sleep_blocked_by: string | null;
}

export interface PackageInfo {
  path: string;
  media_mode: MediaMode;
  /** Whether the caller has unpublished changes. */
  dirty: boolean;
  error?: string | null;
  links?: Json;
}

export interface DraftInfo {
  dirty: boolean;
  base_revision: number;
  shared_revision: number;
  workspace?: Workspace;
  can_save?: boolean;
  behind?: boolean;
}

/** Use revision from the caller's view for edits, draft operations and publication. */
export interface DraftStatus extends DraftInfo {
  revision: number;
  workspace: Workspace;
  can_save: boolean;
  behind: boolean;
  actor_id: string;
  can_submit: boolean;
  isolated: boolean;
}
export type DraftResult = { revision: number; draft: DraftInfo };
export type SharedSnapshot = Pick<Snapshot, "revision" | "document">;
export type SyncResult<T extends SharedSnapshot> = Omit<T, "document"> & {
  /** Null when since matches the caller's revision. Draft metadata can still change. */
  document: T["document"] | null;
};

export interface Snapshot extends Session {
  build: BuildInfo;
  session_id?: string | null;
  package?: PackageInfo | null;
  draft: DraftInfo;
  media_generation: number;
  midi_ports: {
    desktop: boolean; auto_connect: boolean;
    remembered: { name: string; targets: string[]; reconnect: boolean }[];
    enabled: boolean; os_virtual_ports: boolean; create_virtual_port: boolean; error: string | null;
    ports: { id: string; name: string; direction: "input" | "output";
             connected: boolean; targets: string[] }[];
  };
  cursor: number;
  document: { file: string; revision: number; project: Project | null; source: string; error: string | null };
  settings: Fields;
  settings_file: string;
  settings_error: string | null;
}

/** The engine returns only these snapshot fields to a bound participant. */
export type ParticipantSnapshot = Pick<Snapshot, "revision" | "status" | "cursor" | "document" | "draft"> & {
  build: BuildInfo;
  session_id: string;
  package: Pick<PackageInfo, "dirty">;
};

interface Batch extends Session {
  changed: boolean;
  count: number;
}

export type Preview = Batch & { preview: true; project: Project; source: string };
export type Commit = Batch & { preview: false };

export interface Event {
  seq: number;
  change_id: number;
  source: string;
  operation: string;
  topic: Topic;
  origin: string;
  data: Fields;
}

export type Changes = { cursor: number; oldest: number; latest: number; truncated: boolean } & (
  | { rate_limited: true; events: [] }
  | { rate_limited: false; events: Event[] }
);

export interface KeymapBindingInput {
  id: string;
  key: string;
  command: string;
  when?: string;
  args?: Json;
  trigger?: "press" | "release" | "hold";
  tap_hold?: { layer: string; threshold_ms?: number; on_other_key?: boolean } | null;
  priority?: number;
  enabled?: boolean;
  physical?: boolean;
  label?: string;
  color?: readonly [number, number, number] | null;
}

export interface KeymapBinding extends Required<Omit<KeymapBindingInput, "tap_hold" | "color">> {
  tap_hold?: { layer: string; threshold_ms: number; on_other_key: boolean };
  color: [number, number, number] | null;
}

export interface KeymapBase { id: string; version: number }

export interface KeymapPresetInput extends KeymapBase {
  schema: 1;
  name: string;
  platform?: string;
  reference?: string;
  base?: KeymapBase | null;
  keys: readonly KeymapBindingInput[];
  /** Omit to inherit gestures. An explicit empty list clears them. */
  mouse?: readonly KeymapBindingInput[];
  mouse_removed?: readonly string[];
  mouse_clear?: boolean;
  mouse_order?: readonly string[];
  removed?: readonly string[];
  clear?: boolean;
  order?: readonly string[];
}

export interface KeymapPreset extends KeymapPresetInput {
  platform: string;
  reference: string;
  base?: KeymapBase;
  keys: KeymapBinding[];
  mouse?: KeymapBinding[];
  mouse_removed?: string[];
  mouse_order?: string[];
  removed?: string[];
  order?: string[];
}

export type KeymapQuery = {
  keep_switches?: boolean;
  flatten?: boolean;
  binding?: string;
  command?: string;
  key?: string;
} & (
  | { id: string; preset?: never }
  | { id?: never; preset?: KeymapPresetInput }
);

export interface KeymapConflict {
  binding: string;
  other: string;
  reason: "chord_prefix" | "physical_logical" | "conditional" | "priority" | "last_row";
}

export interface KeymapPreview {
  keys: KeymapBinding[];
  added: string[];
  changed: string[];
  removed: string[];
  conflicts: KeymapConflict[];
  sources: Record<string, string>;
}

export interface Keymaps {
  settings_version: string | null;
  active: string;
  active_mouse: string;
  presets: (Pick<KeymapPreset, "id" | "name" | "schema" | "version" | "reference" | "platform"> & {
    base: KeymapBase | null;
    builtin: boolean;
  })[];
  preset: KeymapPreset;
  preview: KeymapPreview;
  mouse_preview: KeymapPreview;
  mouse_unavailable: string[];
  unavailable: string[];
  keep_switches: boolean;
}

export type KeymapScope = "both" | "keyboard" | "mouse";

export type KeymapChange =
  | { action: "save"; preset: KeymapPresetInput }
  | { action: "clone"; id: string; new_id: string; name: string; inherit?: boolean }
  | { action: "rename"; id: string; name: string }
  | { action: "switch"; id: string; keep_switches?: boolean; scope?: KeymapScope }
  | { action: "replace"; keys: readonly KeymapBindingInput[] }
  | { action: "replace_mouse"; mouse: readonly KeymapBindingInput[] }
  | { action: "reset"; binding?: string; scope?: KeymapScope };

export interface VeltoClient {
  readonly binding?: SessionBinding;
  /** Disconnect only this client without requesting a managed session shutdown. */
  close(): void;
  get(): Promise<Snapshot>;
  /** Full, read-only snapshots. All ranges and offsets count UTF-8 bytes. */
  sourceLanguage(request: { method: "initialize" }): Promise<{
    protocol: number; sync: "full"; offset_encoding: "utf-8"; line_base: 1;
    max_bytes: number; max_line_bytes: number; methods: string[];
  }>;
  sourceLanguage(request: SourceDraft & { method: "open" | "change" | "diagnostics" }): Promise<{
    version: number; diagnostics: (SourceRange & { line: number; message: string })[];
  }>;
  sourceLanguage(request: SourceDraft & { method: "completion"; offset: number }): Promise<{
    version: number; items: (SourceRange & { text: string })[];
  }>;
  sourceLanguage(request: SourceDraft & { method: "hover"; offset: number }): Promise<{
    version: number; hover: (SourceRange & { signature: string; declaration_line: number | null }) | null;
  }>;
  sync(since?: number): Promise<SyncResult<Snapshot>>;
  draftStatus(): Promise<DraftStatus>;
  /** Preview or merge the latest saved version into the workspace while retaining draft edits. */
  syncWorkspace(revision: number, preview: boolean): Promise<WorkspaceDiff>;
  /** Read the published document without replacing the caller's draft. */
  sharedSnapshot(): Promise<SharedSnapshot>;
  describe(): Promise<{ version: number; tools: Tool[]; extensions: Tool[] }>;
  status(): Promise<Session & { build: BuildInfo; engine_pid: number }>;
  select(track: string, clip?: string): Promise<Session>;
  realtimeStatus(): Promise<RealtimeStatus>;
  setRealtimeMode(mode: RealtimeMode): Promise<RealtimeStatus>;
  listCapabilities(): Promise<Capabilities>;
  getKeymaps(options?: KeymapQuery): Promise<Keymaps>;
  setKeymap(settingsVersion: string, change: KeymapChange): Promise<{ settings_version: string; active: string; active_mouse: string }>;
  listActions(): Promise<{ actions: Action[]; catalog: number; error: string | null }>;
  describeAction(id: string): Promise<Action>;
  /** Scripts return a running job. Built-ins and macros return their operation result. */
  executeAction(id: string, options?: ActionOptions): Promise<RunningJob | (Record<string, unknown> & { job?: never })>;
  getActionsStatus(job?: number): Promise<{ tasks: (RunningJob | FinishedJob)[] }>;
  cancelAction(job: number): Promise<CancelledJob>;
  waitForAction(job: number): Promise<FinishedJob>;

  getContext<K extends keyof Context = keyof Context>(options?: {
    fields?: readonly K[]; window?: string; selection?: Selection;
  }): Promise<Pick<Context, K | "revision">>;
  query<K extends keyof PluginParameter = never>(entity: "parameters", options: {
    filter: Partial<PluginParameter> & ({ instance_id: string } | { address: PluginAddress });
    fields?: readonly K[]; offset?: number; limit?: number;
  }): Promise<QueryPage<PluginParameter, K>>;
  query<K extends keyof BuiltinParameter = never>(entity: "parameters", options: {
    filter: Partial<BuiltinParameter> & { track: string };
    fields?: readonly K[]; offset?: number; limit?: number;
  }): Promise<QueryPage<BuiltinParameter, K>>;
  query<E extends keyof Rows, K extends keyof Rows[E] = never>(entity: E, options?: {
    filter?: Partial<Rows[E]> & (E extends "clips" | "notes" ? Region : unknown); fields?: readonly K[]; offset?: number; limit?: number;
  }): Promise<QueryPage<Rows[E], K>>;

  reuseResource(revision: number, id: string, options?: {
    version?: string; track?: string; start?: number; instance?: string | CurveInstance;
  }): Promise<Session>;
  protectResource(revision: number, id: string, value: boolean): Promise<Session>;
  checkMedia(revision: number, id?: string): Promise<MediaCheck>;
  readMediaPeaks(revision: number, options: MediaPeaksRequest): Promise<MediaPeaksPage>;
  setAudioInput(options: { armed: false } | {
    armed: true; input: string; track: string; monitor?: boolean;
  }): Promise<{ armed_track: string | null; monitoring: boolean }>;
  audioRecording<A extends AudioRecording["action"]>(
    request: AudioRecording & { action: A }): Promise<AudioRecordingReply[A]>;
  midiRecording<A extends MidiRecording["action"]>(
    request: MidiRecording & { action: A }): Promise<MidiRecordingReply[A]>;
  midiInput(message: MidiMessage): Promise<{ released: number } | {
    repeated: boolean; trigger_id: string; channel: number; target?: string; targets?: string[];
  }>;
  /** Load with the exact project path and optional lowercase SHA-256, or unload by ID. */
  prepareMedia(revision: number, options: MediaPreparation): Promise<MediaPreparationResult>;
  /** Export an archive directory. Its internal text cannot be opened as a project. */
  collectProject(revision: number, options: CollectionOptions): Promise<CollectionResult>;
  /** Preview or confirm a new .veltopack copy without switching sessions. */
  packProject(revision: number, options: CollectionOptions): Promise<CollectionResult>;
  /** Create a new .veltopack and return its absolute path without switching sessions. */
  newFromTemplate(revision: number, id: string, path: string): Promise<{
    revision: number; created: true; project: string;
  }>;
  /** Recover into a new .veltopack without replacing the open package. */
  recoverBackup(revision: number, id: string, path: string): Promise<{ revision: number; path: string }>;
  keepDraft(revision: number): Promise<DraftResult>;
  discardDraft(revision: number): Promise<DraftResult>;
  /** Submit the caller's draft for review without publishing it. */
  submitDraft(revision: number, title: string): Promise<DraftProposal>;
  /** Publish the caller's draft to the current package. */
  savePackage(revision: number, message?: string): Promise<DraftResult & { path: string; package: PackageInfo; saved: true }>;
  relinkMediaLink(revision: number, path: string, source: string): Promise<{
    revision: number; file: CollectionFile;
  }>;
  editMedia(revision: number, options: MediaEdit | (MediaEdit & {
    action: "add"; placement: { track: string; start: number };
  })): Promise<Session>;
  consolidate(revision: number, options: ConsolidateOptions): Promise<Session & { jobs: [number] }>;
  /** The engine saves the generated media inside the current package. */
  freezeTrack(revision: number, options: {
    track: string; sample_rate?: 44100 | 48000 | 96000;
  }): Promise<Session & { jobs: [number] }>;
  thawTrack(revision: number, track: string): Promise<Session>;
  editClip(revision: number, options: ClipEdit): Promise<Session>;
  editTrack(revision: number, options: Omit<Extract<Edit, { op: "edit_track" }>, "op">): Promise<Session>;
  editNote(revision: number, options: Omit<Extract<Edit, { op: "edit_note" }>, "op">): Promise<Session>;
  setTempo(revision: number, tempo: number): Promise<Session>;
  editTimeMap(revision: number, options: TimeMapEdit): Promise<Session>;
  convertTime(position: TimePosition): Promise<{
    revision: number; beat: number; bar: number; beat_in_bar: number; quarter: number;
    seconds: number; frame: number; sample_rate: number; tempo: number; meter: [number, number];
    groups: number[]; accents: number[];
    clip?: string; local_seconds?: number; source_seconds?: number; source_frame?: number | null;
    source_sample_rate?: number | null;
  }>;
  previewCurveImport(request: CurveImport): Promise<{
    revision: number; changes: CurveChange[];
    paths: (CurvePreview & { index: number; start: number; source: CurveSource; sampled_preset: boolean })[];
  }>;
  previewCurveTransform(transform: CurveTransform): Promise<CurvePreview & {
    revision: number; points: CurveSample[]; generated_ids: string[]; interpolation: "linear" | "hold" | null;
  }>;
  exportCurve(request: CurveExport): Promise<{
    revision: number; format: CurveFormat; bytes: number;
  } & ({ text: string } | { path: string })>;
  importMidiControls(revision: number, path: string, track: string, options?: {
    beat?: number; from_beat?: number; channel?: number;
  }): Promise<Commit & { controls: number }>;
  sampleCurve(address: string, position: { beat: number; note_id?: string } | { note_id: string }): Promise<{
    revision: number; address: string; beat: number; seconds: number; note_id: string | null;
    domain: CurveDomain; value: number | boolean | FadeShape | null; instance: string | null;
    source: string | null; local_beat: number | null;
  }>;
  getParameter<A extends string>(address: A, beat?: A extends PluginAddress ? never : number): Promise<{
    revision: number; parameter: ParameterAt<A>; beat: A extends PluginAddress ? null : number | null;
    value: ParameterAt<A>["value"];
  }>;
  setParameter<A extends string>(revision: number, address: A, value: ParameterAt<A>["value"],
    recordAt?: A extends PluginAddress ? never : number): Promise<Session>;
  editPluginParameter(revision: number, edit: PluginParameterEdit): Promise<Commit>;
  listPlugins(): Promise<PluginCatalog>;
  listPluginDevices(): Promise<PluginDevices>;
  setInstrumentParts(revision: number, instance: string, parts: readonly InstrumentPart[]): Promise<Session>;
  listPluginHosts(): Promise<PluginHosts>;
  editNetwork(revision: number, network: MixerNetwork): Promise<Commit>;
  editPluginDevice(revision: number, edit: PluginDeviceChange): Promise<Commit & { instance_id: string }>;
  previewTransaction(revision: number, edits: readonly Edit[]): Promise<Preview>;
  transaction(revision: number, edits: readonly Edit[], name?: string): Promise<Commit>;
  mergeTransaction(revision: number, edits: readonly Edit[], options: {
    preview: true; base?: never;
  }): Promise<Preview & { base: string }>;
  mergeTransaction(revision: number, edits: readonly Edit[], options: {
    preview?: false; base: string;
  }): Promise<Commit>;
  /** Supply a nonblank, single-line title of up to 256 UTF-8 bytes. */
  proposeTransaction(revision: number, edits: readonly Edit[], title: string): Promise<Proposal>;
  listProposals(): Promise<{ revision: number; proposals: Proposal[] }>;
  listChanges(): Promise<{ revision: number; changes: TransactionChange[] }>;
  undoChange(revision: number, options?: { transaction_id?: string; actor?: string }): Promise<Session & {
    undone: string; history: HistoryReceipt;
  }>;
  undo(revision: number, transactionId?: number): Promise<Session & { history: HistoryReceipt }>;
  redo(revision: number, transactionId?: number): Promise<Session & { history: HistoryReceipt }>;
  listTransactions(): Promise<{ revision: number; transactions: WorkspaceTransaction[] }>;
  listCommits(): Promise<{ commits: SnapshotCommit[] }>;
  /** Applying a revert creates a draft transaction. Publication requires a separate save. */
  revertTransaction(revision: number, transactionId: number, preview: boolean,
    resolutions?: ConflictResolutions): Promise<RevertResult>;
  revertCommit(revision: number, commit: string, preview: boolean,
    resolutions?: ConflictResolutions): Promise<RevertResult>;
  /** Pass null explicitly to remove a tag. */
  setSnapshotTag(name: string, commit: string | null): Promise<Fields>;
  restoreSnapshot(revision: number, commit: string, preview: boolean): Promise<WorkspaceDiff>;

  subscribeEvents(options?: {
    topics?: readonly Topic[]; exclude_origin?: string; min_interval_ms?: number;
  }): Promise<{ subscription: number; cursor: number }>;
  getChanges(options?: {
    since?: number; topics?: readonly Topic[]; subscription?: number; limit?: number;
  }): Promise<Changes>;
  unsubscribeEvents(subscription: number): Promise<{ released: number }>;
}

export type ParticipantClient = Pick<VeltoClient,
  "close" | "describe" | "status" | "sourceLanguage" | "listCapabilities" | "getContext" | "query" |
  "getParameter" | "convertTime" | "select" | "editClip" | "editTrack" | "editNote" | "setTempo" | "editTimeMap" |
  "setParameter" | "previewTransaction" | "transaction" | "mergeTransaction" |
  "proposeTransaction" | "listProposals" | "listChanges" | "undoChange" |
  "listTransactions" | "listCommits" | "revertTransaction" | "revertCommit" | "setSnapshotTag" | "restoreSnapshot" |
  "draftStatus" | "syncWorkspace" | "sharedSnapshot" | "keepDraft" | "discardDraft" | "submitDraft"
> & {
  readonly binding: SessionBinding;
  get(): Promise<ParticipantSnapshot>;
  sync(since?: number): Promise<SyncResult<ParticipantSnapshot>>;
  /** Publish the workspace with the current grant. Check can_save in draftStatus() first. */
  savePackage(revision: number, message?: string): Promise<DraftResult>;
  /** Pass status.undo_id for the workspace, including when another actor made the edit. */
  undo(revision: number, transactionId: number): Promise<Session & { history: HistoryReceipt }>;
  /** Pass status.redo_id from the same workspace revision. */
  redo(revision: number, transactionId: number): Promise<Session & { history: HistoryReceipt }>;
  listParticipants(): Promise<{ session_id: string; participants: Participant[] }>;
  /** Omit capabilities for role defaults. An empty list explicitly clears them. */
  setParticipant(actorId: string, role: ParticipantRole, tracks?: readonly string[],
    capabilities?: readonly ParticipantCapability[]): Promise<ParticipantGrant & Partial<Participant>>;
  /** Omit clientId to follow the verified desktop. */
  followSelection(follow: boolean, clientId?: string): Promise<{ follow: boolean; client_id?: string | null }>;
  updateDraftProposal(revision: number, proposalId: string, version: number, title: string): Promise<DraftProposal>;
  withdrawDraftProposal(revision: number, proposalId: string, version: number): Promise<DraftProposalReceipt & {
    withdrawn: true; changed: false;
  }>;
  resolveProposal(revision: number, proposalId: string, accept: boolean, version?: number): Promise<
    | (DraftProposalReceipt & ({ accepted: true; changed: true } | { accepted: false; changed: false }))
    | ({ proposal_id: string; version?: never; versions?: never } &
        ((Commit & { accepted: true }) | { revision: number; accepted: false; changed: false }))
  >;
};

interface ParticipantOptions {
  port: number;
  session_id: string;
  actor: string;
  /** Per connection. Omit to let the engine choose from the current grant. */
  workspace?: Workspace;
  /** If supplied, must match the absolute .veltopack path advertised by the session. */
  project?: string;
  timeoutMs?: number;
}

/** Use connect({ ...session, actor }) for a new viewer on a dedicated socket. */
export function connect(options: ParticipantOptions & { credential?: never }): Promise<ParticipantClient & {
  readonly binding: SessionBinding & { readonly role: "viewer"; readonly credential: string };
}>;
/** Explicitly supply the private credential to restore the identity and its current grant. */
export function connect(options: ParticipantOptions & { credential?: string }): Promise<ParticipantClient>;
/** Connect to IPv4 loopback. The timeout applies to opening and to each in-flight request. */
export function connect(options?: {
  port?: number; timeoutMs?: number; session_id?: never; actor?: never; project?: never; credential?: never; workspace?: never;
}): Promise<VeltoClient>;
