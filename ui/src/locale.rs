//! Build the resident table directly from the embedded JSON objects.
use serde::de::{Deserializer, MapAccess, Visitor};
use std::{borrow::Cow, collections::HashMap, fmt};

pub(super) type Table<'a> = HashMap<Cow<'a, str>, Cow<'a, str>>;

// Plain strings can point into the binary. JSON escapes need decoded storage.
#[derive(serde::Deserialize)]
#[serde(transparent)]
struct Text<'a>(#[serde(borrow)] Cow<'a, str>);

struct Append<'a, 'de>(&'a mut Table<'de>);

impl<'de> Visitor<'de> for Append<'_, 'de> {
    type Value = ();

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a locale object with string values")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<(), A::Error> {
        while let Some((Text(key), Text(value))) = map.next_entry()? {
            self.0.insert(key, value);
        }
        Ok(())
    }
}

pub(super) fn load<'a>(
    resources: impl IntoIterator<Item = &'a str>,
) -> serde_json::Result<Table<'a>> {
    let mut table = Table::new();
    for resource in resources {
        let mut json = serde_json::Deserializer::from_str(resource);
        json.deserialize_map(Append(&mut table))?;
        json.end()?;
    }
    Ok(table)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn startup_borrows_plain_strings_and_keeps_the_last_translation() {
        let table = load([
            r#"{"Open":"old","Close":"first","Close":"last"}"#,
            r#"{"Open":"new","Line\u0020break":"one\ntwo","Save":"Save"}"#,
        ])
        .unwrap();
        assert_eq!(table.len(), 4);
        assert_eq!(table["Open"], "new");
        assert_eq!(table["Close"], "last");
        assert_eq!(table["Line break"], "one\ntwo");
        let owned = table
            .keys()
            .chain(table.values())
            .filter(|text| matches!(text, Cow::Owned(_)))
            .count();
        assert_eq!(owned, 2);
    }

    #[test]
    fn startup_checks_every_resource_including_trailing_input() {
        for invalid in [r#"{"key":false}"#, r#"{"key":"value"} {}"#, "[]", "{"] {
            assert!(load(["{}", invalid, "{}"]).is_err());
        }
    }
}
