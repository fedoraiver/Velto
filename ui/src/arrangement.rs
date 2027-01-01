//! The two editors draw optimistic drag previews, then send one revisioned command on release.
mod automation;
mod clip_drag;
mod common_edits;
mod drag_feedback;
pub(crate) mod freeze_names;
mod header_divider;
mod headers;
mod marquee;
mod piano;
mod previews;
pub(crate) mod reorder;
mod split;
#[cfg(test)]
pub(crate) mod tests;
mod timeline;
mod track_groups;
mod track_versions;
mod transients;
mod waveforms;

use crate::{
    Action,
    actions::Hints,
    cursor::{self, Kind},
    mouse::{self, Dispatch},
    theme::Theme,
    tr,
};
use drag_feedback::{DragFeedback, DragPreview};
use egui::*;
use marquee::NoteChange;
pub(crate) use piano::PianoScale;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use timeline::{Geometry, Timeline, View};
use velto_protocol::time_snap::{SnapMode, TimeSnap};
use velto_protocol::{Clip, Document, Project, Status, Track};

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    #[default]
    Select,
    Draw,
    Erase,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Gestures {
    pub reverse_zoom: bool,
    pub audition_edits: bool,
    pub right_erase: bool,
    pub shift_bypass_snap: bool,
    pub note_drag: DragFeedback,
    pub clip_drag: DragFeedback,
}

impl Default for Gestures {
    fn default() -> Self {
        Self {
            reverse_zoom: false,
            audition_edits: false,
            right_erase: false,
            shift_bypass_snap: true,
            note_drag: DragFeedback::default(),
            clip_drag: DragFeedback::default(),
        }
    }
}

impl Gestures {
    pub(crate) fn bypass_snap(self, modifiers: Modifiers) -> bool {
        self.shift_bypass_snap && modifiers.shift
    }
}

#[derive(Default)]
pub struct Canvas {
    pub snap_mode: SnapMode,
    pub display_beat: Option<f64>,
    pub tool: Tool,
    pub curve_ruler: Option<crate::curves::Ruler>,
    pub gestures: Gestures,
    pub piano_scale: PianoScale,
    pub context_actions: Vec<(String, String)>,
    pub pending_action: Option<String>,
    pub note_action: Option<Action>,
    pub can_paste_notes: bool,
    mouse: Value,
    hovered_panel: &'static str,
    zoom_factor: f32,
    tracks: View,
    pub(crate) automation: crate::curves::Tracks,
    pub(crate) session_view: crate::session_view::View,
    track_drag: Option<reorder::Drag>,
    previews: previews::Previews,
    pub(crate) waveforms: waveforms::Waveforms,
    pub(crate) transients: transients::Transients,
    roll: View,
    ghost_notes: piano::GhostNotes,
    pub(crate) piano_input: Option<crate::keyboard::PianoInput>,
    roll_rows: Option<piano::Rows>,
    pub(crate) key_map: piano::KeyEditor,
    piano_focus: bool,
    opened: Option<(String, String)>,
    selection: piano::Selection,
    version_notes: track_versions::NoteMemory,
    note_surface: Option<piano::NoteSurface>,
    piano_hover_blocked: bool,
    // An empty roll after a hover is never permission to edit the whole clip.
    piano_hover_focus: bool,
    clip_drag: clip_drag::State,
    marquee: Option<marquee::Marquee>,
    piano_overlay: Option<(u64, Vec<velto_protocol::PianoMark>)>,
}

pub(crate) fn selected<'a>(doc: &'a Document, status: &Status) -> Option<(&'a Track, &'a Clip)> {
    let track_id = status.track.as_ref()?;
    let clip_id = status.clip.as_ref()?;
    let track = doc
        .project
        .as_ref()?
        .tracks
        .iter()
        .find(|t| &t.id == track_id)?;
    let clip = track.clips.iter().find(|c| &c.id == clip_id)?;
    Some((track, clip))
}

fn clip_request(revision: u64, action: &str, track: &Track, clip: &Clip) -> Value {
    let id = if clip.media.is_some() {
        &clip.uid
    } else {
        &clip.id
    };
    json!({"op":"edit_clip","revision":revision,"action":action,"track":track.id,"clip":id})
}

fn label(p: &Painter, r: Rect, text: impl ToString, size: f32, color: Color32) {
    if r.is_positive() && r.intersects(p.clip_rect()) {
        p.with_clip_rect(r).text(
            r.left_center(),
            Align2::LEFT_CENTER,
            text,
            FontId::proportional(size),
            color,
        );
    }
}

fn menu_item(ui: &mut Ui, zh: bool, title: &str, keys: impl Into<String>) -> bool {
    if ui
        .add(Button::new(tr(zh, title)).shortcut_text(keys.into()))
        .clicked()
    {
        ui.close();
        true
    } else {
        false
    }
}

