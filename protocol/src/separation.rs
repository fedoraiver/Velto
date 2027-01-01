//! A verified desktop hands one prepared placement to a local UVR6 window.
//! Request paths never identify inputs, output files or a working directory.
use crate::BeatRange;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum Request {
    /// Inspect the current source. Only explicit preparation may load an authorized file.
    Inspect {
        revision: u64,
        clip_uid: String,
        #[serde(default)]
        prepare: bool,
    },
    /// Remember a local GUI executable without starting it.
    Configure { executable: String },
    /// Authorize just this copy. Omit selection for the whole placement.
    Start {
        revision: u64,
        clip_uid: String,
        media_generation: u64,
        fingerprint: String,
        executable: String,
        selection: Option<BeatRange>,
        authorized: bool,
    },
    /// Report the handoff phase and audition position, never an inferred UVR percentage.
    Status { job: String },
    /// Check the job's private results directory after the user confirms completion.
    Collect { job: String },
    /// Switch sources at the current position, or seek in seconds. Omit listen to pause.
    Audition {
        job: String,
        listen: Option<Listen>,
        seconds: Option<f64>,
    },
    /// Commit the checked stems in one package edit. Never infer a selection from audition.
    Import {
        revision: u64,
        job: String,
        stems: Vec<Stem>,
        #[serde(default = "group_by_default")]
        group: bool,
        #[serde(default)]
        mute_original: bool,
    },
    /// Discard this handoff only. The user controls Stop in the UVR6 window.
    Cancel { job: String },
}

fn group_by_default() -> bool {
    true
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(tag = "source", rename_all = "snake_case", deny_unknown_fields)]
pub enum Listen {
    Original,
    Stems { stems: Vec<Stem> },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Stem {
    Vocals,
    Instrumental,
    Drums,
    Bass,
    Other,
}

impl Stem {
    pub const PAIR: [Self; 2] = [Self::Vocals, Self::Instrumental];
    pub const FOUR: [Self; 4] = [Self::Vocals, Self::Drums, Self::Bass, Self::Other];

    pub fn label(self) -> &'static str {
        match self {
            Self::Vocals => "Vocals",
            Self::Instrumental => "Instrumental",
            Self::Drums => "Drums",
            Self::Bass => "Bass",
            Self::Other => "Other",
        }
    }

    pub fn validate(available: &[Self], selected: &[Self]) -> Result<(), &'static str> {
        if selected.is_empty()
            || selected.len() > available.len()
            || selected
                .iter()
                .enumerate()
                .any(|(i, stem)| !available.contains(stem) || selected[..i].contains(stem))
        {
            return Err("Choose one or more distinct stems from this separation.");
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Inspection {
    pub executable: Option<String>,
    pub media_generation: u64,
    pub fingerprint: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    Preparing,
    Waiting,
    Checking,
    Ready,
    Failed,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Status {
    pub job: String,
    pub phase: Phase,
    pub results_dir: Option<String>,
    pub exited: bool,
    pub stems: Vec<Stem>,
    pub seconds: f64,
    pub duration_seconds: f64,
    pub playing: bool,
    pub can_mute: bool,
    pub error: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn separation_selection_must_be_explicit_unique_and_available() {
        assert!(Stem::validate(&Stem::FOUR, &[]).is_err());
        assert!(Stem::validate(&Stem::FOUR, &[Stem::Bass, Stem::Bass]).is_err());
        assert!(Stem::validate(&Stem::PAIR, &[Stem::Drums]).is_err());
        assert!(Stem::validate(&Stem::FOUR, &[Stem::Drums, Stem::Bass]).is_ok());
    }

    #[test]
    fn separation_forbids_output_overrides_and_defaults_to_audible_original() {
        let mut request = json!({"action":"import","job":"one","revision":1,
            "stems":["vocals","instrumental"]});
        assert!(matches!(
            serde_json::from_value::<Request>(request.clone()).unwrap(),
            Request::Import {
                mute_original: false,
                group: true,
                ..
            }
        ));
        request["path"] = "unrelated.wav".into();
        assert!(serde_json::from_value::<Request>(request).is_err());
        let collect = json!({"action":"collect","job":"one","results_dir":"elsewhere"});
        assert!(serde_json::from_value::<Request>(collect).is_err());
        let start = json!({"action":"start","clip_uid":"track:clip","revision":1,
            "media_generation":2,"fingerprint":"abc","executable":"gui"});
        assert!(serde_json::from_value::<Request>(start).is_err());
    }
}
