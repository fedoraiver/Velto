use bevy_egui::egui::{self, *};
use serde_json::{Value, json};
use velto_protocol::{Project, Status};

const BG: Color32 = Color32::from_rgb(16, 18, 24);
const PANEL: Color32 = Color32::from_rgb(24, 27, 36);
const LINE: Color32 = Color32::from_rgb(42, 46, 59);
const TEXT: Color32 = Color32::from_rgb(235, 237, 246);
const DIM: Color32 = Color32::from_rgb(151, 158, 179);
const ACCENT: Color32 = Color32::from_rgb(151, 134, 255);

fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect::from_min_size(pos2(x, y), vec2(w, h))
}

fn tint(color: Color32, alpha: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), alpha)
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

// The time ruler and the left column stay pinned while the contents scroll.
struct Timeline {
    p: Painter,
    view: Rect,
    body: Rect,
    origin: Pos2,
    scale: f32,
    hover: Option<Pos2>,
    click: Option<Pos2>,
}

impl Timeline {
    fn x(&self, beat: f64) -> f32 {
        self.origin.x + beat as f32 * self.scale
    }

    fn seek(&self, start: f64, length: f64) -> Option<Value> {
        let pos = self.click.filter(|pos| pos.x >= self.body.left())?;
        let beat = ((pos.x - self.origin.x) / self.scale) as f64;
        Some(json!({"op":"seek", "beat":start + beat.clamp(0.0, length)}))
    }

    fn playhead(&self, beat: f64) {
        let x = self.x(beat);
        if x < self.body.left() - 0.1 || x > self.body.right() + 0.1 {
            return;
        }
        let y = self.view.top();
        let p = &self.p;
        p.line_segment([pos2(x, y), pos2(x, self.body.bottom())], (1.4, TEXT));
        p.add(Shape::convex_polygon(
            vec![
                pos2(x - 5., y),
                pos2(x + 5., y),
                pos2(x + 5., y + 6.),
                pos2(x, y + 11.),
                pos2(x - 5., y + 6.),
            ],
            TEXT,
            Stroke::NONE,
        ));
    }

    fn ruler(&self, beats: u32, bars: u32, piano: bool) {
        let bw = self.scale * beats as f32;
        let first = ((self.body.left() - self.origin.x) / bw).floor() as u32;
        let last = ((self.body.right() - self.origin.x) / bw).ceil() as u32;
        let top = self.view.top();
        let p = self.p.with_clip_rect(Rect::from_min_max(
            pos2(self.body.left(), top),
            self.body.max,
        ));
        let subdivisions = if piano && self.scale >= 36. { 4 } else { 1 };
        let tick = self.scale / subdivisions as f32;
        for bar in first..last.min(bars) {
            let x = self.origin.x + bar as f32 * bw;
            if tick >= 7. {
                for j in 1..beats * subdivisions {
                    let xx = x + tick * j as f32;
                    let strong = j % subdivisions == 0;
                    let color = tint(DIM, if strong { 29 } else { 14 });
                    p.line_segment(
                        [pos2(xx, self.body.top()), pos2(xx, self.body.bottom())],
                        (1., color),
                    );
                    if strong {
                        p.line_segment(
                            [pos2(xx, self.body.top() - 5.), pos2(xx, self.body.top())],
                            (1., DIM),
                        );
                    }
                }
            }
            p.line_segment([pos2(x, top), pos2(x, self.body.bottom())], (1., LINE));
            label(
                &p,
                rect(x + 6., self.body.top() - 22., bw - 7., 21.),
                bar + 1,
                11.,
                DIM,
            );
        }
        p.line_segment([self.body.left_top(), self.body.right_top()], (1., LINE));
    }
}

