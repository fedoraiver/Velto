//! A paged step editor over the same expanded clip notes as the piano roll.
use crate::{theme::Theme, tr};
use egui::*;
use serde_json::{Value, json};
use velto_protocol::{Clip, Document, Status};

const ROWS: usize = 12;
const DIVISIONS: [usize; 7] = [1, 2, 3, 4, 6, 8, 12];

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

    fn controls(&mut self, ui: &mut Ui, bars: usize, zh: bool, theme: &Theme) {
        ui.horizontal_wrapped(|ui| {
            ui.label(tr(zh, "Bar"));
            if ui.add_enabled(self.bar > 1, Button::new("<")).clicked() {
                self.bar -= 1;
            }
            ui.add(DragValue::new(&mut self.bar).range(1..=bars).speed(0.1));
            ui.colored_label(theme.muted, format!("/ {bars}"));
            if ui.add_enabled(self.bar < bars, Button::new(">")).clicked() {
                self.bar += 1;
            }
            ui.separator();
            ui.label(tr(zh, "Steps per beat"));
            ComboBox::from_id_salt("divisions")
                .selected_text(self.division.to_string())
                .width(48.)
                .show_ui(ui, |ui| {
                    for value in DIVISIONS {
                        ui.selectable_value(&mut self.division, value, value.to_string());
                    }
                });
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

    fn grid(self, clip: &Clip, beats: usize) -> Grid {
        let offset = ((self.bar - 1) * beats) as f64;
        // A project bar can fill only part of the last pattern-local page.
        let remaining = (clip.length - offset).min(beats as f64);
        let columns = (remaining * self.division as f64).ceil().max(1.) as usize;
        let mut cells = vec![Cell::default(); columns * ROWS];
        // A fractional onset remains untouched when toggling a nearby grid point.
        for note in &clip.notes {
            let Some(row) = (note.midi as usize)
                .checked_sub(self.base as usize)
                .filter(|&r| r < ROWS)
            else {
                continue;
            };
            let x = (note.start - offset) * self.division as f64;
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

struct Grid {
    page: Page,
    length: f64,
    columns: usize,
    offset: f64,
    cells: Vec<Cell>,
}

impl Grid {
    fn edit(&self, row: usize, col: usize, accent: bool) -> Value {
        let cell = &self.cells[row * self.columns + col];
        let mut cmd = json!({"op":"edit_note"});
        if cell.note_ids.is_empty() {
            cmd["action"] = json!("add");
            cmd["midi"] = json!(self.page.base as usize + row);
            let start = self.offset + col as f64 / self.page.division as f64;
            cmd["start"] = json!(start);
            cmd["length"] = json!((0.5 / self.page.division as f64).min(self.length - start));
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

    fn draw(&self, ui: &mut Ui, beat: f64, revision: u64, zh: bool, t: &Theme) -> Option<Value> {
        let mut request = None;
        let header = vec2(52., 22.);
        let w = ((ui.available_width() - header.x - 10.) / self.columns as f32).clamp(18., 88.);
        let h = (t.font + 7.).clamp(16., 30.);
        let size = Vec2::new(w * self.columns as f32, h * ROWS as f32) + header;
        let play = ((beat - self.offset) * self.page.division as f64).floor() as i32;
        ScrollArea::both()
            .id_salt("step_grid")
            .auto_shrink([false, false])
            .min_scrolled_height(0.)
            .min_scrolled_width(0.)
            .show_viewport(ui, |ui, viewport| {
                let (r, _) = ui.allocate_exact_size(size, Sense::hover());
                let view = viewport
                    .translate(r.min.to_vec2())
                    .intersect(ui.clip_rect());
                let body = Rect::from_min_max(view.min + header, view.max);
                if !body.is_positive() {
                    return;
                }
                let p = ui.painter_at(body);
                let labels = ui.painter_at(Rect::from_min_max(view.min, body.left_bottom()));
                let ruler = ui.painter_at(Rect::from_min_max(
                    pos2(body.left(), view.top()),
                    body.right_top(),
                ));
                let origin = r.min + header;
                for row in 0..ROWS {
                    let y = origin.y + (ROWS - 1 - row) as f32 * h;
                    if y + h < body.top() || y > body.bottom() {
                        continue;
                    }
                    let pitch = pitch_name(self.page.base + row as u8);
                    labels.text(
                        pos2(body.left() - 8., y + h * 0.5),
                        Align2::RIGHT_CENTER,
                        &pitch,
                        FontId::monospace(t.font - 1.),
                        t.muted,
                    );
                    for col in 0..self.columns {
                        let x = origin.x + w * col as f32;
                        if x + w < body.left() || x > body.right() {
                            continue;
                        }
                        let cell = &self.cells[row * self.columns + col];
                        let b = Rect::from_min_size(pos2(x, y), vec2(w, h)).shrink(1.5);
                        let response = ui.interact(
                            b.intersect(body),
                            ui.id().with((revision, row, col)),
                            Sense::click(),
                        );
                        let background = if (col / self.page.division).is_multiple_of(2) {
                            t.raised
                        } else {
                            t.line
                        };
                        let fill = if !cell.note_ids.is_empty() {
                            t.bg.lerp_to_gamma(
                                t.accent,
                                0.35 + 0.65 * f32::from(cell.velocity) / 127.,
                            )
                        } else if response.hovered() {
                            t.muted
                        } else {
                            background
                        };
                        p.rect_filled(b, t.radius, fill);
                        if play == col as i32 {
                            p.rect_stroke(b, t.radius, (1., t.text), StrokeKind::Inside);
                        }
                        if cell.between {
                            p.circle_filled(b.right_bottom() - Vec2::splat(4.), 1.8, t.text);
                        }
                        if response.clicked() || response.secondary_clicked() {
                            request = Some(self.edit(row, col, response.secondary_clicked()));
                        }
                        if response.hovered() {
                            let msg = if cell.between {
                                "An off-grid note is preserved in this step."
                            } else {
                                "Click to toggle. Right-click for accent."
                            };
                            response
                                .on_hover_cursor(CursorIcon::PointingHand)
                                .on_hover_text(tr(zh, msg));
                        }
                    }
                }
                for col in 0..self.columns {
                    let x = origin.x + w * col as f32;
                    if x + w < body.left() || x > body.right() {
                        continue;
                    }
                    if col.is_multiple_of(self.page.division) {
                        ruler.text(
                            pos2(x + 4., body.top() - header.y * 0.5),
                            Align2::LEFT_CENTER,
                            col / self.page.division + 1,
                            FontId::monospace(t.font - 1.),
                            t.muted,
                        );
                    }
                    if play == col as i32 {
                        ruler.hline(x + 1. ..=x + w - 1., body.top() - 2., (2., t.accent));
                    }
                }
            });
        request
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
    let beats = project.meter.0 as usize;
    let bars = (clip.length / beats as f64).ceil().max(1.) as usize;
    page.bar = page.bar.clamp(1, bars);
    page.controls(ui, bars, zh, t);
    ui.data_mut(|d| d.insert_temp(id, page));
    let grid = page.grid(clip, beats);
    let mut request = ui
        .push_id((id, page.base, page.division), |ui| {
            grid.draw(ui, s.beat - clip.start, doc.revision, zh, t)
        })
        .inner?;
    request["revision"] = json!(doc.revision);
    request["track"] = json!(track.id);
    request["clip"] = json!(clip.id);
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
            start: 24.,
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
    #[test]
    fn toggles_are_relative_to_clip_and_respect_odd_meters_and_triplets() {
        let clip = clip();
        let page = Page {
            bar: 2,
            division: 3,
            ..Page::new(&clip)
        };
        let grid = page.grid(&clip, 3);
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
        let grid = page.grid(&clip, 4);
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
        let grid = page.grid(&clip, 3);
        let add = grid.edit(11, grid.columns - 1, true);
        assert_eq!(add["midi"], 127);
        assert_eq!(add["start"], 5.75);
        assert_eq!(add["length"], 0.125);
    }

    #[test]
    fn clicking_a_pad_edits_the_corresponding_pitch_and_beat() {
        let clip = clip();
        let page = Page::new(&clip);
        let grid = page.grid(&clip, 3);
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
}
