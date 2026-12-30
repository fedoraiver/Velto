use super::*;

impl Session {
    pub(super) fn tools(&mut self, ui: &mut Ui, snap: &Snapshot, project: &Project, zh: bool) {
        let t = |key: &str| tr(zh, key);
        if self.canvas.grouping {
            ui.horizontal_wrapped(|ui| {
                ui.label(format!(
                    "{} · {}",
                    t("Select modules"),
                    self.canvas.marked.len()
                ));
                if ui.button(t("Create group")).clicked() {
                    match self.draft.group(snap, &self.canvas.marked) {
                        Ok(id) => {
                            self.canvas.select(id);
                            self.canvas.grouping = false;
                            self.canvas.marked.clear();
                            self.error = None;
                        }
                        Err(error) => self.error = Some(error),
                    }
                }
                if ui.button(t("Cancel")).clicked() {
                    self.canvas.marked.clear();
                    self.canvas.grouping = false;
                    self.error = None;
                }
            });
            return;
        }
        ui.horizontal_wrapped(|ui| {
            let selection = self.canvas.selected.clone().unwrap_or_default();
            let wire = self
                .draft
                .graph
                .edges
                .iter()
                .find(|e| e.id == selection)
                .map(|e| e.id.clone());
            let effect = self
                .draft
                .graph
                .nodes
                .iter()
                .any(|n| n.id == selection && n.kind == Kind::Effect);
            ui.menu_button(t("Add in series"), |ui| {
                self.pick(ui, snap, zh, Insert::Serial(wire))
            })
            .response
            .on_hover_text(t(
                "Insert on the selected cable or at the end. Instruments go first.",
            ));
            ui.add_enabled_ui(effect, |ui| {
                ui.menu_button(t("Add in parallel"), |ui| {
                    self.pick(ui, snap, zh, Insert::Parallel(selection))
                });
            })
            .response
            .on_disabled_hover_text(t("Select a connected effect for the parallel branch."));
            ui.menu_button(t("Add unconnected"), |ui| {
                for (kind, label) in [(Kind::Split, "Signal split"), (Kind::Merge, "Signal merge")]
                {
                    if ui
                        .add_enabled(
                            self.draft.graph.nodes.len() < velto_protocol::network::MAX_NODES,
                            Button::new(t(label)),
                        )
                        .clicked()
                    {
                        self.canvas.select(self.draft.junction(snap, kind));
                        self.error = None;
                        ui.close();
                    }
                }
                ui.separator();
                self.pick(ui, snap, zh, Insert::Loose);
            });
            if !self.draft.saved() && self.draft.graph.nodes.is_empty() && !snap.chains.is_empty() {
                ui.menu_button(t("Reuse chain"), |ui| {
                    ui.weak(t(
                        "Copies routing, groups and pinned plug-ins with new instances.",
                    ));
                    for chain in &snap.chains {
                        let label =
                            format!("{} · {}", track_title(project, &chain.source), chain.id);
                        if ui.button(label).clicked() {
                            self.error = self.draft.template(snap, chain).err();
                            if self.error.is_none() {
                                self.canvas = Canvas::default();
                            }
                            ui.close();
                        }
                    }
                });
            }
            if ui.button(t("Group modules")).clicked() {
                self.canvas.grouping = true;
                self.canvas.armed = None;
                self.canvas.selected = None;
            }
            if !self.draft.graph.groups.is_empty() {
                ui.menu_button(t("Module groups"), |ui| {
                    for group in &self.draft.graph.groups {
                        if ui
                            .button(format!("{} · {}", group.name, group.id))
                            .clicked()
                        {
                            self.canvas.select(group.id.clone());
                            ui.close();
                        }
                    }
                });
            }
            if ui.button(t("Auto arrange")).clicked() {
                self.canvas.arrange();
                crate::zoom::queue(ui.ctx(), "network", crate::zoom::Command::Fit);
            }
        });
        self.inspector(ui, zh);
    }

    fn pick(&mut self, ui: &mut Ui, snap: &Snapshot, zh: bool, how: Insert) {
        if let Some(node) = catalog::picker(ui, zh, &mut self.query, &mut self.draft, snap, &how) {
            let id = node.id.clone();
            self.error = self.draft.add(snap, node, how).err();
            if self.error.is_none() {
                self.canvas.select(id);
            }
        }
    }

    fn inspector(&mut self, ui: &mut Ui, zh: bool) {
        let t = |key: &str| tr(zh, key);
        ui.horizontal_wrapped(|ui| {
            if !self.draft.graph.edges.is_empty() {
                ui.menu_button(t("Cables"), |ui| {
                    for edge in &self.draft.graph.edges {
                        let label = format!("{} → {} · {}", edge.from, edge.to, edge.id);
                        if ui
                            .selectable_label(
                                self.canvas.selected.as_ref() == Some(&edge.id),
                                label,
                            )
                            .clicked()
                        {
                            self.canvas.select(edge.id.clone());
                            ui.close();
                        }
                    }
                });
            }
            if let Some(from) = &self.canvas.armed {
                ui.label(format!("{} → …", from));
                if ui.button(t("Cancel connection")).clicked() {
                    self.canvas.armed = None;
                }
                return;
            }
            let id = self.canvas.selected.clone().unwrap_or_default();
            let g = &mut self.draft.graph;
            let delete = if let Some(node) = g.nodes.iter_mut().find(|n| n.id == id) {
                ui.label(id.as_str());
                widgets::text_field(
                    ui,
                    TextEdit::singleline(&mut node.name)
                        .id_salt((&id, "name"))
                        .desired_width(146.),
                );
                if let Some(device) = &mut node.device {
                    ui.checkbox(&mut device.bypassed, t("Bypass"))
                        .on_hover_text(format!(
                            "{} · {}\n{}",
                            device.instance_id,
                            device.class_id,
                            device.fingerprint.as_deref().unwrap_or_default()
                        ));
                }
                ui.button(t("Delete module")).clicked()
            } else if let Some(group) = g.groups.iter_mut().find(|m| m.id == id) {
                ui.label(id.as_str());
                widgets::text_field(
                    ui,
                    TextEdit::singleline(&mut group.name)
                        .id_salt((&id, "group"))
                        .desired_width(146.),
                );
                let label = if self.canvas.folded.contains(&id) {
                    "Expand group"
                } else {
                    "Collapse group"
                };
                if ui.button(t(label)).clicked() {
                    self.canvas.fold(&id);
                }
                ui.button(t("Ungroup")).clicked()
            } else if let Some(edge) = g.edges.iter().find(|e| e.id == id) {
                ui.label(format!("{} → {} · {}", edge.from, edge.to, edge.id));
                ui.button(t("Delete cable")).clicked()
            } else {
                ui.weak(t(
                    "Drag an output to an input. Select a cable at its midpoint.",
                ));
                false
            };
            if delete {
                self.draft.delete(&id);
                self.canvas.folded.remove(&id);
                self.canvas.selected = None;
                self.error = None;
            }
        });
    }
}
