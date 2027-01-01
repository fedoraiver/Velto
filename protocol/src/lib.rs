//! Wire data and a synchronous JSON client. No filesystem, audio or GUI dependency.
pub mod chain_presets;
pub mod conditions;
pub mod curve_io;
pub mod curves;
pub mod devices;
pub mod editor_surface;
pub mod editor_timeline;
pub mod history;
pub mod key_map;
pub mod keyboard;
pub mod levels;
pub mod live;
pub mod loudness;
pub mod manager;
pub mod media;
pub mod midi_chain;
pub mod midi_learn;
pub mod midi_ports;
pub mod mix_snapshots;
pub mod modulation;
pub mod mouse;
pub mod network;
pub mod note_clipboard;
pub mod parameter_macros;
pub mod parameters;
pub mod plugins;
pub mod quantize;
pub mod retrospective;
pub mod routing;
pub mod score;
pub mod separation;
pub mod session_view;
pub mod source;
pub use routing::Routing;
pub mod settings;
pub mod time_map;
pub mod time_snap;
pub mod track_groups;
pub mod track_versions;
pub mod vca;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    net::{Ipv4Addr, TcpStream},
    time::Duration,
};
use tungstenite::{Message, WebSocket};

pub const DEFAULT_PORT: u16 = 47351;
pub const ENDPOINT: &str = "/v1";
pub const MAX_EXPORT_JOBS: usize = 128;
pub const EXPORT_SAMPLE_RATES: [u32; 3] = [44100, 48000, 96000];
pub const TAP_TEMPO: &str = "velto.tap_tempo";
pub const MAX_ID_BYTES: usize = 128;
pub const MAX_COUNT_IN_BEATS: u8 = 32;

/// The identity compiled into this binary, independent of any running engine.
pub fn build_info() -> Value {
    serde_json::json!({
        "id": env!("VELTO_BUILD_ID"),
        "commit": env!("VELTO_COMMIT"),
        "built_at": env!("VELTO_BUILT_AT"),
    })
}

/// Identifier tokens in Velto project text. Compound addresses have their own grammar.
pub fn identifier(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= MAX_ID_BYTES
        && !id.as_bytes()[0].is_ascii_digit()
        && !id.starts_with('-')
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct BackupInfo {
    pub id: String,
    pub file: std::path::PathBuf,
    pub project_id: String,
    pub id_persisted: bool,
    pub revision: u64,
    pub created_ms: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct BackupSettings {
    pub enabled: bool,
    #[schemars(range(min = 1, max = 86400))]
    pub interval_seconds: u32,
    #[schemars(range(min = 1, max = 100))]
    pub keep: u16,
}

impl Default for BackupSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            interval_seconds: 300,
            keep: 10,
        }
    }
}

impl BackupSettings {
    pub fn validate(&self) -> Result<(), String> {
        if !(1..=86400).contains(&self.interval_seconds) || !(1..=100).contains(&self.keep) {
            return Err("Use a backup interval of 1-86400 seconds and keep 1-100 copies.".into());
        }
        Ok(())
    }
}

/// Shared by the command palette, CLI and MCP. The selected operation owns the tag.
pub fn command(op: &str, mut args: Value) -> Result<Value, &'static str> {
    let fields = args.as_object_mut().ok_or("Expected a JSON object")?;
    if op.trim().is_empty() || fields.contains_key("op") {
        return Err("Provide an operation name and omit op from its arguments");
    }
    fields.insert("op".into(), Value::String(op.into()));
    Ok(args)
}

pub struct Client(WebSocket<TcpStream>);

impl Client {
    pub fn connect(port: u16) -> Result<Self, String> {
        Self::connect_as(port, "client")
    }
    /// Label requests for event attribution. This is not authentication.
    pub fn connect_as(port: u16, source: &'static str) -> Result<Self, String> {
        Self::handshake(port, source).map(|(client, _)| client)
    }

    /// The challenge is public to this socket. Only a reply via the inherited
    /// desktop pipe can associate the socket with the engine's child.
    pub fn connect_desktop(port: u16) -> Result<(Self, Option<u128>), String> {
        let connected = Self::handshake(port, "desktop")?;
        #[cfg(target_os = "macos")]
        {
            let (client, _) = &connected;
            velto_local::manager::engine_parent()
                .and_then(|pid| manager::macos::check_connection(client.0.get_ref(), pid, None))
                .map_err(|_| "Cannot verify the desktop's parent engine.")?;
        }
        Ok(connected)
    }

