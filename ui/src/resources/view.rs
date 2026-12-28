use super::*;
use velto_protocol::Project;

impl Resource {
    pub(super) fn kind_name(&self, zh: bool) -> String {
        tr(
            zh,
            match self.kind.as_str() {
                "pattern" => "Pattern",
                "plugin_state" => "Plugin state",
                "media" => "Media",
                "curve_source" => "Curve source",
                other => return other.to_owned(),
            },
        )
    }

    fn usage(&self, zh: bool) -> String {
        match self.users {
            0 => format!("0 · {}", tr(zh, "Unused")),
            1 => "1".into(),
            n => format!("{n} · {}", tr(zh, "Shared")),
        }
    }
}

impl Manager {
    pub(super) fn browser(
        &mut self,
        ui: &mut Ui,
        project: &Project,
        status: &Status,
        zh: bool,
        can_preview: bool,
    ) -> Option<Value> {
        let text = |key| tr(zh, key);
        if let Some(receipt) = &self.receipt {
            receipt.draw(ui, zh);
        }
        if let Some(item) = self.page.as_ref().and_then(|page| {
            page.resources
                .iter()
                .find(|item| item.resource.id == self.selected.id)
        }) {
            if ui.button(text("Back to resources")).clicked() {
                self.selected = Selection::default();
                self.error = None;
                return None;
            }
            ui.strong(&item.resource.name);
            ui.weak(&item.resource.id);
            return if self.selected.find_users {
                item.users(ui, zh)
            } else {
                self.selected.reuse(ui, item, project, self.revision, zh)
            };
        }
        let mut request = None;
        ui.horizontal_wrapped(|ui| {
            let filter = ui.checkbox(&mut self.unused, text("Show Unused")).changed();
            if ui.button(text("Refresh")).clicked() || filter {
                request = Some(self.list(0));
            }
            if let Some(page) = &self.page {
                let end = page.offset + page.resources.len();
                if page.total > PAGE_SIZE {
                    if ui
                        .add_enabled(page.offset > 0, Button::new(text("Previous")))
                        .clicked()
                    {
                        request = Some(self.list(page.offset.saturating_sub(PAGE_SIZE)));
                    }
                    ui.label(format!("{}–{end} / {}", page.offset + 1, page.total));
                    if ui
                        .add_enabled(end < page.total, Button::new(text("Next")))
                        .clicked()
                    {
                        request = Some(self.list(end));
                    }
                } else {
                    ui.weak(format!("{} · {}", text("Resources"), page.total));
                }
                if ui
                    .add_enabled(can_preview, Button::new(text("Purge Unused Data…")))
                    .on_disabled_hover_text(text("Purge preview unavailable on this engine"))
                    .on_hover_text(text("Preview the entire project before confirming"))
                    .clicked()
                {
                    request = Some(Preview::request(self.revision, false, false));
                }
            }
        });
        let Some(page) = &self.page else {
            return request;
        };
        if page.resources.is_empty() {
            ui.weak(text("No matching resources"));
            return request;
        }
        ui.separator();
        Grid::new("resources")
            .striped(true)
            .spacing([12., 5.])
            .show(ui, |ui| {
                for label in ["Name", "Type", "Users", "Size", "Protection"] {
                    ui.strong(text(label));
                }
                ui.end_row();
                for item in &page.resources {
                    let r = &item.resource;
                    ui.label(&r.name).on_hover_text(&r.id);
                    ui.label(r.kind_name(zh));
                    ui.label(r.usage(zh));
                    ui.label(format!("{} B", r.size_bytes))
                        .on_hover_text(text("Logical size may include shared data"));
                    let mut protected = r.protected;
                    if ui.checkbox(&mut protected, text("Protected")).changed() {
                        request = Some(json!({"op":"protect_resource","revision":self.revision,
                        "id":r.id,"protected":protected}));
                    }
                    let find = ui.small_button(text("Find Users")).clicked();
                    let reusable = matches!(r.kind.as_str(), "pattern" | "plugin_state" | "media")
                        || (r.kind == "curve_source" && !r.in_source);
                    if ui
                        .add_enabled(reusable, Button::new(text("Reuse…")).small())
                        .clicked()
                        || find
                    {
                        self.selected = Selection {
                            id: r.id.clone(),
                            version: item.version.clone(),
                            track: status
                                .track
                                .clone()
                                .or_else(|| project.tracks.first().map(|t| t.id.clone()))
                                .unwrap_or_default(),
                            start: status.beat,
                            find_users: find,
                            ..Default::default()
                        };
                    }
                    ui.end_row();
                }
            });
        request
    }
}

