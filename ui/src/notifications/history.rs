//! Project edit details come from the confirmed engine response, never
//! the current selection, a guessed action or an untrusted request label.
use super::{Origin, Studio, tr};
use serde_json::Value;
use velto_protocol::history::{Edit, Operation, Receipt, display_target};

const EMPTY_HISTORY: &str = "No history available.";

fn label(operation: Operation) -> &'static str {
    use Operation::*;
    match operation {
        ProjectEdit => "Project edit",
        Apply => "Apply project source",
        Replace => "Replace project text",
        SetTempo => "Set tempo",
        SetKeyMap => "Set key map",
        SetMidiChain => "Set MIDI chain",
        SetTrack => "Set track mix",
        SaveMixSnapshot => "Save mix snapshot",
        RenameMixSnapshot => "Rename mix snapshot",
        RecallMixSnapshot => "Recall mix snapshot",
        DeleteMixSnapshot => "Delete mix snapshot",
        SetParameter => "Set parameter",
        EditParameterMacro => "Edit parameter macro",
        EditPluginParameter => "Edit plug-in parameter",
        EditTimeMap => "Edit tempo and meter",
        EditCurves => "Edit curves",
        SetInstrumentParts => "Set instrument parts",
        AddTrack => "Add track",
        UpdateTrack => "Edit track",
        DuplicateTrack => "Duplicate track",
        DeleteTrack => "Delete track",
        EditTrackGroup => "Edit track group",
        EditTrackVersion => "Edit track version",
        EditModulation => "Edit modulation",
        EditVca => "Edit VCA",
        AddRoute => "Add routing",
        UpdateRoute => "Edit routing",
        DeleteRoute => "Delete routing",
        AddMedia => "Add media",
        RelinkMedia => "Relink media",
        DeleteMedia => "Delete media",
        AddClip => "Add clip",
        UpdateClip => "Edit clip",
        DuplicateClip => "Duplicate clip",
        DeleteClip => "Delete clip",
        SplitClip => "Split clip",
        TrimClip => "Trim clip",
        SlipClip => "Slip clip",
        Crossfade => "Crossfade clips",
        AddNote => "Add notes",
        UpdateNote => "Edit notes",
        DuplicateNote => "Duplicate notes",
        DeleteNote => "Delete notes",
        QuantizeNote => "Quantize notes",
        SplitNote => "Split notes",
        AddPoint => "Add automation point",
        UpdatePoint => "Edit automation point",
        DeletePoint => "Delete automation point",
        ImportMidi => "Import MIDI",
        ImportMidiControls => "Import MIDI controls",
        ImportMusicXml => "Import MusicXML",
        MidiRecording => "Commit MIDI recording",
        RecoverMidi => "Recover MIDI",
        PrependMidi => "Prepend previous performance",
        AudioRecording => "Commit audio recording",
        AddPlugin => "Add plug-in",
        PlacePlugin => "Place plug-in",
        DeletePlugin => "Delete plug-in",
        ReplacePlugin => "Replace plug-in",
        MovePlugin => "Move plug-in",
        CopyPlugin => "Copy plug-in",
        BypassPlugin => "Set plug-in bypass",
        PresetPlugin => "Apply plug-in preset",
        ApplyChainPreset => "Apply plug-in chain",
        AnnotatePlugin => "Update plug-in metadata",
        PluginState => "Save plug-in state",
        PersistProjectId => "Save project ID",
        ReuseResource => "Reuse resource",
        FreezeTrack => "Freeze track",
        ThawTrack => "Thaw track",
        Consolidate => "Consolidate clips",
        Transaction => "Batch edit",
        UndoChange => "Selective undo",
        Undo => "Undo",
        Redo => "Redo",
        RestoreSnapshot => "Restore project snapshot",
    }
}

fn detail(zh: bool, edit: &Edit) -> String {
    let mut parts = vec![tr(zh, label(edit.operation))];
    if edit.operation == Operation::Transaction {
        parts.extend(edit.operations.iter().take(4).map(|op| tr(zh, label(*op))));
    }
    if let Some(tempo) = edit.tempo {
        parts.push(format!("{tempo} BPM"));
    }
    if let Some(count) = edit.count {
        parts.push(format!("{} {count}", tr(zh, "Edits in batch")));
    }
    if let Some(start) = edit.start {
        parts.push(if let Some(end) = edit.end {
            format!("{} [{start}, {end})", tr(zh, "Project beats"))
        } else {
            format!("{} {start}", tr(zh, "Project beat"))
        });
    }
    parts.extend(
        edit.targets
            .iter()
            .filter(|a| display_target(a))
            .take(4)
            .cloned(),
    );
    parts.join(" · ")
}

impl Studio {
    // Each explicit Undo gets feedback. Only replies check this revision,
    // so a delayed duplicate cannot add another message for the same state.
    pub(crate) fn report_empty_history(&mut self, revision: u64, origin: Option<Origin>) {
        self.notifications.empty_history = Some(revision);
        self.fail_from(tr(self.settings.zh, EMPTY_HISTORY), origin);
    }

    // Settings history calls this only after the preferences write succeeds.
    pub(crate) fn history_success(&mut self, redo: bool, detail: &str, origin: Option<Origin>) {
        self.notifications.empty_history = None;
        let verb = tr(self.settings.zh, if redo { "Redid" } else { "Undid" });
        self.notice = format!("{verb} · {detail}");
        self.error = false;
        self.notifications.post(&self.notice, false, origin);
    }

    pub(crate) fn history_response(
        &mut self,
        op: &str,
        reply: &Value,
        origin: Option<Origin>,
    ) -> bool {
        let history = &reply["result"]["history"];
        let direct = matches!(op, "undo" | "redo" | "undo_change");
        if reply["ok"] == true {
            if (direct || matches!(op, "execute_action" | "editor_history"))
                && !history.is_null()
                && let Ok(receipt) = serde_json::from_value::<Receipt>(history.clone())
                && (!direct || (op == "redo") == receipt.redo)
            {
                self.history_success(
                    receipt.redo,
                    &detail(self.settings.zh, &receipt.edit),
                    origin,
                );
                return true;
            }
            return false;
        }
        let Some(error) = reply["error"].as_str() else {
            return false;
        };
        let empty = error == EMPTY_HISTORY;
        if !direct && op != "editor_history" && !(op == "execute_action" && empty) {
            return false;
        }
        if empty {
            let revision = reply["revision"]
                .as_u64()
                .or_else(|| self.doc.as_ref().map(|d| d.revision))
                .unwrap_or_default();
            if self.notifications.empty_history != Some(revision) {
                self.report_empty_history(revision, origin);
            }
        } else {
            self.fail_from(velto_protocol::history::diagnostic(error), origin);
        }
        true
    }
}