    fn handshake(port: u16, source: &'static str) -> Result<(Self, Option<u128>), String> {
        use tungstenite::client::IntoClientRequest;
        let addr = (Ipv4Addr::LOCALHOST, port);
        let s = TcpStream::connect_timeout(&addr.into(), Duration::from_secs(1))
            .map_err(|e| format!("127.0.0.1:{port} · {e}"))?;
        let timeout = Some(Duration::from_secs(8));
        s.set_nodelay(true).map_err(|e| e.to_string())?;
        s.set_read_timeout(timeout).map_err(|e| e.to_string())?;
        s.set_write_timeout(timeout).map_err(|e| e.to_string())?;
        let url = format!("ws://127.0.0.1:{port}{ENDPOINT}");
        let mut request = url.into_client_request().map_err(|e| e.to_string())?;
        request.headers_mut().insert(
            "velto-client",
            source.parse().map_err(|_| "Invalid client label")?,
        );
        let (mut ws, response) = tungstenite::client(request, s).map_err(|e| e.to_string())?;
        ws.set_config(|cfg| cfg.max_frame_size = cfg.max_message_size);
        let challenge = response
            .headers()
            .get(keyboard::editor::DESKTOP_CHALLENGE)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| u128::from_str_radix(value, 16).ok());
        Ok((Client(ws), challenge))
    }

    pub fn request(&mut self, request: Value) -> Result<Value, String> {
        // File operations and ARA edits can verify large resources synchronously.
        // An ARA checkpoint alone can outlast the usual eight-second socket timeout.
        // Keep status polling and subsequent requests on their ordinary budget.
        if matches!(
            request["op"].as_str(),
            Some(
                "collect_project"
                    | "pack_project"
                    | "save_package"
                    | "relink_media_link"
                    | "edit_ara_clip"
                    | "list_chain_presets"
                    | "save_chain_preset"
                    | "preview_chain_preset"
                    | "apply_chain_preset"
            )
        ) || (request["op"] == "execute_action"
            && matches!(
                request["id"].as_str(),
                Some(
                    "velto.collect_project"
                        | "velto.list_chain_presets"
                        | "velto.save_chain_preset"
                        | "velto.preview_chain_preset"
                        | "velto.apply_chain_preset"
                )
            ))
        {
            let socket = self.0.get_ref();
            let previous = socket.read_timeout().map_err(|e| e.to_string())?;
            socket
                .set_read_timeout(Some(Duration::from_secs(300)))
                .map_err(|e| e.to_string())?;
            let result = self.exchange(request);
            let _ = self.0.get_ref().set_read_timeout(previous);
            return result;
        }
        self.exchange(request)
    }

    fn exchange(&mut self, request: Value) -> Result<Value, String> {
        self.0
            .send(Message::text(request.to_string()))
            .map_err(|e| e.to_string())?;
        loop {
            match self.0.read().map_err(|e| e.to_string())? {
                Message::Text(t) => return serde_json::from_str(&t).map_err(|e| e.to_string()),
                Message::Close(_) => return Err("Connection closed".into()),
                _ => (),
            }
        }
    }
}

