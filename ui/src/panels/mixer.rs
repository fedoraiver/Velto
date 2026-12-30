//! The mixer owns desktop positions, camera and local multi-selection. Channel
//! controls and patch cables still issue the same revision-checked commands.
mod board;
mod canvas;
mod managed;
mod network;
#[cfg(test)]
mod tests;

pub(crate) use board::Layouts;
pub(crate) use managed::{Managed, managed};

use super::{color, mixer_effects, routing, switches};
use crate::{
    music_controls::{Controls, Number, ShapeKind, meter},
    patchbay::{Surface, View, nodes, routes::MASTER},
    plugins::Manager,
    theme::State,
    tr,
    widgets::Control,
};
use board::{Board, Metrics};
use canvas::{Canvas, Scene, Tool};
use egui::*;
use serde_json::{Value, json};
use velto_protocol::{Document, Project, Status, Track, parameters::Parameter};

pub(crate) fn network_output(ctx: &Context, doc: &Document, track: &str) -> bool {
    managed(ctx, doc).output(track)
}

pub(crate) fn mixer(
    ui: &mut Ui,
    doc: &Document,
    status: &Status,
    controls: Controls<'_>,
    plugins: &Manager,
    layouts: &mut Layouts,
    automation_links: impl FnOnce(&mut Ui),
) -> Option<Value> {
    let project = doc.project.as_ref()?;
    let mixer = Mixer {
        doc,
        status,
        project,
        controls,
        plugins,
        effects_height: mixer_effects::height(ui, project),
    };
    let board = layouts.entry(project.id.clone()).or_default();
    board.sync(project);
    let id = ui.make_persistent_id((
        "mixer-board",
        ui.ctx().viewport_id(),
        &doc.file,
        &project.id,
    ));
    let mut canvas = ui
        .data_mut(|d| d.remove_temp::<Canvas>(id))
        .unwrap_or_default();
    canvas.sync(project, &status.track);
    let mut tool = None;
    let command = mixer.toolbar(ui, &mut canvas, &mut tool, automation_links);
    let (_, view) = ui.allocate_space(ui.available_size().max(Vec2::ZERO));
    let mut child = crate::layout::child(ui, view, id, Layout::top_down(Align::Min));
    let edit = mixer.draw(&mut child, board, &mut canvas, tool);
    ui.data_mut(|d| d.insert_temp(id, canvas));
    command.or(edit)
}

struct Mixer<'a> {
    doc: &'a Document,
    status: &'a Status,
    project: &'a Project,
    controls: Controls<'a>,
    plugins: &'a Manager,
    effects_height: f32,
}

fn navigation(ui: &mut Ui, canvas: &mut Canvas, zh: bool, tool: &mut Option<Tool>) {
    let menu = egui::containers::menu::is_in_menu(ui);
    ui.horizontal(|ui| {
        if ui
            .small_button("−")
            .on_hover_text(tr(zh, "Zoom out"))
            .clicked()
        {
            *tool = Some(Tool::Zoom(0.8));
        }
        ui.small(if canvas.camera.zoom < 0.01 {
            "<1%".into()
        } else {
            format!("{:.0}%", canvas.camera.zoom * 100.)
        });
        if ui
            .small_button("+")
            .on_hover_text(tr(zh, "Zoom in"))
            .clicked()
        {
            *tool = Some(Tool::Zoom(1.25));
        }
    });
    if ui.add(Button::selectable(canvas.pan, tr(zh, "Pan view")).small())
        .on_hover_text(tr(zh, "Drag empty space to select nodes. Use the middle button or Pan view to move the canvas."))
        .clicked() {
        canvas.pan = !canvas.pan;
        if menu { ui.close(); }
    }
    let mut button = |ui: &mut Ui, label, action| {
        if ui.small_button(tr(zh, label)).clicked() {
            *tool = Some(action);
            if menu {
                ui.close();
            }
        }
    };
    button(ui, "Focus selection", Tool::Focus);
    button(ui, "Fit all", Tool::Fit);
    button(ui, "Auto arrange", Tool::Arrange);
    button(ui, "Single row", Tool::Row);
}

