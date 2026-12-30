//! A paged step editor over the same expanded clip notes as the piano roll.
use crate::{
    theme::{GridDetail, State, TextRole, Theme, pointer_state},
    tr,
    widgets::dropdown,
    zoom,
};
use egui::*;
use serde_json::{Value, json};
use velto_protocol::{Clip, Document, Project, Status, time_map::Grouping};

const ROWS: usize = 12;
const HEADER: Vec2 = vec2(52., 22.);
const DIVISIONS: [usize; 7] = [1, 2, 3, 4, 6, 8, 12];

#[cfg(test)]
mod zoom_tests;

// Column zero is on the left. Row zero in the viewport is the highest pitch.
#[derive(Clone, Copy)]
struct View {
    x: zoom::Axis,
    y: zoom::Axis,
}

impl View {
    fn axis(old: Option<zoom::Axis>, total: f32, default_visible: f32) -> zoom::Axis {
        let default_visible = default_visible.min(16. * total);
        let mut axis = zoom::Axis {
            total,
            visible: default_visible,
            offset: 0.,
            min_visible: default_visible.min(1.) * 0.5,
            default_visible,
        };
        // Let untouched axes follow the pad metrics. Preserve a navigated
        // range across resizes, including margins beyond the real page.
        if let Some(old) = old
            && (old.visible != old.default_visible || old.offset != 0.)
        {
            let scale = total / old.total;
            axis.visible = (old.visible * scale).max(axis.min_visible);
            axis.offset = old.offset * scale;
        }
        axis
    }

    fn open(ui: &mut Ui, body: Rect, columns: usize, theme: &Theme) -> (Self, bool) {
        let id = Id::new("steps-zoom");
        let old = ui.data(|d| d.get_temp::<Self>(id));
        let columns = columns as f32;
        let height = theme
            .canvas
            .step_height
            .unwrap_or_else(|| (theme.font + 7.).clamp(16., 30.));
        let mut view = Self {
            x: Self::axis(
                old.map(|v| v.x),
                columns,
                columns.clamp(body.width() / 88., body.width() / 18.),
            ),
            y: Self::axis(old.map(|v| v.y), ROWS as f32, body.height() / height),
        };
        let navigating = zoom::navigate(
            ui,
            id,
            "steps",
            body,
            &mut view.x,
            &mut view.y,
            zoom::Kind::Axes,
            None,
            theme,
        );
        ui.data_mut(|d| d.insert_temp(id, view));
        (view, navigating)
    }
}

#[derive(Clone, Copy)]
struct Page {
    bar: usize,
    division: usize,
    base: u8,
    velocity: u8,
}

impl Page {
    fn new(clip: &Clip) -> Self {
        let pitch = clip.notes.first().map_or(60, |n| n.midi);
        Self {
            bar: 1,
            division: 4,
            base: (pitch / 12 * 12).min(116),
            velocity: 96,
        }
    }

    fn controls(&mut self, ui: &mut Ui, first: usize, last: usize, zh: bool, theme: &Theme) {
        ui.horizontal_wrapped(|ui| {
            ui.label(tr(zh, "Bar"));
            if ui.add_enabled(self.bar > first, Button::new("<")).clicked() {
                self.bar -= 1;
            }
            ui.add(DragValue::new(&mut self.bar).range(first..=last).speed(0.1));
            ui.colored_label(theme.muted, format!("/ {last}"));
            if ui.add_enabled(self.bar < last, Button::new(">")).clicked() {
                self.bar += 1;
            }
            ui.separator();
            ui.label(tr(zh, "Steps per beat"));
            dropdown(
                ui,
                ComboBox::from_id_salt("divisions")
                    .selected_text(self.division.to_string())
                    .width(48.),
                |ui| {
                    for value in DIVISIONS {
                        ui.selectable_value(&mut self.division, value, value.to_string());
                    }
                },
            );
            ui.separator();
            ui.label(tr(zh, "Lowest key"));
            ui.add(DragValue::new(&mut self.base).range(0..=116).speed(0.2))
                .on_hover_text(tr(zh, "MIDI pitch of the bottom row"));
            ui.colored_label(theme.muted, pitch_name(self.base));
            ui.separator();
            ui.label(tr(zh, "Velocity"));
            ui.add(DragValue::new(&mut self.velocity).range(1..=127));
        });
    }

