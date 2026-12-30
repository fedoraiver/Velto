//! The two editors draw optimistic drag previews, then send one revisioned command on release.
mod common_edits;
mod drag_feedback;
mod header_divider;
mod headers;
mod marquee;
mod piano;
mod previews;
mod split;
#[cfg(test)]
pub(crate) mod tests;
mod timeline;
mod waveforms;

use crate::{
    Action,
    actions::Hints,
    cursor::{self, Kind},
    mouse::{self, Dispatch},
    patchbay,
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
    previews: previews::Previews,
    pub(crate) waveforms: waveforms::Waveforms,
    roll: View,
    pub(crate) piano_input: Option<crate::keyboard::PianoInput>,
    roll_rows: Option<piano::Rows>,
    pub(crate) key_map: piano::KeyEditor,
    piano_focus: bool,
    opened: Option<(String, String)>,
    selection: piano::Selection,
    marquee: Option<marquee::Marquee>,
    piano_overlay: Option<(u64, Vec<velto_protocol::PianoMark>)>,
}

pub(crate) fn selected<'a>(doc: &'a Document, status: &Status) -> Option<(&'a Track, &'a Clip)> {
    let track = doc
        .project
        .as_ref()?
        .tracks
        .iter()
        .find(|t| Some(&t.id) == status.track.as_ref())?;
    let clip = track
        .clips
        .iter()
        .find(|c| Some(&c.id) == status.clip.as_ref())?;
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

fn track_color(track: &Track) -> Color32 {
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
                    target.selection = Some(m.range);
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
        let tool = match self.tool {
            Tool::Select => "select",
            Tool::Draw => "draw",
            Tool::Erase => "erase",
        };
        let note_ids = selected(doc, status)
            .map(|(_, clip)| {
                self.selection
                    .indices(doc, status)
                    .iter()
                    .filter_map(|&i| clip.notes.get(i).map(|n| n.id.as_str()))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let mut view = json!({"panel":self.hovered_panel,"mouse":self.mouse,"zoom":self.zoom_factor.max(1.),"tool":tool,"note_ids":note_ids,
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
        let indices = self.selection.indices(doc, s);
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
        if self.piano_focus {
            let notes = self.selection.indices(doc, status);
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
        if self.piano_focus {
            let index = self.selected_note(doc, status)?;
            let midi = i16::from(selected(doc, status)?.1.notes[index].midi) + semitones;
            request["midi"] = json!(midi.clamp(0, 127));
        } else {
            request["transpose"] = json!(semitones);
        }
        Some(request)
    }

    pub fn zoom(&mut self, factor: f32) {
        if self.piano_focus {
            self.roll.zoom(factor)
        } else {
            self.tracks.zoom(factor)
        }
    }

    pub fn fit(&mut self) {
        self.tracks.fit();
        self.roll.fit();
        self.opened = None;
    }

    pub fn clear_note_selection(&mut self) {
        self.selection = Default::default();
        self.marquee = None;
        self.piano_focus = false;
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
        let project = doc.project.as_ref()?;
        let mut routes = patchbay::View::new(ui, doc, status, zh, patchbay::Surface::Arrangement);
        // Reserve ports independently of the drag so the rail cannot jump underneath it.
        let mut timeline = ui.available_rect_before_wrap();
        let automatic = header_divider::automatic(timeline.width());
        let gutter =
            if routes.active() && timeline.width() - automatic >= headers::PORTS_WIDTH + 24. {
                let x = timeline.left();
                timeline.min.x += headers::PORTS_WIDTH;
                Some(x)
            } else {
                None
            };
        let (left, preview) = header_divider::width(ui, timeline.width(), automatic, header_width);
        let compact =
            project.sections.is_empty() && !routes.active() && left >= headers::TOOLBAR_WIDTH;
        let top = if compact { 23. } else { 45. };
        let geometry = Geometry {
            header: vec2(left, top),
            footer: 0.,
            rows: project.tracks.len(),
            row: track_height.clamp(38., 180.),
            keep_center: false,
            length: project.beats(),
        };
        let builder = UiBuilder::new().id_salt("arrangement").max_rect(timeline);
        // A wider grid can clamp zoom and scroll. Keep those changes local until release.
        let mut preview_view = preview.then(|| self.tracks.clone());
        let tracks = preview_view.as_mut().unwrap_or(&mut self.tracks);
        let mut t = ui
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
            .inner?;
        self.curve_ruler = Some(t.curve_ruler(0.));
        draw_tracks(
            &t,
            project,
            status,
            theme,
            zh,
            &mut self.previews,
            &mut self.waveforms,
        );
        if self
            .marquee
            .as_ref()
            .is_some_and(|m| m.revision != doc.revision)
        {
            self.marquee = None;
        }
        self.selection.refresh(doc, status);
        if let Some(pos) = t.hover {
            self.hovered_panel = "arrangement";
            self.zoom_factor = t.scale * t.length as f32 / t.body.width();
            let track = (pos.y >= t.body.top())
                .then(|| project.tracks.get(t.row_at(pos.y)))
                .flatten();
            let clip = if let Hit::Clip(_, c, _) = hit(&t, project, pos) {
                Some(c)
            } else {
                None
            };
            self.mouse = json!({"beat":t.beat(pos.x),"track":track.map(|v|&v.id),"clip":clip.map(|v|&v.id),
                "clip_uid":clip.map(|v|&v.uid),"x":pos.x,"y":pos.y});
        }
        let mut result = self.arrangement_transport(&t, doc.revision, status, theme);
        if let Some(command) = headers::show(ui, &mut t, doc, status, theme, zh, &mut routes) {
            self.clear_note_selection();
            result = Some(command);
        }
        if let Some(pos) = t.hover {
            match hit(&t, project, pos) {
                Hit::Clip(..) if self.tool == Tool::Erase => cursor::mark(ui, t.body, Kind::Eraser),
                Hit::Clip(_, _, Some(_)) => cursor::mark(ui, t.body, Kind::Stretch),
                Hit::Clip(..) => cursor::mark(ui, t.body, Kind::Move),
                Hit::Space(_) => cursor::mark(ui, t.body, self.tool.cursor()),
                Hit::Header(_) => ui.set_cursor_icon(CursorIcon::Grab),
                Hit::Toggle(..) => ui.set_cursor_icon(CursorIcon::PointingHand),
                Hit::None => (),
            }
        }
        let mut previewing_selection = false;
        if let Some(g) = t.gesture {
            // On release the current hit owns the cursor, even if the edit commits elsewhere.
            let preview_cursor = |kind| {
                if !g.commit {
                    cursor::mark(ui, t.body, kind);
                }
            };
            let target = hit(&t, project, g.origin);
            let selecting = self.tool == Tool::Select
                && g.drag
                && (matches!(target, Hit::Space(_))
                    || g.modifiers.alt && matches!(target, Hit::Clip(..)));
            if !selecting && g.origin.y >= t.body.top() {
                self.clear_note_selection();
            }
            let create = !g.drag
                && g.commit
                && self.tool == Tool::Select
                && click_action(&t, target, g.origin, false) == Dispatch::Local;
            match target {
                _ if selecting => {
                    preview_cursor(Kind::Select);
                    previewing_selection = true;
                    let area = marquee::Marquee::drag(&t, project, doc.revision, g);
                    if g.commit {
                        self.clear_note_selection();
                        self.marquee = area;
                    } else if let Some(m) = area {
                        m.draw(&t, theme, true);
                    }
                }
                Hit::Header(track) if g.drag => {
                    let index = project.tracks.iter().position(|v| v.id == track.id)?;
                    let target = t.row_at(g.point.y).min(project.tracks.len() - 1);
                    if target != index {
                        let y = t.y(target + usize::from(target > index));
                        t.p.hline(t.view.x_range(), y, (2., theme.accent));
                        if g.commit {
                            result =
                                Some(json!({"op":"edit_track","action":"update","track":track.id,
                                "revision":doc.revision,"position":target}));
                        }
                    }
                }
                Hit::Space(track) if self.tool == Tool::Draw || create => {
                    preview_cursor(Kind::Pencil);
                    let (start, length) = new_clip(&t, project, g.origin.x, g.point.x);
                    let lane = t.row_at(g.origin.y);
                    if g.commit {
                        result = Some(
                            json!({"op":"edit_clip","revision":doc.revision,"action":"add",
                            "track":track.id,"start":start,"length":length}),
                        );
                    } else {
                        ghost(&t, lane, start, length, theme);
                        t.range_guides(theme, start, start + length);
                    }
                }
                Hit::Header(track) | Hit::Space(track) if !g.drag && g.commit => {
                    result = Some(json!({"op":"select","track":track.id}));
                }
                Hit::Clip(track, clip, edge) => {
                    let preview = |lane, start, length| {
                        if !g.commit {
                            let feedback = DragPreview::new(theme, zh, self.gestures.clip_drag);
                            let source =
                                clip_rect(&t, t.row_at(g.origin.y), clip.start, clip.length);
                            feedback.source(&t, source, theme.radius);
                            ghost(&t, lane, start, length, theme);
                            feedback.range(&t, clip.start, start, start + length);
                        }
                    };
                    if self.tool == Tool::Erase {
                        preview_cursor(Kind::Eraser);
                        if g.commit {
                            result = Some(clip_request(doc.revision, "delete", track, clip));
                        }
                    } else if g.drag
                        && let Some(edge) = edge
                        && let Some(target) = crate::media::Target::new(track, clip)
                    {
                        preview_cursor(Kind::Stretch);
                        let delta = f64::from((g.point.x - g.origin.x) / t.scale);
                        let mut start = clip.start;
                        let mut end = start + clip.length;
                        let boundary = match edge {
                            Edge::Left => &mut start,
                            Edge::Right => &mut end,
                        };
                        let original = *boundary;
                        *boundary = t
                            .snap
                            .at(original + delta, Some(original))
                            .clamp(0., project.beats());
                        let span = velto_protocol::BeatRange { start, end };
                        if target.trimmed(project, span).is_some() {
                            preview(t.row_at(g.origin.y), start, end - start);
                            if g.commit && (start != clip.start || end != clip.start + clip.length)
                            {
                                let mut request = clip_request(doc.revision, "trim", track, clip);
                                request["start"] = json!(start);
                                request["end"] = json!(end);
                                result = Some(request);
                            }
                        } else {
                            preview_cursor(Kind::Forbidden);
                        }
                    } else if g.drag {
                        let resize = edge.is_some();
                        let copy = g.modifiers.command || g.modifiers.ctrl;
                        let mut request = clip_request(
                            doc.revision,
                            if copy && !resize {
                                "duplicate"
                            } else {
                                "update"
                            },
                            track,
                            clip,
                        );
                        let delta = f64::from((g.point.x - g.origin.x) / t.scale);
                        if resize {
                            preview_cursor(Kind::Stretch);
                            let max = project.beats() - clip.start;
                            let end = clip.start + clip.length;
                            let length = (t.snap.at(end + delta, Some(end)) - clip.start).clamp(
                                TimeSnap::minimum_span(project.beats())
                                    .min(clip.length)
                                    .min(max),
                                max,
                            );
                            request["length"] = json!(length);
                            preview(t.row_at(g.origin.y), clip.start, length);
                            if g.commit && (clip.length - length).abs() > 1e-8 {
                                result = Some(request);
                            }
                        } else {
                            preview_cursor(if copy { Kind::Copy } else { Kind::Move });
                            let lane = t.row_at(g.point.y).min(project.tracks.len() - 1);
                            let latest = clip.media.as_ref().map_or(
                                project.beats() - clip.length,
                                |region| {
                                    let elapsed = region.output_seconds();
                                    project.beat_at_seconds(
                                        (project.seconds_at(project.beats()) - elapsed).max(0.),
                                    )
                                },
                            );
                            let start = t
                                .snap
                                .at(clip.start + delta, Some(clip.start))
                                .clamp(0., latest.max(0.));
                            request["start"] = json!(start);
                            if track.id != project.tracks[lane].id {
                                request["target_track"] = json!(project.tracks[lane].id);
                            }
                            let length = clip
                                .media
                                .as_ref()
                                .and_then(|m| m.range(project, start))
                                .map_or(clip.length, |r| r.end - r.start);
                            preview(lane, start, length);
                            if g.commit
                                && (copy
                                    || start != clip.start
                                    || track.id != project.tracks[lane].id)
                            {
                                result = Some(request);
                            }
                        }
                    } else if g.commit {
                        result = Some(json!({"op":"select","track":track.id,"clip":clip.id}));
                    }
                }
                _ => (),
            }
        }
        if let Some(m) = &self.marquee {
            if !previewing_selection || t.gesture.is_some_and(|g| g.commit) {
                m.draw(&t, theme, false);
            }
        } else if t.response.secondary_clicked() && !t.menu.is_some_and(|pos| t.on_ruler(pos)) {
            self.clear_note_selection();
        }
        if let Some(pos) = t.menu {
            let target = hit(&t, project, pos);
            let dispatch = if !t.response.secondary_clicked() {
                Dispatch::Unbound
            } else if t.on_ruler(pos) {
                t.ruler_click(pos, status)
            } else {
                click_action(&t, target, pos, self.gestures.right_erase)
            };
            if dispatch != Dispatch::Unbound {
                match (dispatch, target) {
                    (Dispatch::Local, Hit::None) if t.on_ruler(pos) => {
                        result = self.deselect_clip(status);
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
                t.response.context_menu(|ui| {
                    match target {
                        Hit::Clip(track,clip,_) => {
                            if menu_item(ui,zh,"Duplicate clip", hints.action(Action::Duplicate)) {
                                result = Some(clip_request(doc.revision,"duplicate",track,clip));
                            }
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
                            if menu_item(ui,zh,"Duplicate track", "") {
                                result = Some(json!({"op":"edit_track","revision":doc.revision,"action":"duplicate","track":track.id}));
                            }
                            if project.tracks.len() > 1 && menu_item(ui,zh,"Delete track", "") {
                                result = Some(json!({"op":"edit_track","revision":doc.revision,"action":"delete","track":track.id}));
                            }
                        }
                        Hit::None => {
                            if t.on_ruler(pos) {
                                let enabled = status.clip.is_some() || self.marquee.is_some();
                                let keys = mouse::ruler_hint(ui.ctx(), hints.action(Action::Deselect));
                                let item = Button::new(tr(zh, "Deselect clip")).shortcut_text(keys);
                                if ui.add_enabled(enabled, item).clicked() {
                                    ui.close();
                                    result = self.deselect_clip(status);
                                }
                            }
                            if menu_item(ui,zh,"Add track", hints.action(Action::AddTrack)) {
                                result = Some(json!({"op":"edit_track","revision":doc.revision,"action":"add"}));
                            }
                        }
                    }
                    if menu_item(ui,zh,"Fit timeline", hints.action(Action::Fit)) { self.tracks.fit(); }
                    self.extension_menu(ui, hints);
                });
            }
        }
        t.playhead(self.display_beat.unwrap_or(status.beat), theme);
        header_divider::show(ui, &t, theme, zh);
        headers::finish(ui, &t, project, theme, routes, gutter).or(result)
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

fn clip_rect(t: &Timeline, lane: usize, start: f64, length: f64) -> Rect {
    let gap = t.style.clip_gap;
    Rect::from_min_size(
        pos2(t.x(start) + 1., t.y(lane) + gap * 0.5),
        vec2((length as f32 * t.scale - 2.).max(2.), t.row - gap),
    )
}

fn ghost(t: &Timeline, lane: usize, start: f64, length: f64, theme: &Theme) {
    let p = t.p.with_clip_rect(t.body);
    let r = clip_rect(t, lane, start, length);
    theme.outline(&p, r, theme.radius);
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

fn hit<'a>(t: &Timeline, project: &'a Project, pos: Pos2) -> Hit<'a> {
    let index = t.row_at(pos.y);
    if pos.y < t.body.top() || pos.y > t.body.bottom() {
        return Hit::None;
    }
    let Some(track) = project.tracks.get(index) else {
        return Hit::None;
    };
    if pos.x < t.body.left() {
        return if headers::over_button(t, index, track, pos) {
            Hit::Toggle(track)
        } else {
            Hit::Header(track)
        };
    }
    for clip in track.clips.iter().rev() {
        let r = clip_rect(t, index, clip.start, clip.length);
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

fn draw_tracks(
    t: &Timeline,
    project: &Project,
    status: &Status,
    theme: &Theme,
    zh: bool,
    previews: &mut previews::Previews,
    waveforms: &mut waveforms::Waveforms,
) {
    let left = t.view.left();
    let top = t.view.top();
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
    let grid = t.p.with_clip_rect(t.body);
    let audibility = project.audibility();
    let first = t.row_at(t.body.top());
    let last = t.row_at(t.body.bottom()).saturating_add(1);
    for (index, track) in project.tracks.iter().enumerate().take(last).skip(first) {
        let y = t.y(index);
        if y + t.row <= t.body.top() || y >= t.body.bottom() {
            continue;
        }
        let color = track_color(track);
        let selected = status.track.as_ref() == Some(&track.id);
        let header = Rect::from_min_max(pos2(left, y), pos2(t.body.left(), y + t.row));
        if selected {
            grid.rect_filled(
                Rect::from_min_max(header.right_top(), pos2(t.body.right(), y + t.row)),
                0,
                theme
                    .color(crate::theme::State::Selected)
                    .gamma_multiply(0.22),
            );
        }
        rows.hline(t.view.x_range(), y + t.row, theme.grid_line(0.28));
        let audible = audibility[index];
        let ink = if audible {
            color.lerp_to_gamma(theme.text, 0.10)
        } else {
            theme.muted
        };
        for clip in &track.clips {
            let r = clip_rect(t, index, clip.start, clip.length);
            if !r.intersects(grid.clip_rect()) {
                continue;
            }
            let focused = selected && status.clip.as_ref() == Some(&clip.id);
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
                            m.source,
                            (duration * 1000.).round() / 1000.,
                            m.edits.gain_db
                        )
                    },
                ),
                theme.font_id(crate::theme::TextRole::Unit).size.min(14.),
                if focused { theme.text } else { ink },
            );
            if let Some(region) = &clip.media
                && r.width() >= 12.
            {
                let inner = clip_content(r);
                let p = grid.with_clip_rect(inner);
                let mut color = theme.canvas.waveform_color.unwrap_or(theme.accent);
                if !audible {
                    color = color.gamma_multiply(theme.disabled_alpha);
                }
                waveforms.draw(t, &p, inner, clip, color, zh);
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
