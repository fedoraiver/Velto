//! Project transactions stage only text edits. No live state, watcher, transport,
//! device, history or file changes occur until the final revision-checked save.
use super::{Change, Command, Outcome, Session, Value, conflict, edit, invalid, json};
use crate::api::{NoteAction, NoteEdit};
use std::collections::VecDeque;

const MAX_EDITS: usize = 8192;
const MAX_STAGES: usize = 128;

/// Only engine-owned jobs can attach a take ID or deactivate instrument clips.
pub(super) enum Publication<'a> {
    Recording(&'a str),
    Stems(&'a [crate::audio::wav::FreezeOutput]),
    Embedded {
        media_id: &'a str,
        output: Option<&'a crate::audio::wav::FreezeOutput>,
        recording: bool,
    },
    Freeze {
        track: &'a str,
        media_id: &'a str,
        output: Option<&'a crate::audio::wav::FreezeOutput>,
    },
}

fn can_batch(e: &NoteEdit) -> bool {
    e.action == NoteAction::Add
        || (matches!(e.action, NoteAction::Update | NoteAction::Delete)
            && (e.note_id.is_some() || e.note_ids.is_some()))
}

fn clear_switch_target(command: &Command) -> Option<&str> {
    match command {
        Command::SetTrack {
            track,
            mute: Some(false),
            solo: Some(false),
            gain: None,
            pan: None,
            ..
        } => Some(track),
        _ => None,
    }
}

fn decode(revision: u64, edits: Vec<Value>) -> Outcome<VecDeque<Command>> {
    if !(1..=MAX_EDITS).contains(&edits.len()) {
        return Err(invalid("Use 1 to 8192 edits per transaction."));
    }
    edits
        .into_iter()
        .enumerate()
        .map(|(i, mut request)| {
            let fields = request
                .as_object_mut()
                .ok_or_else(|| invalid("Each edit must be an object."))?;
            if fields.contains_key("revision") {
                return Err(invalid("Specify revision only on the transaction."));
            }
            if !matches!(
                fields.get("op").and_then(Value::as_str),
                Some(
                    "edit_note"
                        | "edit_clip"
                        | "edit_media"
                        | "edit_track"
                        | "edit_mix_snapshot"
                        | "edit_track_version"
                        | "edit_modulation"
                        | "edit_vca"
                        | "edit_network"
                        | "edit_routing"
                        | "edit_plugin_device"
                        | "edit_time_map"
                        | "set_tempo"
                        | "set_track"
                        | "set_key_map"
                        | "set_midi_chain"
                        | "set_instrument_parts"
                        | "set_parameter"
                        | "edit_parameter_macro"
                        | "edit_plugin_parameter"
                        | "edit_automation"
                        | "edit_curves"
                        | "persist_project_id"
                )
            ) {
                return Err(invalid(format!(
                    "Edit {i} is not a supported project operation."
                )));
            }
            fields.insert("revision".into(), revision.into());
            serde_json::from_value(request).map_err(|e| invalid(format!("Edit {i}: {e}")))
        })
        .collect()
}

impl Session {
    pub(super) fn transaction(
        &mut self,
        revision: u64,
        edits: Vec<Value>,
        preview: bool,
    ) -> Outcome<Value> {
        self.transaction_with_publication(revision, edits, preview, None)
    }

    pub(super) fn transaction_with_publication(
        &mut self,
        revision: u64,
        edits: Vec<Value>,
        preview: bool,
        publication: Option<Publication<'_>>,
    ) -> Outcome<Value> {
        self.check(revision)?;
        if let Some(error) = &self.doc.error {
            return Err(invalid(error));
        }
        let queue = decode(revision, edits)?;
        self.check_source_ids(&queue)?;
        let edit = (!preview).then(|| {
            super::history::batch(&queue, publication.as_ref(), self.history_edit.as_ref())
        });
        self.with_history_edit(edit, |s| {
            s.stage_transaction(revision, queue, preview, publication)
        })
    }

    fn stage_transaction(
        &mut self,
        revision: u64,
        mut queue: VecDeque<Command>,
        preview: bool,
        publication: Option<Publication<'_>>,
    ) -> Outcome<Value> {
        if queue.iter().any(|cmd| {
            matches!(cmd, Command::EditParameterMacro { .. })
                || matches!(cmd, Command::SetParameter { address, .. } if address.starts_with("macro:"))
        }) {
            if queue.len() != 1 || publication.is_some() {
                return Err(invalid("Submit one macro operation separately."));
            }
            return self.parameter_macro_transaction(revision, queue.pop_front().unwrap(), preview);
        }
        if queue.iter().any(|cmd| {
            matches!(cmd, Command::EditPluginParameter { .. })
                || matches!(cmd, Command::SetParameter {address, ..} if address.starts_with("plugin:"))
        }) {
            return self.plugin_transaction(revision, queue, preview);
        }
        if queue
            .iter()
            .any(|cmd| matches!(cmd, Command::EditNetwork { .. }))
        {
            if queue.len() == 1
                && publication.is_none()
                && let Some(Command::EditNetwork { network, .. }) = queue.pop_front()
            {
                return self.edit_network(revision, network, preview);
            }
            return Err(invalid("Edit one mixer network separately."));
        }
        if queue
            .iter()
            .any(|cmd| matches!(cmd, Command::EditPluginDevice(_)))
        {
            if queue.len() == 1
                && let Some(Command::EditPluginDevice(e)) = queue.pop_front()
            {
                return self.edit_plugin_device(e, preview);
            }
            return Err(invalid("Edit one plugin device separately."));
        }
        let change = self.track_change(queue.iter().filter_map(|command| match command {
            Command::EditTrack(edit) => Some(edit),
            _ => None,
        }));
        let reserved = self.pattern_ids()?;
        let count = queue.len();
        let mut source = self.doc.source.clone();
        let mut staged = None;
        let mut selected: Option<(String, Option<String>)> = None;
        let mut version_focus = None;
        let (mut stages, mut bytes, mut expanded) = (0, 0, 0);
        while let Some(command) = queue.pop_front() {
            let project = staged.as_ref().unwrap_or(self.project()?);
            // Bound repeated full passes even when a small file expands many repetitions.
            stages += 1;
            bytes += source.len();
            expanded += project
                .tracks
                .iter()
                .flat_map(|t| t.all_clips())
                .map(|c| c.notes.len())
                .sum::<usize>();
            if stages > MAX_STAGES || bytes > 64 * 1024 * 1024 || expanded > 2_000_000 {
                return Err(invalid(
                    "Transaction exceeds the staging budget. Group note edits by clip and ID.",
                ));
            }
            let result = match command {
                Command::EditTrack(e) => edit::track(project, &source, e).map_err(invalid)?,
                Command::EditTrackVersion(e) => {
                    let pending = self.prepare_version_focus(&e)?;
                    let clip = match &selected {
                        Some((track, clip)) if track == &e.track => clip.as_deref(),
                        None if self.state.track.as_ref() == Some(&e.track) => {
                            self.state.clip.as_deref()
                        }
                        _ => None,
                    };
                    let edit = edit::track_versions::edit(
                        project,
                        &source,
                        e,
                        clip,
                        self.managed.is_none(),
                    )
                    .map_err(invalid)?;
                    if edit.select.is_some() {
                        version_focus = Some(pending);
                    }
                    edit
                }
                Command::EditModulation { modulation, .. } => {
                    edit::modulation::replace(project, &source, modulation).map_err(invalid)?
                }
                Command::EditVca(e) => edit::vca::apply(project, &source, e).map_err(invalid)?,
                Command::EditMixSnapshot(e) => {
                    edit::mix_snapshots::apply(project, &source, &e).map_err(invalid)?
                }
                Command::EditRouting(e) => edit::routing(project, &source, e).map_err(invalid)?,
                Command::EditClip(e) => {
                    edit::clip(project, &source, e, &reserved).map_err(invalid)?
                }
                Command::EditMedia(e) => edit::media(project, &source, e).map_err(invalid)?,
                Command::EditTimeMap {
                    initial_meter,
                    changes,
                    ..
                } => edit::time_map(project, &source, initial_meter, changes).map_err(invalid)?,
                Command::EditNote(e) => {
                    let mut batch = vec![e];
                    if can_batch(&batch[0]) {
                        while let Some(Command::EditNote(next)) = queue.front() {
                            let first = &batch[0];
                            if !can_batch(next)
                                || next.track != first.track
                                || next.clip != first.clip
                                || next.scope != first.scope
                            {
                                break;
                            }
                            let Some(Command::EditNote(next)) = queue.pop_front() else {
                                unreachable!()
                            };
                            batch.push(next);
                        }
                    }
                    edit::note_batch(project, &source, &batch, &reserved).map_err(invalid)?
                }
                Command::PersistProjectId { .. } => crate::identity::persist(project, source),
                Command::SetTempo { tempo, .. } => {
                    edit::property(&mut source, None, "tempo", &tempo.to_string());
                    edit::Edit {
                        source,
                        select: None,
                    }
                }
                Command::SetInstrumentParts {
                    instance, parts, ..
                } => edit::parts::set(project, &source, &instance, &parts).map_err(invalid)?,
                Command::SetMidiChain {
                    track, processors, ..
                } => {
                    edit::midi_chain::set(project, &source, &track, &processors).map_err(invalid)?
                }
                Command::SetKeyMap {
                    track,
                    instance,
                    map,
                    ..
                } => edit::key_map(project, &source, &track, instance.as_deref(), &map)
                    .map_err(invalid)?,
                // Consecutive clears commute and never change track boundaries. Count
                // them as one full pass while retaining every edit for checks and history.
                command if clear_switch_target(&command).is_some() => {
                    let tracks: Vec<_> = std::iter::once(&command)
                        .chain(&queue)
                        .map_while(clear_switch_target)
                        .collect();
                    let extra = tracks.len() - 1;
                    let edit = edit::parameters::clear_switches(project, &source, &tracks)
                        .map_err(invalid)?;
                    queue.drain(..extra);
                    edit
                }
                Command::SetTrack {
                    track,
                    mute,
                    solo,
                    gain,
                    pan,
                    ..
                } => edit::parameters::mix(project, &source, &track, mute, solo, gain, pan)
                    .map_err(invalid)?,
                Command::SetParameter {
                    revision,
                    address,
                    value,
                    record_at,
                } => edit::parameters::set(project, &source, revision, address, value, record_at)
                    .map_err(invalid)?,
                Command::EditAutomation(e) => {
                    edit::parameters::automation(project, &source, e).map_err(invalid)?
                }
                Command::EditCurves { changes, .. } => {
                    edit::curves(project, &source, changes).map_err(invalid)?
                }
                _ => return Err(invalid("Unsupported transaction operation.")),
            };
            source = result.source;
            let (parsed, states) = self
                .parse_cache
                .parse_document(&source, &self.temporary_id)
                .map_err(invalid)?;
            if preview && queue.is_empty() && matches!(change, Change::DeleteTrackDevices(_)) {
                self.check_device_write(&parsed, &source, &states, &change)?;
                self.prepare_plugin_change(&states, &change)?;
            }
            if result.select.is_some() {
                selected = result.select;
            }
            if let Some((id, clip)) = &mut selected {
                if let Some(t) = parsed.tracks.iter().find(|t| t.id == *id) {
                    if !t.clips.iter().any(|c| Some(&c.id) == clip.as_ref()) {
                        *clip = None;
                    }
                } else {
                    selected = None;
                }
            }
            staged = Some(parsed);
        }
        let (recording, outputs, new_id): (Option<&str>, &[_], Option<&str>) = match publication {
            Some(Publication::Recording(id)) => (Some(id), &[], None),
            Some(Publication::Stems(outputs)) => {
                if preview
                    || self.workspace.is_none()
                    || !(1..=4).contains(&outputs.len())
                    || outputs.iter().enumerate().any(|(i, o)| {
                        let source = &o.loaded.native;
                        !matches!(o.target, crate::audio::wav::FreezeTarget::Package(_))
                            || source.path != format!("Media/{}.wav", source.id)
                            || !source.id.starts_with("import_")
                            || outputs[..i].iter().any(|p| p.loaded.native.id == source.id)
                    })
                {
                    return Err(invalid("Expected distinct new separation outputs."));
                }
                (None, outputs, None)
            }
            Some(Publication::Embedded {
                media_id,
                output,
                recording,
            }) => {
                if self.workspace.is_none()
                    || (!preview && output.is_none())
                    || output.is_some_and(|o| {
                        o.loaded.native.id != media_id
                            || !matches!(&o.target, crate::audio::wav::FreezeTarget::Package(_))
                    })
                {
                    return Err(invalid("Missing or mismatched package media."));
                }
                (
                    recording.then_some(media_id),
                    output.map_or(&[][..], std::slice::from_ref),
                    Some(media_id),
                )
            }
            Some(Publication::Freeze {
                track,
                media_id,
                output,
            }) => {
                source = edit::freeze(staged.as_ref().unwrap(), &source, track, media_id)
                    .map_err(invalid)?
                    .source;
                staged = Some(
                    self.parse_cache
                        .parse_document(&source, &self.temporary_id)
                        .map_err(invalid)?
                        .0,
                );
                if !preview && output.is_none() {
                    return Err(invalid("Missing freeze result."));
                }
                (
                    None,
                    output.map_or(&[][..], std::slice::from_ref),
                    Some(media_id),
                )
            }
            None => (None, &[], None),
        };
        let changed = source != self.doc.source;
        if preview {
            if let Some(project) = &staged {
                self.check_package_media_except(project, new_id.as_slice())?;
                self.hosts.check_buses(project).map_err(invalid)?;
            }
            if self.read().as_ref() != Ok(&self.doc.source) {
                return Err(conflict());
            }
            return Ok(
                json!({"revision":revision,"preview":true,"changed":changed,"count":count,
                "source":source,"project":staged,"status":self.state}),
            );
        }
        let version = self.save_with_publication(source, change, recording, outputs)?;
        if let Some((track, clip)) = selected {
            self.state.track = Some(track);
            self.state.clip = clip;
        }
        if let Some(focus) = version_focus {
            self.commit_version_focus(revision, focus);
        }
        let mut reply = json!({"revision":self.doc.revision,"preview":false,"changed":changed,"count":count,"status":self.state});
        if let Some(version) = version {
            reply["resource_version"] = json!(version);
        }
        Ok(reply)
    }
}
