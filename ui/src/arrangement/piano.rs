mod audition;
mod feedback;
mod ghost_notes;
mod hover;
mod key_map;
mod keys;
mod pending;
mod scale;
use feedback::Feedback;
pub(super) use ghost_notes::GhostNotes;
use hover::NoteGrid;
pub(super) use hover::NoteSurface;
pub(crate) use key_map::Editor as KeyEditor;

use super::timeline::Gesture;
use super::*;
use crate::lane_divider;
pub(crate) use scale::PianoScale;
pub(super) use scale::Rows;
use scale::{Pitches, Roll as Timeline};
use std::collections::HashSet;
use velto_protocol::{BeatRange, Note};

// An expanded note's index is valid only for the document and placement it came from.
#[derive(Default)]
pub(super) struct Selection {
    revision: u64,
    track: String,
    clip: String,
    ids: Vec<usize>,
    stable: Vec<String>,
    placement: Option<Id>,
    range: Option<BeatRange>,
    range_pitches: Option<(u8, u8)>,
    zoom: Option<NoteZoom>,
    boxed: bool,
}

// Resolve against the displayed placement, including a released edit waiting for sync.
struct NoteZoom {
    revision: u64,
    placement: Id,
    indices: Vec<usize>,
}

impl Selection {
    fn current(&self, doc: &Document, status: &Status) -> bool {
        self.revision == doc.revision
            && status.track.as_ref() == Some(&self.track)
            && status.clip.as_ref() == Some(&self.clip)
            && selected(doc, status).is_some_and(|(_, clip)| {
                Some(pending::key(doc, clip)) == self.placement
                    && self
                        .ids
                        .iter()
                        .zip(&self.stable)
                        .all(|(&index, id)| clip.notes.get(index).is_some_and(|n| n.id == *id))
            })
    }

    pub(super) fn range(&self, doc: &Document, status: &Status) -> Option<BeatRange> {
        self.range.filter(|_| self.current(doc, status))
    }

    pub(super) fn refresh(&mut self, doc: &Document, status: &Status) {
        if self.stable.is_empty() || doc.revision == self.revision {
            return;
        }
        let Some((track, clip)) = selected(doc, status)
            .filter(|(_, clip)| Some(pending::key(doc, clip)) == self.placement)
        else {
            *self = Self::default();
            return;
        };
        let by_id: std::collections::HashMap<_, _> = clip
            .notes
            .iter()
            .enumerate()
            .map(|(i, n)| (n.id.as_str(), i))
            .collect();
        let indices = self
            .stable
            .iter()
            .filter_map(|id| by_id.get(id.as_str()).copied())
            .collect();
        self.set(doc, track, clip, indices, self.boxed);
    }
    pub(super) fn indices(&self, doc: &Document, status: &Status) -> &[usize] {
        if self.current(doc, status) {
            &self.ids
        } else {
            &[]
        }
    }

    fn set(&mut self, doc: &Document, track: &Track, clip: &Clip, ids: Vec<usize>, boxed: bool) {
        self.range = None;
        self.range_pitches = None;
        self.zoom = None;
        self.boxed = boxed && !ids.is_empty();
        self.revision = doc.revision;
        self.track.clone_from(&track.id);
        self.clip.clone_from(&clip.id);
        self.placement = Some(pending::key(doc, clip));
        self.stable = ids.iter().map(|&i| clip.notes[i].id.clone()).collect();
        self.ids = ids;
    }
}

pub(super) fn note_request(
    revision: u64,
    action: &str,
    track: &Track,
    clip: &Clip,
    indices: &[usize],
) -> Value {
    let mut request = json!({"op":"edit_note","revision":revision,"action":action,"track":track.id,"clip":clip.id});
    match indices {
        [] => (),
        [idx] => request["note_id"] = json!(clip.notes[*idx].id),
        _ => {
            request["note_ids"] = json!(
                indices
                    .iter()
                    .map(|&i| &clip.notes[i].id)
                    .collect::<Vec<_>>()
            )
        }
    }
    request
}

impl Canvas {
    pub(super) fn zoom_notes(&mut self, doc: &Document, status: &Status) {
        let Some((_, clip)) = selected(doc, status).filter(|(_, c)| c.media.is_none()) else {
            return;
        };
        let indices = self.note_targets(doc, status);
        if !indices.is_empty() || self.selection.range(doc, status).is_some() {
            self.selection.zoom = Some(NoteZoom {
                revision: doc.revision,
                placement: pending::key(doc, clip),
                indices: indices.to_vec(),
            });
        }
    }

