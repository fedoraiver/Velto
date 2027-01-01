//! Dockable notation over the selected MIDI placement. No separate score document.
use crate::{Action, Canvas, Panel, Studio, arrangement, theme::Theme, tr, widgets};
use egui::*;
use serde_json::{Value, json};
use velto_protocol::{
    Clip, Document, Note, Project, Track,
    score::{Bar, Clef, Staff, length, midi_tracks, pitch_name},
    time_snap::TimeSnap,
};

mod canvas;
mod exchange;
#[cfg(test)]
mod tests;

use exchange::{Dialog, Kind};

#[derive(Default)]
pub(crate) struct Editor {
    placement: Option<Id>,
    page: Page,
    dialog: Option<Dialog>,
}

struct Page {
    bar: u32,
    selected: Option<String>,
    insert: bool,
    quarters: f64,
    velocity: u8,
    clef: Clef,
    drag: Option<canvas::Drag>,
    warning: Option<&'static str>,
}

impl Default for Page {
    fn default() -> Self {
        Self {
            bar: 1,
            selected: None,
            insert: false,
            quarters: 1.,
            velocity: 96,
            clef: Clef::Treble,
            drag: None,
            warning: None,
        }
    }
}

struct Target<'a> {
    project: &'a Project,
    track: &'a Track,
    clip: &'a Clip,
    revision: u64,
}

impl Target<'_> {
    fn request(&self, action: &str, note: Option<&Note>) -> Value {
        let mut cmd = json!({"op":"edit_note","revision":self.revision,"action":action,"track":self.track.id,
            "clip":self.clip.id,"scope":"instance"});
        if let Some(n) = note {
            cmd["note_id"] = json!(n.id);
        }
        cmd
    }

    fn update(&self, note: &Note, key: &str, value: Value) -> Value {
        let mut cmd = self.request("update", Some(note));
        cmd[key] = value;
        cmd
    }

    fn duration(&self, start: f64, quarters: f64) -> Option<f64> {
        let beats = length(self.project, self.clip.start + start, quarters);
        (start >= 0. && beats > 0. && start + beats <= self.clip.length + 1e-10)
            .then_some(beats.min(self.clip.length - start))
    }

    fn insert(&self, start: f64, midi: u8, page: &Page) -> Option<Value> {
        let duration = self.duration(start, page.quarters)?;
        let mut cmd = self.request("add", None);
        cmd["midi"] = json!(midi);
        cmd["start"] = json!(start);
        cmd["length"] = json!(duration);
        cmd["velocity"] = json!(page.velocity);
        Some(cmd)
    }

    fn bars(&self) -> (u32, u32) {
        let first = self.project.bar_position(self.clip.start).0;
        let (end, pos) = self
            .project
            .bar_position(self.clip.start + self.clip.length);
        (
            first,
            (end - u32::from(pos == 1.))
                .max(first)
                .min(self.project.bars),
        )
    }
}

fn select(track: &Track, clip: &Clip) -> Value {
    json!({"op":"select","track":track.id,"clip":clip.id})
}