impl Mixer<'_> {
    fn toolbar(
        &self,
        ui: &mut Ui,
        canvas: &mut Canvas,
        tool: &mut Option<Tool>,
        automation_links: impl FnOnce(&mut Ui),
    ) -> Option<Value> {
        let zh = self.controls.zh;
        let doc = self.doc;
        let project = self.project;
        ui.horizontal(|ui| {
            let mut command = network::editor(ui, doc, self.status, zh);
            let writable = ui.is_enabled() && doc.error.is_none();
            let tools = |ui: &mut Ui| {
                let add = ui.push_id((&doc.file, &project.id, doc.revision), |ui| {
                    ui.add_enabled(writable, Button::new(tr(zh, "Add bus")).small())
                });
                if add.inner.clicked() {
                    command = Some(json!({
                        "op":"edit_track", "action":"add", "revision":doc.revision, "name":tr(zh,"Bus")
                    }));
                    if egui::containers::menu::is_in_menu(ui) {
                        ui.close();
                    }
                }
                ui.separator();
                if let Some(track) = project.tracks.iter().find(|t| Some(&t.id) == self.status.track.as_ref()) {
                    ui.push_id((&doc.file, &project.id, &track.id), |ui| {
                        automation_links(ui);
                    });
                    let name = format!("{} · {}", track.name, track.id);
                    ui.add(Label::new(&name).truncate()).on_hover_text(name);
                } else {
                    ui.weak(tr(zh, "Select a track"));
                }
            };
            let unit = ui.text_style_height(&TextStyle::Button);
            if ui.available_width() < unit * 28. {
                ui.menu_button("…", |ui| {
                    tools(ui);
                    ui.separator();
                    navigation(ui, canvas, zh, tool);
                }).response.on_hover_text(format!("{} · {} · {}",tr(zh, "Add bus"), tr(zh, "Automation"), tr(zh, "Mixer layout")));
            } else {
                if ui.available_width() >= unit * 63. {
                    navigation(ui, canvas, zh, tool);
                } else {
                    ui.menu_button(tr(zh, "Mixer layout"), |ui| navigation(ui, canvas, zh, tool));
                }
                tools(ui);
            }
            command
        }).inner
    }

    fn metrics(&self, ui: &Ui) -> Metrics {
        let theme = self.controls.theme;
        let gap = theme.canvas.strip_gap.unwrap_or(theme.padding);
        let row = ui
            .spacing()
            .interact_size
            .y
            .max(ui.text_style_height(&TextStyle::Body));
        let height = 54.
            + row * 2.
            + Control::new(theme, "M").size(ui).y
            + 36.
            + self.effects_height
            + 146.
            + 7. * ui.spacing().item_spacing.y;
        let size = vec2(theme.strip + 76., height);
        Metrics {
            size,
            folded: (row * 2. + 44.).max(84.),
            pitch: size + vec2(52. + gap, 32. + gap),
        }
    }

    fn draw(
        &self,
        ui: &mut Ui,
        board: &mut Board,
        canvas: &mut Canvas,
        tool: Option<Tool>,
    ) -> Option<Value> {
        let theme = self.controls.theme;
        let zh = self.controls.zh;
        let view = ui.max_rect();
        let scene = Scene {
            project: self.project,
            view,
            metrics: self.metrics(ui),
            snapshot: ui.id().with((self.doc.revision, self.doc.error.is_some())),
            animate: theme.transitions_enabled(ui),
        };
        let target = canvas.preview(ui, &scene, board, tool);
        let animation = canvas.display(ui, &target);
        let rects = animation.as_ref().unwrap_or(&target);
        ui.painter().rect_filled(view, 0, theme.bg);
        let background = ui.interact(view, scene.snapshot.with("space"), Sense::click_and_drag());
        if !canvas.pan {
            canvas.background(ui, &background, &scene);
        }
        let managed = managed(ui.ctx(), self.doc);
        let mut routes = View::new(ui, self.doc, self.status, zh, Surface::Mixer);
        let audible = self.project.audibility();
        let mut command = None;
        let mut toggle = None;
        for (index, track) in self
            .project
            .tracks
            .iter()
            .map(Some)
            .chain([None])
            .enumerate()
        {
            let id = track.map_or(MASTER, |t| t.id.as_str());
            let rect = target[id];
            let shown = rects[id];
            if !ui.is_rect_visible(shown) && !ui.is_rect_visible(rect) {
                continue;
            }
            let key = scene.snapshot.with(id);
            let folded = board.0[id].folded;
            let selected = canvas.marquee.map_or_else(
                || canvas.selected.contains(id),
                |area| area.intersects(rect),
            );
            let stroke = if selected {
                Stroke::new(theme.stroke.max(1.5), theme.color(State::Focus))
            } else {
                Stroke::new(theme.stroke, theme.line)
            };
            let accent = track.map_or(theme.accent, color);
            let ink = if track.is_none() || audible.get(index) == Some(&true) {
                theme.text
            } else {
                theme.muted
            };
            let name = track.map_or_else(|| tr(zh, "Master"), |t| t.name.clone());
            let peak = track.map_or(self.status.peaks, |_| {
                self.status
                    .track_peaks
                    .get(index)
                    .copied()
                    .unwrap_or_default()
            });
            let painter = ui.painter_at(shown);
            painter.rect(shown, theme.radius, theme.panel, stroke, StrokeKind::Inside);
            painter.hline(shown.x_range(), shown.top() + 2., (3., accent));
            // An overview can be smaller than a single control. The whole
            // miniature is a title handle at that scale.
            let mini = rect.width() < 76. || rect.height() < 42.;
            let header = |r: Rect| {
                if mini {
                    return r;
                }
                let top = r.top() + 5.;
                Rect::from_min_max(pos2(r.left() + 14., top), pos2(r.right() - 35., top + 24.))
            };
            ui.interact(rect, key.with("surface"), Sense::click_and_drag());
            let title = ui
                .interact(header(rect), key.with("title"), Sense::click_and_drag())
                .on_hover_cursor(CursorIcon::Grab)
                .on_hover_text(format!("{name} · {id}"));
            if canvas.title(ui, &title, &scene, id)
                && let Some(track) = track
                && self.doc.error.is_none()
            {
                command = Some(json!({"op":"select", "track":track.id}));
            }
            if shown.width() > 28. && shown.height() > 15. {
                let label = header(shown);
                ui.painter_at(label.intersect(shown)).text(
                    label.center(),
                    Align2::CENTER_CENTER,
                    &name,
                    TextStyle::Button.resolve(ui.style()),
                    ink,
                );
            }
            if mini {
                continue;
            }
            let fold = |r: Rect| {
                Rect::from_center_size(pos2(r.right() - 24., r.top() + 17.), Vec2::splat(20.))
            };
            let response = ui.interact(fold(rect), key.with("fold"), Sense::click());
            if response.hovered() {
                painter.rect_filled(fold(shown), theme.radius, theme.raised);
            }
            painter.text(
                fold(shown).center(),
                Align2::CENTER_CENTER,
                if folded { "▸" } else { "▾" },
                TextStyle::Button.resolve(ui.style()),
                ink,
            );
            if response
                .on_hover_text(tr(
                    zh,
                    if folded {
                        "Expand node"
                    } else {
                        "Collapse node"
                    },
                ))
                .clicked()
            {
                toggle = Some(id);
            }

            let content = rect.shrink2(vec2(14., 7.)).with_min_y(rect.top() + 32.);
            if !content.is_positive() {
                continue;
            }
            let mut channel =
                crate::layout::child(ui, content, key, Layout::top_down(Align::Center));
            if track.is_some() && self.doc.error.is_some() {
                channel.disable();
            }
            let locked = managed.invalid || managed.internal.contains(id);
            let detail = rect.height() / scene.metrics.size.y;
            let mut render = |ui: &mut Ui| {
                if folded || detail < 0.65 {
                    self.summary(ui, track, peak, &name)
                } else {
                    self.channel(ui, track, peak, locked, detail >= 0.88, &mut routes)
                }
            };
            let edit = if shown == rect {
                render(&mut channel)
            } else {
                // Only transform painting. Controls stay registered at the committed target.
                let scale = shown.width() / rect.width();
                let shift = emath::TSTransform {
                    scaling: scale,
                    translation: shown.min.to_vec2() - rect.min.to_vec2() * scale,
                };
                channel.set_clip_rect(content.intersect(shift.inverse() * ui.clip_rect()));
                let mut result = None;
                channel.with_visual_transform(shift, |ui| result = render(ui));
                result
            };
            command = command.or(edit);
        }
        if canvas.pan {
            let hand = ui
                .interact(view, scene.snapshot.with("pan"), Sense::click_and_drag())
                .on_hover_cursor(CursorIcon::Grab);
            canvas.background(ui, &hand, &scene);
        }
        if let Some(id) = toggle {
            let node = board.0.get_mut(id).unwrap();
            node.folded = !node.folded;
            ui.ctx().request_repaint();
        }
        if let Some(area) = canvas.marquee {
            let ink = theme.color(State::Focus);
            ui.painter().rect(
                area,
                2,
                ink.linear_multiply(0.12),
                (1., ink),
                StrokeKind::Inside,
            );
        }
        canvas.scroll(ui, view);
        let output = routes.finish(ui);
        nodes::draw(ui, self.doc, self.status, zh, rects)
            .or(output)
            .or(command)
    }

    fn summary(
        &self,
        ui: &mut Ui,
        track: Option<&Track>,
        peak: [f32; 2],
        name: &str,
    ) -> Option<Value> {
        let theme = self.controls.theme;
        let zh = self.controls.zh;
        let width = ui.available_width();
        if ui.available_height() < 12. {
            return None;
        }
        let (bar, _) = ui.allocate_exact_size(vec2(width, 12.), Sense::hover());
        meter(ui, bar, peak, self.controls.options.hold, theme, name, zh);
        if ui.available_height() < 24. {
            return None;
        }
        ui.horizontal(|ui| {
            let mut command = None;
            if let Some(track) = track
                && width >= Control::new(theme, "M").size(ui).x * 2. + theme.padding
            {
                ui.spacing_mut().item_spacing.x = theme.padding;
                command = switches(ui, self.doc, track, zh, theme);
            }
            let db = track.map_or(self.status.master_gain, |t| t.gain_db);
            ui.add(Label::new(format!("{db:.1} dB")).truncate());
            command
        })
        .inner
    }

    fn channel(
        &self,
        ui: &mut Ui,
        track: Option<&Track>,
        peak: [f32; 2],
        locked: bool,
        show_slots: bool,
        routes: &mut View<'_>,
    ) -> Option<Value> {
        let controls = &self.controls;
        let theme = controls.theme;
        let zh = controls.zh;
        let width = ui.available_width();
        let mut command = None;
        let (gain, label) = if let Some(track) = track {
            routes.selector(ui, track, width);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = theme.padding;
                let button_width = Control::new(theme, "M").size(ui).x;
                let leading = (width - 2. * button_width - theme.padding) * 0.5;
                ui.add_space((leading - theme.padding).max(0.));
                if let Some(next) = switches(ui, self.doc, track, zh, theme) {
                    command = Some(next);
                }
            });
            let pan = Number::Track(Parameter::Pan.address(&track.id));
            let label = format!("{} · {}", track.name, tr(zh, "Pan"));
            ui.push_id("pan", |ui| {
                if let Some(reading) = pan.read(ui.ctx(), self.doc, self.status)
                    && let Some(value) =
                        controls.edit(ui, ShapeKind::Knob, &label, &reading, vec2(width, 36.))
                {
                    command = Some(pan.write(ui.ctx(), self.doc, value));
                }
            });
            if show_slots {
                ui.add_enabled_ui(!locked, |ui| {
                    if let Some(next) =
                        routing::channel(ui, self.doc, self.project, track, zh, self.plugins)
                    {
                        command = Some(next);
                    }
                    if let Some(next) = mixer_effects::strip(
                        ui,
                        self.doc,
                        self.project,
                        track,
                        zh,
                        self.effects_height,
                    ) {
                        command = Some(next);
                    }
                });
            }
            (
                Number::Track(Parameter::Gain.address(&track.id)),
                format!("{} · {}", track.name, tr(zh, "Gain (dB)")),
            )
        } else {
            ui.add(Label::new(RichText::new(tr(zh, "Stereo out")).color(theme.muted)).truncate());
            (Number::MasterGain, tr(zh, "Master gain (dB)"))
        };
        let height = ui.available_height().max(76.);
        if let Some(reading) = gain.read(ui.ctx(), self.doc, self.status)
            && let Some(value) = controls.edit(
                ui,
                ShapeKind::Vertical(peak),
                &label,
                &reading,
                vec2(width, height),
            )
        {
            command = Some(gain.write(ui.ctx(), self.doc, value));
        }
        command
    }
}