    fn grid(self, clip: &Clip, project: &Project) -> Grid {
        let start = project.bar_start(self.bar as u32);
        let end = project.bar_start(self.bar as u32 + 1);
        let division = self.division as f64;
        // A partial first cell starts at the clip edge. Later cells stay on
        // project subdivisions even when the placement is between beats.
        let first_step = ((clip.start - start).max(0.) * division).floor() as usize;
        let offset = start - clip.start + first_step as f64 / division;
        let remaining = clip.length.min(end - clip.start) - offset;
        let columns = (remaining * division - 1e-9).ceil().max(1.) as usize;
        let mut cells = vec![Cell::default(); columns * ROWS];
        // A fractional onset remains untouched when toggling a nearby grid point.
        for note in &clip.notes {
            let Some(row) = (note.midi as usize)
                .checked_sub(self.base as usize)
                .filter(|&r| r < ROWS)
            else {
                continue;
            };
            let x = if offset < 0. && note.start == 0. {
                0.
            } else {
                (note.start - offset) * division
            };
            let on_grid = (x.round() - x).abs() <= 1e-7;
            let column = if on_grid { x.round() } else { x.floor() };
            if column < 0. || column >= columns as f64 {
                continue;
            }
            let cell = &mut cells[row * columns + column as usize];
            if on_grid {
                cell.note_ids.push(note.id.clone());
                cell.velocity = cell.velocity.max(note.velocity);
            } else {
                cell.between = true;
            }
        }
        Grid {
            page: self,
            first_step,
            grouping: project.grouping_at(start).clone(),
            length: clip.length,
            offset,
            columns,
            cells,
        }
    }
}

fn pitch_name(midi: u8) -> String {
    let pitch = [
        "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
    ][midi as usize % 12];
    format!("{}{}", pitch, midi as i16 / 12 - 1)
}

#[derive(Default, Clone)]
struct Cell {
    note_ids: Vec<String>,
    velocity: u8,
    between: bool,
}

#[derive(Clone, Copy)]
struct PadChange {
    row: usize,
    anchor: usize,
    end: usize,
    velocity: u8,
    accent: bool,
}

impl PadChange {
    fn apply(self, row: usize, col: usize, velocity: u8) -> u8 {
        if row == self.row
            && (self.anchor.min(self.end)..=self.anchor.max(self.end)).contains(&col)
            && (self.accent || velocity == 0 || self.velocity == 0)
        {
            self.velocity
        } else {
            velocity
        }
    }
}

struct Grid {
    page: Page,
    first_step: usize,
    grouping: Grouping,
    length: f64,
    columns: usize,
    offset: f64,
    cells: Vec<Cell>,
}

impl Grid {
    // A horizontal stroke always follows the initial pad. Existing notes in
    // a fill and off-grid notes in a clear must keep their IDs and velocities.
    fn stroke(&self, row: usize, anchor: usize, end: usize) -> Option<Value> {
        let empty = |col: usize| self.cells[row * self.columns + col].note_ids.is_empty();
        let fill = empty(anchor);
        let cols = anchor.min(end)..=anchor.max(end);
        if !fill {
            let ids: Vec<_> = cols
                .flat_map(|col| &self.cells[row * self.columns + col].note_ids)
                .collect();
            return Some(json!({"op":"edit_note", "action":"delete", "note_ids":ids}));
        }
        let mut edits: Vec<_> = cols
            .filter(|&col| empty(col))
            .map(|col| self.edit(row, col, false))
            .collect();
        if edits.len() <= 1 {
            return edits.pop();
        }
        Some(json!({"op":"transaction", "edits":edits}))
    }

    fn edit(&self, row: usize, col: usize, accent: bool) -> Value {
        let cell = &self.cells[row * self.columns + col];
        let mut cmd = json!({"op":"edit_note"});
        if cell.note_ids.is_empty() {
            cmd["action"] = json!("add");
            cmd["midi"] = json!(self.page.base as usize + row);
            let division = self.page.division as f64;
            let start = (self.offset + col as f64 / division).max(0.);
            let end = (self.offset + (col + 1) as f64 / division).min(self.length);
            cmd["start"] = json!(start);
            cmd["length"] = json!((0.5 / division).min(end - start));
            cmd["velocity"] = json!(if accent { 127 } else { self.page.velocity });
        } else if accent {
            cmd["action"] = json!("update");
            cmd["note_id"] = json!(cell.note_ids[0]);
            cmd["velocity"] = json!(if cell.velocity == 127 {
                self.page.velocity
            } else {
                127
            });
        } else {
            cmd["action"] = json!("delete");
            cmd["note_ids"] = json!(&cell.note_ids);
        }
        cmd
    }