#[cfg(test)]
mod client_tests;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Document {
    pub file: String,
    pub revision: u64,
    pub project: Option<Project>,
    pub source: String,
    pub error: Option<String>,
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct Status {
    pub beat: f64,
    pub playing: bool,
    pub looping: bool,
    pub metronome: bool,
    pub loop_start: f64,
    /// Zero follows the project end, including after a length change.
    pub loop_end: f64,
    /// Stereo bus gain in dB, shared by preview and offline render.
    pub master_gain: f32,
    pub peaks: [f32; 2],
    /// Stereo peaks in project track order, before applying the master gain.
    pub track_peaks: Vec<[f32; 2]>,
    /// Node outputs followed by effective targets in connection order.
    #[serde(default)]
    pub modulation: Vec<f32>,
    /// Session records by stable ID, independent of the live peak bars.
    pub levels: levels::Levels,
    pub export: Option<ExportStatus>,
    #[serde(default)]
    pub exports: Vec<ExportJob>,
    pub track: Option<String>,
    pub clip: Option<String>,
    pub can_undo: bool,
    pub can_redo: bool,
    /// Creation revisions of the top steps within this project session.
    #[serde(default)]
    pub undo_id: Option<u64>,
    #[serde(default)]
    pub redo_id: Option<u64>,
    pub audio_error: Option<String>,
    #[serde(default)]
    pub devices: devices::DeviceStatus,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExportStatus {
    pub path: String,
    pub frames: u64,
    pub written: u64,
    pub done: bool,
    pub error: Option<String>,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ExportFormat {
    #[default]
    Wav,
    Aiff,
    Mp3,
    Flac,
    #[serde(rename = "ogg_vorbis")]
    OggVorbis,
    Aac,
}

impl ExportFormat {
    pub const ALL: [Self; 6] = [
        Self::Wav,
        Self::Aiff,
        Self::Mp3,
        Self::Flac,
        Self::OggVorbis,
        Self::Aac,
    ];

    pub fn is_lossy(self) -> bool {
        matches!(self, Self::Mp3 | Self::OggVorbis | Self::Aac)
    }

    pub fn sample_rates(self) -> &'static [u32] {
        match self {
            Self::Mp3 => &[44100, 48000],
            _ => &EXPORT_SAMPLE_RATES,
        }
    }

    /// Lossy codecs accept only the request default and encode floating-point
    /// input directly. PCM and FLAC use signed integers or IEEE float (WAV 32).
    pub fn bit_depths(self) -> &'static [u8] {
        match self {
            Self::Wav => &[16, 24, 32],
            Self::Aiff | Self::Flac => &[16, 24],
            Self::Mp3 | Self::OggVorbis | Self::Aac => &[16],
        }
    }

    pub fn extensions(self) -> &'static [&'static str] {
        match self {
            Self::Wav => &["wav"],
            Self::Aiff => &["aiff", "aif"],
            Self::Mp3 => &["mp3"],
            Self::Flac => &["flac"],
            Self::OggVorbis => &["ogg"],
            Self::Aac => &["aac"],
        }
    }

    pub fn matches_path(self, path: &std::path::Path) -> bool {
        path.extension().is_some_and(|ext| {
            self.extensions()
                .iter()
                .any(|suffix| ext.eq_ignore_ascii_case(suffix))
        })
    }
}

pub fn default_export_bit_depth() -> u8 {
    16
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExportState {
    Queued,
    Running,
    Cancelling,
    Cancelled,
    Failed,
    Completed,
}

impl ExportState {
    pub fn finished(self) -> bool {
        matches!(self, Self::Cancelled | Self::Failed | Self::Completed)
    }
}

/// A selection frozen by UID. Publication and project replacement can succeed independently.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Consolidation {
    /// For a track freeze, clips names the retained instrument placements.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub freeze_track: Option<String>,
    pub clips: Vec<String>,
    pub media_id: String,
    pub media_path: String,
    pub clip_uid: Option<String>,
    pub committed_revision: Option<u64>,
    pub error: Option<String>,
}

