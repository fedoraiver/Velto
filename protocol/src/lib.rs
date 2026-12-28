//! Wire data and a synchronous JSON client. No filesystem, audio or GUI dependency.
pub mod conditions;
pub mod curve_io;
pub mod curves;
pub mod devices;
pub mod keyboard;
pub mod live;
pub mod midi_ports;
pub mod parameters;
pub mod plugins;
pub mod quantize;
pub mod time_map;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::{BTreeSet, HashMap},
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
        let (mut ws, _) = tungstenite::client(request, s).map_err(|e| e.to_string())?;
        ws.set_config(|cfg| cfg.max_frame_size = cfg.max_message_size);
        Ok(Client(ws))
    }

    pub fn request(&mut self, request: Value) -> Result<Value, String> {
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
    pub export: Option<ExportStatus>,
    #[serde(default)]
    pub exports: Vec<ExportJob>,
    pub track: Option<String>,
    pub clip: Option<String>,
    pub can_undo: bool,
    pub can_redo: bool,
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
}

impl ExportFormat {
    pub const ALL: [Self; 2] = [Self::Wav, Self::Aiff];

    /// 16 and 24 mean signed PCM. 32 always means IEEE float.
    pub fn bit_depths(self) -> &'static [u8] {
        match self {
            Self::Wav => &[16, 24, 32],
            Self::Aiff => &[16, 24],
        }
    }

    pub fn extensions(self) -> &'static [&'static str] {
        match self {
            Self::Wav => &["wav"],
            Self::Aiff => &["aiff", "aif"],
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

/// One file in the session queue. Frame offsets are absolute, written is relative.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExportJob {
    pub id: u64,
    pub attempt: u32,
    pub state: ExportState,
    pub priority: i8,
    pub project: String,
    pub revision: u64,
    pub source: Option<String>,
    pub through_master: bool,
    pub master_gain: f32,
    pub start: f64,
    pub end: f64,
    pub sample_rate: u32,
    #[serde(default)]
    pub format: ExportFormat,
    #[serde(default = "default_export_bit_depth")]
    pub bit_depth: u8,
    pub first_frame: u64,
    pub frames: u64,
    pub written: u64,
    pub path: String,
    pub error: Option<String>,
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
    pub tracks: Vec<Track>,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct Track {
    pub id: String,
    pub name: String,
    pub color: [u8; 3],
    pub sound: Sound,
    pub gain_db: f32,
    pub pan: f32,
    pub mute: bool,
    pub solo: bool,
    pub output: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub automation: Vec<parameters::Point>,
    pub clips: Vec<Clip>,
    pub line: usize,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct Clip {
    /// Project-wide placement identity, retained when moving to a different track.
    pub uid: String,
    pub id: String,
    pub pattern: String,
    pub line: usize,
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
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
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

/// Indices refer to project tracks. The engine compiles the resolved edges
/// into DSP nodes. Clients can use the same solo and mute rules for display.
pub struct Routing {
    pub outputs: Vec<Option<usize>>,
    pub order: Vec<usize>,
    pub sources: Vec<bool>,
    pub channels: Vec<bool>,
}

impl Project {
    pub fn beats(&self) -> f64 {
        self.bar_start(self.bars + 1)
    }
    /// Duration of the initial beat at the header tempo. Use seconds_at for positions.
    pub fn seconds_per_beat(&self) -> f64 {
        60.0 / self.tempo * 4.0 / f64::from(self.meter.1)
    }
    pub fn routing(&self) -> Result<Routing, (usize, String)> {
        let tracks = &self.tracks;
        let ids: HashMap<_, _> = tracks
            .iter()
            .enumerate()
            .map(|(i, t)| (t.id.as_str(), i))
            .collect();
        let mut outputs = Vec::with_capacity(tracks.len());
        let mut dependencies = vec![0usize; tracks.len()];
        for t in tracks {
            outputs.push(match t.output.as_deref() {
                None => None,
                Some(id) => {
                    let &target = ids
                        .get(id)
                        .ok_or_else(|| (t.line, format!("Unknown output track '{id}'.")))?;
                    dependencies[target] += 1;
                    Some(target)
                }
            });
        }
        // Break ties by stable identity so floating-point summation is
        // deterministic when the arrangement view is reordered.
        let mut ready: BTreeSet<_> = tracks
            .iter()
            .enumerate()
            .filter(|(i, _)| dependencies[*i] == 0)
            .map(|(i, t)| (&t.id, i))
            .collect();
        let mut order = Vec::with_capacity(tracks.len());
        while let Some((_, i)) = ready.pop_first() {
            order.push(i);
            if let Some(target) = outputs[i] {
                dependencies[target] -= 1;
                if dependencies[target] == 0 {
                    ready.insert((&tracks[target].id, target));
                }
            }
        }
        if let Some(i) = dependencies.iter().position(|&n| n > 0) {
            let t = &tracks[i];
            return Err((
                t.line,
                format!("Output routing creates a cycle at '{}'.", t.id),
            ));
        }
        let solo = tracks.iter().any(|t| t.solo);
        let mut to_master = vec![true; tracks.len()];
        let mut sources = vec![false; tracks.len()];
        for &i in order.iter().rev() {
            to_master[i] = !tracks[i].mute && outputs[i].is_none_or(|target| to_master[target]);
            sources[i] = to_master[i]
                && (!solo || tracks[i].solo || outputs[i].is_some_and(|target| sources[target]));
        }
        // A soloed source keeps its destination buses open without unmuting
        // their own instruments or other sources feeding the same buses.
        let mut channels = sources.clone();
        for &i in &order {
            if channels[i]
                && let Some(target) = outputs[i]
            {
                channels[target] = true;
            }
        }
        Ok(Routing {
            outputs,
            order,
            sources,
            channels,
        })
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
