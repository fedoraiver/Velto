use super::{color, mixer_effects, routing, switches};
use crate::{
    music_controls::{Controls, Number, ShapeKind},
    patchbay::{Surface, View},
    plugins::Manager,
    theme::State,
    tr,
    widgets::Control,
};
use egui::*;
use serde_json::{Value, json};
use velto_protocol::{Document, Project, Status, Track, parameters::Parameter};

#[cfg(test)]
mod tests;

const PORT_HEIGHT: f32 = 42.;
const MIN_FADER_HEIGHT: f32 = 124.;

pub(crate) fn mixer(
    ui: &mut Ui,
    doc: &Document,
    status: &Status,
    controls: Controls<'_>,
    plugins: &Manager,
    automation_links: impl FnOnce(&mut Ui),
) -> Option<Value> {
    let project = doc.project.as_ref()?;
    let zh = controls.zh;
    let mut routes = View::new(ui, doc, status, zh, Surface::Mixer);
    let mixer = Mixer {
        doc,
        status,
        project,
        controls,
        plugins,
        effects_height: mixer_effects::height(ui, project),
    };
    let mut command = None;
    ui.horizontal(|ui| {
        routes.toolbar(ui);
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
            if let Some(track) = project
                .tracks
                .iter()
                .find(|t| Some(&t.id) == status.track.as_ref())
            {
                ui.push_id((&doc.file, &project.id, &track.id), |ui| {
                    automation_links(ui);
                });
                let name = format!("{} · {}", track.name, track.id);
                ui.add(Label::new(&name).truncate()).on_hover_text(name);
            } else {
                ui.weak(tr(zh, "Select a track"));
            }
        };
        if ui.available_width() < ui.text_style_height(&TextStyle::Button) * 24. {
            ui.menu_button("…", tools).response.on_hover_text(format!(
                "{} · {}",
                tr(zh, "Add bus"),
                tr(zh, "Automation")
            ));
        } else {
            tools(ui);
        }
    });
    ui.scope(|ui| {
        let scroll_style = ui.spacing().scroll;
        ui.spacing_mut().scroll.floating = false;
        ScrollArea::both()
            .id_salt("mixer_strips")
            .auto_shrink([false; 2])
            .min_scrolled_width(0.)
            .min_scrolled_height(0.)
            .content_margin(Margin::ZERO)
            .show_viewport(ui, |ui, viewport| {
                ui.spacing_mut().scroll = scroll_style;
                mixer.strips(ui, viewport, routes)
            })
            .inner
    })
    .inner
    .or(command)
}

struct Mixer<'a> {
    doc: &'a Document,
    status: &'a Status,
    project: &'a Project,
    controls: Controls<'a>,
    plugins: &'a Manager,
    effects_height: f32,
}

