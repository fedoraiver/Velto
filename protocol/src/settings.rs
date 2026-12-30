//! Read local settings against their actual Serde models. Only a struct or
//! struct variant declares a closed set of keys. Maps, flattened extensions
//! and arbitrary JSON payloads keep their own keys.
use serde::de::{
    DeserializeOwned, DeserializeSeed, Deserializer, EnumAccess, IntoDeserializer, VariantAccess,
    Visitor,
    value::{MapDeserializer, SeqDeserializer, StrDeserializer},
};
use serde_json::{Error, Value};
use std::cell::Cell;

/// Use one reader per candidate. Discard the candidate on any validation error.
#[derive(Default)]
pub struct Reader {
    removed: Cell<bool>,
}

impl Reader {
    pub fn changed(&self) -> bool {
        self.removed.get()
    }

    pub fn read<T: DeserializeOwned>(&self, value: &mut Value) -> Result<T, String> {
        T::deserialize(Input(self, value)).map_err(|e| e.to_string())
    }

    pub fn retain(&self, value: &mut Value, fields: &[&str]) {
        if let Some(object) = value.as_object_mut() {
            let before = object.len();
            object.retain(|key, _| fields.contains(&key.as_str()));
            if object.len() != before {
                self.removed.set(true);
            }
        }
    }

    /// These codecs buffer raw JSON before deserializing their typed contents.
    /// Visit the buffered parts explicitly, keeping command arguments opaque.
    pub fn desktop_fields(&self, desktop: &mut Value) -> Result<(), String> {
        if let Some(custom) = desktop
            .pointer_mut("/keymaps/custom")
            .and_then(Value::as_array_mut)
        {
            for preset in custom {
                for key in ["keys", "mouse"] {
                    if let Some(rows) = preset.get_mut(key) {
                        self.read::<crate::keyboard::actions::Keymap>(rows)?;
                    }
                }
            }
        }
        if let Some(rows) = desktop
            .get_mut("midi_bindings")
            .and_then(Value::as_array_mut)
        {
            for row in rows {
                if let Some(target) = row.get_mut("target") {
                    match target["kind"].as_str() {
                        Some("action") => {
                            self.retain(target, &["kind", "command", "args", "edge", "threshold"])
                        }
                        Some("parameter") => {
                            self.retain(target, &["kind", "project", "address", "low", "high"])
                        }
                        _ => {}
                    }
                }
            }
        }
        Ok(())
    }
}

// Keep the sparse input alongside the decoded value. Serializing a decoded
// desktop would materialize defaults and normalize unrelated user choices.
struct Input<'a>(&'a Reader, &'a mut Value);

impl<'de> IntoDeserializer<'de, Error> for Input<'de> {
    type Deserializer = Self;
    fn into_deserializer(self) -> Self {
        self
    }
}

impl<'de> Deserializer<'de> for Input<'de> {
    type Error = Error;

    fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        (&*self.1).deserialize_any(visitor)
    }

    fn deserialize_option<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        if self.1.is_null() {
            visitor.visit_none()
        } else {
            visitor.visit_some(self)
        }
    }

    fn deserialize_struct<V: Visitor<'de>>(
        self,
        _: &'static str,
        fields: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Error> {
        self.0.retain(self.1, fields);
        self.deserialize_map(visitor)
    }

    fn deserialize_map<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        let Self(reader, value) = self;
        match value {
            Value::Object(object) => MapDeserializer::new(
                object
                    .iter_mut()
                    .map(|(key, value)| (Key(key), Input(reader, value))),
            )
            .deserialize_map(visitor),
            _ => (&*value).deserialize_map(visitor),
        }
    }

    fn deserialize_seq<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        let Self(reader, value) = self;
        match value {
            Value::Array(values) => {
                SeqDeserializer::new(values.iter_mut().map(|v| Input(reader, v)))
                    .deserialize_seq(visitor)
            }
            _ => (&*value).deserialize_seq(visitor),
        }
    }

    fn deserialize_tuple<V: Visitor<'de>>(self, _: usize, visitor: V) -> Result<V::Value, Error> {
        self.deserialize_seq(visitor)
    }

    fn deserialize_newtype_struct<V: Visitor<'de>>(
        self,
        _: &'static str,
        visitor: V,
    ) -> Result<V::Value, Error> {
        visitor.visit_newtype_struct(self)
    }

    fn deserialize_enum<V: Visitor<'de>>(
        self,
        name: &'static str,
        variants: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Error> {
        if !self.1.as_object().is_some_and(|map| map.len() == 1) {
            return (&*self.1).deserialize_enum(name, variants, visitor);
        }
        let (key, value) = self.1.as_object_mut().unwrap().iter_mut().next().unwrap();
        visitor.visit_enum(Variant(key, Input(self.0, value)))
    }

    serde::forward_to_deserialize_any! {
        bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string
        bytes byte_buf unit unit_struct tuple_struct identifier ignored_any
    }
}

