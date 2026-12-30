use super::*;
use velto_protocol::BeatRange;

pub(crate) struct ClipSelection<'a> {
    pub focused_track: Option<&'a Track>,
    marquee: bool,
}

impl ClipSelection<'_> {
    pub(crate) fn can_deselect(&self) -> bool {
        self.focused_track.is_some() || self.marquee
    }
}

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

    pub(crate) fn clip_selection<'a>(
        &self,
        doc: &'a Document,
        status: &Status,
    ) -> ClipSelection<'a> {
        ClipSelection {
            focused_track: selected(doc, status).map(|(track, _)| track),
            marquee: self.marquee.as_ref().is_some_and(|m| {
                m.revision == doc.revision
                    && doc
                        .project
                        .as_ref()
                        .is_some_and(|p| m.range.within(p.beats()))
            }),
        }
    }

    pub(crate) fn deselect_clip(&mut self, doc: &Document, status: &Status) -> Option<Value> {
        let selection = self.clip_selection(doc, status);
        if !selection.can_deselect() {
            return None;
        }
        self.deselect("arrangement");
        // A marquee can exist without an engine selection.
        let track = selection.focused_track?;
        Some(json!({"op":"select","track":track.id}))
    }

    pub(super) fn reset_range(ctx: &egui::Context, doc: &Document) -> Value {
        let command = crate::actions::reset_loop_range();
        crate::music_controls::stage_loop(ctx, doc, &command);
        command
    }

    pub(super) fn ruler_menu(
        &mut self,
        ui: &mut Ui,
        doc: &Document,
        status: &Status,
        zh: bool,
        hints: &Hints,
    ) -> Option<Value> {
        let enabled = self.clip_selection(doc, status).can_deselect();
        let mut item = Button::new(tr(zh, "Deselect clip"));
        if enabled {
            let action = Action::Deselect;
            item = item.shortcut_text(mouse::ruler_hint(ui.ctx(), action, hints.action(action)));
        }
        if ui.add_enabled(enabled, item).clicked() {
            ui.close();
            return self.deselect_clip(doc, status);
        }
        let (start, end) = crate::music_controls::loop_range(ui.ctx(), doc, status);
        if (start > 0. || end > 0.) && !enabled {
            ui.weak(tr(zh, "Only a loop range is set. No clip is selected."));
        }
        {
            let reset = Action::ResetLoopRange;
            let keys = mouse::ruler_hint(ui.ctx(), reset, hints.action(reset));
            if menu_item(ui, zh, reset.name(), keys) {
                return Some(Self::reset_range(ui.ctx(), doc));
            }
        }
        None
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
        for &i in self.note_targets(doc, s) {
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
            let ids = self.note_targets(doc, s);
            if ids.is_empty() {
                return None;
            }
            selection["note_ids"] =
                json!(ids.iter().map(|&i| &clip.notes[i].id).collect::<Vec<_>>());
        }
        Some(selection)
    }
}