impl Mixer<'_> {
    fn strips(&self, ui: &mut Ui, viewport: Rect, mut routes: View<'_>) -> Option<Value> {
        let theme = self.controls.theme;
        let gap = theme.canvas.strip_gap.unwrap_or(theme.padding);
        let margin = (theme.padding + 1.).min(9.).round();
        let stride = theme.strip + gap;
        let width = self.project.tracks.len() as f32 * stride + theme.strip;
        let spacing = ui.spacing().item_spacing.y;
        let row = ui.spacing().interact_size.y;
        let stroke = theme.stroke.max(1.);
        let full_height = row + 2. * (margin + stroke) + PORT_HEIGHT + spacing;
        // When the pinned footer would hide the controls, only pin the ports.
        // The output selector then scrolls with its fader.
        // Keep the name fully visible below the strip margin and color marker.
        let label_height = row.max(ui.text_style_height(&TextStyle::Body));
        let channel_header = margin + stroke + 3. + spacing + label_height;
        let compact = viewport.height() < full_height + spacing + channel_header;
        let (port_height, footer_height) = if compact {
            let height = (viewport.height() * 0.4).min(PORT_HEIGHT);
            (height, height + 2. * stroke)
        } else {
            (PORT_HEIGHT, full_height)
        };
        let body_height = (viewport.height() - footer_height - spacing).max(0.);
        let origin = ui.max_rect().min;
        let view = viewport.translate(origin.to_vec2());
        let footer_top = view.bottom() - footer_height;
        let body_clip = Rect::from_min_max(view.min, pos2(view.right(), view.top() + body_height));
        let footer_clip = view.with_min_y(footer_top.max(view.top()));
        let mut body = ui.new_child(UiBuilder::new().id_salt("channels"));
        body.shrink_clip_rect(body_clip);
        // The footer uses the scrolled X origin and the visible Y origin of the same viewport.
        let mut footer = ui.new_child(UiBuilder::new().id_salt("routing_footer"));
        footer.shrink_clip_rect(footer_clip);

        let audible = self.project.audibility();
        let mut command = None;
        let mut content_height = body_height;
        for (index, track) in self
            .project
            .tracks
            .iter()
            .map(Some)
            .chain(std::iter::once(None))
            .enumerate()
        {
            let left = origin.x + index as f32 * stride;
            let key = (&self.doc.file, self.doc.revision, track.map(|a| &a.id));
            let selected = track.is_some_and(|a| Some(&a.id) == self.status.track.as_ref());
            let stroke = if selected {
                theme.stroke.max(1.)
            } else {
                theme.stroke
            };
            let frame = Frame::new()
                .fill(theme.panel)
                .corner_radius(theme.radius)
                .inner_margin(margin)
                .stroke(Stroke::new(
                    stroke,
                    if selected {
                        theme.color(State::Focus)
                    } else {
                        theme.line
                    },
                ));
            let channel_width = theme.strip - 2. * (margin + stroke);
            let disabled = track.is_some() && self.doc.error.is_some();
            let output = |ui: &mut Ui, routes: &mut View<'_>| {
                if let Some(track) = track {
                    routes.selector(ui, track, channel_width);
                } else {
                    ui.add_sized(
                        vec2(channel_width, row),
                        Label::new(
                            RichText::new(tr(self.controls.zh, "Stereo out")).color(theme.muted),
                        )
                        .truncate(),
                    );
                }
            };
            let mut channel = strip_ui(&mut body, key, left, origin.y, theme.strip, disabled);
            let peak = track.map_or(self.status.peaks, |_| {
                self.status
                    .track_peaks
                    .get(index)
                    .copied()
                    .unwrap_or_default()
            });
            frame.show(&mut channel, |ui| {
                ui.set_width(channel_width);
                let bottom = origin.y + body_height - margin - stroke;
                let lit = audible.get(index) == Some(&true);
                if let Some(next) = self.channel(ui, track, lit, peak, bottom) {
                    command = Some(next);
                }
                if compact {
                    output(ui, &mut routes);
                }
            });
            content_height = content_height.max(channel.min_rect().bottom() - origin.y);

            let mut channel = strip_ui(&mut footer, key, left, footer_top, theme.strip, disabled);
            let frame = if compact {
                frame.inner_margin(Margin::symmetric(margin as i8, 0))
            } else {
                frame
            };
            frame.show(&mut channel, |ui| {
                ui.set_width(channel_width);
                let (_, rect) = ui.allocate_space(vec2(channel_width, port_height));
                routes.ports(ui, track, rect);
                if !compact {
                    output(ui, &mut routes);
                }
            });
        }
        ui.set_min_size(vec2(width, content_height + spacing + footer_height));
        routes.finish(&mut footer).or(command)
    }

    fn channel(
        &self,
        ui: &mut Ui,
        track: Option<&Track>,
        audible: bool,
        peak: [f32; 2],
        bottom: f32,
    ) -> Option<Value> {
        let controls = &self.controls;
        let theme = controls.theme;
        let zh = controls.zh;
        let width = ui.available_width();
        let (marker, _) = ui.allocate_exact_size(vec2(width, 3.), Sense::hover());
        ui.painter()
            .rect_filled(marker, 0, track.map_or(theme.accent, color));
        ui.vertical_centered(|ui| {
            let mut command = None;
            let (gain, label) = if let Some(track) = track {
                let ink = if audible { theme.text } else { theme.muted };
                if ui
                    .add(
                        Label::new(RichText::new(&track.name).color(ink).strong())
                            .truncate()
                            .sense(Sense::click()),
                    )
                    .on_hover_text(&track.name)
                    .clicked()
                {
                    command = Some(json!({"op":"select","track":track.id}));
                }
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
                    if let Some(reading) = pan.read(self.doc, self.status)
                        && let Some(value) =
                            controls.edit(ui, ShapeKind::Knob, &label, &reading, vec2(width, 36.))
                    {
                        command = Some(pan.write(self.doc, value));
                    }
                });
                if let Some(next) =
                    routing::channel(ui, self.doc, self.project, track, zh, self.plugins)
                {
                    command = Some(next);
                }
                if let Some(next) =
                    mixer_effects::strip(ui, self.doc, self.project, track, zh, self.effects_height)
                {
                    command = Some(next);
                }
                (
                    Number::Track(Parameter::Gain.address(&track.id)),
                    format!("{} · {}", track.name, tr(zh, "Gain (dB)")),
                )
            } else {
                ui.strong(tr(zh, "Master"));
                let switch_height = Control::new(theme, "M").size(ui).y;
                ui.add_space(
                    switch_height
                        + 36.
                        + ui.spacing().interact_size.y
                        + 3. * ui.spacing().item_spacing.y,
                );
                ui.allocate_space(vec2(width, self.effects_height));
                (Number::MasterGain, tr(zh, "Master gain (dB)"))
            };
            let height = (bottom - ui.next_widget_position().y).max(MIN_FADER_HEIGHT);
            if let Some(reading) = gain.read(self.doc, self.status)
                && let Some(value) = controls.edit(
                    ui,
                    ShapeKind::Vertical(peak),
                    &label,
                    &reading,
                    vec2(width, height),
                )
            {
                command = Some(gain.write(self.doc, value));
            }
            command
        })
        .inner
    }
}

fn strip_ui(
    ui: &mut Ui,
    id: impl std::hash::Hash + std::fmt::Debug,
    left: f32,
    top: f32,
    width: f32,
    disabled: bool,
) -> Ui {
    let rect = Rect::from_min_max(
        pos2(left, top),
        pos2(left + width, ui.max_rect().bottom().max(top)),
    );
    let mut builder = UiBuilder::new()
        .id_salt(id)
        .max_rect(rect)
        .layout(Layout::top_down(Align::Min));
    if disabled {
        builder = builder.disabled();
    }
    let mut strip = ui.new_child(builder);
    let clip = ui.clip_rect();
    strip.shrink_clip_rect(Rect::from_min_max(
        pos2(left, clip.top()),
        pos2(left + width, clip.bottom()),
    ));
    strip
}