// JSON object keys are strings, including the numeric IDs in panels.items.
struct Key<'a>(&'a str);

impl<'de> IntoDeserializer<'de, Error> for Key<'de> {
    type Deserializer = Self;
    fn into_deserializer(self) -> Self {
        self
    }
}

impl<'de> Deserializer<'de> for Key<'de> {
    type Error = Error;

    fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        visitor.visit_borrowed_str(self.0)
    }

    fn deserialize_u64<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        visitor.visit_u64(serde_json::from_str(self.0)?)
    }

    fn deserialize_enum<V: Visitor<'de>>(
        self,
        name: &'static str,
        variants: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Error> {
        StrDeserializer::new(self.0).deserialize_enum(name, variants, visitor)
    }

    serde::forward_to_deserialize_any! {
        bool i8 i16 i32 i64 i128 u8 u16 u32 u128 f32 f64 char str string bytes byte_buf
        option unit unit_struct newtype_struct seq tuple tuple_struct map struct identifier ignored_any
    }
}

struct Variant<'a>(&'a str, Input<'a>);

impl<'de> EnumAccess<'de> for Variant<'de> {
    type Error = Error;
    type Variant = Input<'de>;

    fn variant_seed<V: DeserializeSeed<'de>>(
        self,
        seed: V,
    ) -> Result<(V::Value, Self::Variant), Error> {
        Ok((
            seed.deserialize(StrDeserializer::<Error>::new(self.0))?,
            self.1,
        ))
    }
}

impl<'de> VariantAccess<'de> for Input<'de> {
    type Error = Error;

    fn unit_variant(self) -> Result<(), Error> {
        serde::Deserialize::deserialize(self)
    }
    fn newtype_variant_seed<T: DeserializeSeed<'de>>(self, seed: T) -> Result<T::Value, Error> {
        seed.deserialize(self)
    }
    fn tuple_variant<V: Visitor<'de>>(self, len: usize, visitor: V) -> Result<V::Value, Error> {
        self.deserialize_tuple(len, visitor)
    }
    fn struct_variant<V: Visitor<'de>>(
        self,
        fields: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Error> {
        self.deserialize_struct("variant", fields, visitor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keyboard::presets::{self, Presets};
    use serde_json::json;

    #[test]
    fn settings_cleanup_follows_typed_preset_lists_without_weakening_imports() {
        let row = json!({"id":"custom","key":"f8","command":"user.action","when":"windowFocus",
            "args":{"old":{"key":"custom"}},"tap_hold":{"layer":"stage","threshold_ms":222}});
        let clean = json!({"keymaps":{
            "custom":[{"schema":1,"id":"test","name":"Test","version":1,
                "base":{"id":"velto","version":1},"keys":[row],"mouse":[]}],
            "edits":{"test":{"keys":[row]}},"mouse_edits":{"test":{"keys":[]}},
            "retained":[row]
        }});
        let mut dirty = clean.clone();
        for path in [
            "/keymaps",
            "/keymaps/custom/0",
            "/keymaps/custom/0/base",
            "/keymaps/custom/0/keys/0",
            "/keymaps/custom/0/keys/0/tap_hold",
            "/keymaps/edits/test",
            "/keymaps/edits/test/keys/0",
            "/keymaps/retained/0",
        ] {
            dirty.pointer_mut(path).unwrap()["old"] = json!(true);
        }
        assert!(presets::parse(&dirty["keymaps"]["custom"][0].to_string()).is_err());
        let reader = Reader::default();
        reader.desktop_fields(&mut dirty).unwrap();
        reader.read::<Presets>(&mut dirty["keymaps"]).unwrap();
        assert!(reader.changed());
        assert_eq!(dirty, clean);
        let second = Reader::default();
        second.desktop_fields(&mut dirty).unwrap();
        second.read::<Presets>(&mut dirty["keymaps"]).unwrap();
        assert!(!second.changed());
    }
}