impl Studio {
    pub(crate) fn score_panel(&mut self, ui: &mut Ui, doc: &Document) -> Option<Value> {
        let theme = self.desktop.theme.for_panel(Panel::Score);
        let zh = self.settings.zh;
        let project = doc.project.as_ref()?;
        let selected = arrangement::selected(doc, &self.state).filter(|(_, c)| c.media.is_none());
        let mut request = None;
        let mut undo = false;
        let bypass = self.desktop.gestures.bypass_snap(ui.input(|i| i.modifiers));
        let snap = TimeSnap {
            mode: self.desktop.snap_mode.effective(bypass),
            step: self.desktop.grid,
            origin: 0.,
            points_per_beat: 1.,
        };
        if self.offline.is_some() || doc.error.is_some() {
            self.score.dialog = None;
            self.score.page.drag = None;
            ui.disable();
        }
        let modal = self.score.modal_open();
        ui.add_enabled_ui(!modal, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(tr(zh, "Score part"));
                let name = selected.map_or_else(
                    || tr(zh, "Choose a MIDI clip"),
                    |(t, c)| format!("{} / {}", t.name, c.id),
                );
                widgets::dropdown(
                    ui,
                    ComboBox::from_id_salt("score-part").selected_text(name),
                    |ui| {
                        for track in midi_tracks(project) {
                            for clip in track.clips.iter().filter(|c| c.media.is_none()) {
                                if ui
                                    .selectable_label(
                                        selected.is_some_and(|(_, s)| s.uid == clip.uid),
                                        format!("{} / {}", track.name, clip.id),
                                    )
                                    .clicked()
                                {
                                    request = Some(select(track, clip));
                                }
                            }
                        }
                    },
                );
                undo = ui.button(tr(zh, "Undo")).clicked();
                for kind in [Kind::Import, Kind::Export, Kind::Print] {
                    let dirty = kind == Kind::Import && self.draft.dirty;
                    if ui
                        .add_enabled(!dirty, Button::new(tr(zh, kind.title())))
                        .on_disabled_hover_text(tr(zh, "Save or discard the source draft first."))
                        .clicked()
                    {
                        self.score.dialog = Some(Dialog::new(kind, doc));
                        self.score.page.drag = None;
                    }
                }
            });
            let Some((track, original)) = selected else {
                self.score.placement = None;
                self.score.page.drag = None;
                ui.weak(tr(zh, "Select a MIDI clip to edit its score."));
                return;
            };
            let placement = Id::new((&doc.file, &project.id, &original.uid));
            let piano = Canvas::pending_notes(ui.ctx(), doc, original);
            let target = Target {
                project,
                track,
                clip: piano.as_deref().unwrap_or(original),
                revision: doc.revision,
            };
            if self.score.placement != Some(placement) {
                self.score.placement = Some(placement);
                self.score.page = Page {
                    bar: target.bars().0,
                    clef: Clef::for_track(track),
                    ..Default::default()
                };
            }
            let busy = placement.with(("score-edit", doc.revision));
            let waiting = crate::preview::get::<()>(ui.ctx(), busy).is_some();
            let edit = ui
                .add_enabled_ui(!waiting && piano.is_none() && request.is_none(), |ui| {
                    self.score
                        .page
                        .draw(ui, &target, &theme, zh, snap, self.state.beat)
                })
                .inner;
            if let Some(cmd) = edit {
                crate::preview::stage(
                    ui.ctx(),
                    busy,
                    &cmd,
                    crate::preview::Until::Document(doc.revision),
                    (),
                );
                request = Some(cmd);
            }
        });
        if undo {
            return self.execute(Action::Undo, doc, ui.ctx());
        }
        request
    }
}

impl Editor {
    pub(crate) fn modal_open(&self) -> bool {
        self.dialog.is_some()
    }

    pub(crate) fn show_dialog(&mut self, ctx: &Context, doc: &Document, zh: bool) -> Option<Value> {
        let result = self.dialog.as_mut()?.show(ctx, doc, zh);
        if result.closed {
            self.dialog = None;
        }
        result.request
    }

    pub(crate) fn dispatched(&mut self, request: Option<&Value>, ticket: Option<u64>) {
        if let Some(dialog) = &mut self.dialog {
            dialog.dispatched(request, ticket);
        }
    }

    pub(crate) fn receive(&mut self, ticket: u64, op: &str, reply: &Value) {
        if let Some(dialog) = self.dialog.as_mut()
            && dialog.receive(ticket, op, reply)
        {
            self.dialog = None;
            self.placement = None;
        }
    }
}

const OUTSIDE: &str = "The note must fit inside this MIDI clip.";