pub(crate) fn track_color(track: &Track) -> Color32 {
    let [r, g, b] = track.color;
    Color32::from_rgb(r, g, b)
}

impl Canvas {
    pub(crate) fn clip_at_cursor(
        &self,
        project: &Project,
        beat: f64,
        mode: SnapMode,
        step: f64,
    ) -> (f64, f64) {
        let snap = TimeSnap {
            mode,
            step,
            origin: 0.,
            // Until a ruler has been shown there is no nearby screen target.
            points_per_beat: self.tracks.points_per_beat.unwrap_or(f64::INFINITY),
        };
        clip_span(snap, project, beat, beat)
    }

    pub fn clear_previews(&mut self) {
        self.previews = Default::default();
    }

    // A clear-all edit changes the project revision but leaves the selected
    // occurrences in place. Reuse indices only after checking their identities.
    pub(crate) fn retain_mix_selection(&mut self, before: &Document, after: &Document) {
        let Some(area) = self.marquee.as_mut() else {
            return;
        };
        if area.revision != before.revision
            || after.revision <= before.revision
            || before.file != after.file
            || before.error.is_some()
            || after.error.is_some()
        {
            return;
        }
        let (Some(old), Some(new)) = (&before.project, &after.project) else {
            return;
        };
        if old.id == new.id
            && old.tracks.len() == new.tracks.len()
            && old.tracks.iter().any(|t| t.mute || t.solo)
            && old.tracks.iter().zip(&new.tracks).all(|(a, b)| {
                !b.mute
                    && !b.solo
                    && a.id == b.id
                    && a.clips.len() == b.clips.len()
                    && a.clips.iter().zip(&b.clips).all(|(x, y)| {
                        x.uid == y.uid
                            && x.start == y.start
                            && x.length == y.length
                            && x.notes == y.notes
                    })
            })
        {
            area.revision = after.revision;
        }
    }

