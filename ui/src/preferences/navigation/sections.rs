use super::*;

#[derive(Clone, Copy)]
pub(super) struct Highlight {
    target: &'static str,
    first_frame: bool,
    strength: f32,
}

impl Highlight {
    fn at(self, names: &[&str]) -> bool {
        names.contains(&self.target)
    }
}

impl State {
    fn highlight(&mut self, ui: &Ui) -> Option<Highlight> {
        let destination = self.destination.as_mut()?;
        let now = ui.input(|i| i.time);
        // A specific action scrolls the keyboard editor to its own search field.
        let first_frame = destination.started.is_none() && !destination.action;
        let age = now - *destination.started.get_or_insert(now);
        if age >= 2. {
            return None;
        }
        let animated = ui.style().animation_time > 0.;
        let strength = if animated && age >= 1.5 {
            ui.ctx().request_repaint();
            ((2. - age) * 2.) as f32
        } else {
            let until = if animated { 1.5 } else { 2. };
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_secs_f64(until - age));
            1.
        };
        Some(Highlight {
            target: destination.target,
            first_frame,
            strength,
        })
    }
}

/// Keep a constant frame width so the outline never shifts the controls.
pub(super) fn card<R>(
    ui: &mut Ui,
    highlight: Option<Highlight>,
    contents: impl FnOnce(&mut Ui) -> R,
) -> R {
    let style = ui.visuals();
    let border = style.window_stroke.color;
    let color = highlight.map_or(border, |h| {
        border.lerp_to_gamma(style.hyperlink_color, h.strength)
    });
    let response = Frame::new()
        .fill(style.panel_fill)
        .stroke(Stroke::new(1., color))
        .corner_radius(9)
        .inner_margin(if ui.available_width() < 400. { 7 } else { 12 })
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            contents(ui)
        });
    if let Some(h) = highlight.filter(|h| h.first_frame) {
        if h.at(&[
            "History storage",
            "Jobs and logs",
            "Participants in this session",
            "Monitor through track",
            "Dragging notes and clips",
        ]) {
            let rect = response.response.rect;
            ui.scroll_to_rect(
                Rect::from_two_pos(rect.left_bottom(), rect.left_bottom()),
                Some(Align::Max),
            );
        } else {
            response.response.scroll_to_me(Some(Align::Min));
        }
    }
    response.inner
}

fn open_header(ui: &Ui, highlight: Option<Highlight>, salt: &str) {
    if highlight.is_some_and(|h| h.first_frame) {
        // egui 0.36's CollapsingHeader derives its ID inside a vertical
        // child. Mirror that scope without allocating an extra widget.
        let column = ui.id().with(IdSalt::new("child"));
        expand(ui.ctx(), column.with(IdSalt::new(salt)));
    }
}

