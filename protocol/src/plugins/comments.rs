//! Optional display text. Never use a source comment to select or authorize a module.
use super::{PluginCatalog, PluginDevice, PluginFormat, PluginRole};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

const PREFIX: &str = "// velto-plugin ";

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Comment {
    instance: String,
    format: PluginFormat,
    class_id: String,
    fingerprint: String,
    name: String,
    vendor: String,
    role: PluginRole,
}

fn safe_text(text: &str) -> bool {
    text.len() <= 256
        && !text.chars().any(|c| {
            c.is_control() || matches!(c, '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        })
}

impl Comment {
    fn valid(&self) -> bool {
        crate::identifier(&self.instance)
            && self.format.valid_id(&self.class_id)
            && safe_text(&self.class_id)
            && self.fingerprint.len() == 64
            && self.fingerprint.bytes().all(|c| c.is_ascii_hexdigit())
            && !self.name.trim().is_empty()
            && safe_text(&self.name)
            && safe_text(&self.vendor)
    }

    fn parse(line: &str) -> Option<Self> {
        let json = line.trim().strip_prefix(PREFIX)?;
        let comment: Self = serde_json::from_str(json).ok()?;
        comment.valid().then_some(comment)
    }

    // Check the adjacent declaration even when the document is an unsaved draft.
    // Quoted CLAP IDs can contain whitespace, escaped quotes and literal "//".
    fn matches(&self, mut rest: &str) -> bool {
        if !word(&mut rest).is_some_and(crate::identifier)
            || !word(&mut rest).is_some_and(crate::identifier)
            || word(&mut rest) != Some(self.format.key())
        {
            return false;
        }
        if self.format == PluginFormat::Clap && rest.starts_with('"') {
            let quoted = serde_json::to_string(&self.class_id).unwrap();
            let Some(tail) = rest.strip_prefix(&quoted) else {
                return false;
            };
            if !tail.starts_with(char::is_whitespace) {
                return false;
            }
            rest = tail.trim_start();
        } else if !word(&mut rest).is_some_and(|cid| match self.format {
            PluginFormat::Clap => !cid.contains("//") && !cid.contains('"') && cid == self.class_id,
            _ => cid.eq_ignore_ascii_case(&self.class_id),
        }) {
            return false;
        }
        word(&mut rest).is_some_and(|hash| hash.eq_ignore_ascii_case(&self.fingerprint))
            && matches!(rest.split("//").next().unwrap().trim_end(), "on" | "bypass")
    }
}

fn word<'a>(line: &mut &'a str) -> Option<&'a str> {
    let (token, tail) = line.split_once(char::is_whitespace)?;
    *line = tail.trim_start();
    Some(token)
}

impl PluginCatalog {
    /// Format a single display comment only for an unambiguous, pinned catalog match.
    pub fn device_comment(&self, device: &PluginDevice) -> Option<String> {
        if self.busy || !self.discovered || self.error.is_some() {
            return None;
        }
        let hash = device.fingerprint.as_deref()?;
        let mut classes = self
            .modules
            .iter()
            .filter(|module| {
                module.error.is_none()
                    && module.format == device.format
                    && module.fingerprint.as_deref() == Some(hash)
            })
            .flat_map(|module| &module.classes)
            .filter(|class| match device.format {
                PluginFormat::Clap => class.cid == device.class_id,
                _ => class.cid.eq_ignore_ascii_case(&device.class_id),
            });
        let class = classes.next()?;
        if classes.any(|other| {
            other.name != class.name || other.vendor != class.vendor || other.role != class.role
        }) {
            return None;
        }
        let comment = Comment {
            instance: device.instance_id.clone(),
            format: device.format,
            class_id: device.class_id.clone(),
            fingerprint: hash.into(),
            name: class.name.clone(),
            vendor: class.vendor.clone(),
            role: class.role,
        };
        comment
            .valid()
            .then(|| format!("{PREFIX}{}", serde_json::to_string(&comment).unwrap()))
    }
}

/// Only a complete reserved comment for this instance is managed by the editor.
pub fn is_plugin_device_comment(line: &str, instance: &str) -> bool {
    Comment::parse(line).is_some_and(|comment| comment.instance == instance)
}

/// Read display names keyed by instance from the source alone, including offline projects.
/// Ignore detached, stale or ambiguous labels. The names are untrusted display text.
pub fn plugin_device_names(source: &str) -> HashMap<String, String> {
    let mut names = HashMap::new();
    let mut seen = HashSet::new();
    let mut previous = "";
    for line in source.lines() {
        let mut rest = line.trim_start();
        if rest.starts_with("plugin_device")
            && word(&mut rest) == Some("plugin_device")
            && let Some(instance) = word(&mut rest)
        {
            if !seen.insert(instance) {
                names.remove(instance);
            } else if let Some(comment) = Comment::parse(previous)
                && comment.instance == instance
                && comment.matches(rest)
            {
                names.insert(comment.instance, comment.name);
            }
        }
        previous = line;
    }
    names
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::{PluginClass, PluginModule, PluginSource};

    fn fixture(format: PluginFormat, cid: &str) -> (PluginCatalog, PluginDevice) {
        let hash = "a".repeat(64);
        let device = PluginDevice::new(format, "fx".into(), cid, Some(&hash), false).unwrap();
        let module = PluginModule {
            scan: None,
            id: "local".into(),
            path: "private".into(),
            format,
            fingerprint: Some(hash),
            source: PluginSource::Cache,
            classes: vec![PluginClass {
                plugin_id: String::new(),
                cid: cid.into(),
                name: r#"Echo // "Room""#.into(),
                vendor: "Studio".into(),
                role: PluginRole::Effect,
            }],
            duplicates: vec![],
            error: None,
        };
        let catalog = PluginCatalog {
            discovered: true,
            modules: vec![module],
            ..Default::default()
        };
        (catalog, device)
    }

    #[test]
    fn names_require_an_adjacent_declaration_with_the_same_identity() {
        let cid = r#"org.Example//A "Room" \FX"#;
        let (catalog, device) = fixture(PluginFormat::Clap, cid);
        let label = catalog.device_comment(&device).unwrap();
        assert!(!label.contains("private"));
        let row = format!(
            r#"plugin_device fx keys slot clap "org.Example//A \"Room\" \\FX" {} bypass//keep"#,
            "A".repeat(64)
        );
        let read = |row: &str| plugin_device_names(&format!("  {label}\r\n\t{row}"));
        assert_eq!(read(&row)["fx"], catalog.modules[0].classes[0].name);
        for stale in [
            row.replace(" fx ", " other "),
            row.replace(" clap ", " vst3 "),
            row.replace("Example", "example"),
            row.replace(&"A".repeat(64), &"b".repeat(64)),
            row.replace(&"A".repeat(64), "-"),
            row.replace("bypass", "on extra"),
            format!("\n{row}"),
            format!("// detached\n{row}"),
            format!("{row}\n{row}"),
        ] {
            assert!(read(&stale).is_empty(), "{stale}");
        }
        assert!(!is_plugin_device_comment(&format!("{label} // note"), "fx"));
        assert!(!is_plugin_device_comment(&label, "other"));
        assert!(!is_plugin_device_comment("// velto-plugin my notes", "fx"));
    }

    #[test]
    fn names_accept_hex_case_and_unquoted_clap_ids() {
        for (format, cid) in [
            (PluginFormat::Vst3, "abcdef0123456789abcdef0123456789"),
            (PluginFormat::Vst2, "abcdef01"),
            (PluginFormat::Clap, "org.Example"),
            (PluginFormat::Auv2, "61756d756162636441424344"),
            (PluginFormat::Auv3, "61756d756162636441424344"),
        ] {
            let (catalog, device) = fixture(format, cid);
            let label = catalog.device_comment(&device).unwrap();
            let source = format!(
                "{label}\nplugin_device fx t s {} {cid} {} on",
                format.key(),
                "a".repeat(64)
            );
            assert_eq!(plugin_device_names(&source).len(), 1);
        }
    }

    #[test]
    fn catalog_comments_require_safe_unambiguous_pinned_metadata() {
        let (mut catalog, mut device) = fixture(PluginFormat::Clap, "org.Example");
        let original = catalog.modules[0].clone();
        let label = catalog.device_comment(&device).unwrap();
        catalog.modules.push(original.clone());
        assert_eq!(catalog.device_comment(&device).unwrap(), label);
        catalog.modules[1].classes[0].vendor = "Another".into();
        assert!(catalog.device_comment(&device).is_none());
        catalog.modules[1].fingerprint = Some("b".repeat(64));
        assert_eq!(catalog.device_comment(&device).unwrap(), label);
        catalog.modules[0].format = PluginFormat::Vst3;
        assert!(catalog.device_comment(&device).is_none());
        catalog.modules[0].format = PluginFormat::Clap;
        catalog.modules[0].classes[0].cid = "org.example".into();
        assert!(catalog.device_comment(&device).is_none());
        catalog.modules[0] = original;
        for bad in ["bad\r\nfinish", "bad\u{2028}line", "\u{202e}reverse"] {
            catalog.modules[0].classes[0].vendor = bad.into();
            assert!(catalog.device_comment(&device).is_none());
            let forged = label.replace(r#""Studio""#, &serde_json::to_string(bad).unwrap());
            assert!(!is_plugin_device_comment(&forged, "fx"));
        }
        catalog.modules[0].classes[0].vendor.clear();
        catalog.busy = true;
        assert!(catalog.device_comment(&device).is_none());
        catalog.busy = false;
        device.fingerprint = None;
        assert!(catalog.device_comment(&device).is_none());
    }
}