    #[cfg(test)]
    fn draw(&self, ui: &mut Ui, beat: f64, revision: u64, zh: bool, t: &Theme) -> Option<Value> {
        self.draw_pending(ui, beat, revision, zh, t, None).0
    }

    fn draw_pending(
        &self,
        ui: &mut Ui,
        beat: f64,
        revision: u64,
        zh: bool,
        t: &Theme,
        mut change: Option<PadChange>,
    ) -> (Option<Value>, Option<PadChange>) {
        let mut request = None;
        let (outer, _) = ui.allocate_exact_size(ui.available_size(), Sense::hover());
        let view = outer.intersect(ui.clip_rect());
        let body = Rect::from_min_max(view.min + HEADER, view.max - Vec2::splat(zoom::BAR));
        if !body.is_positive() {
            return (None, change);
        }
        let (axes, navigating) = View::open(ui, body, self.columns, t);
        let w = body.width() / axes.x.visible;
        let h = body.height() / axes.y.visible;
        let origin = body.min - vec2(axes.x.offset * w, axes.y.offset * h);
        let content = Rect::from_min_size(origin, vec2(self.columns as f32 * w, ROWS as f32 * h))
            .intersect(body);
        let columns = axes.x.offset.floor().max(0.) as usize
            ..((axes.x.offset + axes.x.visible).ceil() as usize).min(self.columns);
        let play = ((beat - self.offset) * self.page.division as f64).floor() as i32;
        if change.is_some() {
            ui.disable();
        }
        let p = ui.painter_at(body);
        let labels = ui.painter_at(Rect::from_min_max(view.min, body.left_bottom()));
        let ruler = ui.painter_at(Rect::from_min_max(
            pos2(body.left(), view.top()),
            body.right_top(),
        ));
        let inset = Vec2::splat(t.canvas.step_gap * 0.5).min(vec2(w, h) * 0.25);
        let pad = |row, col| {
            let y = origin.y + (ROWS - 1 - row) as f32 * h;
            let x = origin.x + w * col as f32;
            Rect::from_min_size(pos2(x, y), vec2(w, h)).shrink2(inset)
        };
        let mut stroke = None;
        let mut visible = Vec::new();
        let cancel = navigating || !ui.is_enabled() || ui.input(crate::widgets::pointer_cancelled);
        let owner = ui.id().with("step-stroke");
        let press = ui.input(|i| {
            i.pointer
                .press_origin()
                .or(i.pointer.interact_pos())
                .filter(|_| i.pointer.any_pressed())
        });
        let mut active = ui.data(|d| d.get_temp::<Id>(owner));
        if press.is_some() || cancel {
            active = None;
        }
        let row_stride = (t.font / h).ceil() as usize;
        for row in 0..ROWS {
            let y = origin.y + (ROWS - 1 - row) as f32 * h;
            if y + h <= body.top() || y >= body.bottom() {
                continue;
            }
            if row.is_multiple_of(row_stride) {
                labels.text(
                    pos2(body.left() - 8., y + h * 0.5),
                    Align2::RIGHT_CENTER,
                    pitch_name(self.page.base + row as u8),
                    t.font_id(TextRole::Unit),
                    t.muted,
                );
            }
            for col in columns.clone() {
                let cell = &self.cells[row * self.columns + col];
                let b = pad(row, col);
                let hit = b.intersect(content);
                if !hit.is_positive() {
                    continue;
                }
                let response = ui.interact(
                    hit,
                    ui.id().with((revision, self.page.bar, row, col)),
                    Sense::click_and_drag(),
                );
                if !cancel
                    && press.is_some_and(|p| hit.contains(p))
                    && (response.is_pointer_button_down_on()
                        || response.clicked()
                        || response.secondary_clicked())
                {
                    active = Some(response.id);
                }
                if active == Some(response.id)
                    && (response.dragged_by(PointerButton::Primary)
                        || response.drag_stopped_by(PointerButton::Primary))
                    && response.enabled()
                    && !cancel
                    && let Some(pos) = response.interact_pointer_pos()
                {
                    let end =
                        (((pos.x - origin.x) / w) as usize).clamp(columns.start, columns.end - 1);
                    stroke = Some((row, col, end));
                    if response.drag_stopped_by(PointerButton::Primary) {
                        request = self.stroke(row, col, end);
                        change = Some(PadChange {
                            row,
                            anchor: col,
                            end,
                            velocity: if cell.note_ids.is_empty() {
                                self.page.velocity
                            } else {
                                0
                            },
                            accent: false,
                        });
                        stroke = None;
                    }
                }
                let keyboard = response.clicked() && !response.clicked_by(PointerButton::Primary);
                if !cancel
                    && (active == Some(response.id) || keyboard)
                    && (response.clicked() || response.secondary_clicked())
                {
                    let edit = self.edit(row, col, response.secondary_clicked());
                    change = Some(PadChange {
                        row,
                        anchor: col,
                        end: col,
                        velocity: edit["velocity"].as_u64().unwrap_or(0) as u8,
                        accent: response.secondary_clicked(),
                    });
                    request = Some(edit);
                }
                visible.push((row, col, b, response));
            }
        }
        // Resolve releases before painting. A right-to-left drag changes
        // cells that precede its anchor in display order.
        for (row, col, b, response) in visible {
            let cell = &self.cells[row * self.columns + col];
            let velocity = change.map_or(cell.velocity, |v| v.apply(row, col, cell.velocity));
            let background = if matches!(t.canvas.grid, GridDetail::Off | GridDetail::Bars)
                || ((self.first_step + col) / self.page.division).is_multiple_of(2)
            {
                t.raised
            } else {
                t.canvas
                    .grid_color
                    .map_or(t.line, |ink| t.raised.lerp_to_gamma(ink, 0.2))
            };
            let highlight = pointer_state(&response)
                .filter(|_| !navigating)
                .map(|state| t.color(state));
            let occupied = velocity != 0;
            let fill = if occupied {
                t.bg.lerp_to_gamma(t.accent, 0.35 + 0.65 * f32::from(velocity) / 127.)
            } else {
                highlight.unwrap_or(background)
            };
            p.rect_filled(b, t.radius, fill);
            // The face of an occupied pad encodes velocity. Keep it visible
            // beneath the pointer and reserve the outer edge for focus.
            if occupied
                && b.width().min(b.height()) > 3.
                && let Some(color) = highlight
            {
                p.rect_stroke(b.shrink(1.5), t.radius, (1.5, color), StrokeKind::Inside);
            }
            if response.enabled() && response.has_focus() {
                p.rect_stroke(
                    b,
                    t.radius,
                    (1.5, t.color(State::Focus)),
                    StrokeKind::Inside,
                );
            } else if highlight.is_some() {
                p.rect_stroke(b, t.radius, (1.5, t.feedback()), StrokeKind::Inside);
            } else if play == col as i32 {
                p.rect_stroke(b, t.radius, (1., t.text), StrokeKind::Inside);
            }
            if cell.between {
                let scale = (b.width().min(b.height()) / 8.).min(1.);
                p.circle_filled(
                    b.right_bottom() - Vec2::splat(4. * scale),
                    1.8 * scale,
                    t.interaction_text(fill, t.text),
                );
            }
            if !navigating && response.hovered() {
                crate::cursor::mark(ui, response.rect, crate::cursor::Kind::step(!occupied));
                let msg = if cell.between {
                    "An off-grid note is preserved in this step."
                } else {
                    "Drag to fill or clear a row. Right-click for accent."
                };
                response
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .on_hover_text(tr(zh, msg));
            }
        }
        if let Some(id) = active
            && ui.input(|i| i.pointer.primary_down() || i.pointer.secondary_down())
        {
            ui.data_mut(|d| d.insert_temp(owner, id));
        } else {
            ui.data_mut(|d| d.remove::<Id>(owner));
        }
        if let Some((row, anchor, end)) = stroke {
            let fill = self.cells[row * self.columns + anchor].note_ids.is_empty();
            if ui.input(|i| i.pointer.primary_down()) {
                crate::cursor::mark(ui, body, crate::cursor::Kind::step(fill));
            }
            let mut changed = 0;
            for col in anchor.min(end)..=anchor.max(end) {
                let cell = &self.cells[row * self.columns + col];
                if cell.note_ids.is_empty() == fill {
                    changed += 1;
                    let b = pad(row, col);
                    if !fill {
                        p.rect_filled(b, t.radius, t.bg.gamma_multiply(0.8));
                    }
                    t.outline(&p, b, t.radius);
                }
            }
            if t.canvas.guides {
                let label = if fill { "Fill" } else { "Clear" };
                t.readout(
                    &p,
                    pad(row, end).center(),
                    format!("{}  {changed}", tr(zh, label)),
                );
            }
        }
        let beat_stride = (t.font * 1.5 / (w * self.page.division as f32)).ceil() as u32;
        for col in columns {
            let x = origin.x + w * col as f32;
            let step = self.first_step + col;
            if step.is_multiple_of(self.page.division) {
                let offset = (step / self.page.division) as u32;
                let grouped = Grouping::starts(&self.grouping.groups, offset);
                let accented = Grouping::starts(self.grouping.accent_lengths(), offset);
                if grouped && !matches!(t.canvas.grid, GridDetail::Off | GridDetail::Bars) {
                    p.vline(x, content.y_range(), (1.5, t.muted));
                }
                if offset.is_multiple_of(beat_stride) {
                    ruler.text(
                        pos2(x + 4., body.top() - HEADER.y * 0.5),
                        Align2::LEFT_CENTER,
                        offset + 1,
                        FontId::monospace(t.font - 1.),
                        if accented { t.accent } else { t.muted },
                    );
                }
            }
            if play == col as i32 {
                let edge = (w * 0.25).min(1.);
                ruler.hline(x + edge..=x + w - edge, body.top() - 2., (2., t.accent));
            }
        }
        (request, change)
    }
}