    fn apply_note_zoom(&mut self, doc: &Document, status: &Status, clip: &Clip, rows: &Rows) {
        let Some(target) = self.selection.zoom.take() else {
            return;
        };
        if target.revision != doc.revision || target.placement != pending::key(doc, clip) {
            return;
        }
        let mut time = BeatRange {
            start: clip.length,
            end: 0.,
        };
        let (mut first, mut last) = (rows.len(), 0);
        for index in target.indices {
            let Some(note) = clip.notes.get(index).filter(|n| rows.visible(n.midi)) else {
                continue;
            };
            time.start = time.start.min(note.start);
            time.end = time.end.max(note.start + note.length);
            let row = rows.row(note.midi);
            first = first.min(row);
            last = last.max(row);
        }
        if let Some(range) = self.selection.range(doc, status) {
            time.start = (range.start - clip.start).max(0.);
            time.end = (range.end - clip.start).min(clip.length);
            if first > last
                && let Some((high, low)) = self.selection.range_pitches
            {
                first = rows.center(high);
                last = rows.center(low);
            }
        }
        if first <= last && time.within(clip.length) {
            self.roll.zoom_selection(doc.revision, time, first, last);
        }
    }

    pub fn piano_input(&self, track: &Track, midi: u8) -> u8 {
        Pitches::new(&self.piano_scale, track).input(midi)
    }

    pub fn set_piano_overlay(&mut self, data: &Value) {
        if let Some(revision) = data["revision"].as_u64()
            && let Ok(marks) = serde_json::from_value::<Vec<velto_protocol::PianoMark>>(
                data["arguments"]["marks"].clone(),
            )
            && marks.len() <= velto_protocol::MAX_PIANO_MARKS
        {
            self.piano_overlay = (!marks.is_empty()).then_some((revision, marks));
        }
    }

    pub fn selected_note(&self, doc: &Document, status: &Status) -> Option<usize> {
        self.selection.indices(doc, status).first().copied()
    }

    pub fn select_all(&mut self, doc: &Document, status: &Status) {
        if let Some((track, clip)) = selected(doc, status).filter(|(_, c)| c.media.is_none()) {
            self.marquee = None;
            self.piano_focus = true;
            let rows = Pitches::new(&self.piano_scale, track).rows;
            let ids = visible_indices(clip, &rows);
            self.selection.set(doc, track, clip, ids, true);
        }
    }

