//! Track writes separately from references. Two children of the same parent
//! are independent, but removing their parent must not discard either child.
use super::rows::Row;
use std::collections::BTreeSet;

#[derive(Default, PartialEq)]
pub(super) struct Effects {
    pub objects: BTreeSet<String>,
    pub parameters: BTreeSet<String>,
    pub devices: BTreeSet<String>,
    pub files: bool,
    pub blocked: Option<&'static str>,
    reads: BTreeSet<String>,
    // A source edit affects its placements. Distinct placements and distinct
    // source events should not collide merely because they share a source.
    members: BTreeSet<String>,
    placements: BTreeSet<String>,
}

impl Effects {
    pub fn overlap<'a>(&'a self, other: &'a Self) -> Option<&'a str> {
        [
            (&self.objects, &other.objects),
            (&self.objects, &other.reads),
            (&other.objects, &self.reads),
            (&self.members, &other.placements),
            (&other.members, &self.placements),
        ]
        .into_iter()
        .find_map(|(a, b)| a.intersection(b).next().map(String::as_str))
    }

    pub fn touch(&mut self, row: &Row<'_>, structural: bool) {
        let mut words = row.text.split("//").next().unwrap_or("").split_whitespace();
        let kind = words.next().unwrap_or("");
        let id = words.next().unwrap_or("");
        let mut address = row.key.clone();
        if let Some(rest) = address.strip_prefix("track:") {
            let (track, property) = rest.split_once(':').unwrap();
            let parent = format!("track:{track}");
            self.reads.insert(parent.clone());
            if let Some(uid) = property.strip_prefix("clip:") {
                address = format!("clip:{uid}");
            } else if structural && matches!(property, "name" | "end") {
                address = parent;
            }
        }
        match kind {
            "velto" | "finish" => {
                self.blocked =
                    Some("Project identity and document boundaries require global undo.");
            }
            "frozen_clip" => {
                self.blocked =
                    Some("Use global undo to restore frozen placements and their media together.");
            }
            "gain" | "pan" | "mute" | "solo" => {
                self.parameters.insert(address.clone());
            }
            "note" | "step" => {
                if let Some(first) = row.notes.first() {
                    let pattern = format!("pattern:{}", first.split(':').nth(1).unwrap());
                    self.members.insert(pattern.clone());
                    self.reads.insert(pattern);
                    self.objects.extend(row.notes.iter().cloned());
                }
                self.reads.insert("project:meter".into());
            }
            "pattern" => {
                self.reads.insert("project:meter".into());
            }
            "clip" | "media_clip" => {
                let source = words.nth(1).unwrap();
                let key = if kind == "clip" {
                    format!("pattern:{source}")
                } else {
                    self.reads.insert("project:tempo".into());
                    format!("media:{source}")
                };
                self.placements.insert(key.clone());
                self.reads.insert(key);
                self.reads.insert("project:meter".into());
                self.reads.insert("project:time_map".into());
            }
            "meter_point" | "tempo_point" => {
                self.objects.insert("project:time_map".into());
                self.reads.insert("project:meter".into());
            }
            "media" => self.files = true,
            "output" => {
                self.reads.insert(format!("track:{id}"));
            }
            "send" => {
                let mut target = words.nth(1).unwrap().split(':');
                let track = target.next().unwrap();
                self.reads.insert(format!("track:{track}"));
                if let Some(slot) = target.next() {
                    self.reads.insert(format!("track:{track}:insert:{slot}"));
                }
            }
            "plugin_device" | "plugin_state" => {
                self.devices.insert(id.to_owned());
                address = format!("plugin:{id}");
                if kind == "plugin_device" {
                    let track = words.next().unwrap();
                    let slot = words.next().unwrap();
                    self.reads.insert(format!("track:{track}"));
                    self.reads.insert(format!("track:{track}:insert:{slot}"));
                }
            }
            "instrument_part" => {
                self.reads
                    .insert(format!("plugin:{}", words.next().unwrap()));
                self.reads
                    .insert(format!("track:{}", words.next().unwrap()));
            }
            "instrument_key" => {
                self.reads.insert(format!("plugin:{id}"));
            }
            "curve_point" => {
                self.members.insert(format!("curve_source:{id}"));
                self.reads.insert(format!("curve_source:{id}"));
            }
            "curve_instance" => {
                let source = format!("curve_source:{}", words.next().unwrap());
                self.placements.insert(source.clone());
                self.reads.insert(source);
                let start = words.next().unwrap();
                let length = words.next().unwrap();
                if start == "note" {
                    self.reads.extend(row.notes.iter().cloned());
                    if let Some((uid, _)) = length.rsplit_once(':') {
                        self.reads.insert(format!("clip:{uid}"));
                    }
                }
                let target = words.next().unwrap();
                if let Some((uid, _)) = crate::model::media::ClipParameter::parse(target) {
                    self.reads.insert(format!("clip:{uid}"));
                } else if let Some((kind, tail)) = target.split_once(':') {
                    let owner = tail.split(':').next().unwrap();
                    let prefix = if kind == "plugin" { "plugin" } else { "track" };
                    self.reads.insert(format!("{prefix}:{owner}"));
                }
                if words.nth(3) == Some("link")
                    && let Some(driver) = words.nth(1)
                {
                    self.reads.insert(format!("curve_instance:{driver}"));
                }
            }
            _ => {}
        }
        self.objects.insert(address);
    }
}
