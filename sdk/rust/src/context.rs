use crate::Result;
use serde::Deserialize;
use serde_json::{Map, Value};

/// The invocation ID selects an action within the package. The context owns
/// only JSON data for this call. Queries borrow strings from that data.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Context {
    pub(crate) abi: u32,
    pub(crate) id: String,
    pub(crate) args: Value,
    #[serde(rename = "context")]
    pub(crate) snapshot: Map<String, Value>,
}

/// Query additional fields through the same permission checks as typed views.
#[derive(Clone, Copy, Debug)]
#[non_exhaustive]
pub enum Field {
    Project,
    Selection,
    Events,
    Transport,
    Ui,
    Keyboard,
    Midi,
    Graph,
    Templates,
    Plugins,
    Backups,
}

impl Context {
    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn revision(&self) -> Option<u64> {
        self.snapshot.get("revision")?.as_u64()
    }

    pub fn trigger(&self) -> Option<&Value> {
        self.snapshot.get("trigger")
    }

    pub fn args<'a, T: Deserialize<'a>>(&'a self) -> Result<T> {
        T::deserialize(&self.args).map_err(|_| "Invalid action arguments.".into())
    }

    pub fn has(&self, permission: &str) -> bool {
        self.snapshot
            .get("capabilities")
            .and_then(Value::as_array)
            .is_some_and(|grants| grants.iter().any(|grant| grant == permission))
    }

    pub fn require(&self, permission: &str) -> Result<()> {
        if self.has(permission) {
            Ok(())
        } else {
            Err(format!("This action requires the {permission} permission."))
        }
    }

    /// Access the complete field, including properties added by newer hosts.
    pub fn field(&self, field: Field) -> Result<&Value> {
        let (key, permission) = match field {
            Field::Project => ("project", "project.read"),
            Field::Selection => ("selection", "selection.read"),
            Field::Events => ("events", "events.read"),
            Field::Transport => ("transport", "transport.read"),
            Field::Ui => ("ui", "ui.read"),
            Field::Keyboard => ("keyboard", "ui.read"),
            Field::Midi => ("midi", "midi.write"),
            Field::Graph => ("graph", "graph.read"),
            Field::Templates => ("templates", "templates.read"),
            Field::Plugins => ("plugins", "plugins.read"),
            Field::Backups => ("backups", "backups.read"),
        };
        self.require(permission)?;
        self.snapshot
            .get(key)
            .filter(|v| !v.is_null())
            .ok_or_else(|| format!("The {key} snapshot is unavailable for this invocation."))
    }

    pub fn query<'a, T: Deserialize<'a>>(&'a self, field: Field) -> Result<T> {
        T::deserialize(self.field(field)?)
            .map_err(|_| format!("The {field:?} snapshot does not match the requested type."))
    }

    pub fn project(&self) -> Result<Project<'_>> {
        self.query(Field::Project)
    }

    pub fn selection(&self) -> Result<Selection<'_>> {
        self.query(Field::Selection)
    }

    pub fn events(&self) -> Result<Events<'_>> {
        self.query(Field::Events)
    }

    pub fn transport(&self) -> Result<Transport> {
        self.query(Field::Transport)
    }
}

#[derive(Debug, Deserialize)]
#[non_exhaustive]
pub struct Project<'a> {
    #[serde(borrow)]
    pub id: Option<&'a str>,
    pub title: &'a str,
    pub tempo: Option<f64>,
    #[serde(default, borrow)]
    pub tracks: Vec<Track<'a>>,
}

impl Project<'_> {
    pub fn track(&self, id: &str) -> Result<&Track<'_>> {
        self.tracks
            .iter()
            .find(|track| track.id == id)
            .ok_or_else(|| "Unknown track ID in this project.".into())
    }
}

#[derive(Debug, Deserialize)]
#[non_exhaustive]
pub struct Track<'a> {
    pub id: &'a str,
    pub name: Option<&'a str>,
    pub gain_db: Option<f32>,
    pub pan: Option<f32>,
    pub mute: Option<bool>,
    pub solo: Option<bool>,
    pub output: Option<&'a str>,
}

#[derive(Debug, Deserialize)]
#[non_exhaustive]
pub struct Selection<'a> {
    #[serde(borrow)]
    pub track: Option<&'a str>,
    pub clip: Option<&'a str>,
    #[serde(default)]
    pub tracks: Vec<&'a str>,
    #[serde(default)]
    pub clip_uids: Vec<&'a str>,
    #[serde(default)]
    pub note_ids: Vec<&'a str>,
    #[serde(default)]
    pub notes: Vec<Note<'a>>,
    pub range: Option<BeatRange>,
}

/// A half-open interval in zero-based project beats.
#[derive(Debug, Deserialize)]
pub struct BeatRange {
    pub start: f64,
    pub end: f64,
}

/// One selected occurrence. Start and length are in beats.
#[derive(Debug, Deserialize)]
#[non_exhaustive]
pub struct Note<'a> {
    pub id: &'a str,
    pub source_id: &'a str,
    pub track: &'a str,
    pub clip: &'a str,
    pub clip_uid: &'a str,
    pub pattern: &'a str,
    pub start: f64,
    pub project_start: f64,
    pub length: f64,
    pub midi: u8,
    pub velocity: u8,
}

#[derive(Debug, Deserialize)]
#[non_exhaustive]
pub struct Transport {
    pub beat: f64,
    pub playing: bool,
    pub master_gain: f32,
}

/// A cursor can be available even when the host supplies no event page.
#[derive(Debug, Deserialize)]
#[non_exhaustive]
pub struct Events<'a> {
    pub cursor: u64,
    #[serde(borrow)]
    pub page: Option<EventPage<'a>>,
}

#[derive(Debug, Deserialize)]
#[non_exhaustive]
pub struct EventPage<'a> {
    pub cursor: u64,
    pub oldest: u64,
    pub latest: u64,
    pub truncated: bool,
    pub rate_limited: bool,
    #[serde(borrow)]
    pub events: Vec<Event<'a>>,
}

#[derive(Debug, Deserialize)]
#[non_exhaustive]
pub struct Event<'a> {
    pub seq: u64,
    pub change_id: u64,
    pub topic: &'a str,
    pub source: &'a str,
    pub origin: &'a str,
    pub operation: &'a str,
    /// Topic-specific payload. Some grants permit only a revision number.
    pub data: Value,
}
