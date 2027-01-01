//! A VCA controls post-fader level. It has no audio ports or track edit links.
use crate::{
    BeatRange, Project,
    parameters::{Curve, Definition, Kind, ParameterValue, Point, Provider},
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub const MIN_DB: f64 = -90.;
pub const MAX_DB: f64 = 12.;
pub const MAX_VCAS: usize = 1024;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Vca {
    pub id: String,
    pub name: String,
    pub tracks: Vec<String>,
    pub gain_db: f64,
    pub mute: bool,
    pub paused: bool,
    pub automation: Vec<Point>,
    pub line: usize,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum VcaEdit {
    #[schemars(
        description = "Create an independent VCA. Use a unique ID and distinct track IDs. A track can belong to one VCA. Gain is a post-fader offset in dB (-90 to +12, default 0)."
    )]
    Create {
        id: String,
        name: String,
        #[serde(default)]
        tracks: Vec<String>,
        #[serde(default)]
        #[schemars(range(min = -90, max = 12))]
        gain_db: f64,
        #[serde(default)]
        mute: bool,
        #[serde(default)]
        paused: bool,
    },
    #[schemars(
        description = "Change only supplied fields. Tracks replaces the full membership, including [] to clear it. Mute silences post-fader output. Pause bypasses both mute and gain without losing automation or membership."
    )]
    Update {
        id: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        tracks: Option<Vec<String>>,
        #[serde(skip_serializing_if = "Option::is_none")]
        #[schemars(range(min = -90, max = 12))]
        gain_db: Option<f64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        mute: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        paused: Option<bool>,
    },
    #[schemars(
        description = "Remove a VCA, its bindings and its own gain points. Retain member tracks, fader values, automation and routing."
    )]
    Delete { id: String },
}

impl Vca {
    pub fn contains(&self, track: &str) -> bool {
        self.tracks.iter().any(|id| id == track)
    }

    pub fn gain_address(&self) -> String {
        format!("vca:{}:gain", self.id)
    }

    /// A point takes over at its beat. The last value holds until playback stops.
    pub fn automated_db(&self, beat: f64) -> Option<f64> {
        let points = &self.automation;
        let i = points.partition_point(|p| p.beat < beat || BeatRange::same_beat(p.beat, beat));
        let a = points.get(i.checked_sub(1)?)?;
        if a.curve == Curve::Linear
            && let Some(b) = points.get(i)
        {
            let t = ((beat - a.beat) / (b.beat - a.beat)).clamp(0., 1.);
            return Some(a.value + (b.value - a.value) * t);
        }
        Some(a.value)
    }

    /// None is exact silence. Zero dB is unity, including while paused.
    pub fn offset_db(&self, beat: Option<f64>) -> Option<f64> {
        if self.paused {
            return Some(0.);
        }
        if self.mute {
            return None;
        }
        Some(
            beat.and_then(|b| self.automated_db(b))
                .unwrap_or(self.gain_db),
        )
    }
}

pub fn resolve<'a>(project: &'a Project, address: &str) -> Option<(&'a Vca, &'static str)> {
    let (id, key) = address.strip_prefix("vca:")?.split_once(':')?;
    let key = KEYS.into_iter().find(|&field| field == key)?;
    Some((project.vcas.iter().find(|v| v.id == id)?, key))
}

const KEYS: [&str; 3] = ["gain", "mute", "paused"];

fn definition(vca: &Vca, key: &str) -> Definition {
    let gain = key == "gain";
    Definition {
        key: key.into(),
        provider: Provider::Vca,
        source: json!({"id":vca.id}),
        kind: if gain { Kind::Scalar } else { Kind::Boolean },
        unit: Some(if gain { "dB" } else { "boolean" }.into()),
        min: gain.then_some(MIN_DB),
        max: gain.then_some(MAX_DB),
        step: None,
        choices: Vec::new(),
        readable: true,
        writable: true,
        automatable: gain,
        realtime: false,
        undoable: true,
    }
}

fn describe(vca: &Vca, key: &str) -> Value {
    let value = match key {
        "gain" => json!(vca.gain_db),
        "mute" => json!(vca.mute),
        _ => json!(vca.paused),
    };
    let mut row = definition(vca, key).describe(format!("vca:{}:{key}", vca.id), Some(value));
    row["vca"] = json!(vca.id);
    row
}

pub fn parameters(project: &Project) -> Vec<Value> {
    project
        .vcas
        .iter()
        .flat_map(|v| KEYS.map(|key| describe(v, key)))
        .collect()
}

pub fn parameter(project: &Project, address: &str) -> Option<Value> {
    let (vca, key) = resolve(project, address)?;
    Some(describe(vca, key))
}

pub fn automation(project: &Project) -> impl Iterator<Item = Value> + '_ {
    project.vcas.iter().flat_map(|vca| {
        vca.automation.iter().map(move |point| {
            let mut row = json!(point);
            row["vca"] = json!(vca.id);
            row["address"] = json!(vca.gain_address());
            row
        })
    })
}

/// The requested parameter is independent of the pause and mute switches.
pub fn at(project: &Project, address: &str, beat: f64) -> Option<f64> {
    let (vca, "gain") = resolve(project, address)? else {
        return None;
    };
    (0.0..=project.beats())
        .contains(&beat)
        .then(|| vca.automated_db(beat).unwrap_or(vca.gain_db))
}

pub fn set_parameter(
    project: &Project,
    address: &str,
    value: &ParameterValue,
) -> Result<VcaEdit, String> {
    let (vca, key) = resolve(project, address).ok_or("Unknown VCA parameter.")?;
    if !definition(vca, key).accepts(value) {
        return Err("Use -90 to +12 dB for VCA gain and a boolean for mute or paused.".into());
    }
    let switch = match value {
        ParameterValue::Switch(on) => Some(*on),
        _ => None,
    };
    Ok(VcaEdit::Update {
        id: vca.id.clone(),
        name: None,
        tracks: None,
        gain_db: value.number(),
        mute: switch.filter(|_| key == "mute"),
        paused: switch.filter(|_| key == "paused"),
    })
}