impl Item {
    fn users(&self, ui: &mut Ui, zh: bool) -> Option<Value> {
        let text = |key| tr(zh, key);
        ui.label(format!("{} · {}", text("Users"), self.resource.usage(zh)));
        if self.references.is_empty() {
            ui.weak(text("History and backups do not count as current users."));
        }
        let mut request = None;
        for reference in &self.references {
            ui.horizontal_wrapped(|ui| {
                if let (Some(track), Some(clip)) =
                    (reference["track"].as_str(), reference["clip"].as_str())
                    && ui.button(format!("{track} / {clip}")).clicked()
                {
                    request = Some(json!({"op":"select","track":track,"clip":clip}));
                }
                for field in ["instance", "target"] {
                    if let Some(value) = reference[field].as_str() {
                        ui.label(value);
                    }
                }
                for (field, key) in [("start", "Beat"), ("line", "Line")] {
                    if reference[field].is_number() {
                        ui.weak(format!("{} {}", text(key), reference[field]));
                    }
                }
            });
        }
        request
    }
}

impl Selection {
    fn reuse(
        &mut self,
        ui: &mut Ui,
        item: &Item,
        project: &Project,
        revision: u64,
        zh: bool,
    ) -> Option<Value> {
        let text = |key| tr(zh, key);
        if item.versions.len() > 1 && !item.resource.in_source {
            ComboBox::from_label(text("Version"))
                .selected_text(&self.version)
                .show_ui(ui, |ui| {
                    for version in &item.versions {
                        ui.selectable_value(&mut self.version, version.clone(), version);
                    }
                });
        }
        let mut request = json!({"op":"reuse_resource","revision":revision,"id":self.id});
        if self.version != item.version {
            request["version"] = json!(self.version);
        }
        if matches!(item.resource.kind.as_str(), "media" | "curve_source")
            && !item.resource.in_source
            && ui.button(text("Restore definition")).clicked()
        {
            return Some(request);
        }
        let ready = match item.resource.kind.as_str() {
            "pattern" | "media" => {
                ComboBox::from_label(text("Track"))
                    .selected_text(&self.track)
                    .show_ui(ui, |ui| {
                        for t in &project.tracks {
                            ui.selectable_value(
                                &mut self.track,
                                t.id.clone(),
                                format!("{} · {}", t.name, t.id),
                            );
                        }
                    });
                ui.horizontal(|ui| {
                    ui.label(text("Start (beats)"));
                    ui.add(
                        DragValue::new(&mut self.start)
                            .speed(0.1)
                            .range(0.0..=project.beats()),
                    );
                });
                request["track"] = json!(self.track);
                request["start"] = json!(self.start);
                !self.track.is_empty() && self.start < project.beats()
            }
            "plugin_state" => {
                ui.weak(text(
                    "Create an offline placeholder without loading the plugin.",
                ));
                ui.add(TextEdit::singleline(&mut self.instance).hint_text(text("New instance ID")));
                request["instance"] = json!(self.instance.trim());
                velto_protocol::identifier(self.instance.trim())
            }
            "curve_source" => return None,
            _ => false,
        };
        ui.add_enabled(ready, Button::new(text("Reuse")))
            .clicked()
            .then_some(request)
    }
}
