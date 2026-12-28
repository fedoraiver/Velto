use super::{theme::Theme, tr};
use egui::*;
use serde_json::{Value, json};
use velto_protocol::{Document, Status, command};

#[derive(Default)]
pub struct Draft {
    text: String,
    base: u64,
    pub dirty: bool,
}
impl Draft {
    pub fn update(&mut self, doc: &Document) {
        if !self.dirty || self.text == doc.source {
            self.reset(doc);
        }
    }
    fn reset(&mut self, doc: &Document) {
        self.text.clone_from(&doc.source);
        self.base = doc.revision;
        self.dirty = false;
    }
    pub fn draw(&mut self, ui: &mut Ui, doc: &Document, zh: bool, theme: &Theme) -> Option<Value> {
        let t = |key: &str| tr(zh, key);
        let mut request = None;
        let conflict = self.base != doc.revision;
        ui.horizontal(|ui| {
            if ui
                .add_enabled(
                    self.dirty && !conflict,
                    Button::new(t("Save project")).fill(theme.accent),
                )
                .clicked()
            {
                request = Some(json!({"op":"apply","revision":self.base,"source":self.text}));
            }
            if ui.button(t("Validate")).clicked() {
                request = Some(json!({"op":"validate","source":self.text}));
            }
            if ui
                .add_enabled(self.dirty, Button::new(t("Discard draft and reload")))
                .clicked()
            {
                self.reset(doc);
            }
            if conflict {
                ui.colored_label(
                    theme.warning,
                    t("Project changed. Copy your edits before reloading and merging."),
                );
            } else {
                ui.colored_label(
                    theme.muted,
                    format!(
                        "UTF-8    {} {}    {}",
                        self.text.lines().count(),
                        t("lines"),
                        if self.dirty { t("Unsaved") } else { t("Saved") }
                    ),
                );
            }
        });
        ScrollArea::both().id_salt("source").show(ui, |ui| {
            let r = ui.add(
                TextEdit::multiline(&mut self.text)
                    .code_editor()
                    .desired_width(ui.available_width())
                    .desired_rows(8),
            );
            if r.changed() {
                self.dirty = self.text != doc.source;
                if !self.dirty {
                    self.base = doc.revision;
                }
            }
        });
        request
    }
}

#[derive(Default)]
pub struct Palette {
    pub tools: Vec<Value>,
    index: usize,
    args: String,
    initialized: bool,
    pub output: String,
    error: String,
}