/// One file in the session queue. Frame offsets are absolute, written is relative.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExportJob {
    pub id: u64,
    pub attempt: u32,
    pub state: ExportState,
    pub priority: i8,
    pub project: String,
    pub revision: u64,
    #[serde(default)]
    pub realtime: bool,
    #[serde(default)]
    pub realtime_input: Option<String>,
    pub source: Option<String>,
    pub through_master: bool,
    pub master_gain: f32,
    pub start: f64,
    pub end: f64,
    pub sample_rate: u32,
    pub format: ExportFormat,
    pub bit_depth: u8,
    pub first_frame: u64,
    pub tail_frames: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub loudness: Option<loudness::ExportLoudness>,
    pub frames: u64,
    pub written: u64,
    pub path: String,
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub consolidation: Option<Consolidation>,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Sound {
    Sine,
    Triangle,
    Saw,
    Square,
    Noise,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct Project {
    /// Stable for this open document. Persist the ID before storing references across sessions.
    pub id: String,
    pub id_persisted: bool,
    pub title: String,
    pub tempo: f64,
    pub meter: (u32, u32),
    pub bars: u32,
    #[serde(default)]
    pub time_map: time_map::TimeMap,
    #[serde(default)]
    pub curves: curves::Curves,
    pub sections: Vec<(u32, String)>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub media: Vec<media::Source>,
    /// Logical instrument tracks share one physical processor and checkpoint.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub instrument_parts: Vec<plugins::InstrumentPart>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mix_snapshots: Vec<mix_snapshots::Snapshot>,
    #[serde(default)]
    pub modulation: modulation::Modulation,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub vcas: Vec<vca::Vca>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub parameter_macros: Vec<parameter_macros::ParameterMacro>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub track_groups: Vec<track_groups::TrackGroup>,
    pub tracks: Vec<Track>,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct Track {
    pub id: String,
    /// Assigned on first capture. Track copies must not inherit it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mix_uid: Option<String>,
    #[serde(default, skip_serializing_if = "key_map::Maps::is_empty")]
    pub key_maps: key_map::Maps,
    #[serde(default)]
    pub midi_chain: Vec<midi_chain::Processor>,
    /// One-based note channel for arrangement controls and Standard MIDI File exchange.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub midi_channel: Option<u8>,
    pub name: String,
    pub color: [u8; 3],
    pub sound: Sound,
    pub gain_db: f32,
    pub pan: f32,
    pub mute: bool,
    pub solo: bool,
    pub output: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sends: Vec<routing::SendRoute>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub inserts: Vec<routing::Insert>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub automation: Vec<parameters::Point>,
    /// Inactive pattern placements. Only `clips` feeds playback and export.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub frozen_clips: Vec<Clip>,
    /// Active placements stay in clips. Other versions retain their own placements.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub versions: Vec<track_versions::TrackVersion>,
    pub clips: Vec<Clip>,
    pub line: usize,
}

impl Track {
    /// Resource references and identity allocation include inactive placements.
    pub fn all_clips(&self) -> impl Iterator<Item = &Clip> {
        self.clips
            .iter()
            .chain(&self.frozen_clips)
            .chain(self.inactive_clips())
    }
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct Clip {
    /// Project-wide placement identity, retained when moving to a different track.
    pub uid: String,
    pub id: String,
    /// Present for a media placement. Only MIDI clips have pattern fields.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub media: Option<media::Region>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub pattern: String,
    pub line: usize,
    #[serde(default, skip_serializing_if = "media::no_pattern")]
    pub pattern_line: usize,
    pub start: f64,
    pub length: f64,
    pub notes: Vec<Note>,
}

#[derive(Serialize, Deserialize, Debug, Default, Clone, PartialEq)]
pub struct Note {
    /// Opaque identity of this occurrence, including its placement and repeat.
    pub id: String,
    /// Opaque identity of the underlying pattern event shared by occurrences.
    pub source_id: String,
    pub start: f64,
    pub length: f64,
    pub midi: u8,
    pub velocity: u8,
}

/// A read-only piano roll annotation, positioned in project beats.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PianoMark {
    pub start: f64,
    pub length: f64,
    pub midi: u8,
    pub rgba: [u8; 4],
}

pub const MAX_PIANO_MARKS: usize = 256;

/// Half-open interval in zero-based project beats, shared by both editors and the engine.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BeatRange {
    pub start: f64,
    pub end: f64,
}

impl BeatRange {
    // A decimal beat can round differently after converting a one-based bar:beat
    // position or adding a duration. Do not create a second sliver at such a cut.
    pub fn same_beat(a: f64, b: f64) -> bool {
        (a - b).abs() <= 8. * f64::EPSILON * a.abs().max(b.abs()).max(1.)
    }

    pub fn within(self, length: f64) -> bool {
        0. <= self.start
            && self.start < self.end
            && self.end <= length
            && !Self::same_beat(self.start, self.end)
    }

    pub fn overlaps(self, start: f64, length: f64) -> bool {
        start < self.end
            && start + length > self.start
            && !Self::same_beat(start, self.end)
            && !Self::same_beat(start + length, self.start)
    }
}

impl Project {
    pub fn beats(&self) -> f64 {
        self.bar_start(self.bars + 1)
    }
    /// Duration of the initial beat at the header tempo. Use seconds_at for positions.
    pub fn seconds_per_beat(&self) -> f64 {
        60.0 / self.tempo * 4.0 / f64::from(self.meter.1)
    }
    pub fn audibility(&self) -> Vec<bool> {
        self.routing()
            .map(|r| r.channels)
            .unwrap_or_else(|_| vec![false; self.tracks.len()])
    }

    pub fn audible(&self, track: &Track) -> bool {
        self.tracks
            .iter()
            .position(|t| t.id == track.id)
            .is_some_and(|i| self.audibility()[i])
    }
}
