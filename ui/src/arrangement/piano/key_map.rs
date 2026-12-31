//! One revision-bound draft for a track or a placed instrument.
use crate::tr;
use egui::{Button, Color32, ComboBox, DragValue, Id, TextEdit, Ui, Window};
use serde_json::{Value, json};
use velto_protocol::{
    Document, Track,
    key_map::{Key as Entry, KeyMap, Presets},
    keyboard::mapping::note_name,
};

#[derive(Default)]
pub(super) struct Key<'a> {
    pub(super) name: Option<&'a str>,
    pub(super) color: Option<Color32>,
    pub(super) comment: Option<&'a str>,
    pub(super) keyswitch: bool,
}

pub(super) fn lookup(track: &Track, midi: u8) -> Key<'_> {
    let Some((_, key)) = track.mapped_key(midi) else {
        return Key::default();
    };
    Key {
        name: key.name.as_deref(),
        color: key.color.map(|[r, g, b]| Color32::from_rgb(r, g, b)),
        comment: key.comment.as_deref(),
        keyswitch: key.keyswitch,
    }
}

#[derive(Default)]
pub(crate) struct Editor(Option<Draft>);

struct Draft {
    revision: u64,
    track: String,
    instance: Option<String>,
    midi: u8,
    map: KeyMap,
    preset: String,
    transfer: String,
    error: Option<String>,
}

impl Draft {
    fn new(revision: u64, track: &Track, instance: Option<&str>, midi: u8) -> Self {
        Self {
            revision,
            track: track.id.clone(),
            instance: instance.map(str::to_owned),
            midi,
            map: track.key_maps.scope(instance).cloned().unwrap_or_default(),
            preset: String::new(),
            transfer: String::new(),
            error: None,
        }
    }

    fn request(&self) -> Value {
        let mut request =
            json!({"op":"set_key_map","revision":self.revision,"track":self.track,"map":self.map});
        if let Some(id) = &self.instance {
            request["instance"] = json!(id);
        }
        request
    }

    fn update(&mut self, key: Entry) {
        let old = self.map.keys.iter().position(|k| k.midi == key.midi);
        if key.name.is_none() && key.comment.is_none() && key.color.is_none() && !key.keyswitch {
            if let Some(i) = old {
                self.map.keys.remove(i);
            }
        } else if let Some(i) = old {
            self.map.keys[i] = key;
        } else {
            self.map.keys.push(key);
        }
    }

    fn parse(text: &str) -> Result<KeyMap, String> {
        let map: KeyMap = serde_json::from_str(text).map_err(|e| e.to_string())?;
        map.validate()?;
        Ok(map)
    }

    fn load(&mut self, result: Result<KeyMap, String>) {
        match result {
            Ok(map) => {
                self.map = map;
                self.error = None;
            }
            Err(error) => self.error = Some(error),
        }
    }

    fn key(&self) -> Entry {
        self.map.get(self.midi).cloned().unwrap_or(Entry {
            midi: self.midi,
            ..Default::default()
        })
    }

    fn fields(&mut self, ui: &mut Ui, zh: bool) {
        let t = |s| tr(zh, s);
        ui.horizontal(|ui| {
            ui.label("MIDI");
            ui.add(DragValue::new(&mut self.midi).range(0..=127));
            ui.strong(note_name(self.midi));
            if ui.button(t("Restore default key")).clicked() {
                self.map.keys.retain(|k| k.midi != self.midi);
            }
        });
        let mut key = self.key();
        egui::Grid::new("annotation").show(ui, |ui| {
            for (title, value, limit) in [
                ("Key name", &mut key.name, 64),
                ("Key comment", &mut key.comment, 512),
            ] {
                ui.label(t(title));
                let mut text = value.take().unwrap_or_default();
                ui.add(TextEdit::singleline(&mut text).char_limit(limit));
                *value = (!text.is_empty()).then_some(text);
                ui.end_row();
            }
            let mut enabled = key.color.is_some();
            ui.checkbox(&mut enabled, t("Key color"));
            if enabled {
                ui.color_edit_button_srgb(key.color.get_or_insert([126, 146, 252]));
            } else {
                key.color = None;
            }
            ui.end_row();
        });
        ui.checkbox(&mut key.keyswitch, t("Keyswitch"));
        self.update(key);
    }