fn canvas(
    ui: &mut Ui,
    id: Id,
    height: f32,
    header: Vec2,
    minimum: Vec2,
    beats: f64,
    draw: impl FnOnce(Timeline) -> Option<Value>,
) -> Option<Value> {
    let (outer, _) =
        ui.allocate_exact_size(vec2(ui.available_width(), height.max(0.)), Sense::hover());
    if outer.width() <= header.x || height <= header.y {
        return None;
    }
    let mut child = ui.new_child(UiBuilder::new().max_rect(outer).id_salt(id));
    egui::ScrollArea::both()
        .auto_shrink([false, false])
        .content_margin(0)
        .min_scrolled_width(0.)
        .min_scrolled_height(0.)
        .show_viewport(&mut child, |ui, viewport| {
            let size = (viewport.size() - header).max(minimum);
            let (space, response) = ui.allocate_exact_size(header + size, Sense::click());
            let view = viewport.translate(space.min.to_vec2()).intersect(outer);
            let body = Rect::from_min_max(view.min + header, view.max);
            let p = ui.painter_at(view);
            p.rect_filled(view, 0, PANEL);
            p.rect_filled(body, 0, BG);
            let hover = response.hover_pos().filter(|pt| view.contains(*pt));
            let click = response
                .interact_pointer_pos()
                .filter(|pt| response.clicked() && view.contains(*pt));
            draw(Timeline {
                p,
                view,
                body,
                origin: space.min + header,
                scale: size.x / beats as f32,
                hover,
                click,
            })
        })
        .inner
}

