//! Private live input stays in the engine. Only availability and settings
//! cross the wire before an explicit recovery.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Deserialize, Serialize, JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    #[schemars(description = "Turning this off immediately discards all buffered performances.")]
    pub enabled: bool,
    #[schemars(
        description = "Rolling in-memory window, in minutes. Default 10.",
        range(min = 1, max = 60)
    )]
    pub buffer_minutes: u16,
    #[schemars(
        description = "Split at this many seconds after all keys and sustain pedals are up. Default 5.",
        range(min = 1, max = 12)
    )]
    pub pause_seconds: u16,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            enabled: true,
            buffer_minutes: 10,
            pause_seconds: 5,
        }
    }
}

impl Settings {
    pub fn validate(self) -> Result<(), String> {
        if !(1..=60).contains(&self.buffer_minutes) || !(1..=12).contains(&self.pause_seconds) {
            return Err(
                "Use a MIDI buffer of 1 to 60 minutes and a pause of 1 to 12 seconds.".into(),
            );
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct Status {
    pub settings: Settings,
    pub can_recover: bool,
    pub can_prepend: bool,
    pub can_clear: bool,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Status,
    Clear,
    Recover,
    Prepend,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Request {
    #[schemars(
        description = "Status and clear take no other fields. Recover creates one independent MIDI clip. Prepend extends that clip by the preceding performance, preserving the gap."
    )]
    pub action: Action,
    #[schemars(description = "Recover and prepend require the current document.project.id.")]
    pub project_id: Option<String>,
    #[schemars(description = "Current project revision for recover and prepend.")]
    pub revision: Option<u64>,
    #[schemars(description = "Destination track ID for recover and prepend.")]
    pub track: Option<String>,
    #[schemars(
        description = "Prepend only. The placement UID returned by recover on this connection."
    )]
    pub clip_uid: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retrospective_defaults_limits_and_closed_request_shape() {
        let settings = Settings::default();
        assert!(settings.enabled);
        assert_eq!((settings.buffer_minutes, settings.pause_seconds), (10, 5));
        for (buffer_minutes, pause_seconds, valid) in [
            (0, 5, false),
            (1, 1, true),
            (60, 12, true),
            (61, 5, false),
            (10, 0, false),
            (10, 13, false),
        ] {
            assert_eq!(
                Settings {
                    buffer_minutes,
                    pause_seconds,
                    ..settings
                }
                .validate()
                .is_ok(),
                valid
            );
        }
        for field in [
            "events",
            "source",
            "connection",
            "input_port",
            "time_us",
            "stream",
        ] {
            let mut value = serde_json::json!({"action":"recover"});
            value[field] = serde_json::json!([]);
            assert!(serde_json::from_value::<Request>(value).is_err());
        }
    }
}