    pub(crate) fn media_targets<'a>(
        &'a self,
        doc: &'a Document,
        status: &Status,
    ) -> Vec<crate::media::Target<'a>> {
        if let Some(m) = &self.marquee
            && m.revision == doc.revision
            && let Some(p) = &doc.project
        {
            return m
                .targets(p)
                .filter_map(|(track, clip, _)| crate::media::Target::new(track, clip))
                .map(|mut target| {
                    target.selection = m.time_range();
                    target
                })
                .collect();
        }
        selected(doc, status)
            .and_then(|(t, c)| crate::media::Target::new(t, c))
            .into_iter()
            .collect()
    }

    pub fn context(&self, doc: &Document, status: &Status) -> Value {
        self.context_with_notes(doc, status, self.note_targets(doc, status))
    }

    pub(crate) fn selection_context(&self, doc: &Document, status: &Status) -> Value {
        self.context_with_notes(doc, status, self.selection.indices(doc, status))
    }

    fn context_with_notes(&self, doc: &Document, status: &Status, indices: &[usize]) -> Value {
        let tool = match self.tool {
            Tool::Select => "select",
            Tool::Draw => "draw",
            Tool::Erase => "erase",
        };
        let note_ids = selected(doc, status)
            .map(|(_, clip)| {
                indices
                    .iter()
                    .filter_map(|&i| clip.notes.get(i).map(|n| n.id.as_str()))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let mut view = json!({"panel":self.hovered_panel,"mouse":self.mouse,"zoom":if self.zoom_factor>0. {self.zoom_factor} else {1.},"tool":tool,"note_ids":note_ids,
            "range": self.selection.range(doc,status)});
        if let Some(m) = &self.marquee
            && m.revision == doc.revision
            && let Some(project) = &doc.project
        {
            m.context(project, &mut view);
        }
        view
    }

    fn extension_menu(&mut self, ui: &mut Ui, hints: &Hints) {
        if self.context_actions.is_empty() {
            return;
        }
        ui.separator();
        for (id, name) in &self.context_actions {
            if ui
                .add(Button::new(name).shortcut_text(hints.command(id)))
                .clicked()
            {
                self.pending_action = Some(id.clone());
                ui.close();
            }
        }
    }
    pub fn delete_notes(&self, doc: &Document, s: &Status) -> Option<Value> {
        if let Some(m) = &self.marquee {
            return m.request(doc, NoteChange::Delete);
        }
        let (track, clip) = selected(doc, s)?;
        let indices = self.note_targets(doc, s);
        (!indices.is_empty())
            .then(|| piano::note_request(doc.revision, "delete", track, clip, indices))
    }
    pub fn delete_clip(&self, doc: &Document, s: &Status) -> Option<Value> {
        if let Some(m) = &self.marquee {
            return m.request(doc, NoteChange::Delete);
        }
        let (track, clip) = selected(doc, s)?;
        Some(clip_request(doc.revision, "delete", track, clip))
    }
    fn selected_action(
        &self,
        doc: &Document,
        status: &Status,
        change: NoteChange,
    ) -> Option<Value> {
        if let Some(m) = &self.marquee {
            return m.request(doc, change);
        }
        let action = change.action();
        let (track, clip) = selected(doc, status)?;
        if clip.media.is_some() && matches!(change, NoteChange::Transpose(_)) {
            return None;
        }
        if self.piano_focus || self.piano_hover_focus {
            let notes = self.note_targets(doc, status);
            if notes.is_empty() {
                return None;
            }
            Some(piano::note_request(
                doc.revision,
                action,
                track,
                clip,
                notes,
            ))
        } else {
            Some(clip_request(doc.revision, action, track, clip))
        }
    }

    pub fn delete(&self, doc: &Document, status: &Status) -> Option<Value> {
        self.selected_action(doc, status, NoteChange::Delete)
    }

    pub fn duplicate(&self, doc: &Document, status: &Status) -> Option<Value> {
        self.selected_action(doc, status, NoteChange::Duplicate)
    }

    pub fn transpose(&self, doc: &Document, status: &Status, semitones: i16) -> Option<Value> {
        let mut request = self.selected_action(doc, status, NoteChange::Transpose(semitones))?;
        if self.marquee.is_some() {
            return Some(request);
        }
        if self.piano_focus || self.piano_hover_focus {
            let &index = self.note_targets(doc, status).first()?;
            let midi = i16::from(selected(doc, status)?.1.notes[index].midi) + semitones;
            request["midi"] = json!(midi.clamp(0, 127));
        } else {
            request["transpose"] = json!(semitones);
        }
        Some(request)
    }

    #[cfg(test)]
    pub fn fit(&mut self) {
        self.tracks.fit();
        self.roll.fit();
        self.opened = None;
    }

    pub fn clear_note_selection(&mut self) {
        self.selection = Default::default();
        self.clear_piano_hover();
        self.marquee = None;
        self.piano_focus = false;
        self.piano_hover_focus = false;
    }

    #[allow(clippy::too_many_arguments)]
    pub fn arrangement(
        &mut self,
        ui: &mut Ui,
        doc: &Document,
        status: &Status,
        zh: bool,
        theme: &Theme,
        grid: f64,
        track_height: f32,
        header_width: &mut Option<f32>,
        hints: &Hints,
    ) -> Option<Value> {
        self.automation.sync(doc);
        let pending = self.clip_drag.pending(ui.ctx(), doc, &mut self.tracks);
        let project = doc.project.as_ref()?;
        let marker_seek = self.transients.controls(ui, zh);
        let timeline = ui.available_rect_before_wrap();
        let automatic = header_divider::automatic(timeline.width());
        let (left, preview) = header_divider::width(ui, timeline.width(), automatic, header_width);
        let top = timeline::arrangement_header(!project.sections.is_empty());
        let slots = automation::Slots::new(project, &self.automation);
        let geometry = Geometry {
            header: vec2(left, top),
            footer: 0.,
            rows: slots.start(project.tracks.len()),
            row: track_height.clamp(38., 180.),
            keep_center: false,
            length: project.beats(),
        };
        let builder = UiBuilder::new()
            .id_salt(("arrangement", &doc.file, &project.id))
            .max_rect(timeline);
        // A wider grid can clamp zoom and scroll. Keep those changes local until release.
        let mut preview_view = preview.then(|| self.tracks.clone());
        let tracks = preview_view.as_mut().unwrap_or(&mut self.tracks);
        let Some(mut t) = ui
            .scope_builder(builder, |ui| {
                tracks.open(
                    ui,
                    geometry,
                    doc.revision,
                    grid,
                    self.snap_mode,
                    self.gestures,
                    theme,
                )
            })
            .inner
        else {
            return marker_seek;
        };
        t.slots = slots;
        self.curve_ruler = Some(t.curve_ruler(0.));
        let (order, drop_request) =
            self.track_order(&mut t, doc, project, theme.transitions_enabled(ui));
        // A child row owns its entire height, including the padding and track list.
        let child = |pos: Pos2| {
            let row = t.row_at(pos.y);
            t.content().y_range().contains(pos.y)
                && row < t.slots.start(project.tracks.len())
                && t.slots.track(row).is_none()
        };
        let gesture = t.gesture.filter(|g| !child(g.origin));
        let menu = t.menu.filter(|&p| !child(p));
        let hover = t.hover.filter(|&p| !child(p));
        t.gesture = gesture;
        t.menu = menu;
        t.hover = hover;
        self.automation_rows(&t, &order);
        self.session_view.record_rows(
            t.body,
            t.row,
            order.visible(&t).map(|(row, _)| (row.source, row.top)),
        );
        // A drag or marquee must not resolve its source indices against an
        // earlier document. Clicks can still use the displayed placement.
        if pending.is_some() {
            t.gesture = t.gesture.filter(|g| !g.drag || !t.body.contains(g.origin));
        }
        if self
            .marquee
            .as_ref()
            .is_some_and(|m| m.revision != doc.revision)
        {
            self.marquee = None;
        }
        let selecting = t.gesture.filter(|g| {
            if self.tool != Tool::Select || !g.drag || !t.body.contains(g.origin) {
                return false;
            }
            match hit(&t, &order, g.origin) {
                Hit::Space(_) | Hit::None => true,
                Hit::Clip(..) => g.modifiers.alt,
                _ => false,
            }
        });
        let mut live = selecting.and_then(|g| marquee::Marquee::drag(&t, project, doc.revision, g));
        if let Some(g) = selecting.filter(|g| g.commit) {
            let previous = self.marquee.take();
            self.clear_note_selection();
            self.marquee = match previous {
                Some(m) if g.modifiers.shift => m.extend(project, live.take()),
                _ => live.take(),
            };
        }
        let toggle = t
            .gesture
            .filter(|g| {
                !g.drag
                    && g.commit
                    && g.modifiers.shift
                    && self.tool == Tool::Select
                    && pending.is_none()
            })
            .and_then(|g| match hit(&t, &order, g.origin) {
                Hit::Clip(track, clip, _) => Some((track, clip)),
                _ => None,
            });
        if let Some((track, clip)) = toggle {
            let old = self.marquee.take();
            self.clear_note_selection();
            self.marquee = marquee::Marquee::toggle(old, project, doc.revision, track, clip);
        }
        let drag = self
            .clip_drag
            .drag(&t, &order, status, self.tool, self.marquee.as_ref());
        if let Some(drag) = &drag
            && !drag.keep_selection
        {
            self.clear_note_selection();
        }
        let showing_box = selecting.is_some_and(|g| !g.commit);
        let stored = self
            .marquee
            .as_ref()
            .filter(|_| !showing_box || selecting.is_some_and(|g| g.modifiers.shift));
        let highlighted = (showing_box || stored.is_some()).then(|| {
            stored
                .into_iter()
                .chain(live.as_ref())
                .flat_map(|m| m.targets(project))
                .map(|(_, clip, _)| clip.uid.as_str())
                .collect::<std::collections::HashSet<_>>()
        });
        let projection = drag
            .as_ref()
            .and_then(|drag| drag.placement.as_deref())
            .or(pending.as_deref());
        let focus = projection.and_then(|edit| edit.focus(status));
        let displayed = focus.as_ref().unwrap_or(status);
        draw_tracks(
            &t,
            &order,
            projection,
            highlighted.as_ref(),
            displayed,
            theme,
            zh,
            &mut self.previews,
            &mut self.waveforms,
            &self.transients,
        );
        self.sync_version_notes(doc, status);
        self.selection.refresh(doc, status);
        if let Some(pos) = t.hover {
            self.piano_hover_focus = false;
            self.hovered_panel = "arrangement";
            self.zoom_factor = t.scale * t.length as f32 / t.body.width();
            let track = t
                .lane_at(pos.y)
                .and_then(|row| t.slots.track(row))
                .and_then(|i| order.track_at(i));
            let clip = if let Hit::Clip(_, c, _) = displayed_hit(&t, &order, projection, pos) {
                Some(c)
            } else {
                None
            };
            self.mouse = json!({"beat":t.beat_at(pos.x),"track":track.map(|v|&v.id),"clip":clip.map(|v|&v.id),
                "clip_uid":clip.map(|v|&v.uid),"x":pos.x,"y":pos.y});
        }
        let follow_up = self.tracks.take_blank_seek(&t, doc, status, self.tool);
        let mut result = self.arrangement_transport(&t, doc, status, theme);
        if let Some(command) = headers::toolbar(ui, &t, &order, theme, zh, hints) {
            result = Some(command);
        }
        if let Some(command) = headers::show(ui, &mut t, &order, displayed, theme, zh) {
            // The request may fail. Save or restore notes only on a confirmed version change.
            if command["op"] != "edit_track_version" {
                self.clear_note_selection();
            }
            result = Some(command);
        }
        if let Some(pos) = t.hover {
            match displayed_hit(&t, &order, projection, pos) {
                Hit::Clip(..) if self.tool == Tool::Erase => cursor::mark(ui, t.body, Kind::Eraser),
                Hit::Clip(_, _, Some(_)) => cursor::mark(ui, t.body, Kind::Stretch),
                Hit::Clip(..) => cursor::mark(ui, t.body, Kind::Move),
                Hit::Space(_) => cursor::mark(ui, t.body, self.tool.cursor()),
                Hit::Header(_) => ui.set_cursor_icon(CursorIcon::Grab),
                Hit::Toggle(..) => ui.set_cursor_icon(CursorIcon::PointingHand),
                Hit::None if self.tool == Tool::Select && t.body.contains(pos) => {
                    cursor::mark(ui, t.body, Kind::Select);
                }
                Hit::None => (),
            }
        }
        if let Some(drag) = &drag {
            if t.gesture.is_some_and(|g| !g.commit) {
                cursor::mark(ui, t.body, drag.cursor);
                if let Some(edit) = &drag.placement {
                    edit.feedback(&t, project, theme, zh, self.gestures.clip_drag);
                }
            }
            if let Some(request) = &drag.request {
                result = Some(request.clone());
            }
        } else if let Some(g) = t.gesture {
            let target = displayed_hit(&t, &order, projection, g.origin);
            let blank = t.body.contains(g.origin) && matches!(target, Hit::Space(_) | Hit::None);
            let click = !g.drag && g.commit && self.tool == Tool::Select;
            let dispatch = if click {
                click_action(&t, target, g.origin, false)
            } else {
                Dispatch::Unbound
            };
            let bound = blank && dispatch == Dispatch::Consumed;
            let member = click
                && matches!(target, Hit::Clip(_, clip, _) if
                self.marquee.as_ref().is_some_and(|m| m.targets(project).any(|(_,c,_)| c.uid == clip.uid)));
            if selecting.is_none()
                && toggle.is_none()
                && !member
                && !bound
                && (!matches!(target, Hit::None) || blank && click)
            {
                self.clear_note_selection();
            }
            match target {
                _ if bound => (),
                _ if toggle.is_some() => {
                    if self.marquee.is_none() {
                        result = self.deselect_clip(doc, status);
                    }
                }
                _ if selecting.is_some() => {
                    if !g.commit {
                        cursor::mark(ui, t.body, Kind::Select);
                        marquee::Marquee::preview(&t, theme, g);
                    }
                }
                Hit::Space(track)
                    if g.commit && (self.tool == Tool::Draw || dispatch == Dispatch::Local) =>
                {
                    let (start, length) = new_clip(&t, project, g.origin.x, g.point.x);
                    result = Some(
                        json!({"op":"edit_clip","revision":doc.revision,"action":"add",
                        "track":track.id,"start":start,"length":length}),
                    );
                }
                _ if blank && click => {
                    result = self.tracks.blank_click(&t, &order, status, g.origin);
                }
                Hit::Header(track) | Hit::Space(track) if !g.drag && g.commit => {
                    result = Some(json!({"op":"select","track":track.id}));
                }
                Hit::Clip(track, clip, _) => {
                    if self.tool == Tool::Erase {
                        if g.commit {
                            result = Some(clip_request(doc.revision, "delete", track, clip));
                        } else {
                            cursor::mark(ui, t.body, Kind::Eraser);
                        }
                    } else if g.commit {
                        result = Some(json!({"op":"select","track":track.id,"clip":clip.id}));
                    }
                }
                _ => (),
            }
        }
        let group_editor = ui.id().with(("track-groups", &doc.file, &project.id));
        if let Some(pos) = t.menu {
            let target = displayed_hit(&t, &order, projection, pos);
            let dispatch = if !t.response.secondary_clicked() {
                Dispatch::Unbound
            } else if t.on_ruler(pos) {
                t.ruler_click(pos, doc, status)
            } else {
                let empty_header =
                    pos.x < t.body.left() && pos.y >= t.body.top() && matches!(target, Hit::None);
                let version_menu = matches!(target, Hit::Header(track) | Hit::Toggle(track)
                        if status.track.as_ref() == Some(&track.id));
                if self.marquee.is_none() && !empty_header && !version_menu {
                    self.clear_note_selection();
                }
                click_action(&t, target, pos, self.gestures.right_erase)
            };
            if dispatch != Dispatch::Unbound {
                match (dispatch, target) {
                    (Dispatch::ResetLoop, Hit::None) if t.on_ruler(pos) => {
                        result = Some(Self::reset_range(ui.ctx(), doc));
                    }
                    (Dispatch::Local, Hit::None) if t.on_ruler(pos) => {
                        result = self.deselect_clip(doc, status);
                    }
                    (Dispatch::LegacyErase, Hit::Clip(track, clip, _)) => {
                        result = Some(clip_request(doc.revision, "delete", track, clip));
                    }
                    (Dispatch::Local, Hit::Clip(track, clip, _)) => {
                        result = Some(json!({"op":"select","track":track.id,"clip":clip.id}));
                    }
                    (Dispatch::Local, Hit::Space(track)) => {
                        let (start, length) = new_clip(&t, project, pos.x, pos.x);
                        result = Some(
                            json!({"op":"edit_clip","revision":doc.revision,"action":"add",
                            "track":track.id,"start":start,"length":length}),
                        );
                    }
                    _ => (),
                }
            } else {
                crate::widgets::context_menu(&t.response).show(|ui| {
                    match target {
                        Hit::Clip(track,clip,_) => {
                            crate::ara::clip_menu(ui, doc, clip, zh);
                            let range = self.marquee.as_ref()
                                .filter(|m| m.revision == doc.revision)
                                .filter(|m| m.targets(project).any(|(_, c, _)| c.uid == clip.uid))
                                .and_then(|m| m.time_range());
                            crate::media::separation::clip_menu(ui, doc, clip, range, zh);
                            if menu_item(ui,zh,"Duplicate clip", hints.action(Action::Duplicate)) {
                                result = Some(clip_request(doc.revision,"duplicate",track,clip));
                            }
                            self.transients.menu(ui, clip, zh);
                            let end = clip.start + clip.length;
                            let point = t.beat(pos.x);
                            let at = t.snap.at(point, Some(clip.start));
                            let inside = |beat| velto_protocol::BeatRange {start:clip.start,end:beat}.within(end)
                                && velto_protocol::BeatRange {start:beat,end}.within(end);
                            if inside(at) {
                                let split = ui.button(tr(zh, "Split here"));
                                if split.hovered() {
                                    cursor::mark(ui, split.rect, Kind::Scissors);
                                }
                                if split.clicked() {
                                    ui.close();
                                    let mut request = clip_request(doc.revision,"split",track,clip);
                                    request["at"] = json!(at);
                                    result = Some(request);
                                }
                            }
                            let right = t.snap.at(point, Some(end));
                            for (label,cut,start,end) in [("Trim start here",at,at,end),("Trim end here",right,clip.start,right)] {
                                if inside(cut) && menu_item(ui,zh,label, "") {
                                    let mut request = clip_request(doc.revision,"trim",track,clip);
                                    request["start"] = json!(start);
                                    request["end"] = json!(end);
                                    result = Some(request);
                                }
                            }
                            if menu_item(ui,zh,"Delete clip", hints.action(Action::DeleteClip)) {
                                result = Some(clip_request(doc.revision,"delete",track,clip));
                            }
                        }
                        Hit::Space(track) => {
                            if menu_item(ui,zh,"Add clip", hints.action(Action::AddClip)) {
                                let (start,length) = new_clip(&t,project,pos.x,pos.x);
                                result = Some(json!({"op":"edit_clip","revision":doc.revision,"action":"add",
                                    "track":track.id,"start":start,"length":length}));
                            }
                        }
                        Hit::Header(track) | Hit::Toggle(track) => {
                            if let Some(request) = track_versions::menu(ui, doc, track, zh) {
                                result = Some(request);
                            }
                            let group = ui.push_id(("track-group", doc.revision, &track.id), |ui| {
                                track_groups::menu(
                                    ui, group_editor, doc, project, track, self.marquee.as_ref(), zh,
                                )
                            });
                            if let Some(request) = group.inner {
                                result = Some(request);
                            }
                            if menu_item(ui,zh,"Duplicate track", "") {
                                result = Some(json!({"op":"edit_track","revision":doc.revision,"action":"duplicate","track":track.id}));
                            }
                            if project.tracks.len() > 1 && menu_item(ui,zh,"Delete track", "") {
                                result = Some(json!({"op":"edit_track","revision":doc.revision,"action":"delete","track":track.id}));
                            }
                            if self.marquee.is_none() && result.as_ref().is_some_and(|cmd| cmd["op"] != "edit_track_version") {
                                self.clear_note_selection();
                            }
                        }
                        Hit::None => {
                            if t.on_ruler(pos)
                                && let Some(request) = self.ruler_menu(ui, doc, status, zh, hints)
                            {
                                result = Some(request);
                            }
                            if menu_item(ui,zh,"Add track", hints.action(Action::AddTrack)) {
                                result = Some(json!({"op":"edit_track","revision":doc.revision,"action":"add"}));
                            }
                        }
                    }
                    if menu_item(ui,zh,"Fit timeline", hints.action(Action::Fit)) { crate::zoom::queue(ui.ctx(),"arrangement", crate::zoom::Command::Fit); }
                    self.extension_menu(ui, hints);
                });
            }
        }
        if let Some(request) = track_groups::show(ui, group_editor, doc, project, zh) {
            result = Some(request);
        }
        // The playhead registers the divider with the handle excluded from its hit area.
        let seek = self.tracks.arrangement_playhead(
            ui,
            &t,
            doc,
            self.display_beat.unwrap_or(status.beat),
            theme,
            zh,
        );
        order.highlight(ui, &t, theme, zh);
        drop_request
            .or(seek)
            .or(marker_seek)
            .or(result)
            .or(follow_up)
    }
}

fn new_clip(t: &Timeline, p: &Project, x: f32, end: f32) -> (f64, f64) {
    clip_span(t.snap, p, t.beat(x), t.beat(end))
}

fn clip_span(snap: TimeSnap, p: &Project, a: f64, b: f64) -> (f64, f64) {
    let limit = p.beats();
    if a == b && a >= limit {
        let start = p.bar_start(p.bars);
        return (start, limit - start);
    }
    snap.draw(a, b, limit, f64::from(p.meter_at(a).0))
}

fn clip_rect(t: &Timeline, top: f32, start: f64, length: f64) -> Rect {
    let gap = t.style.clip_gap;
    Rect::from_min_size(
        pos2(t.x(start) + 1., top + gap * 0.5),
        vec2((length as f32 * t.scale - 2.).max(2.), t.row - gap),
    )
}

#[derive(Clone, Copy)]
enum Edge {
    Left,
    Right,
}

#[derive(Clone, Copy)]
enum Hit<'a> {
    None,
    Header(&'a Track),
    Toggle(&'a Track),
    Space(&'a Track),
    Clip(&'a Track, &'a Clip, Option<Edge>),
}

fn click_action(t: &Timeline, target: Hit<'_>, pos: Pos2, right_erase: bool) -> Dispatch {
    match target {
        Hit::Clip(track, clip, _) => {
            let kind = if clip.media.is_some() {
                mouse::Target::MediaClip
            } else {
                mouse::Target::MidiClip
            };
            mouse::route(
                &t.response,
                kind,
                &clip.uid,
                json!({"track":track.id,"clip":clip.id,"clip_uid":clip.uid,"beat":t.beat(pos.x)}),
                right_erase,
            )
        }
        Hit::Space(track) => mouse::route(
            &t.response,
            mouse::Target::EmptyLane,
            &track.id,
            json!({"track":track.id,"beat":t.beat(pos.x)}),
            false,
        ),
        _ => Dispatch::Unbound,
    }
}

fn hit<'a>(t: &Timeline, order: &reorder::Rows<'a>, pos: Pos2) -> Hit<'a> {
    displayed_hit(t, order, None, pos)
}

fn displayed_hit<'a>(
    t: &Timeline,
    order: &reorder::Rows<'a>,
    projection: Option<&'a clip_drag::Projection>,
    pos: Pos2,
) -> Hit<'a> {
    let Some(index) = t.lane_at(pos.y) else {
        return Hit::None;
    };
    if pos.x >= t.body.left() && t.beat_at(pos.x).is_none() {
        return Hit::None;
    }
    let Some(track) = t.slots.track(index).and_then(|i| order.track_at(i)) else {
        return Hit::None;
    };
    if pos.x < t.body.left() {
        return if headers::over_button(t, t.y(index), pos) {
            Hit::Toggle(track)
        } else {
            Hit::Header(track)
        };
    }
    for clip in clip_drag::clips(track, projection).rev() {
        let r = clip_rect(t, t.y(index), clip.start, clip.length);
        if r.contains(pos) {
            let width = (r.width() * 0.25).min(7.);
            let edge = if r.right() - pos.x <= width {
                Some(Edge::Right)
            } else if clip.media.is_some() && pos.x - r.left() <= width {
                Some(Edge::Left)
            } else {
                None
            };
            return Hit::Clip(track, clip, edge);
        }
    }
    Hit::Space(track)
}

