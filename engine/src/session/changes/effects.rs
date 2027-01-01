//! Track writes separately from references. Two children of the same parent
//! are independent, but removing their parent must not discard either child.
use super::{Outcome, Project, Session, rows::Row};
use crate::model::curves::Target;
use serde::Deserialize;
use std::collections::BTreeSet;

#[derive(Default, PartialEq)]
pub(super) struct Effects {
    pub objects: BTreeSet<String>,
    pub parameters: BTreeSet<String>,
    pub devices: BTreeSet<String>,
    pub files: bool,
    pub blocked: Option<&'static str>,
    pub(super) reads: BTreeSet<String>,
    // A source edit affects its placements. Distinct placements and distinct
    // source events should not collide merely because they share a source.
    pub(super) members: BTreeSet<String>,
    placements: BTreeSet<String>,
}

impl Effects {
    // The parsed project omits unplaced patterns and plugin checkpoints.
    // Even a placed row can change its bytes without changing a parsed value.
    // Authorize the rows themselves as well as the resulting project delta.
    pub fn check_rows(&self, session: &Session, before: &Project, after: &Project) -> Outcome<()> {
        let mut tracks = BTreeSet::new();
        for address in &self.reads {
            if let Some(id) = address.strip_prefix("track:") {
                tracks.insert(id.split(':').next().unwrap().to_owned());
            }
        }
        let mut global = false;
        let mut structure = false;
        let mut plugins = false;
        let mut patterns = BTreeSet::new();
        let mut shapes = BTreeSet::new();
        let mut instances = BTreeSet::new();
        let mut devices = BTreeSet::new();
        for address in self.objects.iter().chain(&self.members) {
            let mut fields = address.split(':');
            let kind = fields.next().unwrap();
            let id = fields.next().unwrap();
            match kind {
                "pattern" => {
                    patterns.insert(id);
                }
                "curve_source" => {
                    shapes.insert(id);
                }
                "curve_instance" => {
                    instances.insert(id);
                }
                "plugin" | "instrument_key" => {
                    devices.insert(id);
                }
                "curve_preset" => global = true,
                "macro_target" => {
                    structure = true;
                    plugins |= fields.next() == Some("plugin");
                }
                "track_group" => structure = true,
                "modulation" => global = true,
                "vca" => {
                    global = true;
                    structure |= matches!(fields.next(), None | Some("member" | "end"));
                }
                "project" if id == "comment" => global = true,
                "mix_snapshot" | "mix_track" => structure = true,
                "project" | "media" | "section" | "instrument_part" => structure = true,
                "track" => match fields.next() {
                    None | Some("mix_uid" | "output" | "insert") => structure = true,
                    Some("solo") => global = true,
                    _ => {}
                },
                _ => {}
            }
        }
        let mut unplaced_patterns = patterns.clone();
        let mut unplaced_shapes = shapes.clone();
        let mut unplaced_devices = devices.clone();
        for project in [before, after] {
            if !patterns.is_empty() {
                for track in &project.tracks {
                    for clip in track.all_clips() {
                        if patterns.contains(clip.pattern.as_str()) {
                            unplaced_patterns.remove(clip.pattern.as_str());
                            tracks.insert(track.id.clone());
                        }
                    }
                }
            }
            if !devices.is_empty() {
                for (track, _, _, device) in project.plugin_devices() {
                    if devices.contains(device.instance_id.as_str()) {
                        unplaced_devices.remove(device.instance_id.as_str());
                        tracks.insert(track.id.clone());
                    }
                }
            }
            if shapes.is_empty() && instances.is_empty() {
                continue;
            }
            let drivers: BTreeSet<_> = project
                .curves
                .instances
                .iter()
                .filter(|i| shapes.contains(i.source.as_str()))
                .map(|i| i.id.as_str())
                .collect();
            for curve in &project.curves.instances {
                if shapes.contains(curve.source.as_str()) {
                    unplaced_shapes.remove(curve.source.as_str());
                } else if !instances.contains(curve.id.as_str())
                    && !curve
                        .link
                        .as_ref()
                        .is_some_and(|l| drivers.contains(l.driver.as_str()))
                {
                    continue;
                }
                let target = project
                    .curve_target(&curve.target)
                    .map_err(super::blocked)?;
                tracks.insert(target.track().to_owned());
                plugins |= matches!(target, Target::Plugin { .. });
            }
        }
        global |= structure
            || !unplaced_patterns.is_empty()
            || !unplaced_shapes.is_empty()
            || !unplaced_devices.is_empty()
            || tracks.is_empty();
        session.check_undo_tracks(&tracks, global)?;
        let caller = session.connection.or_else(|| session.contexts.connection());
        for (needed, capability) in [(structure, "structure"), (plugins, "plugins")] {
            if needed && !caller.is_some_and(|id| session.has_capability(id, capability)) {
                return Err((
                    "denied",
                    format!("Restoring the original text requires the {capability} capability."),
                ));
            }
        }
        Ok(())
    }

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
            if property.starts_with("midi_processor:") {
                // A reorder can move a different row from the one being undone.
                self.objects.insert(format!("{parent}:midi_chain"));
            }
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
            "track_version" => {
                // A new active placement can be inserted without touching any
                // declaration. Replaying just the switch could reparent it.
                self.blocked = Some(
                    "Use global undo to restore track versions and their placements together.",
                );
            }
            "frozen_clip" | "frozen_media_clip" => {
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
            "macro_target" => {
                self.reads.insert(format!("macro:{id}"));
                let target = words.next().unwrap();
                if let Some((uid, _)) = crate::model::media::ClipParameter::parse(target) {
                    self.reads.insert(format!("clip:{uid}"));
                } else if let Some((kind, tail)) = target.split_once(':') {
                    let owner = tail.split(':').next().unwrap();
                    let prefix = if kind == "plugin" { "plugin" } else { "track" };
                    self.reads.insert(format!("{prefix}:{owner}"));
                }
            }
            "mix_track" => {
                self.reads.insert(format!("mix_snapshot:{id}"));
                let track = words.next().unwrap();
                self.reads.insert(format!("track:{track}:mix_uid"));
            }
            "modulation" => {
                // The entire patch is one row. Track identities on either
                // side remain dependencies even for bypassed connections.
                let data = row.text.trim_start().strip_prefix("modulation").unwrap();
                if let Ok(patch) = crate::model::modulation::Modulation::deserialize(
                    &mut serde_json::Deserializer::from_str(data),
                ) {
                    for node in patch.nodes {
                        if let crate::model::modulation::Source::Envelope { track, .. } =
                            node.source
                        {
                            self.reads.insert(format!("track:{track}"));
                        }
                    }
                    for link in patch.connections {
                        if let Some((track, _)) = link
                            .target
                            .strip_prefix("track:")
                            .and_then(|v| v.split_once(':'))
                        {
                            self.reads.insert(format!("track:{track}"));
                        }
                    }
                } else {
                    self.blocked = Some("Cannot resolve modulation dependencies.");
                }
            }
            "member" => {
                self.reads.insert(format!("track:{id}"));
                self.objects.insert(format!("vca_member:{id}"));
            }
            "track_group" => {
                // The state and link mask precede the stable member IDs.
                self.reads
                    .extend(words.skip(2).map(|member| format!("track:{member}")));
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
        if let Some(rest) = address.strip_prefix("vca:") {
            let (group, field) = rest.split_once(':').unwrap();
            let parent = format!("vca:{group}");
            if structural && matches!(field, "header" | "end") {
                address = parent;
            } else {
                self.reads.insert(parent);
            }
        }
        self.objects.insert(address);
    }
}