pub fn draw(ui: &mut Ui, doc: &Document, s: &Status, zh: bool, t: &Theme) -> Option<Value> {
    let project = doc.project.as_ref()?;
    let selected = project
        .tracks
        .iter()
        .find(|track| Some(&track.id) == s.track.as_ref())
        .and_then(|track| {
            track
                .clips
                .iter()
                .find(|clip| clip.media.is_none() && Some(&clip.id) == s.clip.as_ref())
                .map(|c| (track, c))
        });
    let Some((track, clip)) = selected else {
        ui.centered_and_justified(|ui| {
            ui.colored_label(t.muted, tr(zh, "Select a clip to edit its steps"))
        });
        return None;
    };
    let id = Id::new(("step_page", &doc.file, &track.id, &clip.id));
    let mut page = ui
        .data(|d| d.get_temp::<Page>(id))
        .unwrap_or_else(|| Page::new(clip));
    let first = project.bar_position(clip.start).0 as usize;
    let (bar, pos) = project.bar_position(clip.start + clip.length);
    let last = (bar as usize - usize::from(pos == 1.)).max(first);
    page.bar = page.bar.clamp(first, last);
    page.controls(ui, first, last, zh, t);
    ui.data_mut(|d| d.insert_temp(id, page));
    let key = Id::new((
        "step-change",
        &doc.file,
        &project.id,
        &clip.uid,
        doc.revision,
        page.bar,
        page.base,
        page.division,
    ));
    let waiting = crate::preview::get::<PadChange>(ui.ctx(), key);
    let piano = crate::arrangement::Canvas::pending_notes(ui.ctx(), doc, clip);
    if doc.error.is_some() || piano.is_some() {
        ui.disable();
    }
    let grid = page.grid(piano.as_deref().unwrap_or(clip), project);
    let (request, change) = ui
        .push_id((id, page.base, page.division), |ui| {
            grid.draw_pending(ui, s.beat - clip.start, doc.revision, zh, t, waiting)
        })
        .inner;
    let mut request = request?;
    request["revision"] = json!(doc.revision);
    let target = |edit: &mut Value| {
        edit["track"] = json!(track.id);
        edit["clip"] = json!(clip.id);
    };
    if let Some(edits) = request.get_mut("edits").and_then(Value::as_array_mut) {
        edits.iter_mut().for_each(target);
    } else {
        target(&mut request);
    }
    if let Some(change) = change {
        crate::preview::stage(
            ui.ctx(),
            key,
            &request,
            crate::preview::Until::Document(doc.revision),
            change,
        );
    }
    Some(request)
}