fn template(tool: &Value, doc: &Document, state: &Status) -> Value {
    let schema = &tool["inputSchema"];
    let mut args = json!({});
    if let Some(props) = schema["properties"].as_object() {
        for (key, desc) in props {
            if !schema["required"]
                .as_array()
                .is_some_and(|v| v.iter().any(|x| x == key))
            {
                continue;
            }
            args[key] = match key.as_str() {
                "revision" => json!(doc.revision),
                "track" => json!(state.track.as_deref().unwrap_or("")),
                "clip" => json!(state.clip.as_deref().unwrap_or("")),
                "source" => json!(doc.source),
                "tempo" => json!(doc.project.as_ref().map_or(120., |p| p.tempo)),
                "address" => json!(
                    velto_protocol::parameters::Parameter::Gain
                        .address(state.track.as_deref().unwrap_or(""))
                ),
                "value" if tool["name"] == "set_parameter" => json!(0.),
                "beat" => json!(state.beat),
                "enabled" => json!(!state.looping),
                "settings" if tool["name"] == "configure_audio" => json!(state.devices.settings),
                "outputs" if tool["name"] == "queue_exports" => json!([{"path":"mix.wav"}]),
                _ if desc["enum"].is_array() => desc["enum"][0].clone(),
                _ => match desc["type"].as_str() {
                    Some("boolean") => json!(false),
                    Some("number" | "integer") => json!(0),
                    Some("array") => json!([]),
                    Some("object") => json!({}),
                    _ => json!(""),
                },
            };
        }
    }
    if let Some(track) = doc.project.as_ref().and_then(|p| {
        p.tracks
            .iter()
            .find(|t| Some(&t.id) == state.track.as_ref())
    }) {
        match tool["name"].as_str() {
            Some("set_track") => args["gain"] = json!(track.gain_db),
            Some("set_key_map") => args["map"] = json!(track.key_maps.track),
            Some("set_parameter") => args["value"] = json!(track.gain_db),
            Some("edit_automation") => {
                args["beat"] = json!(state.beat);
                args["value"] = velto_protocol::parameters::Parameter::Gain.at(track, state.beat);
            }
            _ => {}
        }
    }
    args
}
impl Palette {
    fn request(&self) -> Result<Value, String> {
        let op = self
            .tools
            .get(self.index)
            .and_then(|t| t["name"].as_str())
            .ok_or("Unknown operation")?;
        let args = serde_json::from_str(&self.args).map_err(|e| e.to_string())?;
        command(op, args).map_err(str::to_owned)
    }
    pub fn draw(
        &mut self,
        ui: &mut Ui,
        doc: &Document,
        state: &Status,
        zh: bool,
        theme: &Theme,
    ) -> Option<Value> {
        let t = |key: &str| tr(zh, key);
        if self.tools.is_empty() {
            return None;
        }
        self.index = self.index.min(self.tools.len() - 1);
        let mut request = None;
        let old = self.index;
        ui.horizontal(|ui| {
            ComboBox::from_id_salt("tool")
                .width(136.)
                .selected_text(self.tools[old]["name"].as_str().unwrap_or_default())
                .show_ui(ui, |ui| {
                    for (i, t) in self.tools.iter().enumerate() {
                        ui.selectable_value(
                            &mut self.index,
                            i,
                            t["name"].as_str().unwrap_or_default(),
                        );
                    }
                });
            let tool = &self.tools[self.index];
            if ui.button(t("Load current values")).clicked()
                || old != self.index
                || !self.initialized
            {
                self.initialized = true;
                self.args = serde_json::to_string_pretty(&template(tool, doc, state)).unwrap();
                if tool["name"] == "set_settings" {
                    self.args = json!({"language":if zh{"zh"}else{"en"}}).to_string();
                }
                self.error.clear();
            }
            if ui
                .add(
                    Button::new(t("Run"))
                        .fill(theme.accent)
                        .min_size(vec2(58., 24.)),
                )
                .clicked()
            {
                match self.request() {
                    Ok(r) => {
                        self.error.clear();
                        request = Some(r);
                    }
                    Err(e) => self.error = e,
                }
            }
            let desc = tool["description"].as_str().unwrap_or_default();
            ui.add(Label::new(RichText::new(desc).color(theme.muted)).truncate())
                .on_hover_text(desc);
        });
        if !self.error.is_empty() {
            ui.colored_label(theme.warning, &self.error);
        }
        let details = serde_json::to_string_pretty(&self.tools[self.index]["inputSchema"]).unwrap();
        ui.columns(3, |cols| {
            cols[0].label(RichText::new(t("Arguments  /  JSON")).color(theme.muted));
            ScrollArea::vertical()
                .id_salt("args")
                .show(&mut cols[0], |ui| {
                    ui.add(
                        egui::TextEdit::multiline(&mut self.args)
                            .code_editor()
                            .desired_width(ui.available_width())
                            .desired_rows(6),
                    );
                });
            cols[1].label(RichText::new(t("Operation  /  JSON Schema")).color(theme.muted));
            ScrollArea::both()
                .id_salt("schema")
                .show(&mut cols[1], |ui| {
                    ui.monospace(details);
                });
            cols[2].horizontal(|ui| {
                ui.label(RichText::new(t("Result")).color(theme.muted));
                if ui.small_button(t("Copy JSON")).clicked() {
                    ui.ctx().copy_text(self.output.clone());
                }
            });
            ScrollArea::both()
                .id_salt("result")
                .show(&mut cols[2], |ui| {
                    ui.monospace(&self.output);
                });
        });
        request
    }
}

#[cfg(test)]
#[path = "live_tests.rs"]
pub(crate) mod live_tests;
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn palette_uses_server_catalog_and_preserves_arbitrary_parameters() {
        let mut p = Palette {
            tools: vec![json!({"name":"future_op"})],
            args: r#"{"nested":{"id":"x"}}"#.into(),
            ..Default::default()
        };
        assert_eq!(
            p.request().unwrap(),
            json!({"op":"future_op","nested":{"id":"x"}})
        );
        p.args = r#"{"op":"play"}"#.into();
        assert!(p.request().is_err());
    }
    #[test]
    fn remote_changes_keep_unsaved_text_bound_to_its_base_version() {
        let mut draft = Draft {
            base: 2,
            text: "local edit".into(),
            dirty: true,
        };
        let mut doc = Document {
            file: "x".into(),
            revision: 3,
            project: None,
            source: "disk".into(),
            error: None,
        };
        draft.update(&doc);
        assert_eq!(draft.base, 2);
        assert_eq!(draft.text, "local edit");
        doc.source = "local edit".into();
        draft.update(&doc);
        assert_eq!(draft.base, 3);
        assert!(!draft.dirty);
    }
}