pub fn arrangement(
    ui: &mut Ui,
    project: &Project,
    status: &Status,
    revision: u64,
    height: f32,
    zh: bool,
) -> Option<Value> {
    let width = ui.available_width();
    let left = (width * 0.17).clamp(147., 216.).min(width * 0.45);
    let top = if project.sections.is_empty() {
        24.
    } else {
        48.
    };
    let n = project.tracks.len().max(1) as f32;
    let row = ((height - top) / n).clamp(58., 90.);
    let minimum = vec2(project.bars as f32 * 38., row * n);
    canvas(
        ui,
        Id::new("arrangement"),
        height,
        vec2(left, top),
        minimum,
        project.beats(),
        |t| {
            let mut result = t.seek(0., project.beats());
            let x = t.view.left();
            let y = t.view.top();
            let p = &t.p;
            label(
                p,
                rect(x + 14., y, left - 14., top),
                format!(
                    "{}    {:02}",
                    if zh { "轨道" } else { "TRACKS" },
                    project.tracks.len()
                ),
                12.,
                DIM,
            );
            t.ruler(project.meter.0, project.bars, false);
            let sections = p.with_clip_rect(rect(t.body.left(), y, t.body.width(), 24.));
            for (i, (bar, name)) in project.sections.iter().enumerate() {
                let start = t.x(((bar - 1) * project.meter.0) as f64);
                let end = project
                    .sections
                    .get(i + 1)
                    .map_or(t.body.right(), |(bar, _)| {
                        t.x(((bar - 1) * project.meter.0) as f64)
                    });
                if start >= t.body.right() || end <= t.body.left() {
                    continue;
                }
                let a = if i % 2 == 0 { ACCENT } else { DIM };
                sections.rect_filled(
                    rect(start + 1., y + 2., end - start - 2., 21.),
                    2,
                    tint(a, 30),
                );
                label(
                    &sections,
                    rect(start + 8., y + 2., end - start - 10., 21.),
                    name,
                    11.5,
                    a,
                );
            }
            let rows = p.with_clip_rect(Rect::from_min_max(pos2(x, t.body.top()), t.view.max));
            let grid = p.with_clip_rect(t.body);
            for (index, track) in project.tracks.iter().enumerate() {
                let y = t.origin.y + row * index as f32;
                if y + row <= t.body.top() || y >= t.body.bottom() {
                    continue;
                }
                let area = rect(x, y, t.view.width(), row);
                let [r, g, b] = track.color;
                let color = Color32::from_rgb(r, g, b);
                let selected = status.track.as_deref() == Some(&track.id);
                let hit = t
                    .click
                    .filter(|pt| pt.y >= t.body.top() && area.contains(*pt));
                if hit.is_some() {
                    result = Some(json!({"op":"select","track":track.id}));
                }
                if selected {
                    rows.rect_filled(area, 0, tint(color, 11));
                    rows.rect_filled(rect(x, y, left, row), 0, tint(color, 17));
                }
                rows.rect_filled(rect(x + 4., y + 6., 3., row - 12.), 2, color);
                let cy = y + row * 0.31;
                label(
                    &rows,
                    rect(x + 15., cy - 10., 23., 20.),
                    format!("{:02}", index + 1),
                    11.,
                    DIM,
                );
                label(
                    &rows,
                    rect(x + 38., cy - 11., left - 44., 22.),
                    &track.name,
                    14.,
                    TEXT,
                );
                let cy = y + row * 0.70;
                for (j, key, field, active, accent) in [
                    (0, "M", "mute", track.mute, Color32::from_rgb(255, 157, 121)),
                    (1, "S", "solo", track.solo, Color32::from_rgb(255, 209, 108)),
                ] {
                    let button = rect(x + 15. + j as f32 * 28., cy - 9., 23., 18.);
                    let hovered = t
                        .hover
                        .is_some_and(|pt| pt.y >= t.body.top() && button.contains(pt));
                    rows.rect_filled(
                        button,
                        4,
                        if active {
                            accent
                        } else if hovered {
                            tint(DIM, 90)
                        } else {
                            LINE
                        },
                    );
                    rows.text(
                        button.center(),
                        Align2::CENTER_CENTER,
                        key,
                        FontId::proportional(11.),
                        if active { BG } else { TEXT },
                    );
                    if hit.is_some_and(|pt| button.contains(pt)) {
                        result = Some(
                            json!({"op":"set_track","track":track.id,"revision":revision,(field):!active}),
                        );
                    }
                }
                label(
                    &rows,
                    rect(x + 77., cy - 10., left - 80., 20.),
                    format!("{:.1} dB", track.gain_db),
                    11.,
                    DIM,
                );
                rows.line_segment([area.left_bottom(), area.right_bottom()], (1., LINE));

                let audible = project.audible(track);
                for clip in &track.clips {
                    let start = t.x(clip.start);
                    let w = (clip.length as f32 * t.scale - 3.).max(2.);
                    let r = rect(start + 1.5, y + 5., w, row - 10.);
                    if !r.intersects(t.body) {
                        continue;
                    }
                    let focused = selected && status.clip.as_deref() == Some(&clip.id);
                    let hovered = t
                        .hover
                        .is_some_and(|pt| t.body.contains(pt) && r.contains(pt));
                    if hit.is_some_and(|pt| t.body.contains(pt) && r.contains(pt)) {
                        result = Some(json!({"op":"select","track":track.id,"clip":clip.id}));
                    }
                    let ink = if audible { color } else { DIM };
                    grid.rect_filled(r, 5, BG);
                    grid.rect_filled(
                        r,
                        5,
                        tint(
                            ink,
                            if focused {
                                98
                            } else if hovered {
                                79
                            } else if audible {
                                59
                            } else {
                                24
                            },
                        ),
                    );
                    grid.rect_stroke(
                        r,
                        5,
                        if focused {
                            (1.5, TEXT)
                        } else {
                            (1., tint(ink, 170))
                        },
                        StrokeKind::Inside,
                    );
                    label(
                        &grid,
                        rect(r.left() + 7., r.top() + 1., w - 11., 18.),
                        &clip.id,
                        11.5,
                        if focused { TEXT } else { ink },
                    );
                    if w <= 6. {
                        continue;
                    }
                    let preview = rect(r.left() + 3., r.top() + 21., w - 6., r.height() - 27.);
                    let notes = grid.with_clip_rect(preview);
                    let lo = clip.notes.iter().map(|note| note.midi).min().unwrap_or(0);
                    let hi = clip.notes.iter().map(|note| note.midi).max().unwrap_or(0);
                    let step = ((preview.height() - 2.) / (hi - lo).max(1) as f32).min(4.);
                    for note in &clip.notes {
                        let x = start + note.start as f32 * t.scale;
                        let y = preview.center().y
                            + ((hi as f32 + lo as f32) * 0.5 - note.midi as f32) * step;
                        let width = (note.length as f32 * t.scale - 1.).max(2.5);
                        if x + width > t.body.left() && x < t.body.right() {
                            notes.rect_filled(
                                rect(x.max(preview.left()), y - 1., width, 2.),
                                1,
                                tint(ink, if audible { 246 } else { 115 }),
                            );
                        }
                    }
                }
            }
            p.line_segment([pos2(t.body.left(), y), t.body.left_bottom()], (1., LINE));
            t.playhead(status.beat);
            result
        },
    )
}

