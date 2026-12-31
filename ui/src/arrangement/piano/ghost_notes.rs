//! Reference placements live outside the editable clip, including its pending preview.
use super::*;
use egui::containers::menu::{MenuButton, MenuConfig};

mod pointer;
#[cfg(test)]
mod tests;

pub(in crate::arrangement) struct GhostNotes {
    project: Option<Id>,
    tracks: HashSet<String>,
    next_group: Option<HashSet<String>>,
    manual: bool,
    shown: bool,
    opacity: u8,
    marks: Vec<Mark>,
    click: Option<pointer::Click>,
}

impl Default for GhostNotes {
    fn default() -> Self {
        Self {
            project: None,
            tracks: HashSet::new(),
            next_group: None,
            manual: false,
            shown: true,
            opacity: 25,
            marks: Vec::new(),
            click: None,
        }
    }
}

// Indices only address this frame's snapshot. A click that outlives the
// frame is matched by placement UID and occurrence ID instead.
#[derive(Clone, Copy)]
struct Mark {
    rect: Rect,
    track: usize,
    clip: usize,
    note: usize,
}

impl Canvas {
    pub(crate) fn toggle_ghost_notes(&mut self) {
        self.ghost_notes.shown = !self.ghost_notes.shown;
        self.ghost_notes.clear_surface();
    }

    /// Supply the current track's group when it changes. An explicitly empty
    /// set of references is a manual choice, too.
    pub(crate) fn set_ghost_note_defaults<'a>(
        &mut self,
        tracks: impl IntoIterator<Item = &'a str>,
    ) {
        // The caller may already have switched projects before this roll opens.
        self.ghost_notes.next_group = Some(tracks.into_iter().map(str::to_owned).collect());
    }

    pub(crate) fn ghost_notes_toolbar(
        &mut self,
        ui: &mut Ui,
        doc: &Document,
        status: &Status,
        zh: bool,
        hints: &Hints,
    ) {
        let Some((track, _)) = selected(doc, status).filter(|(_, c)| c.media.is_none()) else {
            return;
        };
        let Some(project) = doc.project.as_ref() else {
            return;
        };
        self.ghost_notes.scope(doc, project);
        ui.horizontal_wrapped(|ui| {
            let action = Action::ToggleGhostNotes;
            if ui
                .selectable_label(self.ghost_notes.shown, tr(zh, "Ghost notes"))
                .on_hover_text(hints.tooltip(action.id(), tr(zh, action.name())))
                .clicked()
            {
                self.toggle_ghost_notes();
            }
            MenuButton::new(tr(zh, "Reference tracks"))
                .config(
                    MenuConfig::default().close_behavior(PopupCloseBehavior::CloseOnClickOutside),
                )
                .ui(ui, |ui| self.ghost_notes.menu(ui, project, track, zh));
        });
    }
}

impl GhostNotes {
    fn scope(&mut self, doc: &Document, project: &Project) {
        let next_group = self.next_group.take();
        let key = Id::new((&doc.file, &project.id));
        if self.project.replace(key).is_some_and(|old| old != key) {
            *self = Self {
                project: Some(key),
                ..Default::default()
            };
        }
        if !self.manual
            && let Some(tracks) = next_group
            && self.tracks != tracks
        {
            self.tracks = tracks;
            self.clear_surface();
        }
    }

    pub(super) fn clear_surface(&mut self) {
        self.marks.clear();
        self.click = None;
    }

    fn menu(&mut self, ui: &mut Ui, project: &Project, active: &Track, zh: bool) {
        ui.set_min_width(245.);
        ui.add(
            Slider::new(&mut self.opacity, 0..=100)
                .suffix("%")
                .text(tr(zh, "Opacity")),
        );
        let others = || project.tracks.iter().filter(|track| track.id != active.id);
        ui.horizontal(|ui| {
            if ui.button(tr(zh, "Select all")).clicked() {
                self.tracks = others().map(|track| track.id.clone()).collect();
                self.manual = true;
            }
            if ui.button(tr(zh, "Clear")).clicked() {
                self.tracks.clear();
                self.manual = true;
            }
        });
        ui.separator();
        ScrollArea::vertical().max_height(240.).show(ui, |ui| {
            for track in others() {
                ui.push_id(&track.id, |ui| {
                    ui.horizontal(|ui| {
                        let (swatch, _) = ui.allocate_exact_size(Vec2::splat(10.), Sense::hover());
                        ui.painter().rect_filled(swatch, 2, track_color(track));
                        let mut checked = self.tracks.contains(&track.id);
                        if ui
                            .checkbox(&mut checked, &track.name)
                            .on_hover_text(&track.id)
                            .changed()
                        {
                            self.manual = true;
                            if checked {
                                self.tracks.insert(track.id.clone());
                            } else {
                                self.tracks.remove(&track.id);
                            }
                        }
                    });
                });
            }
        });
    }

    pub(super) fn project(&mut self, t: &Timeline, doc: &Document, active: &Clip) {
        self.marks.clear();
        let Some(project) = &doc.project else {
            return;
        };
        self.scope(doc, project);
        if !self.shown || self.opacity == 0 || self.tracks.is_empty() {
            return;
        }
        // The editable range clamps beat() to the active placement. Extend
        // that transform through both visible margins without extending edits.
        let left = t.content().left();
        let origin = active.start + t.beat(left);
        let beat = |x| origin + f64::from((x - left) / t.scale);
        let visible = BeatRange {
            start: beat(t.body.left()),
            end: beat(t.body.right()),
        };
        let grid = NoteGrid::new(t);
        let rows = &t.pitches.rows;
        for (i, track) in project.tracks.iter().enumerate() {
            if track.id == t.pitches.track.id || !self.tracks.contains(&track.id) {
                continue;
            }
            for (j, clip) in track.clips.iter().enumerate() {
                if clip.media.is_some() || !visible.overlaps(clip.start, clip.length) {
                    continue;
                }
                for (k, note) in clip.notes.iter().enumerate() {
                    let start = clip.start + note.start;
                    let length = note.length.min(clip.length - note.start);
                    if length <= 0. || !rows.visible(note.midi) || !visible.overlaps(start, length)
                    {
                        continue;
                    }
                    let rect = grid
                        .span(rows, note.midi, start - active.start, length)
                        .intersect(t.body);
                    if rect.is_positive() {
                        self.marks.push(Mark {
                            rect,
                            track: i,
                            clip: j,
                            note: k,
                        });
                    }
                }
            }
        }
    }

    pub(super) fn paint(&self, t: &Timeline, project: &Project, theme: &Theme) {
        let alpha = (f32::from(self.opacity) * 255. / 100.).round() as u8;
        let painter = t.p.with_clip_rect(t.body);
        for mark in &self.marks {
            let [r, g, b] = project.tracks[mark.track].color;
            let color = Color32::from_rgba_unmultiplied(r, g, b, alpha);
            painter.rect_filled(mark.rect, theme.radius.min(3), color);
        }
    }

    fn at(&self, pos: Pos2) -> Option<Mark> {
        self.marks
            .iter()
            .rev()
            .find(|m| m.rect.contains(pos))
            .copied()
    }

    pub(super) fn contains(&self, pos: Pos2) -> bool {
        self.at(pos).is_some()
    }
}