#[allow(clippy::too_many_arguments)]
fn draw_tracks(
    t: &Timeline,
    order: &reorder::Rows<'_>,
    projection: Option<&clip_drag::Projection>,
    highlighted: Option<&std::collections::HashSet<&str>>,
    status: &Status,
    theme: &Theme,
    zh: bool,
    previews: &mut previews::Previews,
    waveforms: &mut waveforms::Waveforms,
    transients: &transients::Transients,
) {
    let project = order.project;
    let left = t.view.left();
    let top = t.view.top();
    let grid = t.p.with_clip_rect(t.content());
    t.ruler(theme, project, 0.);
    let sections = t.p.with_clip_rect(Rect::from_min_max(
        pos2(t.body.left(), top),
        pos2(t.view.right(), t.ruler_top()),
    ));
    for (i, (bar, name)) in project.sections.iter().enumerate() {
        let x = t.x(project.bar_start(*bar));
        let end = project
            .sections
            .get(i + 1)
            .map_or(t.body.right(), |(b, _)| t.x(project.bar_start(*b)));
        if end < t.body.left() || x > t.body.right() {
            continue;
        }
        sections.vline(x, top + 4. ..=top + 17., (1., theme.muted));
        label(
            &sections,
            Rect::from_min_size(pos2(x + 6., top), vec2(end - x - 8., 21.)),
            name,
            11.,
            theme.text,
        );
    }
    let rows =
        t.p.with_clip_rect(Rect::from_min_max(pos2(left, t.body.top()), t.view.max));
    let audibility = project.audibility();
    let freeze_names = freeze_names::FreezeNames::new(project, zh);
    for (row, track) in order.visible(t) {
        let y = row.top;
        if y + t.row <= t.body.top() || y >= t.body.bottom() {
            continue;
        }
        let color = track_color(track);
        let selected = status.track.as_ref() == Some(&track.id);
        if row.lifted {
            // Cover clips crossing behind the lifted row during a reorder.
            let lane = Rect::from_x_y_ranges(t.body.x_range(), y..=y + t.row);
            grid.rect_filled(lane, 0, theme.bg);
        }
        rows.hline(t.view.x_range(), y + t.row, theme.grid_line(0.28));
        let audible = audibility[row.source];
        let ink = if audible {
            color.lerp_to_gamma(theme.text, 0.10)
        } else {
            theme.muted
        };
        for clip in clip_drag::clips(track, projection) {
            let r = clip_rect(t, y, clip.start, clip.length);
            if !r.intersects(grid.clip_rect()) {
                continue;
            }
            let focused = if let Some(p) = projection.filter(|p| p.group()) {
                p.contains(clip)
            } else if let Some(selection) = highlighted.filter(|_| projection.is_none()) {
                selection.contains(clip.uid.as_str())
            } else {
                selected && status.clip.as_ref() == Some(&clip.id)
            };
            if r.height() < 16. {
                grid.rect_filled(r, 0, ink.gamma_multiply(if audible { 0.78 } else { 0.28 }));
                if focused {
                    grid.rect_stroke(
                        r,
                        0,
                        (theme.stroke.max(1.4), theme.feedback()),
                        StrokeKind::Inside,
                    );
                }
                continue;
            }
            let over = t.hover.is_some_and(|p| r.contains(p));
            let alpha = if !audible {
                0.09
            } else if focused {
                0.32
            } else if over {
                0.26
            } else {
                0.17
            };
            grid.rect_filled(r, theme.radius, theme.bg.lerp_to_gamma(ink, alpha));
            grid.rect_stroke(
                r,
                theme.radius,
                if focused {
                    (theme.stroke.max(1.4), theme.feedback())
                } else {
                    (theme.stroke, ink.gamma_multiply(0.52))
                },
                StrokeKind::Inside,
            );
            label(
                &grid,
                Rect::from_min_size(r.min + vec2(6., 1.), vec2(r.width() - 10., 16.)),
                clip.media.as_ref().map_or_else(
                    || clip.id.clone(),
                    |m| {
                        let direction = if m.edits.reverse { "← " } else { "" };
                        let duration = m.output_seconds();
                        format!(
                            "{direction}{} · {} s · {:.1} dB",
                            freeze_names.clip(track, &m.source),
                            (duration * 1000.).round() / 1000.,
                            m.edits.gain_db
                        )
                    },
                ),
                theme.font_id(crate::theme::TextRole::Unit).size.min(14.),
                if focused { theme.text } else { ink },
            );
            if let Some(region) = &clip.media {
                let inner = waveforms::content(r);
                let p = grid.with_clip_rect(inner);
                let mut color = theme.canvas.waveform_color.unwrap_or(theme.accent);
                if !audible {
                    color = color.gamma_multiply(theme.disabled_alpha);
                }
                let mapping = projection.and_then(|e| e.waveform(project, clip));
                let projected = mapping.is_some();
                waveforms.draw(t, &p, inner, clip, mapping, color, zh);
                if !projected {
                    transients.draw(t, &p, inner, clip, theme);
                }
                if r.width() < 12. {
                    continue;
                }
                let start = project.seconds_at(clip.start);
                let end = start + region.output_seconds();
                let x = |time: f64| t.x(project.beat_at_seconds(time.clamp(start, end)));
                let e = &region.edits;
                for (edge, seconds, at) in [
                    (
                        inner.left_bottom(),
                        e.fade_in_seconds,
                        start + e.fade_in_seconds,
                    ),
                    (
                        inner.right_bottom(),
                        e.fade_out_seconds,
                        end - e.fade_out_seconds,
                    ),
                ] {
                    if seconds > 0. {
                        p.line_segment([edge, pos2(x(at), inner.top())], (1.5, ink));
                    }
                }
                for point in &e.envelope {
                    if (0.0..=end - start).contains(&point.seconds) {
                        let y =
                            inner.bottom() - inner.height() * ((point.gain_db + 90.) / 102.) as f32;
                        p.circle_filled(
                            inner.shrink(2.).clamp(pos2(x(start + point.seconds), y)),
                            2.,
                            ink,
                        );
                    }
                }
                if focused || over {
                    for edge in [inner.left(), inner.right()] {
                        p.vline(edge, inner.y_range(), (2., theme.text));
                    }
                }
            }
            if r.width() < 8. || clip.notes.is_empty() {
                continue;
            }
            previews.draw(
                t,
                clip,
                clip_content(r),
                ink.gamma_multiply(if audible { 0.88 } else { 0.4 }),
            );
        }
    }
}

fn clip_content(rect: Rect) -> Rect {
    let title = 19_f32.min(rect.height() - 10.);
    Rect::from_min_max(rect.min + vec2(3., title), rect.max - vec2(3., 4.))
}
