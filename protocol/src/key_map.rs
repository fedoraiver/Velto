//! Piano-roll annotations. The address is the original MIDI number in one scope.
use crate::Track;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Key {
    #[schemars(range(max = 127))]
    pub midi: u8,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<[u8; 3]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub comment: Option<String>,
    #[serde(default)]
    pub keyswitch: bool,
}

impl Key {
    pub fn validate(&self) -> Result<(), String> {
        if self.midi > 127 {
            return Err("Key MIDI number must be between 0 and 127.".into());
        }
        for (field, value, limit) in [("name", &self.name, 64), ("comment", &self.comment, 512)] {
            if let Some(text) = value
                && (text.trim().is_empty()
                    || text.chars().count() > limit
                    || text.chars().any(char::is_control))
            {
                return Err(format!(
                    "Use 1 to {limit} printable characters for the key {field}."
                ));
            }
        }
        if self.name.is_none() && self.color.is_none() && self.comment.is_none() && !self.keyswitch
        {
            return Err("Remove the MIDI entry to restore its default.".into());
        }
        Ok(())
    }
}

/// Portable JSON contains no destination, file path, binding or executable action.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct KeyMap {
    #[schemars(length(max = 128))]
    pub keys: Vec<Key>,
}

impl KeyMap {
    pub fn validate(&self) -> Result<(), String> {
        let mut used = [false; 128];
        for key in &self.keys {
            key.validate()?;
            if std::mem::replace(&mut used[key.midi as usize], true) {
                return Err(format!("Duplicate key mapping for MIDI {}.", key.midi));
            }
        }
        Ok(())
    }

    pub fn get(&self, midi: u8) -> Option<&Key> {
        self.keys.iter().find(|k| k.midi == midi)
    }
}

/// Named, local copies used by the piano roll across projects.
pub type Presets = BTreeMap<String, KeyMap>;

pub fn validate_presets(presets: &Presets) -> Result<(), String> {
    for (name, map) in presets {
        if name.trim().is_empty() || name.chars().count() > 64 || name.chars().any(char::is_control)
        {
            return Err("Use 1 to 64 printable characters for a key map preset name.".into());
        }
        map.validate()?;
    }
    Ok(())
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Maps {
    pub track: KeyMap,
    pub instances: BTreeMap<String, KeyMap>,
}

impl Maps {
    pub fn is_empty(&self) -> bool {
        self.track.keys.is_empty() && self.instances.is_empty()
    }

    pub fn scope(&self, instance: Option<&str>) -> Option<&KeyMap> {
        match instance {
            None => Some(&self.track),
            Some(id) => self.instances.get(id),
        }
    }
}

impl Track {
    /// A track entry overrides the whole key. Otherwise use the first mapped
    /// instrument in insert order, independently for each MIDI number.
    pub fn mapped_key(&self, midi: u8) -> Option<(Option<&str>, &Key)> {
        if let Some(key) = self.key_maps.track.get(midi) {
            return Some((None, key));
        }
        self.inserts.iter().find_map(|slot| {
            let id = &slot.device.as_ref()?.instance_id;
            Some((
                Some(id.as_str()),
                self.key_maps.instances.get(id)?.get(midi)?,
            ))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn key_map_json_round_trip_and_invalid_entries() {
        let value = json!({"keys":[{"midi":0,"keyswitch":true},
            {"midi":127,"name":"Bell","color":[0,255,12],"comment":"A // B"}]});
        let map: KeyMap = serde_json::from_value(value).unwrap();
        map.validate().unwrap();
        assert_eq!(
            serde_json::from_str::<KeyMap>(&serde_json::to_string(&map).unwrap()).unwrap(),
            map
        );
        for key in [
            json!({"midi":2}),
            json!({"midi":128,"keyswitch":true}),
            json!({"midi":0,"name":"   "}),
            json!({"midi":3,"comment":"a\nfinish"}),
            json!({"midi":3,"comment":"x".repeat(513)}),
            json!({"midi":3,"name":"x".repeat(65)}),
            json!({"midi":3,"color":[0,0,256]}),
            json!({"midi":3,"command":"run"}),
        ] {
            assert!(serde_json::from_value::<Key>(key).map_or(true, |k| k.validate().is_err()));
        }
        let mut duplicate = map.clone();
        duplicate.keys.push(map.keys[0].clone());
        assert!(duplicate.validate().is_err());
    }
}
