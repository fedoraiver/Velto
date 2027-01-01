//! The mixer owns desktop positions, camera and local multi-selection. Channel
//! controls and patch cables still issue the same revision-checked commands.
mod board;
mod canvas;
mod levels;
mod managed;
mod mix_snapshots;
mod network;
#[cfg(test)]
mod tests;
mod vca;
mod viewport;

pub(crate) use board::Layouts;
pub(crate) use managed::{Managed, managed};
pub(crate) use network::{close_network, network_focused};

use super::{color, mixer_effects, routing, switches};
use crate::{
    music_controls::{Controls, Number, ShapeKind, meter},
    patchbay::{Surface, View, modulation, nodes, routes::MASTER},
    plugins::Manager,
    theme::{State, Theme},
    tr,
    widgets::Control,
    zoom,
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
    let id = Id::new(("mixer-board", &doc.file, &project.id));
    let mut canvas = ui
        .data_mut(|d| d.remove_temp::<Canvas>(id))
        .unwrap_or_default();
    canvas.sync(project, &status.track);
    let mut tool = None;
    let mut command = mixer.toolbar(ui, &mut canvas, &mut tool, automation_links);
    if canvas.modulation.open {
        let patch = canvas.modulation.tools(ui, doc, status, mixer.controls.zh);
        command = command.or(patch);
    }
    let (_, view) = ui.allocate_space(ui.available_size().max(Vec2::ZERO));
    let mut child = crate::layout::child(ui, view, id, Layout::top_down(Align::Min));
    let edit = mixer.draw(&mut child, board, &mut canvas, tool, id);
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

// Keep the native controls in screen space. In particular the absolute
// fader and popup anchors read screen positions from the original input.
fn scaled_theme(ui: &mut Ui, mut theme: Theme, scale: f32) -> Theme {
    if scale == 1. {
        return theme;
    }
    let style = ui.style_mut();
    for font in style.text_styles.values_mut() {
        font.size *= scale;
    }
    style.spacing.interact_size *= scale;
    style.spacing.item_spacing *= scale;
    style.spacing.button_padding *= scale;
    theme.padding *= scale;
    theme.fader *= scale;
    theme.stroke *= scale;
    theme.radius = (f32::from(theme.radius) * scale).round() as u8;
    theme.font *= scale;
    for size in [&mut theme.typography.parameter, &mut theme.typography.value]
        .into_iter()
        .flatten()
    {
        *size *= scale;
    }
    theme
}

fn navigation(ui: &mut Ui, canvas: &mut Canvas, zh: bool, tool: &mut Option<Tool>) {
    let menu = egui::containers::menu::is_in_menu(ui);
    ui.horizontal(|ui| {
        if ui
            .small_button("−")
            .on_hover_text(tr(zh, "Zoom out"))
            .clicked()
        {
            zoom::queue(ui.ctx(), "mixer", zoom::Command::Out);
        }
        if ui
            .small_button("+")
            .on_hover_text(tr(zh, "Zoom in"))
            .clicked()
        {
            zoom::queue(ui.ctx(), "mixer", zoom::Command::In);
        }
    });
    if ui
        .add(Button::selectable(canvas.pan, tr(zh, "Pan view")).small())
        .clicked()
    {
        canvas.pan = !canvas.pan;
        if menu {
            ui.close();
        }
    }
    for (label, action) in [
        ("Focus selection", zoom::Command::Selection),
        ("Fit all", zoom::Command::Fit),
    ] {
        if ui.small_button(tr(zh, label)).clicked() {
            zoom::queue(ui.ctx(), "mixer", action);
            if menu {
                ui.close();
            }
        }
    }
    let mut button = |ui: &mut Ui, label, action| {
        if ui.small_button(tr(zh, label)).clicked() {
            *tool = Some(action);
            if menu {
                ui.close();
            }
        }
    };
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
            let mut command = network::editor(ui, doc, self.status, zh, self.controls.theme)
                .or(mix_snapshots::editor(ui, doc, zh))
                .or(vca::editor(ui, self));
            let short = ui.available_width() < 280.;
            if ui.add(Button::selectable(canvas.modulation.open, tr(zh, if short { "Mod" } else { "Modulation" })).small())
                .on_hover_text(tr(zh, "Connect modulators to mixer parameters")).clicked() {
                canvas.modulation.toggle();
                if canvas.modulation.open {
                    canvas.modulation.focus = project.modulation.nodes.first().map(|n| n.id.clone());
                }
            }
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
            + levels::height(ui)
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
        id: Id,
    ) -> Option<Value> {
        let theme = self.controls.theme;
        let zh = self.controls.zh;
        let view = viewport::body(ui.max_rect());
        if !view.is_positive() {
            return None;
        }
        let managed = managed(ui.ctx(), self.doc);
        let mut metrics = self.metrics(ui);
        let modulation = canvas.modulation.open;
        if modulation {
            metrics.size.y += 48.;
            metrics.pitch.y += 48.;
            metrics.folded += 48.;
            let added = board.sync_modulation(self.project, metrics);
            let focus = canvas.modulation.focus.take().and_then(|id| {
                board
                    .0
                    .get(&format!("modulator:{id}"))
                    .map(|node| metrics.bounds(*node).min)
            });
            if let Some(at) = focus.or(added) {
                let size = view.size() / canvas.camera.zoom;
                let top = (at.y + 132. - size.y).max(-16.).min(at.y - 16.);
                canvas.camera.origin = pos2(at.x - 24., top);
            }
        }
        let scene = Scene {
            modulation,
            project: self.project,
            internal: &managed.internal,
            view,
            metrics,
            snapshot: ui.id().with((
                ui.ctx().viewport_id(),
                self.doc.revision,
                self.doc.error.is_some(),
                modulation,
            )),
            animate: theme.transitions_enabled(ui),
        };
        ui.painter().rect_filled(view, 0, theme.bg);
        let mut wiring = nodes::Wiring::new(ui, self.doc, self.status, zh)?;
        let navigating = canvas.navigate(ui, &scene, board, tool, id, theme, &mut wiring);
        ui.set_clip_rect(ui.clip_rect().intersect(view));
        if navigating {
            ui.visuals_mut().disabled_alpha = 1.;
            ui.disable();
        }
        let target = canvas.preview(ui, &scene, board);
        let transform = canvas.camera.transform(view);
        let animation = canvas.display(ui, &target);
        let rects = animation.as_ref().unwrap_or(&target);
        let background = ui.interact(view, scene.snapshot.with("space"), Sense::click_and_drag());
        if !canvas.pan {
            canvas.background(ui, &background, &scene);
        }
        if modulation {
            let mut editor = std::mem::take(&mut canvas.modulation);
            let command = editor.draw(
                ui,
                self.doc,
                self.status,
                zh,
                &target,
                rects,
                transform,
                |ui, response, key| canvas.title(ui, response, &scene, key),
            );
            canvas.modulation = editor;
            return command.or(self.cards(ui, board, canvas, &scene, &target, rects));
        }
        nodes::draw(ui, wiring, &target, animation.as_ref(), transform, |ui| {
            self.cards(ui, board, canvas, &scene, &target, rects)
        })
    }

    fn cards(
        &self,
        ui: &mut Ui,
        board: &mut Board,
        canvas: &mut Canvas,
        scene: &Scene<'_>,
        target: &board::Rects,
        rects: &board::Rects,
    ) -> Option<Value> {
        let theme = self.controls.theme;
        let zh = self.controls.zh;
        let view = scene.view;
        let managed = managed(ui.ctx(), self.doc);
        let transform = canvas.camera.transform(view);
        let scale = transform.scaling;
        let base_style = ui.style().clone();
        let scaled = scaled_theme(ui, *theme, scale);
        let strips = Mixer {
            doc: self.doc,
            status: self.status,
            project: self.project,
            controls: Controls {
                theme: &scaled,
                ..self.controls
            },
            plugins: self.plugins,
            effects_height: self.effects_height * scale,
        };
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
            let rect = transform * target[id];
            let shown = transform * rects[id];
            if !ui.is_rect_visible(shown) && !ui.is_rect_visible(rect) {
                continue;
            }
            let key = scene.snapshot.with(id);
            let folded = board.0[id].folded;
            let selected = canvas.marquee.map_or_else(
                || canvas.selected.contains(id),
                |area| area.intersects(target[id]),
            );
            let stroke = if selected {
                Stroke::new(theme.stroke.max(1.5) * scale, theme.color(State::Focus))
            } else {
                Stroke::new(scaled.stroke, theme.line)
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
            painter.rect(
                shown,
                scaled.radius,
                theme.panel,
                stroke,
                StrokeKind::Inside,
            );
            painter.hline(
                shown.x_range(),
                shown.top() + 2. * scale,
                (3. * scale, accent),
            );
            // An overview can be smaller than a single control. The whole
            // miniature is a title handle at that scale.
            let mini = rect.width() < 76. || rect.height() < 42.;
            let header = |r: Rect| {
                if mini {
                    return r;
                }
                Rect::from_min_max(
                    r.min + vec2(14., 5.) * scale,
                    r.right_top() + vec2(-35., 29.) * scale,
                )
            };
            let title = ui
                .interact(header(rect), key.with("title"), Sense::click_and_drag())
                .on_hover_cursor(CursorIcon::Grab)
                .on_hover_text(format!("{name} · {id}"));
            if canvas.title(ui, &title, scene, id)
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
                Rect::from_center_size(
                    r.right_top() + vec2(-24., 17.) * scale,
                    Vec2::splat(20. * scale),
                )
            };
            let response = ui.interact(fold(rect), key.with("fold"), Sense::click());
            if response.hovered() {
                painter.rect_filled(fold(shown), scaled.radius, theme.raised);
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

            let extra = if scene.modulation
                && let Some(track) = track
            {
                modulation::track_inputs(ui, self.project, self.status, track, shown, scale, zh);
                48.
            } else {
                0.
            };
            let content = rect
                .shrink2(vec2(14., 7.) * scale)
                .with_min_y(rect.top() + (32. + extra) * scale);
            if !content.is_positive() {
                continue;
            }
            let mut channel =
                crate::layout::child(ui, content, key, Layout::top_down(Align::Center));
            if track.is_some() && self.doc.error.is_some() {
                channel.disable();
            }
            let locked = managed.invalid || managed.internal.contains(id);
            let mut render = |ui: &mut Ui| {
                if folded || scale < 0.65 {
                    strips.summary(ui, track, peak, &name, scale)
                } else {
                    strips.channel(
                        ui,
                        track,
                        peak,
                        locked,
                        scale,
                        &mut routes,
                        &mut canvas.effect_lists,
                    )
                }
            };
            let edit = if shown == rect {
                render(&mut channel)
            } else {
                // Only transform painting. Controls stay registered at the committed target.
                let shift = emath::TSTransform::from_translation(shown.min - rect.min);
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
            canvas.background(ui, &hand, scene);
        }
        if let Some(id) = toggle {
            let node = board.0.get_mut(id).unwrap();
            node.folded = !node.folded;
            ui.ctx().request_repaint();
        }
        if let Some(area) = canvas.marquee {
            let ink = theme.color(State::Focus);
            ui.painter().rect(
                transform * area,
                2,
                ink.linear_multiply(0.12),
                (1., ink),
                StrokeKind::Inside,
            );
        }
        ui.set_style(base_style);
        routes.finish(ui).or(command)
    }

    fn summary(
        &self,
        ui: &mut Ui,
        track: Option<&Track>,
        peak: [f32; 2],
        name: &str,
        scale: f32,
    ) -> Option<Value> {
        let theme = self.controls.theme;
        let zh = self.controls.zh;
        let width = ui.available_width();
        if ui.available_height() < 12. * scale {
            return None;
        }
        let (row, _) = ui.allocate_exact_size(vec2(width, 12. * scale), Sense::hover());
        let (bar, reset) = self.level_readout(track).compact(ui, row, scale);
        meter(ui, bar, peak, self.controls.options.hold, theme, name, zh);
        if ui.available_height() < 24. * scale {
            return reset;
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
        .or(reset)
    }

    fn channel(
        &self,
        ui: &mut Ui,
        track: Option<&Track>,
        peak: [f32; 2],
        locked: bool,
        scale: f32,
        routes: &mut View<'_>,
        effect_lists: &mut Vec<Rect>,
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
                    && let Some(value) = controls.edit(
                        ui,
                        ShapeKind::Knob,
                        &label,
                        &reading,
                        vec2(width, 36. * scale),
                    )
                {
                    command = Some(pan.write(ui.ctx(), self.doc, value));
                }
            });
            if scale >= 0.88 {
                ui.add_enabled_ui(!locked, |ui| {
                    if let Some(next) =
                        routing::channel(ui, self.doc, self.project, track, zh, self.plugins)
                    {
                        command = Some(next);
                    }
                    if track.inserts.len() > 3 && ui.is_enabled() {
                        let list = ui.available_rect_before_wrap();
                        let height = self.effects_height - ui.spacing().interact_size.y;
                        effect_lists.push(
                            list.with_max_y(list.top() + height)
                                .intersect(ui.clip_rect()),
                        );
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
        let height = (ui.available_height() - levels::height(ui)).max(76. * scale);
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
        self.level_readout(track).expanded(ui).or(command)
    }
}
