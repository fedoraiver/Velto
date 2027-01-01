//! Managed replay compares only the objects read or written by the entire batch.
//! Build the closure again on the live project so new users count as changes too.
use super::{Digest, Fingerprint, Outcome, Sha256, Value, conflict};
use crate::model::{Clip, Project, media::ClipParameter, parameters::Parameter as Mix};
use std::collections::{BTreeMap, HashMap, HashSet};

#[path = "curves.rs"]
mod curves;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Key<'a> {
    Track(&'a str),
    Parameter(&'a str, &'a str),
    AllocateClip(&'a str),
    Clip(&'a str),
    Pattern(&'a str),
    WholePattern(&'a str),
    Note(&'a str),
    Media(&'a str),
    Source(&'a str),
    Instance(&'a str),
    Preset(&'a str),
    Lane(&'a str),
    Instrument(&'a str),
}

#[derive(Default)]
struct Targets<'a> {
    selected: HashSet<Key<'a>>,
    edges: HashMap<Key<'a>, Vec<Key<'a>>>,
    // A source ID is meaningful only inside the placement named in the edit.
    notes: HashSet<(&'a str, &'a str)>,
}

impl<'a> Targets<'a> {
    fn collect(
        project: &'a Project,
        rows: &[&str],
        edits: &'a [Value],
    ) -> Option<HashSet<Key<'a>>> {
        use Key::*;
        let mut targets = Targets::default();
        targets.edits(project, edits)?;
        super::dependencies::linked_targets(project, edits, |id, link| {
            use crate::model::track_groups::Link;
            targets.selected.insert(Track(id));
            match link {
                Link::Color => {}
                Link::Gain | Link::Pan => {
                    targets.selected.insert(Parameter(id, link.key()));
                }
                Link::Mute | Link::Solo => {
                    // Either switch can clear the other, including a masked solo.
                    targets.selected.insert(Parameter(id, "mute"));
                    targets.selected.insert(Parameter(id, "solo"));
                }
            }
        });
        targets.curve_edges(project)?;
        let mut shared_tracks = HashSet::new();
        for part in &project.instrument_parts {
            targets.link(Track(&part.track), Instrument(&part.instance));
            shared_tracks.insert(part.track.as_str());
        }
        for (track, _, _, device) in project.plugin_devices() {
            let instrument = Instrument(&device.instance_id);
            if targets.edges.contains_key(&instrument) {
                targets.link(Track(&track.id), instrument);
                shared_tracks.insert(track.id.as_str());
            }
        }
        let mut used = HashSet::new();
        for track in &project.tracks {
            let shared = shared_tracks.contains(track.id.as_str());
            let owner = Track(&track.id);
            if shared {
                for key in ["gain", "pan", "mute"] {
                    targets.require(owner, Parameter(&track.id, key));
                }
            }
            for clip in track.all_clips() {
                let repeated = !used.insert(clip.pattern_line);
                targets.placement(&track.id, clip, rows.get(clip.line)?, repeated);
                if shared {
                    targets.require(owner, Clip(&clip.uid));
                    if clip.media.is_none() {
                        targets.require(owner, WholePattern(&clip.pattern));
                    }
                }
            }
        }
        targets.notes.is_empty().then(|| targets.resolve())
    }

    fn require(&mut self, from: Key<'a>, to: Key<'a>) {
        self.edges.entry(from).or_default().push(to);
    }

    fn link(&mut self, a: Key<'a>, b: Key<'a>) {
        self.require(a, b);
        self.require(b, a);
    }

    fn resolve(mut self) -> HashSet<Key<'a>> {
        let mut queue: Vec<_> = self.selected.iter().copied().collect();
        while let Some(key) = queue.pop() {
            if let Some(dependencies) = self.edges.get(&key) {
                for &next in dependencies {
                    if self.selected.insert(next) {
                        queue.push(next);
                    }
                }
            }
        }
        self.selected
    }

    // The strict transaction already decoded these requests. Admit only
    // operations whose inputs can all be resolved on the original project.
    fn edits(&mut self, project: &'a Project, edits: &'a [Value]) -> Option<()> {
        use Key::*;
        let mut adding_notes = false;
        for (index, edit) in edits.iter().enumerate() {
            let op = edit["op"].as_str()?;
            let action = edit["action"].as_str();
            let last = index + 1 == edits.len();
            if op == "edit_note" && action == Some("add") {
                // Generated IDs contain the revision. Never let a later selector
                // refer to an occurrence that existed only in the preview.
                adding_notes = true;
            } else if adding_notes {
                return None;
            }
            if op == "edit_curves" {
                for change in edit["changes"].as_array()? {
                    self.curve_change(project, change)?;
                }
                continue;
            }
            if matches!(op, "set_parameter" | "edit_automation") {
                let address = edit["address"].as_str()?;
                // An implicit point ID, like an added note ID, embeds the revision.
                if op == "edit_automation" && !matches!(action, Some("add" | "update" | "delete")) {
                    return None;
                }
                if !last
                    && (!edit["record_at"].is_null()
                        || (op == "edit_automation" && edit["point_id"].is_null()))
                {
                    return None;
                }
                if let Some((track, parameter)) = Mix::resolve(project, address) {
                    self.selected.insert(Track(&track.id));
                    self.selected.insert(Parameter(&track.id, parameter.key()));
                    if matches!(parameter, Mix::Mute | Mix::Solo) {
                        self.selected.insert(Parameter(
                            &track.id,
                            if parameter == Mix::Mute {
                                "solo"
                            } else {
                                "mute"
                            },
                        ));
                    }
                } else {
                    let (_, clip, _) = ClipParameter::resolve(project, address)?;
                    self.selected.insert(Clip(&clip.uid));
                }
                continue;
            }
            let track = edit["track"].as_str()?;
            let owner = project.tracks.iter().find(|t| t.id == track)?;
            self.selected.insert(Track(track));
            let placement = |field: &str| {
                let id = edit[field].as_str()?;
                owner.clips.iter().find(|c| c.id == id || c.uid == id)
            };
            match op {
                "set_midi_chain" => {}
                "set_track" => {
                    if edit["mute"].is_boolean() || edit["solo"].is_boolean() {
                        self.selected.insert(Parameter(track, "solo"));
                        self.selected.insert(Parameter(track, "mute"));
                    }
                    for key in ["gain", "pan", "mute", "solo"] {
                        if !edit[key].is_null() {
                            self.selected.insert(Parameter(track, key));
                        }
                    }
                }
                "edit_track_version" if last => {
                    self.selected.insert(AllocateClip(track));
                    for clip in owner.all_clips() {
                        self.selected.insert(Clip(&clip.uid));
                        if clip.media.is_none() {
                            self.selected.insert(WholePattern(&clip.pattern));
                        }
                    }
                }
                "edit_track"
                    if action == Some("update")
                        && edit["position"].is_null()
                        && edit["output"].is_null() => {}
                "edit_note" => {
                    let clip = placement("clip")?;
                    if clip.media.is_some()
                        || !edit["index"].is_null()
                        || !edit["indices"].is_null()
                    {
                        return None;
                    }
                    self.selected.insert(Clip(&clip.uid));
                    if adding_notes {
                        continue;
                    }
                    if !(matches!(action, Some("update" | "delete" | "quantize"))
                        || last && matches!(action, Some("duplicate" | "split")))
                    {
                        return None;
                    }
                    if let Some(id) = edit["note_id"].as_str() {
                        self.notes.insert((&clip.uid, id));
                    } else {
                        let ids = edit["note_ids"].as_array()?;
                        if ids.is_empty() {
                            return None;
                        }
                        for id in ids {
                            self.notes.insert((&clip.uid, id.as_str()?));
                        }
                    }
                }
                "edit_clip" => {
                    let destination = edit["target_track"].as_str().unwrap_or(track);
                    if destination != track {
                        project.tracks.iter().find(|t| t.id == destination)?;
                        self.selected.insert(Track(destination));
                        self.selected.insert(AllocateClip(destination));
                    }
                    match action? {
                        "add" => {
                            self.selected.insert(AllocateClip(track));
                            if let Some(id) = edit["media_id"].as_str() {
                                self.selected.insert(Media(id));
                            }
                            continue;
                        }
                        "duplicate" | "split" => {
                            self.selected.insert(AllocateClip(destination));
                        }
                        "crossfade" => {
                            self.selected.insert(Clip(&placement("other_clip")?.uid));
                        }
                        "update" | "delete" | "trim" | "slip" => {}
                        _ => return None,
                    }
                    let clip = placement("clip")?;
                    self.selected.insert(Clip(&clip.uid));
                    if clip.media.is_none() {
                        self.selected.insert(WholePattern(&clip.pattern));
                    }
                }
                _ => return None,
            }
        }
        Some(())
    }

    fn placement(&mut self, track: &'a str, clip: &'a Clip, row: &str, shared: bool) {
        use Key::*;
        let placement = Clip(&clip.uid);
        self.require(placement, Track(track));
        if let Some(region) = &clip.media {
            self.link(placement, Media(&region.source));
            return;
        }
        let pattern = Pattern(&clip.pattern);
        let whole = WholePattern(&clip.pattern);
        self.link(placement, pattern);
        self.require(whole, pattern);
        let velocity = Parameter(track, "velocity");
        if self.edges.contains_key(&velocity) || self.selected.contains(&velocity) {
            self.require(placement, velocity);
            self.require(velocity, whole);
        }
        // Instance edits detach by copying every event, even for repeat 1 or
        // transpose 0. Include frozen users in the sharing decision.
        if shared
            || row
                .split("//")
                .next()
                .unwrap()
                .split_whitespace()
                .skip(4)
                .step_by(2)
                .any(|key| matches!(key, "repeat" | "transpose"))
        {
            self.require(pattern, whole);
        }
        for note in &clip.notes {
            let key = Note(&note.id);
            let occurrence = self.notes.remove(&(clip.uid.as_str(), note.id.as_str()));
            let source = self
                .notes
                .remove(&(clip.uid.as_str(), note.source_id.as_str()));
            if occurrence || source {
                self.selected.insert(key);
            }
            // Only bound events need graph edges. Other events are covered by
            // their own fingerprint or by the full source block when copied.
            if self.edges.contains_key(&key) || self.selected.contains(&key) {
                self.require(key, placement);
                self.require(whole, key);
            }
        }
    }
}

// Keep fixed-size digests per dependency class, never snapshots of up to
// 100,000 events for each outstanding preview. Row numbers are not identities.
pub(super) struct Evidence(BTreeMap<&'static str, Fingerprint>);

#[derive(Default)]
struct Digests(BTreeMap<&'static str, Sha256>);

impl Digests {
    fn add(&mut self, reason: &'static str, value: impl serde::Serialize) -> Option<()> {
        let digest = self.0.entry(reason).or_default();
        serde_json::to_writer(&mut *digest, &value).ok()?;
        digest.update(b"\n");
        Some(())
    }
}

const TRACK: &str = "A target track or its settings changed.";
const PARAMETER: &str = "A target parameter or its automation changed.";
const CLIP: &str = "A clip, its owner or the users of a shared source changed.";
const PATTERN: &str = "A pattern used by the batch changed.";
const CURVE: &str = "A curve, its users, binding or linked input changed.";
const ROUTING: &str = "Routing, a shared instrument or plug-in state changed.";

impl Evidence {
    pub(super) fn read(project: &Project, source: &str, edits: &[Value]) -> Option<Self> {
        use Key::*;
        let rows: Vec<_> = std::iter::once("")
            .chain(source.split_inclusive('\n'))
            .collect();
        let selected = Targets::collect(project, &rows, edits)?;
        let mut hashes = Digests::default();
        for track in &project.tracks {
            hashes.add("Track membership or order changed.", &track.id)?;
            for clip in track.all_clips() {
                // The allocator reserves moved UIDs even on other tracks.
                let origin = clip.uid.split_once(':')?.0;
                if selected.contains(&AllocateClip(&track.id))
                    || selected.contains(&AllocateClip(origin))
                {
                    hashes.add(
                        "The destination clip IDs changed.",
                        (&track.id, &clip.id, &clip.uid),
                    )?;
                }
                if selected.contains(&Clip(&clip.uid)) {
                    hashes.add(CLIP, (&track.id, &clip.uid, rows.get(clip.line)?))?;
                    for note in &clip.notes {
                        if selected.contains(&Note(&note.id)) {
                            hashes.add("A selected or curve-bound note changed.", note)?;
                        }
                    }
                }
            }
        }
        // Read validated command names and IDs only. Keep the original bytes
        // of dependencies absent from the expanded model, including unknown rows.
        let mut track = "";
        let mut pattern = "";
        for row in rows {
            let mut words = row.split("//").next()?.split_whitespace();
            let Some(command) = words.next() else {
                continue;
            };
            let reason = match command {
                "track" => {
                    track = words.next()?;
                    if !selected.contains(&Track(track)) {
                        continue;
                    }
                    TRACK
                }
                "pattern" => {
                    pattern = words.next()?;
                    if !selected.contains(&Pattern(pattern)) {
                        continue;
                    }
                    PATTERN
                }
                "end" => {
                    track = "";
                    pattern = "";
                    continue;
                }
                "note" | "step" => {
                    if !selected.contains(&WholePattern(pattern)) {
                        continue;
                    }
                    PATTERN
                }
                "clip" | "media_clip" | "frozen_clip" | "frozen_media_clip" => continue,
                "track_version" | "sound" | "color" | "key" | "midi_channel" | "midi_processor" => {
                    if !selected.contains(&Track(track)) {
                        continue;
                    }
                    TRACK
                }
                "gain" | "pan" | "mute" | "point" => {
                    let key = if command == "point" {
                        words.next()?
                    } else {
                        command
                    };
                    if !selected.contains(&Parameter(track, key))
                        && !selected.contains(&AllocateClip(track))
                    {
                        continue;
                    }
                    PARAMETER
                }
                "media" => {
                    if !selected.contains(&Media(words.next()?)) {
                        continue;
                    }
                    "A referenced media source changed."
                }
                "curve_source" | "curve_point" | "curve_instance" | "curve_preset" => {
                    let id = words.next()?;
                    let key = match command {
                        "curve_instance" => Instance(id),
                        "curve_preset" => Preset(id),
                        _ => Source(id),
                    };
                    if !selected.contains(&key) {
                        continue;
                    }
                    CURVE
                }
                "tempo" | "tempo_point" | "meter" | "meter_point" | "bars" => {
                    "The project time map or length changed."
                }
                "output" | "send" | "insert" | "solo" | "plugin_device" | "plugin_state"
                | "instrument_part" | "instrument_key" => ROUTING,
                _ => "A project-wide dependency changed.",
            };
            hashes.add(reason, (track, pattern, row))?;
        }
        Some(Self(
            hashes
                .0
                .into_iter()
                .map(|(key, hash)| (key, hash.finalize().into()))
                .collect(),
        ))
    }

    pub(super) fn check(&self, project: &Project, source: &str, edits: &[Value]) -> Outcome<()> {
        let current = Self::read(project, source, edits).ok_or_else(|| {
            conflict("A selected object was removed, moved or can no longer be resolved.")
        })?;
        for reason in self.0.keys().chain(current.0.keys()) {
            if self.0.get(reason) != current.0.get(reason) {
                return Err(conflict(reason));
            }
        }
        Ok(())
    }
}

#[test]
fn hosted_freeze_merge_tracks_only_selected_active_placements() {
    let source = "velto 1 id song\ntitle \"Song\"\ntempo 120\nmeter 4/4\nbars 1\n\
        media input \"in.mock\" 1\nmedia print \"out.mock\" 1\ntrack keys \"Keys\"\n\
        frozen_media_clip take 1:1 input 0 1\nmedia_clip active 1:1 print 0 1\nend\nfinish";
    let project = crate::format::parse(source).unwrap();
    let edit = |id| serde_json::json!({"op":"edit_clip","action":"update","track":"keys","clip":id,"start":1});
    assert!(Evidence::read(&project, source, &[edit("take")]).is_none());
    let edits = [edit("active")];
    let evidence = Evidence::read(&project, source, &edits).unwrap();
    let other = source.replace("input 0 1", "input 0 0.5");
    evidence
        .check(&crate::format::parse(&other).unwrap(), &other, &edits)
        .unwrap();
    let changed = source.replace("print 0 1", "print 0 0.5");
    assert!(
        evidence
            .check(&crate::format::parse(&changed).unwrap(), &changed, &edits)
            .is_err()
    );
}