pub fn piano(
    ui: &mut Ui,
    project: &Project,
    status: &Status,
    height: f32,
    zh: bool,
) -> Option<Value> {
    let selected = project
        .tracks
        .iter()
        .find(|track| Some(track.id.as_str()) == status.track.as_deref())
        .and_then(|track| {
            track
                .clips
                .iter()
                .find(|c| Some(c.id.as_str()) == status.clip.as_deref())
                .map(|clip| (track, clip))
        });
    let Some((track, clip)) = selected else {
        let (r, _) =
            ui.allocate_exact_size(vec2(ui.available_width(), height.max(0.)), Sense::hover());
        let p = ui.painter_at(r);
        p.rect_filled(r, 0, BG);
        p.text(
            r.center(),
            Align2::CENTER_CENTER,
            if zh {
                "选择一个片段查看音符"
            } else {
                "Select a clip to see its notes"
            },
            FontId::proportional(13.),
            DIM,
        );
        return None;
    };
    let [r, g, b] = track.color;
    let color = Color32::from_rgb(r, g, b);
    let lo = clip.notes.iter().map(|n| n.midi).min().unwrap_or(60) as i32;
    let hi = clip.notes.iter().map(|n| n.midi).max().unwrap_or(60) as i32;
    let count = (hi - lo + 5).clamp(13, 128);
    let high = ((hi + lo + count) / 2).clamp(count - 1, 127);
    let bars = (clip.length / project.meter.0 as f64).round() as u32;
    let min_size = vec2(bars as f32 * 76., count as f32 * 9.);
    let id = Id::new(("piano", &track.id, &clip.id));
    canvas(ui, id, height, vec2(62., 23.), min_size, clip.length, |t| {
        let row = ((t.body.height() / count as f32).max(9.)).max(1.);
        let p = t.p.with_clip_rect(Rect::from_min_max(
            pos2(t.view.left(), t.body.top()),
            t.body.max,
        ));
        let grid = p.with_clip_rect(t.body);
        for i in 0..count {
            let key = high - i;
            let y = t.origin.y + i as f32 * row;
            if y + row < t.body.top() || y > t.body.bottom() {
                continue;
            }
            let black = matches!(key % 12, 1 | 3 | 6 | 8 | 10);
            let c = key % 12 == 0;
            let x = t.view.left();
            p.rect_filled(rect(x, y, 61., row - 1.), 0, if black { BG } else { LINE });
            if !black {
                grid.rect_filled(
                    rect(t.body.left(), y, t.body.width(), row),
                    0,
                    tint(DIM, if c { 22 } else { 10 }),
                );
            }
            if c || (row >= 13. && !black) {
                let pitch =
                    ["C", "", "D", "", "E", "F", "", "G", "", "A", "", "B"][(key % 12) as usize];
                p.text(
                    pos2(x + 51., y + row / 2.),
                    Align2::RIGHT_CENTER,
                    format!("{pitch}{}", key / 12 - 1),
                    FontId::proportional((row - 1.).min(11.)),
                    if c { TEXT } else { DIM },
                );
            }
            grid.line_segment(
                [pos2(t.body.left(), y + row), pos2(t.body.right(), y + row)],
                (1., tint(DIM, if c { 50 } else { 15 })),
            );
        }
        t.ruler(project.meter.0, bars, true);
        for note in &clip.notes {
            let x = t.x(note.start);
            let w = (note.length as f32 * t.scale - 1.).max(2.);
            if x + w <= t.body.left() || x >= t.body.right() {
                continue;
            }
            let y = t.origin.y + (high - note.midi as i32) as f32 * row;
            if y + row <= t.body.top() || y >= t.body.bottom() {
                continue;
            }
            grid.rect_filled(
                rect(x, y + 1., w, row - 2.),
                2,
                tint(color, 128 + note.velocity),
            );
            grid.rect_filled(rect(x, y + 1., 2., row - 2.), 1, TEXT);
        }
        t.playhead(status.beat - clip.start);
        t.seek(clip.start, clip.length)
    })
}
