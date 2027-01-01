//! Keep the public description on the same step as the private source.
//! Neither the selection nor the identity of the caller describes an edit.
use super::{
    Change, Command, Outcome, Project, Session, Value, invalid, json, transaction::Publication,
};
use crate::{
    api::{
        ClipAction, MediaAction, NoteAction, PluginDeviceAction, PointAction, RouteKind,
        TrackAction,
    },
    model::{
        curves::CurveChange,
        history::{Edit, Operation, Receipt, display_target},
    },
};
use std::collections::VecDeque;

#[cfg(test)]
#[path = "history/tests.rs"]
mod tests;

#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub(super) struct Step {
    pub actor_id: String,
    pub name: String,
    pub source: String,
    pub id: u64,
    pub edit: Edit,
    // Focus belongs to a live connection. It must not survive draft recovery.
    #[serde(skip)]
    pub version_focus: Option<super::track_versions::VersionFocus>,
}

pub(super) fn operation_name(edit: &Edit) -> String {
    serde_json::to_value(edit.operation)
        .ok()
        .and_then(|v| v.as_str().map(|s| s.replace('_', " ")))
        .unwrap_or_else(|| "project edit".into())
}

pub(super) fn transfer(from: &mut Vec<Step>, to: &mut Vec<Step>, source: String) {
    let step = from.pop().expect("Checked history step");
    to.push(Step { source, ..step });
}

impl Session {
    pub(super) fn sync_history(&mut self) {
        self.state.undo_id = self.undo.last().map(|s| s.id);
        self.state.redo_id = self.redo.last().map(|s| s.id);
        self.state.can_undo = self.state.undo_id.is_some();
        self.state.can_redo = self.state.redo_id.is_some();
    }

    // Nested actions use the actual inner command. A failed edit, preview or
    // no-op must never label a later write, including deferred engine jobs.
    pub(super) fn with_history_edit<T>(
        &mut self,
        edit: Option<Edit>,
        run: impl FnOnce(&mut Self) -> T,
    ) -> T {
        let previous = std::mem::replace(&mut self.history_edit, edit);
        let result = run(self);
        self.history_edit = previous;
        result
    }

    pub(super) fn restore_step(&mut self, redo: bool) -> Outcome<Value> {
        let stack = if redo { &self.redo } else { &self.undo };
        let step = stack
            .last()
            .ok_or_else(|| invalid("No history available."))?;
        if step.source == self.doc.source {
            if let Some(result) = self.restore_relink_step(redo) {
                return result;
            }
            return Err(invalid("The history step matches the current project."));
        }
        let focus = step.version_focus.clone();
        let history = Receipt {
            id: step.id,
            redo,
            edit: step.edit.clone(),
        };
        self.save(
            step.source.clone(),
            if redo { Change::Redo } else { Change::Undo },
        )?;
        if let Some(focus) = focus {
            self.restore_version_focus(&focus, redo);
        }
        self.retrospective.history(history.id, redo);
        Ok(json!({"revision": self.doc.revision, "status": self.state, "history": history}))
    }