    fn library(&mut self, ui: &mut Ui, zh: bool, presets: &mut Presets) {
        let t = |s| tr(zh, s);
        ui.horizontal(|ui| {
            ui.menu_button(t("Load key preset"), |ui| {
                for (title, text) in [
                    (
                        "Basic drums",
                        include_str!("../../../../assets/piano/drums.json"),
                    ),
                    (
                        "String articulations",
                        include_str!("../../../../assets/piano/strings.json"),
                    ),
                ] {
                    if ui.button(t(title)).clicked() {
                        self.load(Self::parse(text));
                        ui.close();
                    }
                }
                if !presets.is_empty() {
                    ui.separator();
                }
                for (name, map) in presets.iter() {
                    if ui.button(name).clicked() {
                        self.preset.clone_from(name);
                        self.map.clone_from(map);
                        self.error = None;
                        ui.close();
                    }
                }
            });
            ui.label(format!("{} {}", self.map.keys.len(), t("mapped keys")));
            if ui.button(t("Clear map")).clicked() {
                self.map.keys.clear();
            }
        });
        ui.horizontal(|ui| {
            ui.add(
                TextEdit::singleline(&mut self.preset)
                    .hint_text(t("Preset name"))
                    .char_limit(64)
                    .desired_width(140.),
            );
            let name = self.preset.trim();
            let exists = presets.contains_key(name);
            let label = if exists {
                "Update preset"
            } else {
                "Save preset"
            };
            if ui
                .add_enabled(
                    !name.is_empty() && self.map.validate().is_ok(),
                    Button::new(t(label)),
                )
                .clicked()
            {
                presets.insert(name.to_owned(), self.map.clone());
            }
            if exists && ui.button(t("Delete preset")).clicked() {
                presets.remove(name);
                self.preset.clear();
            }
        });
        ui.collapsing(t("Import or export JSON"), |ui| {
            ui.add(
                TextEdit::multiline(&mut self.transfer)
                    .desired_rows(4)
                    .hint_text(t("Paste key map JSON")),
            );
            ui.horizontal(|ui| {
                if ui.button(t("Import JSON")).clicked() {
                    self.load(Self::parse(&self.transfer));
                }
                if ui
                    .add_enabled(self.map.validate().is_ok(), Button::new(t("Copy JSON")))
                    .clicked()
                {
                    self.transfer = serde_json::to_string_pretty(&self.map).unwrap();
                    ui.ctx().copy_text(self.transfer.clone());
                    self.error = None;
                }
            });
        });
        if let Some(message) = &self.error {
            ui.colored_label(ui.visuals().error_fg_color, message);
        }
    }

    fn controls(
        &mut self,
        ui: &mut Ui,
        track: &Track,
        zh: bool,
        presets: &mut Presets,
    ) -> Option<Value> {
        let t = |s| tr(zh, s);
        let mut scope = self.instance.clone();
        let label = format!("{} · {}", t("Track"), track.name);
        ComboBox::from_label(t("Key map scope"))
            .selected_text(scope.as_deref().unwrap_or(&label))
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut scope, None, label);
                for device in track.inserts.iter().filter_map(|s| s.device.as_ref()) {
                    let id = &device.instance_id;
                    ui.selectable_value(
                        &mut scope,
                        Some(id.clone()),
                        format!("{} · {id}", t("Instrument")),
                    );
                }
            });
        if scope != self.instance {
            *self = Self::new(self.revision, track, scope.as_deref(), self.midi);
        }
        self.fields(ui, zh);
        ui.separator();
        self.library(ui, zh, presets);
        ui.separator();
        if let Err(message) = self.map.validate() {
            ui.colored_label(ui.visuals().error_fg_color, message);
            return None;
        }
        ui.button(t("Apply key map"))
            .clicked()
            .then(|| self.request())
    }
}

impl Editor {
    pub(crate) fn dirty(&self, doc: &Document) -> bool {
        self.0.as_ref().is_some_and(|draft| {
            !draft.transfer.is_empty()
                || !draft.preset.is_empty()
                || draft.revision != doc.revision
                || doc
                    .project
                    .as_ref()
                    .and_then(|p| p.tracks.iter().find(|t| t.id == draft.track))
                    .is_none_or(|track| {
                        track
                            .key_maps
                            .scope(draft.instance.as_deref())
                            .map_or(!draft.map.keys.is_empty(), |map| *map != draft.map)
                    })
        })
    }