    pub fn quantize(&self, doc: &Document, status: &Status, grid: f64) -> Option<Value> {
        if grid <= 0. {
            return None;
        }
        if let Some(m) = &self.marquee {
            return m.request(doc, NoteChange::Quantize(grid));
        }
        let (track, clip) = selected(doc, status)?;
        if clip.notes.is_empty()
            || (self.selection.range(doc, status).is_some()
                && self.selection.indices(doc, status).is_empty())
        {
            return None;
        }
        let mut ids = self.note_targets(doc, status);
        let visible;
        if ids.is_empty() && self.piano_focus {
            let rows = Pitches::new(&self.piano_scale, track).rows;
            if rows.len() < 128 {
                visible = visible_indices(clip, &rows);
                if visible.is_empty() {
                    return None;
                }
                ids = &visible;
            }
        }
        let mut request = note_request(doc.revision, "quantize", track, clip, ids);
        request["grid"] = json!(grid);
        Some(request)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn piano(
        &mut self,
        ui: &mut Ui,
        doc: &Document,
        status: &Status,
        zh: bool,
        theme: &mut Theme,
        grid: f64,
        hints: &Hints,
    ) -> Option<Value> {
        self.clear_piano_hover();
        let previous_surface = self.note_surface.take();
        let Some((track, source)) = selected(doc, status).filter(|(_, c)| c.media.is_none()) else {
            self.ghost_notes.clear_surface();
            self.opened = None;
            self.selection = Selection::default();
            self.piano_focus = false;
            self.piano_hover_focus = false;
            let (r, _) = ui.allocate_exact_size(ui.available_size(), Sense::hover());
            ui.painter().rect_filled(r, 0, theme.bg);
            ui.painter_at(r).text(
                r.center(),
                Align2::CENTER_CENTER,
                tr(zh, "Select a clip to edit its notes"),
                FontId::proportional(13.),
                theme.muted,
            );
            return None;
        };
        let pending = Self::pending_notes(ui.ctx(), doc, source);
        let clip = pending.as_deref().unwrap_or(source);
        let editable = pending.is_none() && doc.error.is_none();
        if doc.error.is_some()
            || previous_surface.is_some_and(|s| {
                s.placement != pending::key(doc, source) || s.waiting != pending.is_some()
            })
        {
            self.roll.cancel_row_input();
        }
        let footer = lane_divider::velocity_height(ui, theme);
        let scale = self.piano_scale.clone();
        let pitches = Pitches::new(&scale, track);
        let rows = &pitches.rows;
        let previous = self.roll_rows.replace(*rows);
        if !self
            .opened
            .as_ref()
            .is_some_and(|(a, b)| *a == track.id && *b == clip.id)
        {
            let lo = clip.notes.iter().map(|n| n.midi).min().unwrap_or(60);
            let hi = clip.notes.iter().map(|n| n.midi).max().unwrap_or(60);
            self.roll = View::default();
            self.roll
                .center((rows.center(hi) + rows.center(lo)) as f32 * 0.5);
            self.opened = Some((track.id.clone(), clip.id.clone()));
        } else if let Some(old) = previous
            && old != *rows
        {
            self.roll.remap_center(|row| rows.center(old.midi(row)));
        }
        self.apply_note_zoom(doc, status, clip, rows);
        let geometry = Geometry {
            header: vec2(
                theme
                    .canvas
                    .piano_keys
                    .width
                    .min((ui.available_width() - crate::zoom::BAR - 16.).max(32.)),
                22.,
            ),
            footer,
            rows: rows.len(),
            row: theme.piano_row.clamp(10., 30.),
            keep_center: true,
            length: clip.length,
        };
        let timeline = ui
            .push_id("piano", |ui| {
                self.roll.open(
                    ui,
                    geometry,
                    doc.revision,
                    grid,
                    self.snap_mode,
                    self.gestures,
                    theme,
                )
            })
            .inner?;
        self.sync_version_notes(doc, status);
        self.selection.refresh(doc, status);
        let ids = self.selection.indices(doc, status);
        if rows.len() < 128 && ids.iter().any(|&i| !rows.visible(clip.notes[i].midi)) {
            let visible = ids
                .iter()
                .copied()
                .filter(|&i| rows.visible(clip.notes[i].midi))
                .collect();
            self.selection
                .set(doc, track, clip, visible, self.selection.boxed);
        }
        let mut t = Timeline { timeline, pitches };
        self.ghost_notes.project(&t, doc, clip);
        let reference = self
            .ghost_notes
            .pointer(&mut t, doc, clip, self.tool, editable);
        let mut piano_input = if reference.quiet {
            None
        } else {
            audition::pointer(ui, &t, clip, self.tool, self.gestures.audition_edits)
        };
        if reference.start_draw
            && let Some(input) = &mut piano_input
        {
            input.start = true;
        }
        self.curve_ruler = Some(t.curve_ruler(clip.start));
        let mut result = reference.select;
        if result.is_some() {
            self.deselect("piano");
        }
        let ids = self.selection.indices(doc, status);
        let mut feedback = None;
        let mut released = None;
        let mut added = None;
        let mut clipboard = None;
        let click = t
            .gesture
            .filter(|g| g.commit && !g.drag)
            .map(|g| g.origin)
            .or_else(|| t.menu.filter(|_| t.response.secondary_clicked()));
        let dispatch = if let Some(dispatch) = reference.dispatch {
            dispatch
        } else if let Some(pos) = click {
            let target = hit(&t, clip, pos);
            let data = mouse_at(&t, track, clip, pos, target);
            match target {
                Target::Note(i, Part::Move | Part::Length) => mouse::route(
                    &t.response,
                    mouse::Target::Note,
                    (&clip.uid, &clip.notes[i].id),
                    data,
                    self.gestures.right_erase,
                ),
                Target::Space => mouse::route(
                    &t.response,
                    mouse::Target::EmptyRoll,
                    &clip.uid,
                    data,
                    false,
                ),
                Target::Key(midi) => mouse::route(
                    &t.response,
                    mouse::Target::PianoKey,
                    (&clip.uid, midi),
                    data,
                    false,
                ),
                _ => Dispatch::Unbound,
            }
        } else {
            Dispatch::Unbound
        };
        if let Some(g) = t.gesture {
            self.piano_focus = true;
            let target = hit(&t, clip, g.origin);
            if !matches!(target, Target::None) {
                self.marquee = None;
            }
            match target {
                Target::Note(index, part) => {
                    let mut indices = ids.to_vec();
                    if dispatch == Dispatch::Local
                        || (dispatch == Dispatch::Unbound
                            && self.tool == Tool::Erase
                            && part != Part::Velocity)
                    {
                        if g.commit {
                            result =
                                Some(note_request(doc.revision, "delete", track, clip, &[index]));
                        }
                    } else if !g.drag && g.modifiers.shift && part != Part::Velocity {
                        if let Some(i) = indices.iter().position(|&i| i == index) {
                            indices.remove(i);
                        } else {
                            indices.insert(0, index);
                        }
                        self.selection.set(
                            doc,
                            track,
                            clip,
                            indices,
                            self.selection.boxed && !ids.is_empty(),
                        );
                    } else {
                        if let Some(i) = indices.iter().position(|&i| i == index) {
                            indices.swap(0, i);
                        } else {
                            indices = vec![index];
                        }
                        // A second drag cannot compute group deltas against unconfirmed notes.
                        if editable && (g.drag || part == Part::Velocity) {
                            let copy =
                                part == Part::Move && (g.modifiers.ctrl || g.modifiers.command);
                            let mut request = note_request(
                                doc.revision,
                                if copy { "duplicate" } else { "update" },
                                track,
                                clip,
                                &indices,
                            );
                            let (changed, notes) =
                                preview_change(&t, clip, &indices, part, g, &mut request);
                            if let Some(input) = &mut piano_input {
                                input.edit(&clip.notes[index], &request);
                            }
                            if changed && g.commit {
                                let mut after = clip.clone();
                                for (index, mut note) in indices.into_iter().zip(notes) {
                                    if copy {
                                        note.id.clear();
                                        note.source_id.clear();
                                        after.notes.push(note);
                                    } else {
                                        after.notes[index] = note;
                                    }
                                }
                                released =
                                    Some(pending::stage(ui.ctx(), doc, source, &request, after));
                                result = Some(request);
                            } else if !g.commit {
                                feedback = Some(Feedback::Edit {
                                    indices,
                                    notes,
                                    part,
                                });
                            }
                        }
                        // A drag's anchor is local to this gesture. Never promote it
                        // to a selection or replace a group during a preview.
                        if g.commit && !ids.contains(&index) {
                            self.selection = Selection::default();
                        }
                    }
                }
                // A selection-tool click releases explicit targets before a
                // pointer-create binding can consume the same empty cell.
                Target::Space
                    if !g.drag
                        && g.commit
                        && self.tool == Tool::Select
                        && !ids.is_empty()
                        && matches!(dispatch, Dispatch::Local | Dispatch::Unbound)
                        && g.modifiers == Modifiers::NONE =>
                {
                    self.deselect("piano")
                }
                Target::Space
                    if dispatch == Dispatch::Local
                        || (dispatch == Dispatch::Unbound && self.tool == Tool::Draw) =>
                {
                    let note = create_note(&t, g.origin, g.point);
                    if editable
                        && self.gestures.audition_edits
                        && (self.tool != Tool::Draw || reference.dispatch.is_some())
                    {
                        let mut input =
                            crate::keyboard::PianoInput::new(ui, crate::layout::Panel::Piano);
                        input.notes.push(Some((note.midi, note.velocity)));
                        input.end = true;
                        piano_input = Some(input);
                    }
                    if editable && g.commit {
                        self.selection = Selection::default();
                        added = Some(note);
                    } else if editable {
                        feedback = Some(Feedback::Draw(note));
                    }
                }
                Target::Space | Target::VelocityLane if g.drag => {
                    let stems = matches!(target, Target::VelocityLane);
                    let bounds = if stems {
                        velocity_bounds(&t)
                    } else {
                        t.content()
                    };
                    let marquee = Rect::from_two_pos(bounds.clamp(g.origin), bounds.clamp(g.point));
                    let range = BeatRange {
                        start: clip.start + t.beat(marquee.left()),
                        end: clip.start + t.beat(marquee.right()),
                    };
                    let mut indices = if g.modifiers.shift {
                        ids.iter().copied().collect()
                    } else {
                        HashSet::new()
                    };
                    for (i, note) in clip.notes.iter().take(source.notes.len()).enumerate() {
                        if !t.pitches.rows.visible(note.midi) {
                            continue;
                        }
                        let rect = note_rect(&t, note);
                        let selected = if stems {
                            marquee.contains(velocity_tip(&t, note))
                        } else {
                            range.overlaps(clip.start + note.start, note.length)
                                && marquee.top() < rect.bottom()
                                && rect.top() < marquee.bottom()
                        };
                        if selected {
                            indices.insert(i);
                        }
                    }
                    if g.commit {
                        let mut indices = Vec::from_iter(indices);
                        indices.sort_unstable();
                        self.selection.set(doc, track, clip, indices, true);
                        if !stems && !g.modifiers.shift && range.start < range.end {
                            self.selection.range = Some(range);
                            self.selection.range_pitches =
                                Some((midi_at(&t, marquee.top()), midi_at(&t, marquee.bottom())));
                        }
                    } else {
                        feedback = Some(Feedback::Marquee {
                            indices,
                            marquee,
                            stems,
                        });
                    }
                }
                Target::VelocityLane if g.commit => self.selection = Selection::default(),
                Target::Space if g.commit => {
                    self.selection = Selection::default();
                    result = Some(json!({"op":"seek","beat":clip.start+t.beat(g.point.x)}));
                }
                _ => (),
            }
        }
        if piano_input.is_some() {
            self.piano_input = piano_input;
        }
        if dispatch == Dispatch::Local
            && let Some(pos) = click
            && let Target::Key(midi) = hit(&t, clip, pos)
        {
            self.piano_focus = true;
            self.marquee = None;
            let indices = clip
                .notes
                .iter()
                .take(source.notes.len())
                .enumerate()
                .filter_map(|(i, n)| (n.midi == midi).then_some(i))
                .collect();
            self.selection.set(doc, track, clip, indices, false);
        }
        if let Some(pos) = t.menu {
            let target = hit(&t, clip, pos);
            if t.response.secondary_clicked() {
                self.piano_focus = true;
            }
            if t.response.secondary_clicked() && dispatch != Dispatch::Unbound {
                match (dispatch, target) {
                    (Dispatch::Local | Dispatch::LegacyErase, Target::Note(index, _)) => {
                        result = Some(note_request(doc.revision, "delete", track, clip, &[index]));
                    }
                    (Dispatch::Local, Target::Space) if editable => {
                        self.marquee = None;
                        self.selection = Selection::default();
                        added = Some(create_note(&t, pos, pos));
                    }
                    _ => (),
                }
            } else {
                crate::widgets::context_menu(&t.response).show(|ui| {
                    let ids = self.selection.indices(doc, status);
                    let menu_note = match target {
                        Target::Note(index, Part::Move | Part::Length)
                            if ids.is_empty() && self.marquee.is_none() =>
                        {
                            Some(index)
                        }
                        _ => None,
                    };
                    match target {
                        Target::Key(midi) => {
                            result = self.key_map.menu(ui, doc, track, midi, zh);
                            ui.separator();
                        }
                        Target::Note(index, _) => {
                            let indices = if ids.contains(&index) {
                                ids
                            } else {
                                std::slice::from_ref(&index)
                            };
                            if menu_item(ui, zh, "Duplicate notes", hints.action(Action::Duplicate))
                            {
                                result = Some(note_request(
                                    doc.revision,
                                    "duplicate",
                                    track,
                                    clip,
                                    indices,
                                ));
                            }
                            if menu_item(ui, zh, "Delete notes", hints.action(Action::DeleteNotes))
                            {
                                result = Some(note_request(
                                    doc.revision,
                                    "delete",
                                    track,
                                    clip,
                                    indices,
                                ));
                            }
                            if grid > 0.
                                && menu_item(
                                    ui,
                                    zh,
                                    "Quantize notes",
                                    hints.action(Action::Quantize),
                                )
                            {
                                let mut cmd =
                                    note_request(doc.revision, "quantize", track, clip, indices);
                                cmd["grid"] = json!(grid);
                                result = Some(cmd);
                            }
                        }
                        Target::Space if editable && menu_item(ui, zh, "Add note", "") => {
                            added = Some(create_note(&t, pos, pos));
                        }
                        _ => (),
                    }
                    for &action in velto_protocol::keyboard::actions::NOTE_CLIPBOARD {
                        let enabled = if action == Action::PasteNotes {
                            self.can_paste_notes
                        } else {
                            !ids.is_empty() || menu_note.is_some()
                        };
                        if ui
                            .add_enabled(
                                enabled,
                                Button::new(tr(zh, action.name()))
                                    .shortcut_text(hints.action(action)),
                            )
                            .clicked()
                        {
                            if action != Action::PasteNotes {
                                clipboard = menu_note;
                            }
                            self.note_action = Some(action);
                            ui.close();
                        }
                    }
                    let enabled = !ids.is_empty();
                    let mut clear = Button::new(tr(zh, "Deselect notes"));
                    if enabled {
                        clear = clear.shortcut_text(hints.action(Action::Deselect));
                    }
                    if ui.add_enabled(enabled, clear).clicked() {
                        self.deselect("piano");
                        ui.close();
                    }
                    if menu_item(ui, zh, "Select all notes", hints.action(Action::SelectAll)) {
                        self.select_all(doc, status);
                    }
                    if menu_item(ui, zh, "Fit piano roll", hints.action(Action::Fit)) {
                        crate::zoom::queue(ui.ctx(), "piano", crate::zoom::Command::Fit);
                    }
                    ui.menu_button(tr(zh, "Piano roll scale"), |ui| {
                        self.piano_scale.editor(ui, zh);
                    });
                    self.extension_menu(ui, hints);
                });
            }
        }
        if let Some(note) = added {
            let request = add_note(doc.revision, track, clip, &note);
            let mut after = clip.clone();
            after.notes.push(note);
            released = Some(pending::stage(ui.ctx(), doc, source, &request, after));
            result = Some(request);
        }
        let clip = released.as_deref().unwrap_or(clip);
        self.observe_piano(
            &t,
            doc,
            track,
            clip,
            released.is_some() || pending.is_some(),
            clipboard,
        );
        let overlay = self
            .piano_overlay
            .as_ref()
            .filter(|(r, _)| *r == doc.revision)
            .map_or(&[][..], |(_, marks)| marks.as_slice());
        let ids = self.selection.indices(doc, status);
        draw(
            &t,
            doc.project.as_ref()?,
            (track, clip),
            if self.selection.boxed { ids } else { &[] },
            theme,
            overlay,
            &self.ghost_notes,
        );
        let transport = t.transport(clip.start, doc, status, theme);
        if let Some(feedback) = feedback {
            feedback.paint(
                &t,
                clip,
                DragPreview::new(theme, zh, self.gestures.note_drag),
            );
        }
        let drag = t.gesture.filter(|g| g.drag && !g.commit);
        if let Some(pos) = drag.map(|g| g.origin).or(t.hover) {
            let kind = match hit(&t, clip, pos) {
                Target::Note(_, Part::Velocity) => Some(Kind::Velocity),
                Target::Note(..) if self.tool == Tool::Erase => Some(Kind::Eraser),
                Target::Note(_, Part::Length) => Some(Kind::Stretch),
                Target::Note(_, Part::Move)
                    if drag.is_some_and(|g| g.modifiers.ctrl || g.modifiers.command) =>
                {
                    Some(Kind::Copy)
                }
                Target::Note(..) => Some(Kind::Move),
                Target::Space => Some(self.tool.cursor()),
                Target::Key(midi) => {
                    cursor::mark(ui, keys::rect(&t, midi), Kind::Audition);
                    None
                }
                Target::VelocityLane => Some(Kind::Select),
                Target::Pending => Some(Kind::Forbidden),
                Target::None => None,
            };
            if let Some(kind) = kind {
                cursor::mark(ui, t.view, kind);
            }
        }
        t.playhead(self.display_beat.unwrap_or(status.beat) - clip.start, theme);
        let divider = Rect::from_min_max(t.body.min, t.footer.right_top());
        lane_divider::velocity(ui, t.view, divider, footer, theme, zh);
        result.or(transport)
    }
}

fn visible_indices(clip: &Clip, rows: &Rows) -> Vec<usize> {
    clip.notes
        .iter()
        .enumerate()
        .filter_map(|(i, n)| rows.visible(n.midi).then_some(i))
        .collect()
}

fn note_rect(t: &Timeline, note: &Note) -> Rect {
    NoteGrid::new(t).rect(&t.pitches.rows, note)
}

fn velocity_bounds(t: &Timeline) -> Rect {
    if t.footer.height() <= lane_divider::COLLAPSED {
        return Rect::ZERO;
    }
    Rect::from_x_y_ranges(
        t.content().x_range(),
        t.footer.top() + 6. ..=t.footer.bottom() - 4.,
    )
}

fn velocity_y(t: &Timeline, velocity: u8) -> f32 {
    let lane = velocity_bounds(t);
    lane.bottom() - f32::from(velocity) / 127. * lane.height()
}

fn velocity_tip(t: &Timeline, note: &Note) -> Pos2 {
    pos2(t.x(note.start), velocity_y(t, note.velocity))
}

fn stem(t: &Timeline, note: &Note, color: Color32, active: bool) {
    let bounds = velocity_bounds(t);
    let tip = velocity_tip(t, note);
    if !bounds.is_positive() || !bounds.x_range().contains(tip.x) {
        return;
    }
    let width = t.style.velocity_width + f32::from(active);
    let p = t.p.with_clip_rect(bounds.expand2(vec2(0., 5.)));
    p.vline(tip.x, tip.y..=bounds.bottom(), (width, color));
    p.circle_filled(tip, (width * 0.5 + 1.5).min(5.), color);
}

fn midi_at(t: &Timeline, y: f32) -> u8 {
    t.pitches.rows.midi(t.row_at(y))
}

#[derive(Clone, Copy, PartialEq)]
enum Part {
    Length,
    Move,
    Velocity,
}

#[derive(Clone, Copy)]
enum Target {
    Note(usize, Part),
    Pending,
    VelocityLane,
    Key(u8),
    Space,
    None,
}

fn mouse_at(t: &Timeline, track: &Track, clip: &Clip, pos: Pos2, target: Target) -> Value {
    let midi = keys::hit(t, pos).or_else(|| {
        (t.content().contains(pos) && t.row_at(pos.y) < t.pitches.rows.len())
            .then(|| midi_at(t, pos.y))
    });
    mouse_data(track, clip, pos, t.beat(pos.x), midi, target)
}

fn mouse_data(
    track: &Track,
    clip: &Clip,
    pos: Pos2,
    beat: f64,
    midi: Option<u8>,
    target: Target,
) -> Value {
    let note_id = match target {
        Target::Note(i, _) => Some(&clip.notes[i].id),
        _ => None,
    };
    json!({"beat":clip.start+beat,"clip_beat":beat,"track":track.id,
        "clip":clip.id,"clip_uid":clip.uid,"note_id":note_id,"midi":midi,"x":pos.x,"y":pos.y})
}

fn hit(t: &Timeline, clip: &Clip, pos: Pos2) -> Target {
    if pos.y < t.body.top() {
        return Target::None;
    }
    if pos.y >= t.body.bottom() {
        if !t.footer.contains(pos)
            || !velocity_bounds(t).is_positive()
            || !t.content().x_range().contains(pos.x)
        {
            return Target::None;
        }
        let nearest = clip
            .notes
            .iter()
            .enumerate()
            .rev()
            .filter(|(_, n)| {
                if !t.pitches.rows.visible(n.midi) {
                    return false;
                }
                let tip = velocity_tip(t, n);
                velocity_bounds(t).x_range().contains(tip.x) && (pos.x - tip.x).abs() <= 6.
            })
            .min_by(|(_, a), (_, b)| {
                (velocity_y(t, a.velocity) - pos.y)
                    .abs()
                    .total_cmp(&(velocity_y(t, b.velocity) - pos.y).abs())
            });
        return nearest.map_or_else(
            || {
                if velocity_bounds(t).contains(pos) {
                    Target::VelocityLane
                } else {
                    Target::None
                }
            },
            |(i, n)| {
                if n.id.is_empty() {
                    Target::Pending
                } else {
                    Target::Note(i, Part::Velocity)
                }
            },
        );
    }
    if pos.x < t.body.left() {
        return keys::hit(t, pos).map_or(Target::None, Target::Key);
    }
    if !t.content().contains(pos) || t.row_at(pos.y) >= t.pitches.rows.len() {
        return Target::None;
    }
    NoteGrid::new(t).hit(&t.pitches.rows, clip, pos)
}

fn create_note(t: &Timeline, start: Pos2, end: Pos2) -> Note {
    let (beat, length) = t
        .snap
        .draw(t.beat(start.x), t.beat(end.x), t.length, t.snap.step);
    Note {
        id: String::new(),
        source_id: String::new(),
        start: beat,
        midi: t.pitches.input(midi_at(t, start.y)),
        length,
        velocity: 96,
    }
}

fn add_note(revision: u64, track: &Track, clip: &Clip, note: &Note) -> Value {
    let mut request = note_request(revision, "add", track, clip, &[]);
    request["start"] = json!(note.start);
    request["length"] = json!(note.length);
    request["midi"] = json!(note.midi);
    request["velocity"] = json!(note.velocity);
    request
}

fn ghost(t: &Timeline, note: &Note, theme: &Theme) {
    if !t.pitches.rows.visible(note.midi) {
        return;
    }
    let r = note_rect(t, note);
    let p = t.p.with_clip_rect(t.content());
    theme.outline(&p, r, theme.radius.min(3));
}

// Constrain the entire selection as a unit in beats and visible rows.
fn preview_change(
    t: &Timeline,
    clip: &Clip,
    indices: &[usize],
    part: Part,
    g: Gesture,
    request: &mut Value,
) -> (bool, Vec<Note>) {
    let anchor = &clip.notes[indices[0]];
    let dx = f64::from((g.point.x - g.origin.x) / t.scale);
    let mut dt = 0.;
    let rows = &t.pitches.rows;
    let mut dr = 0_i16;
    let mut dl = 0.;
    let mut dv = 0_i16;
    match part {
        Part::Length => {
            let end = anchor.start + anchor.length;
            dl = t.snap.at(end + dx, Some(end)) - end;
        }
        Part::Velocity => {
            let bounds = velocity_bounds(t);
            let v = ((bounds.bottom() - g.point.y) / bounds.height() * 127.).round();
            dv = v.clamp(1., 127.) as i16 - i16::from(anchor.velocity);
        }
        Part::Move => {
            dt = t.snap.at(anchor.start + dx, Some(anchor.start)) - anchor.start;
            dr = rows.row(midi_at(t, g.point.y)) as i16 - rows.row(midi_at(t, g.origin.y)) as i16;
        }
    }
    for &i in indices {
        let n = &clip.notes[i];
        let room = (clip.length - n.start - n.length).max(0.);
        dt = dt.clamp(-n.start, room);
        let minimum = TimeSnap::minimum_span(clip.length);
        dl = dl.clamp(minimum.min(n.length) - n.length, room);
        if dr != 0 {
            let row = rows.row(n.midi) as i16;
            dr = dr.clamp(-row, rows.len() as i16 - 1 - row);
        }
        dv = dv.clamp(1 - i16::from(n.velocity), 127 - i16::from(n.velocity));
    }
    if dt.abs() <= 1e-8 {
        dt = 0.;
    }
    if dl.abs() <= 1e-8 {
        dl = 0.;
    }
    let moved = |midi| t.pitches.shifted(midi, dr);
    let dp = i16::from(moved(anchor.midi)) - i16::from(anchor.midi);
    let mut mixed = false;
    let mut notes = Vec::with_capacity(indices.len());
    for &i in indices {
        let mut n = clip.notes[i].clone();
        n.start += dt;
        n.length += dl;
        n.midi = moved(n.midi);
        mixed |= i16::from(n.midi) - i16::from(clip.notes[i].midi) != dp;
        n.velocity = (i16::from(n.velocity) + dv) as u8;
        notes.push(n);
    }
    // Without an explicit start, duplicate defaults to placing notes after the selection.
    if dt != 0. || request["action"] == "duplicate" {
        request["start"] = json!(anchor.start + dt);
    }
    if dp != 0 {
        request["midi"] = json!(i16::from(anchor.midi) + dp);
    }
    if dl != 0. {
        request["length"] = json!(anchor.length + dl);
    }
    if dv != 0 {
        request["velocity"] = json!(i16::from(anchor.velocity) + dv);
    }
    if mixed && g.commit {
        *request = grouped_move(request, clip, indices, moved, dt);
    }
    (dt != 0. || dp != 0 || mixed || dl != 0. || dv != 0, notes)
}

// One edit_note moves every addressed occurrence by the same semitone delta.
// Batch differing deltas in a single revision-checked, undoable transaction.
fn grouped_move(
    request: &Value,
    clip: &Clip,
    indices: &[usize],
    moved: impl Fn(u8) -> u8,
    dt: f64,
) -> Value {
    let mut groups = std::collections::BTreeMap::<i16, Vec<&Note>>::new();
    for &index in indices {
        let n = &clip.notes[index];
        let delta = i16::from(moved(n.midi)) - i16::from(n.midi);
        groups.entry(delta).or_default().push(n);
    }
    let mut edits = Vec::with_capacity(groups.len());
    for (delta, notes) in groups {
        if delta == 0 && dt.abs() <= 1e-8 && request["action"] == "update" {
            continue;
        }
        let anchor = notes[0];
        let mut edit = json!({
            "op":"edit_note", "action":request["action"], "track":request["track"], "clip":request["clip"],
            "note_ids": notes.iter().map(|n| &n.id).collect::<Vec<_>>(),
            "midi":i16::from(anchor.midi) + delta,
        });
        if request.get("start").is_some() {
            edit["start"] = json!(anchor.start + dt);
        }
        edits.push(edit);
    }
    json!({"op":"transaction", "revision":request["revision"], "edits":edits})
}

fn draw(
    t: &Timeline,
    project: &velto_protocol::Project,
    (track, clip): (&Track, &Clip),
    ids: &[usize],
    theme: &Theme,
    overlay: &[velto_protocol::PianoMark],
    ghost_notes: &GhostNotes,
) {
    let selected: HashSet<_> = ids.iter().copied().collect();
    keys::draw(t, theme);
    let grid = t.p.with_clip_rect(t.content());
    let ink = track_color(track).lerp_to_gamma(theme.text, 0.18);
    label(
        &t.p,
        Rect::from_min_max(t.view.min + vec2(6., 0.), t.body.min),
        &clip.id,
        11.,
        theme.muted,
    );
    for i in t.row_at(t.body.top())..=t.row_at(t.body.bottom()).min(t.pitches.rows.len() - 1) {
        let key = t.pitches.rows.midi(i);
        let black = keys::black(key);
        let root = t.pitches.scale.root(key);
        let y = t.y(i);
        let row = Rect::from_min_size(pos2(t.body.left(), y), vec2(t.body.width(), t.row));
        if t.pitches.dim(key) {
            grid.rect_filled(row, 0, Color32::from_black_alpha(55));
        } else if (root || !black) && theme.canvas.grid != crate::theme::GridDetail::Off {
            grid.rect_filled(
                row,
                0,
                theme.muted.gamma_multiply(if root { 0.13 } else { 0.055 }),
            );
        }
        grid.hline(
            t.body.x_range(),
            y + t.row,
            theme.grid_line(if root { 0.26 } else { 0.06 }),
        );
    }
    let velocity = velocity_bounds(t);
    if velocity.height() >= 2. * theme.canvas.min_spacing {
        t.p.hline(velocity.x_range(), velocity_y(t, 64), theme.grid_line(0.2));
    }
    t.ruler(theme, project, clip.start);
    ghost_notes.paint(t, project, theme);
    // Paint behind real notes. Hit testing, marquee selection and velocity bars
    // always use the actual clip alone.
    let visible = BeatRange {
        start: clip.start,
        end: clip.start + clip.length,
    };
    for mark in overlay {
        if t.pitches.rows.visible(mark.midi) && visible.overlaps(mark.start, mark.length) {
            let start = (mark.start - clip.start).max(0.);
            let end = (mark.start + mark.length - clip.start).min(clip.length);
            let r = note_rect(
                t,
                &Note {
                    start,
                    length: end - start,
                    midi: mark.midi,
                    ..Default::default()
                },
            );
            let [r8, g, b, a] = mark.rgba;
            let color = Color32::from_rgba_unmultiplied(r8, g, b, a);
            grid.rect_filled(
                r,
                theme.radius.min(3),
                if t.pitches.dim(mark.midi) {
                    color.gamma_multiply(0.4)
                } else {
                    color
                },
            );
        }
    }
    for (i, n) in clip.notes.iter().enumerate() {
        if !t.pitches.rows.visible(n.midi) {
            continue;
        }
        let r = note_rect(t, n);
        if r.right() < t.content().left() || r.left() > t.content().right() {
            continue;
        }
        let focused = selected.contains(&i);
        let fill = if focused {
            theme.feedback()
        } else {
            theme
                .bg
                .lerp_to_gamma(ink, 0.50 + 0.47 * f32::from(n.velocity) / 127.)
        };
        let fill = if !focused && t.pitches.dim(n.midi) {
            theme.bg.lerp_to_gamma(fill, 0.4)
        } else {
            fill
        };
        if t.content().intersects(r) {
            grid.rect_filled(r, theme.radius.min(3), fill);
            if focused {
                grid.rect_stroke(r, theme.radius.min(3), (1., theme.text), StrokeKind::Inside);
            }
            if r.width() >= 18. && r.height() >= 4. {
                grid.vline(
                    r.right() - 3.,
                    r.top() + 2. ..=r.bottom() - 2.,
                    (1., theme.bg.gamma_multiply(0.38)),
                );
            }
        }
        stem(t, n, fill, focused);
    }
}