    pub(super) fn committed_edit(&self, change: &Change, after: &Project) -> Edit {
        use Operation::*;
        let mut edit = self.history_edit.clone().unwrap_or_default();
        match change {
            Change::Plugin { instance, .. } if edit.operation == ProjectEdit => {
                edit.operation = PluginState;
                target(&mut edit, &format!("plugin:{instance}"));
            }
            Change::Undo | Change::Redo => {
                let (op, stack) = if matches!(change, Change::Undo) {
                    (Undo, &self.undo)
                } else {
                    (Redo, &self.redo)
                };
                edit.operation = op;
                if let Some(step) = stack.last() {
                    edit.targets.clone_from(&step.edit.targets);
                }
            }
            _ => {}
        }
        if matches!(edit.operation, SetTrack | SetParameter)
            && let Some(before) = &self.doc.project
        {
            for (a, b) in before
                .tracks
                .iter()
                .zip(&after.tracks)
                .filter(|(a, b)| a.id == b.id)
            {
                for (name, changed) in [
                    ("mute", a.mute != b.mute),
                    ("solo", a.solo != b.solo),
                    ("gain", a.gain_db != b.gain_db),
                    ("pan", a.pan != b.pan),
                ] {
                    if changed {
                        target(&mut edit, &format!("track:{}:{name}", a.id));
                    }
                }
            }
        }
        if edit.operation == UpdateTrack
            && let Some(before) = &self.doc.project
            && let Some(id) = edit.targets.first().and_then(|s| s.strip_prefix("track:"))
            && let Some(group) = before.track_group(id)
            && group.links(crate::model::track_groups::Link::Color)
        {
            let colors: std::collections::HashMap<_, _> =
                before.tracks.iter().map(|t| (&t.id, t.color)).collect();
            for track in &after.tracks {
                if colors.get(&track.id) != Some(&track.color) {
                    target(&mut edit, &format!("track:{}", track.id));
                }
            }
        }
        // Capture generated IDs only from the committed project. The edit's
        // resulting selection can point at an unrelated neighbor on deletion.
        if matches!(
            edit.operation,
            AddTrack | DuplicateTrack | AddClip | DuplicateClip | SplitClip
        ) && let Some(before) = self.doc.project.as_ref()
        {
            if matches!(edit.operation, AddTrack | DuplicateTrack) {
                let ids: std::collections::HashSet<_> =
                    before.tracks.iter().map(|t| &t.id).collect();
                for t in after.tracks.iter().filter(|t| !ids.contains(&t.id)).take(4) {
                    target(&mut edit, &format!("track:{}", t.id));
                }
            } else {
                let ids: std::collections::HashSet<_> = before
                    .tracks
                    .iter()
                    .flat_map(|t| t.all_clips())
                    .map(|c| &c.uid)
                    .collect();
                for c in after
                    .tracks
                    .iter()
                    .flat_map(|t| t.all_clips())
                    .filter(|c| !ids.contains(&c.uid))
                    .take(4)
                {
                    target(&mut edit, &format!("clip:{}", c.uid));
                }
            }
        }
        edit
    }
}

pub(super) fn target(edit: &mut Edit, address: &str) {
    if edit.targets.len() < 4
        && display_target(address)
        && !edit.targets.iter().any(|t| t == address)
    {
        edit.targets.push(address.to_owned());
    }
}

pub(super) fn batch(
    commands: &VecDeque<Command>,
    publication: Option<&Publication<'_>>,
    outer: Option<&Edit>,
) -> Edit {
    use Operation::*;
    if let Some(outer) = outer {
        let mut edit = outer.clone();
        // Recording commits can use a take ID with no destination fields.
        // Recover destinations from the actual decoded project writes.
        if matches!(
            edit.operation,
            MidiRecording | AudioRecording | RecoverMidi | PrependMidi
        ) {
            for item in commands.iter().filter_map(describe) {
                for address in item.targets {
                    target(&mut edit, &address);
                }
                if edit.targets.len() == 4 {
                    break;
                }
            }
        }
        return edit;
    }
    if let Some(Publication::Freeze { track, .. }) = publication {
        let mut edit = Edit {
            operation: FreezeTrack,
            ..Default::default()
        };
        target(&mut edit, &format!("track:{track}"));
        return edit;
    }
    let mut items = commands.iter().map(|cmd| describe(cmd).unwrap_or_default());
    let mut edit = items.next().unwrap_or_default();
    for item in items {
        if edit.operation != item.operation {
            if edit.operations.is_empty() {
                edit.operations.push(edit.operation);
            }
            if edit.operations.len() < 4 && !edit.operations.contains(&item.operation) {
                edit.operations.push(item.operation);
            }
            edit.operation = Transaction;
        }
        for address in &item.targets {
            target(&mut edit, address);
        }
        // Distinct ranges and values cannot be summarized by the first one.
        if (edit.start, edit.end) != (item.start, item.end) {
            edit.start = None;
            edit.end = None;
        }
        if edit.tempo != item.tempo {
            edit.tempo = None;
        }
    }
    if commands.len() > 1 {
        edit.count = Some(commands.len());
    }
    edit
}

