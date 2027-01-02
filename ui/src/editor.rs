mod language;
mod readable;
pub(crate) use language::source_preview;

use super::{theme::Theme, tr, zoom};
use egui::*;
use serde_json::{Value, json};
use velto_protocol::{Document, Status, command};

#[derive(Default)]
pub struct Draft {
    text: String,
    base: u64,
    pub dirty: bool,
    raw: bool,
    font_view: Option<zoom::Axis>,
    scroll: Vec2,
    readable: readable::View,
    jump: Option<(&'static str, String)>,
    missing_declaration: bool,
    language: language::Service,
}
impl Draft {
    pub(crate) fn local_source(&self) -> Option<(u64, &str)> {
        self.dirty.then_some((self.base, self.text.as_str()))
    }

    pub fn update(&mut self, doc: &Document) {
        self.readable.update(doc);
        if !self.dirty || self.text == doc.source {
            self.reset(doc);
        }
    }
    fn reset(&mut self, doc: &Document) {
        if self.text != doc.source {
            self.text.clone_from(&doc.source);
            self.language.changed();
        }
        self.base = doc.revision;
        self.dirty = false;
        self.missing_declaration = false;
    }
    fn edited(&mut self, doc: &Document) {
        self.missing_declaration = false;
        self.dirty = self.text != doc.source;
        if !self.dirty {
            self.base = doc.revision;
        }
        self.language.changed();
    }

    fn source_font(&mut self, ui: &mut Ui, theme: &Theme) -> FontId {
        let mut font = TextStyle::Monospace.resolve(ui.style());
        let body = ui.available_rect_before_wrap().intersect(ui.clip_rect());
        // Express the visible span as the inverse font multiplier. The
        // readability limits are in logical points, before interface zoom.
        let min_visible = font.size / 64.;
        let total = font.size / 8.;
        let mut x = zoom::Axis {
            total,
            visible: self
                .font_view
                .map_or(1., |v| v.visible)
                .clamp(min_visible, total),
            offset: 0.,
            min_visible,
            default_visible: 1.,
        };
        if body.is_positive() {
            let mut y = x;
            zoom::navigate(
                ui,
                Id::new("source-zoom"),
                "source",
                body,
                &mut x,
                &mut y,
                zoom::Kind::Font,
                None,
                theme,
            );
        }
        self.font_view = Some(x);
        font.size *= x.default_visible / x.visible;
        font
    }

    pub fn draw(&mut self, ui: &mut Ui, doc: &Document, zh: bool, theme: &Theme) -> Option<Value> {
        let t = |key: &str| tr(zh, key);
        let conflict = self.base != doc.revision;
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.raw, false, t("Readable view"));
            ui.selectable_value(&mut self.raw, true, t("Raw source"));
            if !self.raw && doc.project.is_some() {
                ui.weak(t("Last valid project"));
                if self.dirty {
                    ui.colored_label(theme.warning, t("Unsaved draft excluded"));
                }
            }
        });
        if conflict {
            ui.colored_label(
                theme.warning,
                t("Project changed. Copy your edits before reloading and merging."),
            );
        }
        if let Some(error) = &doc.error {
            ui.colored_label(theme.warning, error);
        }
        if !self.raw {
            self.missing_declaration = false;
            let clean = !self.dirty && !conflict && doc.error.is_none();
            match self.readable.show(ui, doc, zh, theme, clean) {
                Some(readable::Action::Jump(kind, id)) => {
                    self.raw = true;
                    self.jump = Some((kind, id));
                    ui.ctx().request_repaint();
                }
                Some(readable::Action::Annotate(instance)) => {
                    return Some(json!({"op":"edit_plugin_device","revision":doc.revision,
                        "action":"annotate","instance":instance}));
                }
                None => {}
            }
            return None;
        }
        let mut request = None;
        ui.horizontal_wrapped(|ui| {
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
            if self.language.completion_menu(ui, &mut self.text, zh) {
                self.edited(doc);
            }
            if ui
                .add_enabled(self.dirty, Button::new(t("Discard draft and reload")))
                .clicked()
            {
                self.reset(doc);
            }
            if !conflict {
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
        let diagnostic = self.language.status(ui, &self.text, zh, theme);
        let target = self
            .jump
            .take()
            .and_then(|(kind, id)| {
                let range = declaration(&self.text, kind, &id);
                self.missing_declaration = range.is_none();
                range
            })
            .or(diagnostic);
        if self.missing_declaration {
            ui.colored_label(
                theme.warning,
                t("No unique declaration in the current text."),
            );
        }
        let font = self.source_font(ui, theme);
        let scroll = ScrollArea::both()
            .id_salt("source")
            .scroll_offset(self.scroll);
        let area = scroll.show(ui, |ui| {
            let id = Id::new(("raw-source", &doc.file));
            if let Some(range) = target {
                let mut state = TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
                state.cursor.set_char_range(Some(range));
                state.store(ui.ctx(), id);
                ui.ctx().memory_mut(|m| m.request_focus(id));
            }
            let mut layouter = |ui: &Ui, text: &dyn TextBuffer, width: f32| {
                self.language.layout(ui, text.as_str(), width, theme, &font)
            };
            let output = TextEdit::multiline(&mut self.text)
                .id(id)
                .code_editor()
                .font(font.clone())
                .layouter(&mut layouter)
                .desired_width(ui.available_width())
                .desired_rows(8)
                .show(ui);
            if let Some(range) = target {
                let rect = output.galley.pos_from_cursor(range.secondary);
                ui.scroll_to_rect(
                    rect.translate(output.galley_pos.to_vec2()),
                    Some(Align::Center),
                );
            }
            if output.response.changed() {
                self.edited(doc);
            }
            self.language.inspect(&output, &self.text, zh);
        });
        self.scroll = area.state.offset;
        request
    }
}

// Resolve by identity in the actual draft. A stale line number could select unrelated text.
fn declaration(source: &str, kind: &str, id: &str) -> Option<text::CCursorRange> {
    let mut offset = 0;
    let mut found = None;
    for line in source.split_inclusive('\n') {
        let mut fields = line.split_whitespace();
        if fields.next() == Some(kind) && fields.next() == Some(id) {
            if found.is_some() {
                return None;
            }
            let start = source[..offset].chars().count();
            let end = start + line.trim_end_matches(['\r', '\n']).chars().count();
            found = Some(text::CCursorRange::two(
                text::CCursor::new(start),
                text::CCursor::new(end),
            ));
        }
        offset += line.len();
    }
    found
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
            Some("set_midi_chain") => args["processors"] = json!(track.midi_chain),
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
    fn silence_palette_keeps_track_optional_and_preserves_an_explicit_target() {
        let (doc, state) = crate::arrangement::tests::document();
        let tool = json!({"name":"stop_sounds","inputSchema":{
            "type":"object","properties":{"track":{"type":"string"}}
        }});
        let mut palette = Palette {
            args: template(&tool, &doc, &state).to_string(),
            tools: vec![tool],
            ..Default::default()
        };
        assert_eq!(palette.request().unwrap(), json!({"op":"stop_sounds"}));
        palette.args = json!({"track":"other"}).to_string();
        assert_eq!(
            palette.request().unwrap(),
            json!({"op":"stop_sounds","track":"other"})
        );
    }

    #[test]
    fn remote_changes_keep_unsaved_text_bound_to_its_base_version() {
        let mut draft = Draft {
            base: 2,
            text: "local edit".into(),
            dirty: true,
            ..Default::default()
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
