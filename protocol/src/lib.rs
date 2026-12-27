//! Wire data and a synchronous JSON client. No filesystem, audio or GUI dependency.
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    net::{Ipv4Addr, TcpStream},
    time::Duration,
};
use tungstenite::{Message, WebSocket};

pub const DEFAULT_PORT: u16 = 47351;
pub const ENDPOINT: &str = "/v1";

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
        let addr = (Ipv4Addr::LOCALHOST, port);
        let s = TcpStream::connect_timeout(&addr.into(), Duration::from_secs(1))
            .map_err(|e| format!("127.0.0.1:{port} · {e}"))?;
        let timeout = Some(Duration::from_secs(8));
        s.set_nodelay(true).map_err(|e| e.to_string())?;
        s.set_read_timeout(timeout).map_err(|e| e.to_string())?;
        s.set_write_timeout(timeout).map_err(|e| e.to_string())?;
        let url = format!("ws://127.0.0.1:{port}{ENDPOINT}");
        let (mut ws, _) = tungstenite::client(url.as_str(), s).map_err(|e| e.to_string())?;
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
    pub track: Option<String>,
    pub clip: Option<String>,
    pub can_undo: bool,
    pub can_redo: bool,
    pub audio_error: Option<String>,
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
    pub title: String,
    pub tempo: f64,
    pub meter: (u32, u32),
    pub bars: u32,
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
    pub clips: Vec<Clip>,
    pub line: usize,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct Clip {
    pub id: String,
    pub pattern: String,
    pub line: usize,
    pub pattern_line: usize,
    pub start: f64,
    pub length: f64,
    pub notes: Vec<Note>,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy)]
pub struct Note {
    pub start: f64,
    pub length: f64,
    pub midi: u8,
    pub velocity: u8,
}

impl Project {
    pub fn beats(&self) -> f64 {
        f64::from(self.bars * self.meter.0)
    }
    pub fn seconds_per_beat(&self) -> f64 {
        60.0 / self.tempo * 4.0 / f64::from(self.meter.1)
    }
    pub fn audible(&self, track: &Track) -> bool {
        !track.mute && (track.solo || !self.tracks.iter().any(|t| t.solo))
    }
}