// Only reference typed command fields whose meaning is part of the public
// project model. Never serialize a request, action payload or free-form text.
pub(super) fn describe(command: &Command) -> Option<Edit> {
    use Command as C;
    use Operation::*;
    let mut e = Edit::default();
    e.operation = match command {
        C::Apply { .. } => Apply,
        C::Replace { .. } => Replace,
        C::SetTempo { tempo, .. } => {
            e.tempo = Some(*tempo);
            SetTempo
        }
        C::SetTrack {
            track,
            mute,
            solo,
            gain,
            pan,
            ..
        } => {
            for (name, set) in [
                ("mute", mute.is_some()),
                ("solo", solo.is_some()),
                ("gain", gain.is_some()),
                ("pan", pan.is_some()),
            ] {
                if set {
                    target(&mut e, &format!("track:{track}:{name}"));
                }
            }
            SetTrack
        }
        C::SetMidiChain { track, .. } => {
            target(&mut e, &format!("track:{track}:midi_chain"));
            SetMidiChain
        }
        C::SetKeyMap {
            track, instance, ..
        } => {
            target(&mut e, &format!("track:{track}"));
            if let Some(id) = instance {
                target(&mut e, &format!("plugin:{id}"));
            }
            SetKeyMap
        }
        C::SetParameter {
            address, record_at, ..
        } => {
            target(&mut e, address);
            e.start = *record_at;
            SetParameter
        }
        C::EditParameterMacro { change, .. } => {
            target(&mut e, &format!("macro:{}", change.id()));
            if let Some(address) = change.address() {
                target(&mut e, address);
            }
            EditParameterMacro
        }
        C::EditPluginParameter { address, .. } => {
            target(&mut e, address);
            EditPluginParameter
        }
        C::EditTimeMap {
            changes,
            initial_meter,
            ..
        } => {
            if initial_meter.is_some() {
                target(&mut e, "project:meter");
            }
            for point in changes.iter().take(4) {
                target(&mut e, &format!("time_point:{}", point.id));
            }
            EditTimeMap
        }
        C::EditCurves { changes, .. } => {
            use CurveChange::*;
            for change in changes.iter().take(4) {
                let (kind, id) = match change {
                    AddSource { source } => ("curve_source", &source.id),
                    AddInstance { instance } => ("curve_instance", &instance.id),
                    ReplaceRange { source, .. } | DeleteSource { id: source } => {
                        ("curve_source", source)
                    }
                    DeletePreset { preset } => ("curve_preset", preset),
                    Brush { id, .. }
                    | UpdateInstance { id, .. }
                    | Detach { id, .. }
                    | SetLink { id, .. }
                    | BindNote { id, .. }
                    | SetChain { id, .. }
                    | LinkedCopy { id, .. }
                    | Bake { id, .. }
                    | SavePreset { id, .. }
                    | ApplyPreset { id, .. }
                    | DeleteInstance { id } => ("curve_instance", id),
                };
                target(&mut e, &format!("{kind}:{id}"));
            }
            EditCurves
        }
        C::SetInstrumentParts { instance, .. } => {
            target(&mut e, &format!("plugin:{instance}"));
            SetInstrumentParts
        }
        C::EditModulation { .. } => EditModulation,
        C::EditVca(edit) => {
            target(&mut e, &format!("vca:{}", edit.id));
            EditVca
        }
        C::EditMixSnapshot(edit) => {
            use crate::model::mix_snapshots::Action;
            target(&mut e, &format!("mix_snapshot:{}", edit.id));
            match edit.action {
                Action::Save => SaveMixSnapshot,
                Action::Rename => RenameMixSnapshot,
                Action::Recall => RecallMixSnapshot,
                Action::Delete => DeleteMixSnapshot,
            }
        }
        C::EditTrackVersion(edit) => {
            target(&mut e, &format!("track:{}", edit.track));
            EditTrackVersion
        }
        C::EditTrack(edit) => {
            if let Some(id) = &edit.track {
                target(&mut e, &format!("track:{id}"));
            }
            match edit.action {
                TrackAction::Add => AddTrack,
                TrackAction::Update => UpdateTrack,
                TrackAction::Duplicate => DuplicateTrack,
                TrackAction::Delete => DeleteTrack,
                TrackAction::Group => {
                    use crate::model::track_groups::GroupEdit;
                    if let Some(
                        GroupEdit::Create { id, .. }
                        | GroupEdit::Update { id, .. }
                        | GroupEdit::Delete { id },
                    ) = &edit.group
                    {
                        target(&mut e, &format!("track_group:{id}"));
                    }
                    EditTrackGroup
                }
            }
        }
        C::EditNetwork { network, .. } => {
            if let Some(id) = network["source"].as_str() {
                target(&mut e, &format!("track:{id}"));
            }
            UpdateRoute
        }
        C::EditRouting(edit) => {
            let kind = match edit.kind {
                RouteKind::Send => "send",
                RouteKind::Insert => "insert",
            };
            let mut address = format!("track:{}:{kind}", edit.track);
            if let Some(id) = &edit.id {
                address.push(':');
                address.push_str(id);
            }
            target(&mut e, &address);
            match edit.action {
                PointAction::Add => AddRoute,
                PointAction::Update => UpdateRoute,
                PointAction::Delete => DeleteRoute,
            }
        }
        C::ApplyMediaRelink { choices, .. } => {
            for id in choices.keys().take(4) {
                target(&mut e, &format!("media:{id}"));
            }
            RelinkMedia
        }
        C::EditMedia(edit) => {
            target(&mut e, &format!("media:{}", edit.id));
            if let Some(p) = &edit.placement {
                target(&mut e, &format!("track:{}", p.track));
                e.start = Some(p.start);
            }
            match edit.action {
                MediaAction::Add => AddMedia,
                MediaAction::Relink => RelinkMedia,
                MediaAction::Delete => DeleteMedia,
            }
        }
        C::EditClip(edit) => {
            target(&mut e, &format!("track:{}", edit.track));
            if edit.action != ClipAction::Add
                && let Some(id) = &edit.clip
            {
                target(&mut e, &format!("clip:{id}"));
            }
            if let Some(id) = &edit.target_track {
                target(&mut e, &format!("track:{id}"));
            }
            if let Some(id) = &edit.other_clip {
                target(&mut e, &format!("clip:{id}"));
            }
            e.start = edit.at.or(edit.start);
            e.end = edit.end.or_else(|| Some(edit.start? + edit.length?));
            match edit.action {
                ClipAction::Add => AddClip,
                ClipAction::Update => UpdateClip,
                ClipAction::Duplicate => DuplicateClip,
                ClipAction::Delete => DeleteClip,
                ClipAction::Split => SplitClip,
                ClipAction::Trim => TrimClip,
                ClipAction::Slip => SlipClip,
                ClipAction::Crossfade => Crossfade,
            }
        }
        C::EditNote(edit) => {
            target(&mut e, &format!("track:{}", edit.track));
            target(&mut e, &format!("clip:{}", edit.clip));
            for id in edit
                .note_id
                .iter()
                .chain(edit.note_ids.iter().flatten())
                .take(2)
            {
                target(&mut e, &format!("note:{id}"));
            }
            // Note start is local to a placement or pattern. Only a split
            // range is already expressed in project beats.
            if let Some(range) = edit.range {
                e.start = Some(range.start);
                e.end = Some(range.end);
            }
            match edit.action {
                NoteAction::Add => AddNote,
                NoteAction::Update => UpdateNote,
                NoteAction::Duplicate => DuplicateNote,
                NoteAction::Delete => DeleteNote,
                NoteAction::Quantize => QuantizeNote,
                NoteAction::Split => SplitNote,
            }
        }
        C::EditAutomation(edit) => {
            target(&mut e, &edit.address);
            e.start = edit.beat;
            match edit.action {
                PointAction::Add => AddPoint,
                PointAction::Update => UpdatePoint,
                PointAction::Delete => DeletePoint,
            }
        }
        C::ImportMidi { .. } => ImportMidi,
        C::ImportMusicXml { .. } => ImportMusicXml,
        C::ImportMidiControls { track, beat, .. } => {
            target(&mut e, &format!("track:{track}"));
            e.start = *beat;
            ImportMidiControls
        }
        C::MidiRecording(_) => MidiRecording,
        C::RetrospectiveMidi(request) => match request.action {
            crate::model::retrospective::Action::Recover => RecoverMidi,
            crate::model::retrospective::Action::Prepend => PrependMidi,
            _ => return None,
        },
        C::AudioRecording(_) => AudioRecording,
        C::ApplyChainPreset(load) => {
            target(&mut e, &format!("track:{}", load.track));
            ApplyChainPreset
        }
        C::EditPluginDevice(edit) => {
            if let Some(track) = &edit.track {
                target(&mut e, &format!("track:{track}"));
            }
            for id in edit.instance.iter().chain(&edit.new_instance) {
                target(&mut e, &format!("plugin:{id}"));
            }
            match edit.action {
                PluginDeviceAction::Add => AddPlugin,
                PluginDeviceAction::Place => PlacePlugin,
                PluginDeviceAction::Delete => DeletePlugin,
                PluginDeviceAction::Replace => ReplacePlugin,
                PluginDeviceAction::Move => MovePlugin,
                PluginDeviceAction::Copy => CopyPlugin,
                PluginDeviceAction::Bypass => BypassPlugin,
                PluginDeviceAction::Preset => PresetPlugin,
                PluginDeviceAction::Annotate => AnnotatePlugin,
            }
        }
        C::PersistProjectId { .. } => PersistProjectId,
        C::ReuseResource {
            id, track, start, ..
        } => {
            target(&mut e, id);
            if let Some(track) = track {
                target(&mut e, &format!("track:{track}"));
            }
            e.start = *start;
            ReuseResource
        }
        C::ThawTrack { track, .. } => {
            target(&mut e, &format!("track:{track}"));
            ThawTrack
        }
        _ => return None,
    };
    Some(e)
}
