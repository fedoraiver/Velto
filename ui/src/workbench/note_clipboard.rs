//! One in-memory clipboard per studio, shared by its piano roll windows.
use super::*;
use velto_protocol::note_clipboard::NoteClipboard;

#[cfg(test)]
mod tests;

impl Studio {
    pub(super) fn note_view(&self, action: Action, doc: &Document) -> Option<&Value> {
        let mut focused = self.views.iter().filter(|v| v["windowFocus"] == true);
        let view = focused.next()?;
        if focused.next().is_some()
            || !actions::enabled(view)
            || view["panel"] != "piano"
            || view["revision"] != doc.revision
            || doc.error.is_some()
            || self.draft.dirty
            || self.settings.open
            || self.panel_editor.open
            || self.file_action.is_some()
            || self.offline.is_some()
            || view["tracks"].is_array()
            || view["clip_uids"].is_array()
        {
            return None;
        }
        let (track, clip) = arrangement::selected(doc, &self.state)?;
        if clip.media.is_some() || view["track"] != track.id || view["clip"] != clip.id {
            return None;
        }
        if action == PasteNotes {
            self.note_clipboard.as_ref()?;
        } else if view["note_ids"].as_array()?.is_empty()
            && self.canvas.clipboard_note(doc, &self.state).is_none()
        {
            return None;
        }
        Some(view)
    }

    pub(super) fn note_request(&self, action: Action, doc: &Document) -> Option<Value> {
        let view = self.note_view(action, doc)?;
        let (_, clip) = arrangement::selected(doc, &self.state)?;
        let mut selection = json!({"track":view["track"],"clip":clip.uid});
        let mut arguments = json!({});
        if action == PasteNotes {
            arguments = json!({"clipboard":self.note_clipboard,
                "beat":view["range"]["start"].as_f64().unwrap_or(self.state.beat)});
        } else if let Some(id) = self.canvas.clipboard_note(doc, &self.state) {
            selection["note_ids"] = json!([id]);
        } else {
            // The panel may have been resized or scrolled since shortcut lookup.
            // Never cut a different occurrence than the one that enabled the binding.
            let current = self.canvas.note_targets(doc, &self.state);
            let expected = view["note_ids"].as_array()?.iter().map(Value::as_str);
            if !expected.eq(current
                .iter()
                .map(|&i| clip.notes.get(i).map(|n| n.id.as_str())))
            {
                return None;
            }
            selection["note_ids"] = view["note_ids"].clone();
        }
        Some(
            json!({"op":"execute_action","origin":"gui","id":action.id(),
            "revision":doc.revision,"selection":selection,"arguments":arguments}),
        )
    }

    pub(crate) fn receive_notes(&mut self, reply: &Value) -> Option<usize> {
        if reply["ok"] != true {
            return None;
        }
        let value = reply["result"].get("clipboard")?;
        let data: NoteClipboard = serde_json::from_value(value.clone()).ok()?;
        data.validate().ok()?;
        let count = data.notes.len();
        self.note_clipboard = Some(data);
        Some(count)
    }
}
