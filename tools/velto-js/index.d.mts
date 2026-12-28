export type Json = null | boolean | number | string | readonly Json[] | { [key: string]: Json };
type Fields = Record<string, Json>;
type Sound = "sine" | "triangle" | "saw" | "square" | "noise";

export class VeltoError extends Error {
  constructor(code: string, message: string, revision?: number);
  readonly code: string;
  readonly revision?: number;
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
  frames: number;
  written: number;
  path: string;
  error: string | null;
}

export interface Status {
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

interface Clip {
  id: string;
  uid: string;
  pattern: string;
  start: number;
  length: number;
}

export interface Parameter {
  address: string;
  track: string;
  send?: string;
  key: "gain" | "pan" | "mute" | "solo";
  unit: "dB" | "normalized" | "boolean";
  type: "number" | "boolean";
  min: number | null;
  max: number | null;
  value: number | boolean;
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

export interface CurvePoint {
  id: string;
  beat: number;
  value: number;
  curve?: "linear" | "hold" | "bezier";
  handles?: [[number, number], [number, number]];
  incoming?: number;
  step_value?: number;
}
export interface CurveSource { id: string; length: number; points: CurvePoint[] }
export interface CurveInstance {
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
  tap: "pre" | "post";
  gain_db: number;
}

export interface PluginDevice {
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

interface Track {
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

export type TimePosition = { sample_rate?: number } & (
  | { beat: number; seconds?: never; frame?: never; bar?: never; beat_in_bar?: never }
  | { seconds: number; beat?: never; frame?: never; bar?: never; beat_in_bar?: never }
  | { frame: number; beat?: never; seconds?: never; bar?: never; beat_in_bar?: never }
  | { bar: number; beat_in_bar?: number; beat?: never; seconds?: never; frame?: never }
);

export interface TimeMap {
  meters: { id: string; bar: number; meter: [number, number]; beat: number; quarter: number }[];
  tempos: { id: string; beat: number; tempo: number; curve: "step" | "linear";
            quarter: number; seconds: number }[];
}

export interface TimeChange {
  id: string;
  action: "add" | "update" | "delete";
  bar?: number;
  beat_in_bar?: number;
  tempo?: number;
  curve?: "step" | "linear";
  meter?: readonly [number, number];
}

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
  curves: { sources: CurveSource[]; instances: CurveInstance[] };
  tracks: (Track & {
    automation?: AutomationPoint[];
    line: number;
    clips: (Clip & { line: number; pattern_line: number; notes: Note[] })[];
  })[];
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

export interface Rows {
  curve_sources: { id: string; length: number; points: number };
  curve_instances: CurveInstance & { track: string; domain: CurveDomain };
  curve_points: CurvePoint & { source: string };
  parameters: Parameter;
  automation: AutomationPoint & { address: string; track: string };
  tracks: Track & { clips: number };
  clips: Clip & { track: string; notes: number };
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

export type Topic = "project" | "track" | "note" | "clip" | "selection" | "transport"
  | "focus" | "action" | "settings" | "export" | "registry" | "ui";

export interface Capabilities {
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
    }[];
    order: string[];
    latency_frames: number;
  } | null;
  ui: Fields | null;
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
type Processor = { class_id: string; fingerprint?: string };
type Placement = { track: string; position?: number };
export interface PluginDevices {
  project_id: string;
  revision: number;
  devices: (PluginDevice & {
    track: string; slot: string; position: number; format: "vst3"; plugin_id: string;
    state_version: number | null; preset: string | null; bound: boolean;
    status: "unknown" | "missing" | "unauthorized" | "unpinned" | "fingerprint_mismatch";
    load_authorized: boolean; gui_authorized: boolean;
  })[];
  unplaced: {
    instance_id: string; plugin_id: string; state_version: number;
    class_id: string | null; fingerprint: string | null;
  }[];
  presets: {
    id: string; version: string; plugin_id: string; state_version: number;
    protected: boolean; size_bytes: number;
  }[];
}
export type PluginDeviceEdit = { op: "edit_plugin_device" } & PluginDeviceChange;
export type PluginDeviceChange = (
  | ({ action: "add"; new_instance?: string; preset?: string } & Processor & Placement)
  | ({ action: "place"; instance: string } & Processor & Placement)
  | ({ action: "replace"; instance: string; new_instance?: string; preset?: string } & Processor)
  | { action: "move"; instance: string; track?: string; position?: number }
  | { action: "copy"; instance: string; new_instance?: string; track?: string; position?: number }
  | { action: "delete"; instance: string }
  | { action: "preset"; instance: string; preset: string }
  | { action: "bypass"; instance: string; bypassed: boolean }
);
export type Edit =
  | PluginDeviceEdit
  | { op: "edit_curves"; changes: CurveChange[] }
  | RoutingEdit
  | { op: "set_tempo"; tempo: number }
  | { op: "set_parameter"; address: string; value: number | boolean; record_at?: number }
  | { op: "edit_automation"; address: string; action: "add" | "update" | "delete";
      point_id?: string; beat?: number; value?: number; curve?: "linear" | "hold" }
  | { op: "edit_time_map"; changes: readonly TimeChange[] }
  | { op: "persist_project_id" }
  | { op: "set_track"; track: string; mute?: boolean; solo?: boolean; gain?: number; pan?: number }
  | {
      op: "edit_track"; action: Change; track?: string; name?: string; color?: string;
      sound?: Sound; position?: number; output?: string;
    }
  | {
      op: "edit_clip"; action: Change | "split" | "trim"; track: string; clip?: string;
      at?: number; length?: number; start?: number; bars?: number; target_track?: string; transpose?: number;
    }
  | {
      op: "edit_note"; action: Change | "quantize"; track: string; clip: string;
      note_id?: string; note_ids?: readonly string[]; index?: number; indices?: readonly number[];
      scope?: "instance" | "pattern"; start?: number; midi?: number;
      length?: number; velocity?: number; grid?: number;
    };

export interface Session {
  revision: number;
  status: Status;
}

export interface Snapshot extends Session {
  midi_ports: {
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

export interface VeltoClient {
  close(): void;
  get(): Promise<Snapshot>;
  listCapabilities(): Promise<Capabilities>;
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
  query<E extends keyof Rows, K extends keyof Rows[E] = keyof Rows[E]>(entity: E, options?: {
    filter?: Partial<Rows[E]> & (E extends "clips" | "notes" ? Region : unknown); fields?: readonly K[]; offset?: number; limit?: number;
  }): Promise<{ revision: number; items: Pick<Rows[E], K>[]; offset: number; total: number }>;

  convertTime(position: TimePosition): Promise<{
    revision: number; beat: number; bar: number; beat_in_bar: number; quarter: number;
    seconds: number; frame: number; sample_rate: number; tempo: number; meter: [number, number];
  }>;
  sampleCurve(address: string, position: { beat: number } | { note_id: string }): Promise<{
    revision: number; address: string; beat: number; seconds: number; note_id: string | null;
    domain: CurveDomain; value: number | null; instance: string | null;
    source: string | null; local_beat: number | null;
  }>;
  getParameter(address: string, beat?: number): Promise<{
    revision: number; parameter: Parameter; beat: number | null; value: number | boolean;
  }>;
  listPluginDevices(): Promise<PluginDevices>;
  editPluginDevice(revision: number, edit: PluginDeviceChange): Promise<Commit & { instance_id: string }>;
  previewTransaction(revision: number, edits: readonly Edit[]): Promise<Preview>;
  transaction(revision: number, edits: readonly Edit[]): Promise<Commit>;
  undo(revision: number): Promise<Session>;
  redo(revision: number): Promise<Session>;

  subscribeEvents(options?: {
    topics?: readonly Topic[]; exclude_origin?: string; min_interval_ms?: number;
  }): Promise<{ subscription: number; cursor: number }>;
  getChanges(options?: {
    since?: number; topics?: readonly Topic[]; subscription?: number; limit?: number;
  }): Promise<Changes>;
  unsubscribeEvents(subscription: number): Promise<{ released: number }>;
}

/** Connect to IPv4 loopback. The timeout applies to opening and to each in-flight request. */
export function connect(options?: { port?: number; timeoutMs?: number }): Promise<VeltoClient>;
