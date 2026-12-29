use super::*;
use velto_protocol::BeatRange;

impl Canvas {
    fn piano_target(&self, panel: &str) -> bool {
        match panel {
            "piano" => true,
            "arrangement" => false,
            _ => self.piano_focus,
        }
    }

    pub(crate) fn deselect(&mut self, panel: &str) {
        // Keep the editor target so a subsequent Delete or transpose cannot fall
        // through from an empty note selection to the whole clip.
        let piano = self.piano_target(panel);
        self.clear_note_selection();
        self.piano_focus = piano;
    }

    pub(crate) fn deselect_clip(&mut self, status: &Status) -> Option<Value> {
        self.deselect("arrangement");
        status.clip.as_ref()?;
        Some(json!({"op":"select","track":status.track.as_ref()?}))
    }

    pub(crate) fn zoom_selection(&mut self, doc: &Document, s: &Status, panel: &str) {
        if !self.piano_target(panel) {
            let range = match &self.marquee {
                Some(m) if m.revision == doc.revision => m.range,
                Some(_) => return,
                None => {
                    let Some((_, clip)) = selected(doc, s) else {
                        return;
                    };
                    BeatRange {
                        start: clip.start,
                        end: clip.start + clip.length,
                    }
                }
            };
            self.tracks.zoom_selection(doc.revision, range);
            return;
        }
        let Some((track, clip)) = selected(doc, s) else {
            return;
        };
        let mut bounds = BeatRange {
            start: clip.length,
            end: 0.,
        };
        let (mut low, mut high) = (127, 0);
        for &i in self.selection.indices(doc, s) {
            let n = &clip.notes[i];
            bounds.start = bounds.start.min(n.start);
            bounds.end = bounds.end.max(n.start + n.length);
            low = low.min(n.midi);
            high = high.max(n.midi);
        }
        if let Some(range) = self.selection.range(doc, s) {
            bounds.start = (range.start - clip.start).max(0.);
            bounds.end = (range.end - clip.start).min(clip.length);
        }
        if bounds.within(clip.length) {
            if !self
                .opened
                .as_ref()
                .is_some_and(|(t, c)| t == &track.id && c == &clip.id)
            {
                self.roll = View::default();
                self.opened = Some((track.id.clone(), clip.id.clone()));
            }
            if low <= high {
                self.roll
                    .center(127. - (f32::from(low) + f32::from(high)) * 0.5);
            }
            self.roll.zoom_selection(doc.revision, bounds);
        }
    }

    pub(crate) fn edit_selection(
        &self,
        doc: &Document,
        s: &Status,
        panel: &str,
        action: Action,
    ) -> Option<Value> {
        let mix = matches!(action, Action::ToggleMute | Action::ToggleSolo);
        let piano = self.piano_target(panel);
        if let Some(m) = &self.marquee
            && !piano
        {
            if m.revision != doc.revision {
                return None;
            }
            let mut selection = json!({});
            m.context(doc.project.as_ref()?, &mut selection);
            return (mix || !selection["note_ids"].as_array()?.is_empty()).then_some(selection);
        }
        if mix {
            return Some(json!({"track":s.track.as_ref()?}));
        }
        let (track, clip) = selected(doc, s)?;
        if clip.media.is_some() {
            return None;
        }
        let mut selection = json!({"track":track.id,"clip":clip.uid});
        if piano {
            let ids = self.selection.indices(doc, s);
            if ids.is_empty() {
                return None;
            }
            selection["note_ids"] =
                json!(ids.iter().map(|&i| &clip.notes[i].id).collect::<Vec<_>>());
        }
        Some(selection)
    }
}