#[cfg(test)]
mod tests {
    use super::*;
    use velto_protocol::Note;

    fn clip() -> Clip {
        Clip {
            media: None,
            uid: "test-clip".into(),
            id: "beat".into(),
            pattern: "eights".into(),
            line: 5,
            pattern_line: 9,
            start: 0.,
            length: 6.,
            notes: vec![
                Note {
                    id: "note-0".into(),
                    source_id: "source-1".into(),
                    midi: 60,
                    velocity: 80,
                    start: 0.,
                    length: 0.1,
                },
                Note {
                    id: "note-1".into(),
                    source_id: "source-2".into(),
                    midi: 60,
                    velocity: 120,
                    start: 3.01,
                    length: 0.3,
                },
                Note {
                    id: "note-2".into(),
                    source_id: "source-3".into(),
                    midi: 65,
                    velocity: 92,
                    start: 3. + 1. / 3.,
                    length: 0.2,
                },
            ],
        }
    }
    fn project(beats: u32) -> Project {
        let mut project = crate::arrangement::tests::document().0.project.unwrap();
        project.meter.0 = beats;
        project
    }

    #[test]
    fn grouped_meter_step_pages_use_project_bars_and_clip_relative_edits() {
        let mut project = project(4);
        project
            .push_grouped_meter(
                "odd".into(),
                2,
                (7, 8),
                Grouping {
                    groups: vec![2, 2, 3],
                    accents: vec![],
                },
            )
            .unwrap();
        let mut clip = clip();
        clip.start = 3.875;
        clip.length = 7.25;
        let mut page = Page::new(&clip);
        let first = page.grid(&clip, &project);
        assert_eq!(first.columns, 1);
        assert_eq!(first.edit(0, 0, false)["action"], "delete");
        assert_eq!(first.edit(1, 0, false)["start"], 0.);
        assert_eq!(first.edit(1, 0, false)["length"], 0.125);
        page.bar += 1;
        let bridge = page.grid(&clip, &project);
        assert_eq!(bridge.columns, 28);
        assert_eq!(bridge.edit(1, 0, false)["start"], 0.125);
        assert_eq!(bridge.grouping.accent_lengths(), [2, 2, 3]);
        page.bar += 1;
        let end = page.grid(&clip, &project);
        assert_eq!(end.columns, 1);
        assert_eq!(end.edit(1, 0, false)["start"], 7.125);
        assert_eq!(end.edit(1, 0, false)["length"], 0.125);
    }
    #[test]
    fn toggles_are_relative_to_clip_and_respect_odd_meters_and_triplets() {
        let clip = clip();
        let page = Page {
            bar: 2,
            division: 3,
            ..Page::new(&clip)
        };
        let grid = page.grid(&clip, &project(3));
        assert_eq!(grid.columns, 9);
        assert!(grid.cells[0].between);
        let add = grid.edit(0, 0, false);
        assert_eq!(add["start"], 3.);
        assert_eq!(add["midi"], 60);
        assert_eq!(add["action"], "add");
        let remove = grid.edit(5, 1, false);
        assert_eq!(remove["action"], "delete");
        assert_eq!(remove["note_ids"], json!(["note-2"]));
        assert_eq!(grid.edit(5, 1, true)["velocity"], 127);
    }
    #[test]
    fn shorter_final_pattern_page_limits_the_last_cell() {
        let mut clip = clip();
        clip.length = 5.0625;
        let page = Page {
            bar: 2,
            ..Page::new(&clip)
        };
        let grid = page.grid(&clip, &project(4));
        assert_eq!(grid.columns, 5);
        let cmd = grid.edit(2, 4, false);
        assert_eq!(cmd["start"], 5.);
        assert_eq!(cmd["length"], 0.0625);
    }

