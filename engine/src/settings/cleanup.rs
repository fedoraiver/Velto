use crate::model::{
    key_map,
    keyboard::{self, Layer, actions::Keymap, presets::Presets},
    midi_learn,
};
use serde::de::{self, MapAccess, SeqAccess, Visitor};
use serde_json::{Map, Value};
use velto_protocol::settings::Reader;

// Converting straight to Value would silently choose the last duplicate key
// before validation and could permanently erase the other value on cleanup.
struct Document(Value);

impl<'de> de::Deserialize<'de> for Document {
    fn deserialize<D: de::Deserializer<'de>>(de: D) -> Result<Self, D::Error> {
        de.deserialize_any(Json)
    }
}

struct Json;

impl<'de> Visitor<'de> for Json {
    type Value = Document;

    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("JSON settings with unique object keys")
    }
    fn visit_unit<E>(self) -> Result<Document, E> {
        Ok(Document(Value::Null))
    }
    fn visit_bool<E>(self, v: bool) -> Result<Document, E> {
        Ok(Document(v.into()))
    }
    fn visit_str<E>(self, v: &str) -> Result<Document, E> {
        Ok(Document(v.into()))
    }
    fn visit_i64<E>(self, v: i64) -> Result<Document, E> {
        Ok(Document(v.into()))
    }
    fn visit_u64<E>(self, v: u64) -> Result<Document, E> {
        Ok(Document(v.into()))
    }
    fn visit_f64<E>(self, v: f64) -> Result<Document, E> {
        Ok(Document(v.into()))
    }
    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Document, A::Error> {
        let mut items = Vec::new();
        while let Some(Document(item)) = seq.next_element()? {
            items.push(item);
        }
        Ok(Document(Value::Array(items)))
    }
    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Document, A::Error> {
        let mut object = Map::new();
        while let Some(key) = map.next_key::<String>()? {
            if object.contains_key(&key) {
                return Err(de::Error::custom(format!(
                    "Duplicate settings field '{key}'"
                )));
            }
            object.insert(key, map.next_value::<Document>()?.0);
        }
        Ok(Document(Value::Object(object)))
    }
}

pub(super) fn parse(text: &str) -> Result<Value, String> {
    serde_json::from_str::<Document>(text)
        .map(|doc| doc.0)
        .map_err(|e| e.to_string())
}

/// Return whether a desktop must validate additional fields before a rewrite.
pub(super) fn desktop(reader: &Reader, value: &mut Value) -> Result<bool, String> {
    reader.desktop_fields(value)?;
    let fields = value
        .as_object_mut()
        .ok_or("Expected a desktop settings object")?;
    let mut needs_desktop = false;
    for (key, field) in fields {
        match key.as_str() {
            "history" => reader.retain(
                field,
                &[
                    "runtime_steps",
                    "runtime_bytes",
                    "persisted_steps",
                    "persisted_bytes",
                    "git_commits",
                    "git_bytes",
                    "storage",
                    "directory",
                ],
            ),
            "piano_key_presets" => {
                reader.read::<key_map::Presets>(field)?;
            }
            "midi_bindings" => {
                reader.read::<Vec<midi_learn::Mapping>>(field)?;
            }
            "keys" | "mouse_bindings" | "zoom_bindings" => {
                reader.read::<Keymap>(field)?;
            }
            "layers" => {
                reader.read::<Vec<Layer>>(field)?;
            }
            "keymaps" => {
                reader.read::<Presets>(field)?;
            }
            _ => needs_desktop = true,
        }
    }
    Ok(needs_desktop)
}

// Match the desktop's checks on effective bindings before an engine-only write.
pub(super) fn validate_bindings(desktop: &Value) -> Result<(), String> {
    fn read<T: de::DeserializeOwned>(desktop: &Value, key: &str) -> Result<Option<T>, String> {
        desktop
            .get(key)
            .map(T::deserialize)
            .transpose()
            .map_err(|e| e.to_string())
    }
    let mut presets: Presets = read(desktop, "keymaps")?.unwrap_or_default();
    if let Some(keys) = read::<Keymap>(desktop, "keys")? {
        presets.capture(&keys)?;
    }
    if let Some(mouse) = read::<Keymap>(desktop, "mouse_bindings")? {
        presets.capture_mouse(&mouse)?;
    }
    if let Some(mut zoom) = read::<Keymap>(desktop, "zoom_bindings")? {
        keyboard::zoom::validate(&mut zoom)?;
    }
    let mut layers = read::<Vec<Layer>>(desktop, "layers")?.unwrap_or_else(keyboard::layers);
    keyboard::validate(&presets.current()?, &layers)?;
    for layer in &mut layers {
        keyboard::identify(&mut layer.bindings)?;
    }
    Ok(())
}