impl Page {
    fn draw(
        &mut self,
        ui: &mut Ui,
        target: &Target<'_>,
        theme: &Theme,
        zh: bool,
        snap: TimeSnap,
        playhead: f64,
    ) -> Option<Value> {
        let (first, last) = target.bars();
        let old = self.bar;
        self.bar = self.bar.clamp(first, last);
        ui.horizontal_wrapped(|ui| {
            ui.label(tr(zh, "Bar"));
            if ui.add_enabled(self.bar > first, Button::new("<")).clicked() {
                self.bar -= 1;
            }
            ui.add(DragValue::new(&mut self.bar).range(first..=last).speed(0.1));
            ui.weak(format!("/ {last}"));
            if ui.add_enabled(self.bar < last, Button::new(">")).clicked() {
                self.bar += 1;
            }
            for (clef, title) in [(Clef::Treble, "Treble clef"), (Clef::Bass, "Bass clef")] {
                if ui
                    .selectable_value(&mut self.clef, clef, tr(zh, title))
                    .changed()
                {
                    self.drag = None;
                }
            }
            if ui
                .selectable_label(self.insert, tr(zh, "Insert note"))
                .clicked()
            {
                self.insert = !self.insert;
                self.selected = None;
                self.warning = None;
            }
        });
        if self.bar != old {
            self.selected = None;
            self.drag = None;
            self.warning = None;
        }
        let bar = Bar::new(target.project, self.bar);
        let note = target.clip.notes.iter().find(|n| {
            Some(&n.id) == self.selected.as_ref() && bar.fragment(target.clip, n).is_some()
        });
        if note.is_none() {
            self.selected = None;
        }
        let mut request = None;
        ui.push_id(
            (
                target.revision,
                &target.clip.uid,
                self.bar,
                note.map(|n| &n.id),
            ),
            |ui| {
                ui.horizontal_wrapped(|ui| {
                    if let Some(n) = note {
                        ui.strong(pitch_name(n.midi));
                        ui.label("MIDI");
                        if let Some(v) = widgets::number(ui, n.midi.into(), 0.0..=127., 0.15, 0, "")
                        {
                            request = Some(target.update(n, "midi", json!(v.round() as u8)));
                        }
                    }
                    let quarters = note.map_or(self.quarters, |n| {
                        let start = target.clip.start + n.start;
                        target.project.quarter_at(start + n.length)
                            - target.project.quarter_at(start)
                    });
                    ui.label(tr(zh, "Note value"));
                    let values = [
                        (4., "1"),
                        (3., "1/2."),
                        (2., "1/2"),
                        (1.5, "1/4."),
                        (1., "1/4"),
                        (0.75, "1/8."),
                        (0.5, "1/8"),
                        (0.25, "1/16"),
                        (0.125, "1/32"),
                    ];
                    let active = values
                        .iter()
                        .position(|(value, _)| (quarters - value).abs() < 1e-8);
                    let label = active
                        .map_or_else(|| format!("{quarters:.4} q"), |i| values[i].1.to_owned());
                    widgets::dropdown(
                        ui,
                        ComboBox::from_id_salt("score-value")
                            .selected_text(label)
                            .width(86.),
                        |ui| {
                            for (i, (value, label)) in values.into_iter().enumerate() {
                                if ui.selectable_label(active == Some(i), label).clicked() {
                                    self.warning = None;
                                    if let Some(n) = note {
                                        if let Some(length) = target.duration(n.start, value) {
                                            if active != Some(i) {
                                                request =
                                                    Some(target.update(n, "length", json!(length)));
                                            }
                                        } else {
                                            self.warning = Some(OUTSIDE);
                                        }
                                    } else {
                                        self.quarters = value;
                                    }
                                }
                            }
                        },
                    );
                    ui.label(tr(zh, "Velocity"));
                    let velocity = note.map_or(self.velocity, |n| n.velocity);
                    if let Some(v) = widgets::number(ui, velocity.into(), 1.0..=127., 0.3, 0, "") {
                        let v = v.round() as u8;
                        if let Some(n) = note {
                            request = Some(target.update(n, "velocity", json!(v)));
                        } else {
                            self.velocity = v;
                        }
                    }
                    if let Some(n) = note {
                        ui.label(tr(zh, "Beats"));
                        if let Some(v) = widgets::number(
                            ui,
                            n.length,
                            0.000001_f64.min(n.length)
                                ..=(target.clip.length - n.start).max(n.length),
                            0.01,
                            6,
                            "",
                        ) {
                            request = Some(target.update(n, "length", json!(v)));
                        }
                        if ui.button(tr(zh, "Delete")).clicked() {
                            request = Some(target.request("delete", Some(n)));
                        }
                    }
                });
            },
        );
        if let Some(warning) = self.warning {
            ui.colored_label(theme.warning, tr(zh, warning));
        } else {
            ui.weak(tr(
                zh,
                if self.insert {
                    "Click a staff line or space to add a note."
                } else {
                    "Select a note or drag it vertically to change pitch."
                },
            ));
        }
        let visible = target
            .clip
            .notes
            .iter()
            .filter_map(|n| bar.fragment(target.clip, n))
            .take(4097)
            .collect::<Vec<_>>();
        if visible.len() > 4096 {
            ui.colored_label(
                theme.warning,
                tr(zh, "This measure exceeds the 4096 note display limit."),
            );
            self.drag = None;
            return request;
        }
        let width = ui
            .available_width()
            .max(320.)
            .max(bar.meter.0 as f32 * 54. + 132.);
        let staff = Staff::new(bar, self.clef, visible, width);
        let gesture = ScrollArea::both()
            .id_salt("score-staff")
            .show(ui, |ui| {
                self.canvas(ui, target, &staff, theme, snap, playhead)
            })
            .inner;
        request.or(gesture)
    }
}