    pub(super) fn menu(
        &mut self,
        ui: &mut Ui,
        doc: &Document,
        track: &Track,
        midi: u8,
        zh: bool,
    ) -> Option<Value> {
        let key = lookup(track, midi);
        let scope = track.mapped_key(midi).and_then(|(scope, _)| scope);
        let mut title = format!("{} · MIDI {midi}", note_name(midi));
        if let Some(name) = key.name {
            title.push_str(&format!(" · {name}"));
        }
        ui.colored_label(
            key.color.unwrap_or_else(|| ui.visuals().text_color()),
            title,
        );
        if let Some(comment) = key.comment {
            ui.label(comment);
        }
        if ui.button(tr(zh, "Edit key map…")).clicked() {
            crate::floating::Target::PianoKeys.activate(ui.ctx());
            self.0 = Some(Draft::new(doc.revision, track, scope, midi));
            ui.close();
        }
        let mut switch = key.keyswitch;
        let toggle = ui.checkbox(&mut switch, tr(zh, "Keyswitch")).changed();
        let reset = ui
            .add_enabled(
                track.mapped_key(midi).is_some(),
                Button::new(tr(zh, "Restore default key")),
            )
            .clicked();
        if toggle || reset {
            let mut draft = Draft::new(doc.revision, track, scope, midi);
            if reset {
                draft.map.keys.retain(|key| key.midi != midi);
            } else {
                let mut entry = draft.key();
                entry.keyswitch = switch;
                draft.update(entry);
            }
            ui.close();
            return Some(draft.request());
        }
        None
    }

    pub(crate) fn show(
        &mut self,
        ui: &Ui,
        doc: &Document,
        zh: bool,
        presets: &mut Presets,
    ) -> Option<Value> {
        let draft = self.0.as_mut()?;
        let mut open = true;
        let mut result = None;
        crate::floating::Target::PianoKeys.show(
            ui.ctx(),
            Window::new(tr(zh, "Piano key map"))
                .id(Id::new("piano_key_map"))
                .default_width(360.)
                .vscroll(true),
            egui::Frame::window(&ui.ctx().global_style()),
            &mut open,
            |ui| {
                if let Some(track) = doc
                    .project
                    .as_ref()
                    .and_then(|p| p.tracks.iter().find(|t| t.id == draft.track))
                    && doc.revision == draft.revision
                    && doc.error.is_none()
                {
                    result = draft.controls(ui, track, zh, presets);
                } else {
                    ui.label(tr(
                        zh,
                        "Project changed. Reopen the key map to edit this revision.",
                    ));
                }
            },
        );
        if !open || result.is_some() {
            self.0 = None;
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn close_last_floating_window_preserves_key_map_edits_and_import_text() {
        let (doc, _) = crate::arrangement::tests::document();
        let track = &doc.project.as_ref().unwrap().tracks[0];
        let mut editor = Editor(Some(Draft::new(doc.revision, track, None, 60)));
        assert!(!editor.dirty(&doc));
        editor.0.as_mut().unwrap().transfer = "{".into();
        assert!(editor.dirty(&doc));
        let draft = editor.0.as_mut().unwrap();
        draft.transfer.clear();
        let mut key = draft.key();
        key.name = Some("Lead".into());
        draft.update(key);
        assert!(editor.dirty(&doc));
    }

    #[test]
    fn key_map_draft_keeps_midi_and_round_trips_presets_without_rendering() {
        let (doc, _) = crate::arrangement::tests::document();
        let mut track = doc.project.unwrap().tracks.remove(0);
        let mut draft = Draft::new(17, &track, None, 60);
        let mut entry = draft.key();
        entry.name = Some("Lead".into());
        entry.comment = Some("High".into());
        entry.color = Some([2, 3, 4]);
        entry.keyswitch = true;
        draft.update(entry);
        let request = draft.request();
        assert_eq!(request["op"], "set_key_map");
        assert_eq!(request["revision"], 17);
        assert_eq!(request["map"]["keys"][0]["midi"], 60);
        assert!(request.get("instance").is_none());
        track.key_maps.track = draft.map.clone();
        let key = lookup(&track, 60);
        assert_eq!(key.name, Some("Lead"));
        assert_eq!(key.comment, Some("High"));
        assert_eq!(key.color, Some(Color32::from_rgb(2, 3, 4)));
        assert!(key.keyswitch);
        assert!(lookup(&track, 61).name.is_none());
        draft.load(Draft::parse(r#"{"keys":[{"midi":130,"name":"Bad"}]}"#));
        assert!(draft.error.is_some());
        assert_eq!(draft.request(), request);
        for text in [
            include_str!("../../../../assets/piano/drums.json"),
            include_str!("../../../../assets/piano/strings.json"),
        ] {
            draft.load(Draft::parse(text));
            assert!(draft.error.is_none());
            assert!(!draft.map.keys.is_empty());
            let saved = serde_json::to_string(&draft.map).unwrap();
            assert_eq!(Draft::parse(&saved).unwrap(), draft.map);
        }
    }
}
