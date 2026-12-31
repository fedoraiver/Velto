use super::*;
use crate::cursor::{self, Kind};

impl Studio {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn automation_lane(
        &mut self,
        ui: &mut Ui,
        doc: &Document,
        row: TrackRow,
        rect: Rect,
        track: &Track,
        address: &str,
        theme: &Theme,
        settings: &Settings,
    ) -> Option<Value> {
        let project = doc.project.as_ref()?;
        let zh = self.settings.zh;
        let target = project.curve_target(address).ok()?;
        let (name, initial) = match target {
            Target::Parameter { parameter, .. } => (
                tr(
                    zh,
                    if parameter == Parameter::Gain {
                        "Gain"
                    } else {
                        "Pan"
                    },
                ),
                None,
            ),
            Target::Plugin { instance, .. } => self
                .settings
                .plugins
                .parameters
                .automation_parameters(doc, instance)
                .into_iter()
                .find(|(id, _, _)| id == address)
                .map(|(_, title, value)| (title, Some(value)))
                .unwrap_or_else(|| (address.to_owned(), None)),
            _ => (address.to_owned(), None),
        };
        let segments = target::segments(project, track, address, initial);
        let title = format!("{} · {}", name, target.domain().unit);
        let p = ui.painter_at(rect);
        p.hline(rect.x_range(), rect.bottom() - 1., theme.grid_line(0.45));
        let header = Rect::from_min_max(rect.min, pos2(row.button.right() + 5., rect.bottom()));
        let highlighted = self.canvas.automation.highlight.as_deref() == Some(address);
        let background = if highlighted {
            theme.panel.lerp_to_gamma(theme.accent, 0.12)
        } else {
            theme.panel
        };
        p.rect_filled(header, 0, background);
        let left = header.left() + 10.;
        let label = p.with_clip_rect(header.shrink2(vec2(5., 0.)));
        let ink = crate::arrangement::track_color(track);
        label.vline(left - 4., header.y_range(), (2., ink));
        label.text(
            pos2(left, rect.top() + 3.),
            Align2::LEFT_TOP,
            &track.name,
            FontId::proportional(11.),
            theme.muted,
        );
        label.text(
            pos2(left, rect.top() + 17.),
            Align2::LEFT_TOP,
            &title,
            FontId::proportional(12.),
            theme.text,
        );
        let caption = Rect::from_min_max(
            header.min,
            pos2(header.right(), (rect.top() + 33.).min(rect.bottom())),
        );
        ui.interact(caption, ui.id().with("caption"), Sense::hover())
            .on_hover_text(format!(
                "{} · {}\n{}\n{}",
                track.name, track.id, title, address
            ));
        let mut request = None;
        let mut advanced = false;
        let editor = &mut self.curves;
        let selected = segments
            .iter()
            .find(|s| s.id == editor.focus)
            .or_else(|| {
                segments
                    .iter()
                    .rev()
                    .find(|s| s.lane().i.contains(self.state.beat))
            })
            .or_else(|| segments.first());
        if rect.height() >= 50. {
            let bounds =
                Rect::from_min_max(pos2(left, rect.top() + 33.), header.max - vec2(4., 0.));
            let mut tools = layout::child(
                ui,
                bounds,
                ui.id().with("tools"),
                Layout::top_down(Align::Min),
            );
            tools.spacing_mut().item_spacing = vec2(3., 2.);
            let current = TOOLS
                .iter()
                .find(|(tool, _)| *tool == settings.tool)
                .unwrap()
                .1;
            tools.horizontal_wrapped(|ui| {
                ui.menu_button(tr(zh, current.name()), |ui| {
                    for (tool, action) in TOOLS {
                        if ui
                            .add(
                                Button::selectable(settings.tool == tool, tr(zh, action.name()))
                                    .shortcut_text(self.extensions.hints.action(action)),
                            )
                            .clicked()
                        {
                            editor.cancel();
                            self.desktop.curves.track_tool = tool;
                            ui.close();
                        }
                    }
                    ui.separator();
                    let options = &mut self.desktop.curves;
                    toolbar::brush_mode(ui, options, zh);
                    ui.menu_button(tr(zh, "Style"), |ui| toolbar::brush_style(ui, options, zh));
                    ui.menu_button(tr(zh, "Grid"), |ui| {
                        ui.horizontal(|ui| {
                            ui.toggle_value(&mut options.grid.live[0], "X");
                            ui.toggle_value(&mut options.grid.live[1], "Y");
                        });
                        ScrollArea::vertical()
                            .max_height(420.)
                            .show(ui, |ui| options.grid.controls(ui, zh));
                    });
                });
                if ui
                    .small_button("×")
                    .on_hover_text(tr(zh, "Hide automation lane"))
                    .clicked()
                {
                    if let Some(group) = self.canvas.automation.groups.get_mut(&track.id) {
                        group.addresses.retain(|id| id != address);
                        group.open = !group.addresses.is_empty();
                    }
                    editor.cancel();
                    editor.embedded = None;
                    ui.ctx().request_repaint();
                }
            });
            if let Some(segment) = selected {
                let lane = segment.lane();
                let count = target::shared(lane);
                if matches!(segment.curves, std::borrow::Cow::Owned(_))
                    && let Target::Parameter { parameter, .. } = target
                    && !parameter.points(track).is_empty()
                {
                    tools.label(tr(zh, "Track points")).on_hover_text(tr(
                        zh,
                        "Edits that need a curve override track points in this range.",
                    ));
                }
                if count > 1 {
                    tools
                        .colored_label(
                            theme.warning,
                            format!("{} · {} {}", lane.s.id, count, tr(zh, "linked")),
                        )
                        .on_hover_text(tr(zh, "Editing this source changes all linked instances."));
                }
                tools.menu_button(tr(zh, "Points"), |ui| {
                    editor.embedded = Some((
                        Panel::Arrangement,
                        ui.ctx().viewport_id(),
                        rect.intersect(row.clip),
                    ));
                    if editor.focus != segment.id || editor.multi || editor.automation.is_some() {
                        segment.focus(editor);
                    }
                    if count > 1 && !editor.shared_allowed(doc, lane) {
                        ui.label(tr(zh, "Editing this source changes all linked instances."));
                        if ui.button(tr(zh, "Edit shared source")).clicked() {
                            editor.shared_edit =
                                Some((handoff::project_key(doc), doc.revision, segment.id.clone()));
                            ui.close();
                        }
                        if ui.button(tr(zh, Action::CurveDetach.name())).clicked() {
                            request = editor.command(
                                ui.ctx(),
                                Action::CurveDetach,
                                doc,
                                &mut self.desktop.curves,
                            );
                            ui.close();
                        }
                    } else {
                        if ui.button(tr(zh, "Select all points")).clicked() {
                            segment.focus(editor);
                            editor.selected.insert(
                                lane.s.id.clone(),
                                lane.s.points.iter().map(|p| p.id.clone()).collect(),
                            );
                        }
                        if let Some(picked) = editor.picked
                            && ui.button(tr(zh, "Use picked value")).clicked()
                        {
                            editor.stage(ui.ctx(), doc, Edit::Level(picked.value), settings);
                            request = editor.apply(ui.ctx(), doc);
                            ui.close();
                        }
                        request = editor
                            .point_tools(ui, doc, lane, settings, self.state.beat, zh)
                            .or(request.take());
                    }
                    ui.separator();
                    for s in segments
                        .iter()
                        .filter(|s| matches!(s.curves, std::borrow::Cow::Borrowed(_)))
                    {
                        let i = s.lane().i;
                        let enabled = !self.desktop.workspace.disabled.contains(&Panel::Curves);
                        if ui
                            .add_enabled(
                                enabled,
                                Button::new(format!(
                                    "{} · {} [{:.2}–{:.2}]",
                                    tr(zh, "Open in Curves"),
                                    i.id,
                                    i.start,
                                    i.start + i.length
                                )),
                            )
                            .clicked()
                        {
                            s.focus(editor);
                            editor.embedded = None;
                            advanced = true;
                            ui.close();
                        }
                    }
                });
            } else {
                tools.label(tr(zh, PAGE_UNAVAILABLE));
            }
        }
        if advanced {
            self.focus_automation_panel(Panel::Curves);
            return request;
        }
        if row.ruler.left >= row.ruler.right || row.ruler.visible.start >= row.ruler.visible.end {
            return request;
        }
        let plot = row.ruler.plot(rect.top() + 8., rect.bottom() - 8., None);
        if !plot.rect.is_positive() {
            return request;
        }
        let pressed = ui
            .input(|i| i.pointer.press_origin().or(i.pointer.interact_pos()))
            .and_then(|pos| target::at(project, address, &segments, plot.sample(pos).beat));
        let is_draft = |s: &&target::Segment<'_>| matches!(s.curves, std::borrow::Cow::Owned(_));
        let ordered = segments
            .iter()
            .filter(is_draft)
            .chain(segments.iter().filter(|s| !is_draft(s)));
        for segment in ordered {
            let lane = segment.lane();
            let left = plot.x(lane.i.start).max(plot.rect.left());
            let right = plot.x(lane.end()).min(plot.rect.right());
            if right <= left {
                continue;
            }
            if lane.i.start > 0. && left > plot.rect.left() {
                p.vline(left, plot.rect.y_range(), (1., theme.line));
            }
            let area = Rect::from_x_y_ranges(left..=right, plot.rect.y_range());
            let id = ui.id().with((doc.revision, &segment.id));
            let response = ui.interact(area, id, Sense::click_and_drag());
            let active = response.is_pointer_button_down_on()
                || response.clicked()
                || response.secondary_clicked();
            let owner = pressed == Some(segment.id.as_str());
            let editor = &mut self.curves;
            let allowed = editor.shared_allowed(doc, lane);
            if active && owner && ui.input(|i| i.pointer.any_pressed()) && response.enabled() {
                self.canvas.automation.highlight = Some(address.into());
                segment.focus(editor);
                editor.embedded = Some((
                    Panel::Arrangement,
                    ui.ctx().viewport_id(),
                    rect.intersect(row.clip),
                ));
                if !allowed {
                    editor.message =
                        "Choose Points to edit the shared source or detach this instance.".into();
                }
            }
            let mut submitted = editor.submitted.read(ui.ctx(), doc);
            let Some(lane) = submitted.lane(&segment.curves, &segment.id) else {
                continue;
            };
            if allowed
                && (owner || editor.drag.is_some())
                && let Some(cmd) = editor.interact(&response, plot, lane, doc, settings, row.snap)
            {
                request = Some(cmd);
                submitted = editor.submitted.read(ui.ctx(), doc);
            }
            let Some(lane) = submitted.lane(&segment.curves, &segment.id) else {
                continue;
            };
            let focused = editor.focus == segment.id;
            let color = settings.tint.unwrap_or(theme.accent);
            editor.draw_lane(ui, lane, plot, color, settings, theme, focused);
            if let Some(selection) = editor.drag.as_ref().and_then(|d| d.marquee(id)) {
                theme.outline(&p, selection.intersect(area), 0);
            }
            if let Some(pos) = response.hover_pos() {
                cursor::mark(
                    ui,
                    area,
                    if allowed {
                        settings.tool.cursor()
                    } else {
                        Kind::Forbidden
                    },
                );
                let sample = plot.sample(pos);
                self.canvas
                    .automation_hover(pos, &track.id, address, sample.beat);
                response.on_hover_text(format!(
                    "{} · {}\n{:.4} · {:.4} {}\n{}",
                    track.name,
                    name,
                    sample.beat,
                    lane.native(sample.value),
                    lane.domain.unit,
                    if allowed {
                        address.to_owned()
                    } else {
                        tr(
                            zh,
                            "Choose Points to edit the shared source or detach this instance.",
                        )
                    }
                ));
            }
            if focused && !editor.message.is_empty() {
                p.text(
                    area.left_top(),
                    Align2::LEFT_TOP,
                    tr(zh, &editor.message),
                    FontId::proportional(11.),
                    theme.warning,
                );
            }
        }
        request.filter(|_| ui.is_enabled())
    }
}

impl Editor {
    pub(in crate::curves) fn shared_allowed(&self, doc: &Document, lane: Lane<'_>) -> bool {
        target::shared(lane) < 2
            || self.shared_edit.as_ref().is_some_and(|(project, rev, id)| {
                *project == handoff::project_key(doc) && *rev == doc.revision && *id == lane.i.id
            })
    }
}
