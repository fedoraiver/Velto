//! The two editors draw optimistic drag previews, then send one revisioned command on release.
mod marquee;
mod piano;
#[cfg(test)]
pub(crate) mod tests;
mod timeline;

use crate::{Action, actions::Hints, theme::Theme, tr};
use egui::*;
use marquee::NoteChange;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use timeline::{Geometry, Timeline, View};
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
    pub right_erase: bool,
    pub double_click_draw: bool,
    pub shift_bypass_snap: bool,
}

impl Default for Gestures {
    fn default() -> Self {
        Self {
            reverse_zoom: false,
            right_erase: false,
            double_click_draw: true,
            shift_bypass_snap: true,
        }
    }
}

#[derive(Default)]
pub struct Canvas {
    pub tool: Tool,
    pub curve_ruler: Option<crate::curves::Ruler>,
    pub gestures: Gestures,
    pub context_actions: Vec<(String, String)>,
    pub pending_action: Option<String>,
    mouse: Value,
    hovered_panel: &'static str,
    zoom_factor: f32,
    tracks: View,
    roll: View,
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
        hints: &Hints,
    ) -> Option<Value> {
        let project = doc.project.as_ref()?;
        let left = (ui.available_width() * 0.19)
            .clamp(140., 205.)
            .min(ui.available_width() * 0.45);
        let top = if project.sections.is_empty() {
            23.
        } else {
            45.
        };
        let geometry = Geometry {
            header: vec2(left, top),
            footer: 0.,
            rows: project.tracks.len(),
            row: track_height.clamp(38., 180.),
            keep_center: false,
            length: project.beats(),
            bar: project.meter.0,
        };
        let t = ui
            .push_id("arrangement", |ui| {
                self.tracks
                    .open(ui, geometry, doc.revision, grid, self.gestures, theme)
            })
            .inner?;
        self.curve_ruler = Some(t.curve_ruler(0.));
        draw_tracks(&t, project, status, theme, zh);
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
        let mut result = t.transport(0., status, theme);
        if let Some(pos) = t.hover {
            let icon = match hit(&t, project, pos) {
                Hit::Clip(_, _, Some(_)) if self.tool != Tool::Erase => {
                    CursorIcon::ResizeHorizontal
                }
                Hit::Clip(..) if self.tool != Tool::Erase => CursorIcon::Grab,
                Hit::Space(_) if self.tool == Tool::Draw => CursorIcon::Crosshair,
                Hit::Header(_) => CursorIcon::Grab,
                Hit::Toggle(..) | Hit::Clip(..) => CursorIcon::PointingHand,
                _ => CursorIcon::Default,
            };
            ui.set_cursor_icon(icon);
        }
        if let Some(g) = t.gesture {
            let target = hit(&t, project, g.origin);
            let selecting = self.tool == Tool::Select
                && g.drag
                && (matches!(target, Hit::Space(_))
                    || g.modifiers.alt && matches!(target, Hit::Clip(..)));
            if !selecting && g.origin.y >= t.body.top() {
                self.clear_note_selection();
            }
            match target {
                _ if selecting => {
                    let area = marquee::Marquee::drag(&t, project, doc.revision, g);
                    if g.commit {
                        self.clear_note_selection();
                        self.marquee = area;
                    } else if let Some(m) = area {
                        m.draw(&t, theme);
                    }
                }
                Hit::Toggle(track, field, active) if g.commit && !g.drag => {
                    result = Some(crate::panels::update(doc, track, field, json!(!active)));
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
                Hit::Space(track)
                    if self.tool == Tool::Draw || (g.double && self.gestures.double_click_draw) =>
                {
                    let (start, length) = new_clip(&t, project, g.origin.x, g.point.x);
                    let lane = t.row_at(g.origin.y);
                    ghost(&t, lane, start, length, theme);
                    if g.commit {
                        result = Some(
                            json!({"op":"edit_clip","revision":doc.revision,"action":"add",
                            "track":track.id,"start":start,"length":length}),
                        );
                    }
                }
                Hit::Header(track) | Hit::Space(track) if !g.drag && g.commit => {
                    result = Some(json!({"op":"select","track":track.id}));
                }
                Hit::Clip(track, clip, edge) => {
                    if self.tool == Tool::Erase {
                        if g.commit {
                            result = Some(clip_request(doc.revision, "delete", track, clip));
                        }
                    } else if g.drag
                        && let Some(edge) = edge
                        && let Some(target) = crate::media::Target::new(track, clip)
                    {
                        ui.set_cursor_icon(CursorIcon::ResizeHorizontal);
                        let delta = f64::from((g.point.x - g.origin.x) / t.scale);
                        let mut start = clip.start;
                        let mut end = start + clip.length;
                        let boundary = match edge {
                            Edge::Left => &mut start,
                            Edge::Right => &mut end,
                        };
                        let original = *boundary;
                        *boundary = t.snapped(original + delta).clamp(0., project.beats());
                        let span = velto_protocol::BeatRange { start, end };
                        if target.trimmed(project, span).is_some() {
                            ghost(&t, t.row_at(g.origin.y), start, end - start, theme);
                            if g.commit && (start != clip.start || end != clip.start + clip.length)
                            {
                                let mut request = clip_request(doc.revision, "trim", track, clip);
                                request["start"] = json!(start);
                                request["end"] = json!(end);
                                result = Some(request);
                            }
                        } else {
                            ui.set_cursor_icon(CursorIcon::NotAllowed);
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
                            ui.set_cursor_icon(CursorIcon::ResizeHorizontal);
                            let max = project.beats() - clip.start;
                            let length = (t.snapped(clip.start + clip.length + delta) - clip.start)
                                .clamp((1. / 960_f64).min(max), max);
                            request["length"] = json!(length);
                            ghost(&t, t.row_at(g.origin.y), clip.start, length, theme);
                            if g.commit && (clip.length - length).abs() > 1e-8 {
                                result = Some(request);
                            }
                        } else {
                            ui.set_cursor_icon(CursorIcon::Grabbing);
                            let lane = t.row_at(g.point.y).min(project.tracks.len() - 1);
                            let latest = clip.media.as_ref().map_or(
                                project.beats() - clip.length,
                                |region| {
                                    let elapsed = crate::media::output_seconds(region);
                                    project.beat_at_seconds(
                                        (project.seconds_at(project.beats()) - elapsed).max(0.),
                                    )
                                },
                            );
                            let start = t.snapped(clip.start + delta).clamp(0., latest.max(0.));
                            request["start"] = json!(start);
                            if track.id != project.tracks[lane].id {
                                request["target_track"] = json!(project.tracks[lane].id);
                            }
                            let length = clip
                                .media
                                .as_ref()
                                .and_then(|m| m.range(project, start))
                                .map_or(clip.length, |r| r.end - r.start);
                            ghost(&t, lane, start, length, theme);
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
            m.draw(&t, theme);
        } else if t.response.secondary_clicked() {
            self.clear_note_selection();
        }
        if let Some(pos) = t.menu {
            let target = hit(&t, project, pos);
            if let Hit::Clip(track, clip, _) = target
                && self.gestures.right_erase
            {
                if t.response.secondary_clicked() {
                    result = Some(clip_request(doc.revision, "delete", track, clip));
                }
            } else {
                t.response.context_menu(|ui| {
                    match target {
                        Hit::Clip(track,clip,_) => {
                            if menu_item(ui,zh,"Duplicate clip", hints.action(Action::Duplicate)) {
                                result = Some(clip_request(doc.revision,"duplicate",track,clip));
                            }
                            let at = t.snapped(t.beat(pos.x));
                            let end = clip.start + clip.length;
                            if at > clip.start && at < end {
                                if menu_item(ui,zh,"Split here", "") {
                                    let mut request = clip_request(doc.revision,"split",track,clip);
                                    request["at"] = json!(at);
                                    result = Some(request);
                                }
                                for (label,start,end) in [("Trim start here",at,end),("Trim end here",clip.start,at)] {
                                    if menu_item(ui,zh,label, "") {
                                        let mut request = clip_request(doc.revision,"trim",track,clip);
                                        request["start"] = json!(start);
                                        request["end"] = json!(end);
                                        result = Some(request);
                                    }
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
                        Hit::Header(track) | Hit::Toggle(track,..) => {
                            if menu_item(ui,zh,"Duplicate track", "") {
                                result = Some(json!({"op":"edit_track","revision":doc.revision,"action":"duplicate","track":track.id}));
                            }
                            if project.tracks.len() > 1 && menu_item(ui,zh,"Delete track", "") {
                                result = Some(json!({"op":"edit_track","revision":doc.revision,"action":"delete","track":track.id}));
                            }
                        }
                        Hit::None => {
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
        t.playhead(status.beat, theme);
        result
    }
}

fn new_clip(t: &Timeline, p: &Project, x: f32, end: f32) -> (f64, f64) {
    let start = t.cell(x.min(end)).min(p.bar_start(p.bars));
    let first = p.bar_position(start).0;
    let offset = start - p.bar_start(first);
    let target = t.beat(x.max(end)) - offset;
    let (bar, beat) = p.bar_position(target);
    let last = (bar + u32::from(beat > 1.))
        .min(p.bar_position(p.beats() - offset).0)
        .max(first + 1);
    (
        start,
        (p.bar_start(last) - p.bar_start(first)).min(p.beats() - start),
    )
}

fn clip_rect(t: &Timeline, lane: usize, start: f64, length: f64) -> Rect {
    Rect::from_min_size(
        pos2(t.x(start) + 1., t.y(lane) + 3.),
        vec2((length as f32 * t.scale - 2.).max(2.), t.row - 6.),
    )
}

fn ghost(t: &Timeline, lane: usize, start: f64, length: f64, theme: &Theme) {
    let p = t.p.with_clip_rect(t.body);
    let r = clip_rect(t, lane, start, length);
    p.rect_filled(r, 2, theme.accent.gamma_multiply(0.25));
    p.rect_stroke(r, 2, (1.5, theme.accent), StrokeKind::Inside);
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
    Toggle(&'a Track, &'static str, bool),
    Space(&'a Track),
    Clip(&'a Track, &'a Clip, Option<Edge>),
}

fn toggles(t: &Timeline, index: usize) -> [Rect; 2] {
    [0., 26.].map(|dx| {
        Rect::from_min_size(
            pos2(t.view.left() + 12. + dx, t.y(index) + t.row * 0.72 - 9.),
            vec2(22., 18.),
        )
    })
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
        let [mute, solo] = toggles(t, index);
        return if mute.contains(pos) {
            Hit::Toggle(track, "mute", track.mute)
        } else if solo.contains(pos) {
            Hit::Toggle(track, "solo", track.solo)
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

fn draw_tracks(t: &Timeline, project: &Project, status: &Status, theme: &Theme, zh: bool) {
    let left = t.view.left();
    let top = t.view.top();
    let header = Rect::from_min_max(t.view.min, t.body.min);
    label(
        &t.p,
        header.shrink2(vec2(12., 0.)),
        format!("{}   {}", tr(zh, "Tracks"), project.tracks.len()),
        12.,
        theme.muted,
    );
    t.ruler(theme, Some(project));
    let sections = t.p.with_clip_rect(Rect::from_min_max(
        pos2(t.body.left(), top),
        pos2(t.view.right(), t.body.top() - 22.),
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
    let headers = rows.with_clip_rect(Rect::from_min_max(
        pos2(left, t.body.top()),
        t.body.left_bottom(),
    ));
    let grid = t.p.with_clip_rect(t.body);
    let audibility = project.audibility();
    for (index, track) in project.tracks.iter().enumerate() {
        let y = t.y(index);
        if y + t.row <= t.body.top() || y >= t.body.bottom() {
            continue;
        }
        let color = track_color(track);
        let selected = status.track.as_ref() == Some(&track.id);
        let header = Rect::from_min_max(pos2(left, y), pos2(t.body.left(), y + t.row));
        if selected {
            headers.rect_filled(header, 0, theme.raised);
            grid.rect_filled(
                Rect::from_min_max(header.right_top(), pos2(t.body.right(), y + t.row)),
                0,
                theme.text.gamma_multiply(0.025),
            );
        }
        headers.rect_filled(
            Rect::from_min_size(pos2(left + 2., y + 3.), vec2(3., t.row - 6.)),
            1,
            color,
        );
        let cy = y + t.row * 0.28;
        label(
            &headers,
            Rect::from_min_size(pos2(left + 12., cy - 9.), vec2(22., 18.)),
            format!("{:02}", index + 1),
            11.,
            theme.muted,
        );
        label(
            &headers,
            Rect::from_min_size(pos2(left + 36., cy - 10.), vec2(header.width() - 39., 20.)),
            &track.name,
            theme.font.min(16.),
            theme.text,
        );
        let [mute, solo] = toggles(t, index);
        for (r, key, enabled) in [(mute, "M", track.mute), (solo, "S", track.solo)] {
            let over = t.hover.is_some_and(|p| r.contains(p));
            headers.rect_filled(
                r,
                theme.radius,
                if enabled {
                    theme.accent
                } else if over {
                    theme.muted
                } else {
                    theme.line
                },
            );
            headers.text(
                r.center(),
                Align2::CENTER_CENTER,
                key,
                FontId::proportional(11.),
                if enabled || over {
                    theme.bg
                } else {
                    theme.text
                },
            );
        }
        label(
            &headers,
            Rect::from_min_size(
                solo.right_top() + vec2(8., 0.),
                vec2(header.width() - 70., 18.),
            ),
            format!("{:.1} dB", track.gain_db),
            11.,
            theme.muted,
        );
        rows.hline(t.view.x_range(), y + t.row, (1., theme.line));
        let audible = audibility[index];
        let ink = if audible {
            color.lerp_to_gamma(theme.text, 0.10)
        } else {
            theme.muted
        };
        for clip in &track.clips {
            let r = clip_rect(t, index, clip.start, clip.length);
            if !r.intersects(t.body) {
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
                    (1.4, ink)
                } else {
                    (1., ink.gamma_multiply(0.52))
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
                        let duration = crate::media::output_seconds(m);
                        format!(
                            "{direction}{} · {} s · {:.1} dB",
                            m.source,
                            (duration * 1000.).round() / 1000.,
                            m.edits.gain_db
                        )
                    },
                ),
                11.5,
                if focused { theme.text } else { ink },
            );
            if let Some(region) = &clip.media
                && r.width() >= 12.
            {
                let inner = Rect::from_min_max(r.min + vec2(3., 19.), r.max - vec2(3., 4.));
                let p = grid.with_clip_rect(inner);
                let start = project.seconds_at(clip.start);
                let end = start + crate::media::output_seconds(region);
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
            let inner = Rect::from_min_max(r.min + vec2(3., 19.), r.max - vec2(3., 4.));
            let preview = grid.with_clip_rect(inner);
            let lo = clip.notes.iter().map(|n| n.midi).min().unwrap();
            let hi = clip.notes.iter().map(|n| n.midi).max().unwrap();
            let step = ((inner.height() - 2.) / (hi - lo).max(1) as f32).min(4.);
            for note in &clip.notes {
                let x = t.x(clip.start + note.start);
                let y =
                    inner.center().y + ((hi as f32 + lo as f32) * 0.5 - note.midi as f32) * step;
                let w = (note.length as f32 * t.scale - 1.).max(2.);
                if x + w >= t.body.left() && x <= t.body.right() {
                    preview.rect_filled(
                        Rect::from_min_size(pos2(x.max(inner.left()), y - 1.), vec2(w, 2.)),
                        1,
                        ink.gamma_multiply(if audible { 0.88 } else { 0.4 }),
                    );
                }
            }
        }
    }
}