    #[test]
    fn last_step_stays_inside_clip_and_midi_range() {
        let clip = clip();
        let page = Page {
            bar: 2,
            base: 116,
            ..Page::new(&clip)
        };
        let grid = page.grid(&clip, &project(3));
        let add = grid.edit(11, grid.columns - 1, true);
        assert_eq!(add["midi"], 127);
        assert_eq!(add["start"], 5.75);
        assert_eq!(add["length"], 0.125);
    }

    #[test]
    fn clicking_a_pad_edits_the_corresponding_pitch_and_beat() {
        let clip = clip();
        let page = Page::new(&clip);
        let grid = page.grid(&clip, &project(3));
        let theme = Theme::default();
        let ctx = Context::default();
        let mut command = None;
        let mut origin = Pos2::ZERO;
        for pressed in [None, None, Some(true), Some(false)] {
            let pos = origin + vec2(52. + 52. * 4.5, 22. + (theme.font + 7.) * 0.5);
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(686., 384.))),
                events: pressed
                    .map(|pressed| {
                        vec![
                            Event::PointerMoved(pos),
                            Event::PointerButton {
                                pos,
                                button: PointerButton::Primary,
                                pressed,
                                modifiers: Modifiers::NONE,
                            },
                        ]
                    })
                    .unwrap_or_default(),
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| {
                origin = ui.available_rect_before_wrap().min;
                command = grid.draw(ui, 0., 3, false, &theme);
            });
            output.textures_delta.clear();
        }
        let cmd = command.unwrap();
        assert_eq!(cmd["action"], "add");
        assert_eq!(cmd["midi"], 71);
        assert_eq!(cmd["start"], 1.);
    }

    #[test]
    fn pad_feedback_preserves_velocity_off_grid_markers_and_release_edits() {
        let mut clip = clip();
        clip.notes.truncate(2);
        clip.notes[0].velocity = 127;
        let grid = Page::new(&clip).grid(&clip, &project(4));
        let mut t = Theme::default();
        t.semantic.hover = Some(Color32::WHITE);
        let ctx = Context::default();
        let frame = |events| {
            let mut command = None;
            let mut out = ctx.run_ui(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(800., 380.))),
                    events,
                    ..Default::default()
                },
                |ui| command = grid.draw(ui, -1., 3, false, &t),
            );
            out.textures_delta.clear();
            (out, command)
        };
        let (idle, _) = frame(vec![]);
        let occupied = idle
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                Shape::Rect(r)
                    if r.fill == t.accent && r.rect.width().min(r.rect.height()) > zoom::BAR =>
                {
                    Some(r.rect)
                }
                _ => None,
            })
            .unwrap();
        let dot = idle
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                Shape::Circle(c) if c.radius == 1.8 => Some(c.center),
                _ => None,
            })
            .unwrap();
        let (hover, command) = frame(vec![Event::PointerMoved(occupied.center())]);
        assert!(command.is_none());
        assert!(hover.shapes.iter().any(|s| matches!(
            &s.shape, Shape::Rect(r) if r.rect == occupied && r.fill == t.accent
        )));
        assert!(hover.shapes.iter().any(|s| matches!(
            &s.shape, Shape::Rect(r) if occupied.contains_rect(r.rect) && r.stroke.color == Color32::WHITE
        )));
        let (hover, command) = frame(vec![Event::PointerMoved(dot)]);
        assert!(command.is_none());
        assert!(hover.shapes.iter().any(|s| matches!(
            &s.shape, Shape::Circle(c) if c.center == dot && c.fill == Color32::BLACK
        )));
        let button = |pressed| Event::PointerButton {
            pos: dot,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        let (down, command) = frame(vec![button(true)]);
        assert!(command.is_none());
        assert!(down.shapes.iter().any(|s| matches!(
            &s.shape, Shape::Rect(r) if r.rect.contains(dot) && r.fill == t.color(State::Pressed)
        )));
        assert_eq!(frame(vec![button(false)]).1, Some(grid.edit(0, 12, false)));
    }

    #[test]
    fn horizontal_stroke_previews_then_fills_only_empty_steps_in_one_transaction() {
        let (mut doc, status) = crate::arrangement::tests::document();
        let ctx = Context::default();
        let mut theme = Theme::default();
        theme.canvas.step_height = Some(28.);
        theme.canvas.step_gap = 6.;
        theme.canvas.grid = GridDetail::Off;
        theme.interface_animations = false;
        let navigation = std::cell::Cell::new(None);
        let frame = |doc: &Document, events| {
            let mut cmd = None;
            let mut out = ctx.run_ui(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(950., 540.))),
                    events,
                    ..Default::default()
                },
                |ui| {
                    if let Some(command) = navigation.take() {
                        zoom::queue(ui.ctx(), "steps", command);
                    }
                    cmd = draw(ui, doc, &status, false, &theme);
                },
            );
            out.textures_delta.clear();
            let cells: Vec<_> = out
                .shapes
                .iter()
                .filter_map(|s| match &s.shape {
                    Shape::Rect(r)
                        if (r.rect.height() - 22.).abs() < 0.01 && r.rect.width() > 42. =>
                    {
                        Some(r.rect.center())
                    }
                    _ => None,
                })
                .collect();
            let preview = out.shapes.iter().any(|s| {
                matches!(&s.shape,Shape::Rect(r)
                if r.fill == theme.feedback().gamma_multiply(0.14))
            });
            (cmd, cells, preview)
        };
        frame(&doc, vec![]);
        let (_, cells, _) = frame(&doc, vec![]);
        let y = cells.iter().map(|p| p.y).reduce(f32::max).unwrap();
        let pads: Vec<_> = cells.into_iter().filter(|p| p.y == y).collect();
        assert_eq!(pads.len(), 16);
        let down = |pos, pressed| {
            vec![
                Event::PointerMoved(pos),
                Event::PointerButton {
                    pos,
                    pressed,
                    button: PointerButton::Primary,
                    modifiers: Modifiers::NONE,
                },
            ]
        };
        assert!(frame(&doc, down(pads[5], true)).0.is_none());
        let (cmd, _, preview) = frame(&doc, vec![Event::PointerMoved(pads[2])]);
        assert!(cmd.is_none() && preview);
        let (cmd, _, ghost) = frame(&doc, down(pads[2], false));
        assert!(!ghost);
        let cmd = cmd.unwrap();
        let ticket = crate::preview::dispatch(&ctx, Some(&cmd)).unwrap();
        let project = doc.project.as_ref().unwrap();
        let clip = &project
            .tracks
            .iter()
            .find(|t| t.id == "keys")
            .unwrap()
            .clips[0];
        let key = Id::new((
            "step-change",
            &doc.file,
            &project.id,
            &clip.uid,
            doc.revision,
            project.bar_position(clip.start).0 as usize,
            Page::new(clip).base,
            4usize,
        ));
        navigation.set(Some(zoom::Command::OutX));
        for _ in 0..12 {
            assert!(frame(&doc, vec![]).0.is_none());
            let view = ctx
                .data(|d| d.get_temp::<View>(Id::new("steps-zoom")))
                .unwrap();
            assert!(view.x.visible > view.x.total);
            let change = crate::preview::get::<PadChange>(&ctx, key).unwrap();
            assert_eq!(change.apply(0, 2, 0), 96);
            assert_eq!(change.apply(0, 4, 80), 80);
        }
        crate::preview::reply(&ctx, ticket, &json!({"ok":false}));
        navigation.set(Some(zoom::Command::Reset));
        assert!(crate::preview::get::<PadChange>(&ctx, key).is_none());
        assert_eq!(cmd["op"], "transaction");
        assert_eq!(cmd["revision"], 3);
        let edits = cmd["edits"].as_array().unwrap();
        assert_eq!(edits.len(), 3);
        for (edit, beat) in edits.iter().zip([0.5, 0.75, 1.25]) {
            assert_eq!(edit["start"], beat);
            assert_eq!(edit["track"], "keys");
            assert_eq!(edit["clip"], "a");
            assert!(edit.get("revision").is_none());
        }
        assert!(frame(&doc, vec![]).0.is_none());
        assert!(frame(&doc, down(pads[1], true)).0.is_none());
        assert!(frame(&doc, vec![Event::PointerMoved(pads[6])]).2);
        assert!(!frame(&doc, vec![Event::WindowFocused(false)]).2);
        assert!(frame(&doc, down(pads[6], false)).0.is_none());
        assert!(frame(&doc, down(pads[0], true)).0.is_none());
        assert!(frame(&doc, vec![Event::PointerMoved(pads[5])]).2);
        doc.revision += 1;
        assert!(frame(&doc, down(pads[5], false)).0.is_none());
    }

    #[test]
    fn clear_stroke_keeps_off_grid_neighbors() {
        let clip = clip();
        let grid = Page::new(&clip).grid(&clip, &project(4));
        assert!(grid.cells[12].between);
        assert_eq!(
            grid.stroke(0, 0, 12).unwrap(),
            json!({
                "op":"edit_note","action":"delete","note_ids":["note-0"]
            })
        );
    }
}