impl Preferences {
    pub(super) fn page_contents(
        &mut self,
        ui: &mut Ui,
        d: &mut Desktop,
        extensions: &mut Extensions,
        state: &velto_protocol::Status,
        document: Option<&velto_protocol::Document>,
        connected: bool,
    ) -> Option<Value> {
        let zh = self.zh;
        let t = |s| tr(zh, s);
        let project = document.and_then(|doc| doc.project.as_ref());
        if matches!(self.page, KEYBOARD | MOUSE) {
            self.input(ui, d, extensions, project);
            return None;
        }
        let focus = self.navigation.highlight(ui);
        let at = |labels: &[&str]| focus.filter(|h| h.at(labels));
        let mut request = None;
        match self.page {
            0 => {
                ui.heading(t("Language and notifications"));
                card(ui, at(&["Language"]), |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.strong(t("Language"));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let language = |zh| if zh { tr(true, "Simplified Chinese") } else { "English".to_owned() };
                            let combo = ComboBox::from_id_salt("language").selected_text(language(zh));
                            widgets::dropdown(ui, combo, |ui| {
                                for select in [false, true] {
                                    if ui.selectable_label(select == zh, language(select)).clicked() && select != zh {
                                        request = Some(json!({"op":"set_settings","language":if select{"zh"}else{"en"}}));
                                    }
                                }
                            });
                        });
                    });
                });
                card(ui, at(&["Notification duration (seconds)"]), |ui| {
                    catalog::page_rows(ui, d, 0, zh)
                });
                ui.heading(t("Local settings file"));
                card(ui, at(&["Local settings file"]), |ui| {
                    ui.add(
                        Label::new(RichText::new(widgets::display_path(&self.file)).monospace())
                            .wrap(),
                    );
                    if ui.button(t("Copy path")).clicked() {
                        ui.ctx().copy_text(self.file.clone());
                    }
                    if let Some(error) = &self.error {
                        ui.colored_label(d.theme.warning, error);
                    }
                    ui.weak(t(
                        "Preferences save automatically. Commit project edits explicitly.",
                    ));
                });
            }
            1 => {
                let piano = at(&["Piano roll scale"]);
                let title = at(&["Title bar"]);
                card(ui, piano.or(title), |ui| {
                    let label = t("Piano roll scale");
                    open_header(ui, piano, &label);
                    ui.collapsing(label, |ui| d.piano_scale.editor(ui, zh));
                    open_header(ui, title, &t("Title bar"));
                    d.titlebar.ui(ui, zh);
                });
                card(
                    ui,
                    focus.filter(|h| !h.at(&["Piano roll scale", "Title bar"])),
                    |ui| {
                        self.appearance.draw(ui, &mut d.theme, &d.panels, zh);
                    },
                );
            }
            3 => {
                ui.heading(t("Workspace"));
                card(ui, at(&["Workspace"]), |ui| {
                    ui.weak(t("Drag a tab to dock it. Double-click to detach. Close its window to dock again."));
                    if ui.button(t("Reset workspace")).clicked() {
                        self.navigation.reset = Some(reset::Scope::Workspace);
                    }
                });
                ui.heading(t("Toolbar"));
                card(ui, at(&["Toolbar"]), |ui| self.toolbar(ui, d));
            }
            AUDIO_DEVICES | MIDI_PORTS if !connected => {
                card(ui, focus, |ui| {
                    ui.weak(t("Reconnect to the engine to use device controls."));
                });
            }
            AUDIO_DEVICES => {
                request = card(ui, focus, |ui| self.devices.draw(ui, state, project, zh));
            }
            MIDI_PORTS => {
                if let Some(status) = &self.retrospective_midi {
                    request = card(ui, at(&["Retrospective MIDI"]), |ui| {
                        self.recall_controls.settings(ui, status, zh)
                    });
                }
                card(ui, at(&["MIDI Learn"]), |ui| {
                    self.learn.draw(ui, d, extensions, project, &self.ports, zh)
                });
                ui.heading(t("MIDI ports"));
                card(ui, at(&["MIDI ports"]), |ui| {
                    self.ports.picker(ui, project, zh)
                });
            }
            7 => {
                card(ui, at(&["Plug-ins"]), |ui| catalog::page_rows(ui, d, 7, zh));
                let formats = at(&["Group plug-in formats"]);
                card(ui, formats.or(at(&["Format priority"])), |ui| {
                    open_header(ui, formats, "plugin-products");
                    self.plugins.product_settings(ui, d, zh);
                });
                request = card(ui, at(&["Plug-in search folders"]), |ui| {
                    self.plugins.draw(ui, zh)
                });
                #[cfg(all(windows, target_arch = "x86_64"))]
                if request.is_none() {
                    request = card(ui, at(&["Trusted local plug-ins"]), |ui| {
                        self.plugin_trust.draw(ui, zh)
                    });
                }
            }
            5 => request = card(ui, focus, |ui| extensions.settings(ui, d, zh)),
            HISTORY_SETTINGS => {
                ui.heading(t("Backups"));
                request = card(ui, at(&["Automatic backups"]), |ui| {
                    self.backup_controls(ui)
                });
                ui.heading(t("History"));
                card(ui, at(&["History retention", "History storage"]), |ui| {
                    self.history_controls(ui, &mut d.history);
                });
            }
            11 => {
                request = card(ui, focus, |ui| {
                    open_header(ui, at(&["Package media links"]), &t("Package media links"));
                    self.packages.show(ui, document, zh)
                });
            }
            9 | 10 => {
                request = card(ui, focus, |ui| match document {
                    Some(doc) if self.page == 9 => self.sessions.show(ui, doc, zh),
                    Some(doc) if connected => {
                        self.collaboration.show_with_status(ui, doc, zh, state)
                    }
                    _ => {
                        ui.weak(t("Open a connected project to use these settings."));
                        None
                    }
                });
            }
            _ => self.change_page(0),
        }
        request
    }

    pub(in crate::preferences) fn input(
        &mut self,
        ui: &mut Ui,
        d: &mut Desktop,
        extensions: &mut Extensions,
        project: Option<&velto_protocol::Project>,
    ) {
        let zh = self.zh;
        let t = |s| tr(zh, s);
        let focus = self.navigation.highlight(ui);
        let at = |name| focus.filter(|h| h.target == name);
        let presets = at("Keyboard presets");
        card(ui, presets, |ui| {
            open_header(ui, presets, "shortcut-presets");
            self.keyboard
                .draw_presets(ui, d, zh, extensions, self.page == MOUSE);
            ui.horizontal_wrapped(|ui| {
                for (page, label) in [(KEYBOARD, "Keyboard & Layers"), (MOUSE, "Mouse")] {
                    if ui.selectable_label(self.page == page, t(label)).clicked() {
                        self.change_page(page);
                    }
                }
                if ui.button(t("MIDI Learn")).clicked() {
                    self.change_page(MIDI_PORTS);
                }
            });
        });
        match self.page {
            KEYBOARD => {
                self.keyboard.destinations = self.ports.choices(project, zh);
                let bindings = at("All bindings");
                card(ui, bindings.or(at("Keyboard & Layers")), |ui| {
                    self.keyboard.draw(ui, d, zh, extensions)
                });
            }
            MOUSE => {
                card(ui, at("Mouse").or(at("Dragging notes and clips")), |ui| {
                    catalog::page_rows(ui, d, MOUSE, zh);
                    ui.separator();
                    d.gestures.drag_controls(ui, zh);
                });
                let zoom = at("Zoom and pan gestures");
                card(ui, zoom, |ui| {
                    open_header(ui, zoom, &t("Zoom and pan gestures"));
                    crate::zoom_bindings::editor(ui, d, zh);
                });
                card(ui, at("Mouse bindings"), |ui| {
                    self.keyboard.draw_mouse(ui, d, zh, extensions)
                });
            }
            _ => {}
        }
    }

    fn toolbar(&mut self, ui: &mut Ui, d: &mut Desktop) {
        let zh = self.zh;
        let t = |s| tr(zh, s);
        if ui.button(t("Reset toolbar")).clicked() {
            self.navigation.reset = Some(reset::Scope::Toolbar);
        }
        for (i, action) in d.toolbar.clone().into_iter().enumerate() {
            ui.horizontal(|ui| {
                if ui.add_enabled(i > 0, Button::new("↑")).clicked() {
                    d.toolbar.swap(i, i - 1);
                }
                if ui
                    .add_enabled(i + 1 < d.toolbar.len(), Button::new("↓"))
                    .clicked()
                {
                    d.toolbar.swap(i, i + 1);
                }
                if ui.small_button("×").clicked() {
                    d.toolbar.remove(i);
                }
                ui.label(t(action.name()));
            });
        }
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            for &(action, name, _) in actions::CATALOG {
                if !d.toolbar.contains(&action) && ui.button(format!("+ {}", t(name))).clicked() {
                    d.toolbar.push(action);
                }
            }
        });
    }
}
