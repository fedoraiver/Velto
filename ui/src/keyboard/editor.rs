use super::*;
use crate::{actions, extensions::Extensions};
use egui::*;
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
struct Config {
    keys: Keymap,
    layers: Vec<Layer>,
}

impl Config {
    fn read(d: &Desktop) -> Self {
        Self {
            keys: d.keys.clone(),
            layers: d.layers.clone(),
        }
    }

    fn bindings(&self, index: Option<usize>) -> &Keymap {
        index.map_or(&self.keys, |i| &self.layers[i].bindings)
    }

    fn add(&mut self, copy: Option<usize>) -> usize {
        let mut layer = copy.map_or_else(Layer::default, |i| self.layers[i].clone());
        layer.id = (1..)
            .map(|n| format!("layer-{n}"))
            .find(|id| self.layers.iter().all(|l| l.id != *id))
            .unwrap();
        layer.name = if copy.is_some() {
            format!("{} (2)", layer.name)
        } else {
            layer.id.clone()
        };
        self.layers.push(layer);
        self.layers.len() - 1
    }

    fn remove(&mut self, i: usize) {
        let id = self.layers.remove(i).id;
        let cleanup = |b: &Binding| !(b.command.starts_with("layer.") && b.args["layer"] == id);
        self.keys.retain(cleanup);
        for l in &mut self.layers {
            if l.extends.as_ref() == Some(&id) {
                l.extends = None;
            }
            l.bindings.retain(cleanup);
        }
    }

    fn import(text: &str) -> Result<Self, String> {
        let mut file: Self = serde_json::from_str(text).map_err(|e| e.to_string())?;
        validate(&file.layers)?;
        for keys in
            std::iter::once(&mut file.keys).chain(file.layers.iter_mut().map(|l| &mut l.bindings))
        {
            model::identify(keys)?;
            for binding in keys {
                check_binding(binding)?;
            }
        }
        Ok(file)
    }
}

#[derive(Default)]
pub struct Editor {
    pub destinations: Vec<(String, String)>,
    config: Option<Config>,
    selected: Option<usize>,
    edit: Option<Edit>,
    search: String,
    json: Option<String>,
    message: String,
    pressed: HashSet<Key>,
}

struct Edit {
    index: Option<usize>,
    b: Binding,
    args: String,
    recording: Option<Vec<String>>,
}

impl Editor {
    pub fn cancel(&mut self) {
        if let Some(edit) = &mut self.edit {
            edit.recording = None;
        }
        self.pressed.clear();
    }

    fn select(&mut self, index: Option<usize>) {
        self.selected = index;
        self.edit = None;
        self.message.clear();
        self.search.clear();
    }

    pub fn draw(&mut self, ui: &mut Ui, d: &mut Desktop, zh: bool, extensions: &mut Extensions) {
        let mut config = self.config.take().unwrap_or_else(|| Config::read(d));
        let t = |s: &str| tr(zh, s);
        ui.horizontal_wrapped(|ui| {
            ComboBox::from_id_salt("layer")
                .width(130.)
                .selected_text(
                    self.selected
                        .map_or_else(|| t("Default"), |i| config.layers[i].title().into()),
                )
                .show_ui(ui, |ui| {
                    if ui
                        .selectable_label(self.selected.is_none(), t("Default"))
                        .clicked()
                    {
                        self.select(None);
                    }
                    for (i, l) in config.layers.iter().enumerate() {
                        if ui
                            .selectable_label(self.selected == Some(i), l.title())
                            .on_hover_text(&l.id)
                            .clicked()
                        {
                            self.select(Some(i));
                        }
                    }
                });
            if ui.button(t("New layer")).clicked() {
                self.select(Some(config.add(None)));
            }
            if let Some(i) = self.selected {
                if ui.button(t("Copy layer")).clicked() {
                    self.select(Some(config.add(Some(i))));
                }
                if ui.button(t("Delete layer")).clicked() {
                    config.remove(i);
                    self.select(None);
                }
            }
            if ui.button(t("Restore defaults")).clicked() {
                config = Config {
                    keys: keys(),
                    layers: layers(),
                };
                self.select(None);
            }
        });
        if let Some(i) = self.selected {
            ui.push_id(&config.layers[i].id.clone(), |ui| {
                ui.collapsing(t("Layer settings"), |ui| {
                    layer_settings(ui, &mut config.layers, i, zh, &self.destinations)
                });
            });
        } else {
            ui.weak(t(
                "F8 toggles Piano. Hold F9 for Drums. Esc returns to Default.",
            ));
        }
        ui.separator();
        let bindings = config.bindings(self.selected);
        let midi = self
            .selected
            .map(|i| config.layers[i].midi.clone())
            .unwrap_or_default();
        if let Some(note) = self.grid(ui, bindings, d, zh)
            && midi.valid()
        {
            extensions.keyboard.audition(&midi, &bindings[note]);
        }
        let mut commands = extensions.commands(zh);
        commands.extend(COMMANDS.iter().map(|c| (c.to_string(), c.to_string())));
        ui.horizontal_wrapped(|ui| {
            if ui.button(t("Add binding")).clicked() {
                self.edit = Some(Edit::new(bindings, "", None));
            }
            ui.add(
                TextEdit::singleline(&mut self.search)
                    .desired_width(150.)
                    .hint_text(t("Find an action")),
            );
            ui.collapsing(t("Context keys"), |ui| {
                ui.monospace(conditions::KEYS.join(", "));
            });
        });
        if !self.search.is_empty() {
            self.list(ui, bindings, &commands);
        } else {
            ui.collapsing(
                format!("{} ({})", t("All bindings"), bindings.len()),
                |ui| self.list(ui, bindings, &commands),
            );
        }
        if let Some(edit) = &mut self.edit {
            let targets: Vec<_> = std::iter::once((BASE.to_owned(), t("Default")))
                .chain(
                    config
                        .layers
                        .iter()
                        .map(|l| (l.id.clone(), l.title().into())),
                )
                .collect();
            let bindings = self
                .selected
                .map_or(&mut config.keys, |i| &mut config.layers[i].bindings);
            ui.separator();
            if edit.draw(
                ui,
                bindings,
                &commands,
                &targets,
                zh,
                &midi,
                &mut extensions.keyboard,
            ) {
                self.edit = None;
            }
        }
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            if ui.button(t("Edit JSON")).clicked() {
                self.json = Some(serde_json::to_string_pretty(&config).unwrap());
            }
            if ui.button(t("Export to clipboard")).clicked() {
                ui.ctx()
                    .copy_text(serde_json::to_string_pretty(&config).unwrap());
            }
            if ui.button(t("Import JSON")).clicked() {
                self.json = Some(String::new());
            }
        });
        if let Some(buffer) = &mut self.json {
            ScrollArea::vertical()
                .id_salt("source")
                .max_height(165.)
                .show(ui, |ui| {
                    ui.add(
                        TextEdit::multiline(buffer)
                            .code_editor()
                            .desired_rows(5)
                            .desired_width(f32::INFINITY),
                    );
                });
            let mut close = false;
            let mut apply = false;
            ui.horizontal(|ui| {
                apply = ui.button(t("Apply JSON")).clicked();
                close = ui.button(t("Cancel")).clicked();
            });
            if apply {
                match Config::import(buffer) {
                    Ok(new) => {
                        config = new;
                        self.select(None);
                        close = true;
                    }
                    Err(error) => self.message = error,
                }
            }
            if close {
                self.json = None;
                self.message.clear();
            }
        }
        if !self.message.is_empty() {
            ui.colored_label(d.theme.warning, &self.message);
        }
        if let Err(error) = validate(&config.layers) {
            ui.colored_label(d.theme.warning, error);
        } else if config.layers != d.layers || config.keys != d.keys {
            d.layers.clone_from(&config.layers);
            d.keys.clone_from(&config.keys);
            extensions.keyboard.reload();
            extensions.clear_pending();
        }
        self.config = Some(config);
    }

    fn list(&mut self, ui: &mut Ui, bindings: &Keymap, commands: &[(String, String)]) {
        let term = self.search.to_lowercase();
        ScrollArea::vertical()
            .id_salt("bindings")
            .max_height(135.)
            .show(ui, |ui| {
                for (i, b) in bindings.iter().enumerate() {
                    let name = commands
                        .iter()
                        .find(|(id, _)| *id == b.command)
                        .map_or(&b.command, |(_, n)| n);
                    let label = format!("{}    {}    {}   {}", b.key, name, b.label, b.when);
                    if !format!("{label} {} {}", b.command, b.id)
                        .to_lowercase()
                        .contains(&term)
                    {
                        continue;
                    }
                    let text = RichText::new(label);
                    if ui
                        .selectable_label(
                            self.edit.as_ref().and_then(|e| e.index) == Some(i),
                            if b.enabled { text } else { text.weak() },
                        )
                        .on_hover_text(&b.command)
                        .clicked()
                    {
                        self.edit = Some(Edit::new(bindings, "", Some(i)));
                    }
                }
            });
    }

    fn grid(&mut self, ui: &mut Ui, bindings: &Keymap, d: &Desktop, zh: bool) -> Option<usize> {
        let mut audition = None;
        ui.input(|input| {
            for event in &input.events {
                if let Event::Key {
                    key,
                    physical_key,
                    pressed,
                    ..
                } = event
                {
                    let k = physical_key.unwrap_or(*key);
                    if *pressed {
                        self.pressed.insert(k);
                    } else {
                        self.pressed.remove(&k);
                    }
                }
            }
            if !input.focused {
                self.pressed.clear();
            }
        });
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing = vec2(3., 3.);
            ui.spacing_mut().button_padding = vec2(1., 1.);
            let width = ((ui.available_width() - 36.) / 13.).floor().max(21.);
            for (offset, row) in [
                (0., "F1 F2 F3 F4 F5 F6 F7 F8 F9 F10 F11 F12"),
                (0., "1 2 3 4 5 6 7 8 9 0 Minus Equals"),
                (0.4, "Q W E R T Y U I O P OpenBracket CloseBracket"),
                (0.7, "A S D F G H J K L Semicolon Quote"),
                (1.1, "Z X C V B N M Comma Period Slash"),
            ] {
                ui.horizontal(|ui| {
                    ui.add_space(width * offset);
                    for key in row.split_whitespace() {
                        let index = bindings
                            .iter()
                            .enumerate()
                            .filter(|(_, b)| b.key.eq_ignore_ascii_case(key))
                            .max_by_key(|(_, b)| (b.enabled, b.priority))
                            .map(|(i, _)| i);
                        let b = index.map(|i| &bindings[i]);
                        let selected = self
                            .edit
                            .as_ref()
                            .is_some_and(|e| e.b.key.eq_ignore_ascii_case(key));
                        let pressed = self.pressed.iter().any(|k| k.name() == key);
                        let mut label = Key::from_name(key)
                            .map_or(key, |k| k.symbol_or_name())
                            .to_owned();
                        if let Some(binding) = b {
                            if !binding.label.is_empty() {
                                label.push('\n');
                                label.extend(binding.label.chars().take(4));
                            } else if let Some(note) = binding.args["note"].as_i64() {
                                label.push_str(&format!("\n{note}"));
                            }
                        }
                        let mut button = Button::new(RichText::new(label).size(11.)).wrap();
                        if let Some(b) = b.filter(|b| b.enabled) {
                            let color = b
                                .color
                                .map_or(d.theme.accent, |[r, g, b]| Color32::from_rgb(r, g, b));
                            button = button.fill(color.gamma_multiply(0.35));
                        }
                        if pressed {
                            button = button.fill(d.theme.accent);
                        }
                        if selected {
                            button = button.stroke(Stroke::new(1.5, d.theme.accent));
                        }
                        let response = ui.add_sized([width, 31.], button);
                        if let Some(b) = b.filter(|b| {
                            b.enabled && matches!(b.command.as_str(), "midi.note" | "midi.note_on")
                        }) {
                            if response.secondary_clicked() {
                                audition = index;
                            }
                            response.clone().on_hover_text(format!(
                                "{} · {}",
                                b.command,
                                tr(zh, "Right-click to audition")
                            ));
                        } else {
                            response
                                .clone()
                                .on_hover_text(b.map_or(key, |b| b.command.as_str()));
                        }
                        if response.clicked() {
                            self.edit = Some(Edit::new(bindings, &key.to_lowercase(), index));
                        }
                    }
                });
            }
        });
        audition
    }
}

fn layer_settings(
    ui: &mut Ui,
    layers: &mut [Layer],
    index: usize,
    zh: bool,
    options: &[(String, String)],
) {
    let t = |s: &str| tr(zh, s);
    let parents: Vec<_> = layers
        .iter()
        .enumerate()
        .filter(|(i, _)| *i != index)
        .map(|(_, l)| l.id.clone())
        .collect();
    let l = &mut layers[index];
    ui.horizontal_wrapped(|ui| {
        ui.monospace(&l.id);
        ui.label(t("Name"));
        ui.add(
            TextEdit::singleline(&mut l.name)
                .desired_width(105.)
                .char_limit(48),
        );
        ui.label(t("Icon"));
        ui.add(
            TextEdit::singleline(&mut l.icon)
                .desired_width(36.)
                .char_limit(4),
        );
        ui.label("when");
        ui.add(TextEdit::singleline(&mut l.when).desired_width(135.));
    });
    ui.horizontal_wrapped(|ui| {
        ui.label(t("Parent"));
        ComboBox::from_id_salt("parent")
            .selected_text(l.extends.as_deref().unwrap_or("—"))
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut l.extends, None, "—");
                for id in std::iter::once(BASE.to_string()).chain(parents) {
                    ui.selectable_value(&mut l.extends, Some(id.clone()), id);
                }
            });
        ui.label(t("Fallback"));
        for (mode, name) in [
            (Fallback::Inherit, "Inherit"),
            (Fallback::Block, "Block"),
            (Fallback::Passthrough, "Passthrough"),
        ] {
            ui.selectable_value(&mut l.fallback, mode, t(name));
        }
    });
    ui.horizontal_wrapped(|ui| {
        let m = &mut l.midi;
        if m.targets.is_none() {
            ui.label(t("Target"));
            ui.add(TextEdit::singleline(&mut m.target).desired_width(117.));
        }
        ui.label(t("Channel"));
        ui.add(DragValue::new(&mut m.channel).range(1..=16));
        ui.label(t("Velocity"));
        ui.add(DragValue::new(&mut m.velocity).range(1..=127));
        ui.label(t("Octave"));
        ui.add(DragValue::new(&mut m.octave).range(-10..=10));
        ui.label(t("Transpose"));
        ui.add(DragValue::new(&mut m.transpose).range(-127..=127));
    });
    let m = &mut l.midi;
    ui.collapsing(t("Route to tracks and MIDI outputs"), |ui| {
        let mut selected = m.targets.clone().unwrap_or_else(|| {
            vec![if m.target.is_empty() {
                "selected_track".into()
            } else {
                m.target.clone()
            }]
        });
        if crate::midi_ports::destinations(ui, options, &mut selected) {
            if selected.len() > 1 {
                m.target.clear();
                m.targets = Some(selected);
            } else {
                m.target = selected.pop().unwrap_or_else(|| "selected_track".into());
                m.targets = None;
            }
        }
    });
}

fn example(command: &str) -> String {
    match command {
        "layer.activate" | "layer.toggle" | "layer.hold" | "layer.push" => r#"{"layer":"piano"}"#,
        "midi.note" | "midi.note_on" | "midi.note_off" => r#"{"note":60}"#,
        "midi.octave" | "midi.transpose" | "midi.velocity" | "midi.channel" => r#"{"delta":1}"#,
        "midi.target" => r#"{"target":"selected_track"}"#,
        _ => "",
    }
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn import_validates_before_installing_and_persists_layer_and_binding_identity() {
        let mut d = Desktop::default();
        let mut cfg = Config::read(&d);
        let index = cfg.add(Some(0));
        let copy = &mut cfg.layers[index];
        copy.name = "Lead".into();
        copy.extends = Some("piano".into());
        copy.bindings[0].label = "C".into();
        copy.bindings[0].color = Some([45, 80, 120]);
        let id = copy.id.clone();
        cfg.keys.push(Binding {
            key: "f12".into(),
            command: "layer.activate".into(),
            args: json!({"layer":id}),
            ..Default::default()
        });
        let saved = Config::import(&serde_json::to_string(&cfg).unwrap()).unwrap();
        d.keys = saved.keys;
        d.layers = saved.layers;
        let restored = Desktop::load(json!(d)).unwrap();
        assert_eq!(d.layers, restored.layers);
        assert_eq!(restored.keys.last().unwrap().args["layer"], id);
        assert!(!restored.keys.last().unwrap().id.is_empty());
        cfg.remove(index);
        assert_eq!(cfg.keys.len() + 1, d.keys.len());
        for invalid in [
            json!({"keys":[],"layers":[{"id":"a","extends":"a"}]}),
            json!({"keys":[{"key":"a","command":"midi.note","args":{"note":128}}],"layers":[]}),
            json!({"keys":[],"layers":[{"id":"a","midi":{"channel":17}}]}),
        ] {
            assert!(Config::import(&invalid.to_string()).is_err());
        }
    }

    #[test]
    fn diagram_selects_a_binding_and_auditions_only_on_explicit_request() {
        let mut editor = Editor::default();
        editor.select(Some(0));
        let mut d = Desktop::default();
        let mut extensions = Extensions::default();
        let (output, rx) = Output::recorder(8);
        extensions.keyboard.sender.output = Some(output);
        let ctx = Context::default();
        let mut frame = |events| {
            let mut output = ctx.run_ui(
                RawInput {
                    events,
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(540., 740.))),
                    ..Default::default()
                },
                |ui| editor.draw(ui, &mut d, false, &mut extensions),
            );
            output.textures_delta.clear();
            output
        };
        let _ = frame(vec![]);
        let rendered = frame(vec![]);
        let pos = rendered
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                Shape::Text(text) if text.galley.text() == "A\n60" => {
                    Some(text.pos + text.galley.rect.center().to_vec2())
                }
                _ => None,
            })
            .expect("A key with its pitch");
        for button in [PointerButton::Primary, PointerButton::Secondary] {
            for pressed in [true, false] {
                let _ = frame(vec![
                    Event::PointerMoved(pos),
                    Event::PointerButton {
                        pos,
                        button,
                        pressed,
                        modifiers: Modifiers::NONE,
                    },
                ]);
            }
            if button == PointerButton::Primary {
                assert!(rx.try_recv().is_err());
            }
        }
        assert_eq!(editor.edit.as_ref().unwrap().b.key, "a");
        let note = rx.try_recv().unwrap().2;
        assert_eq!(note["note"], 60);
        assert_eq!(note["action"], "note_on");
        extensions
            .keyboard
            .windows
            .get_mut("main")
            .unwrap()
            .previews[0]
            .0 = Instant::now();
        extensions.keyboard.poll();
        let off = rx.try_recv().unwrap().2;
        assert_eq!(off["action"], "note_off");
        assert_eq!(off["trigger_id"], note["trigger_id"]);
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn physical_highlight_recording_and_logical_capture_do_not_play() {
        let mut editor = Editor::default();
        let mut d = Desktop::default();
        let mut extensions = Extensions::default();
        let (output, rx) = Output::recorder(8);
        extensions.keyboard.sender.output = Some(output);
        for (physical, expected) in [(true, "a"), (false, "q")] {
            let mut edit = Edit::new(&d.keys, "", None);
            edit.b.physical = physical;
            edit.recording = Some(Vec::new());
            editor.edit = Some(edit);
            let event = Event::Key {
                key: Key::Q,
                physical_key: Some(Key::A),
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            };
            let mut output = Context::default().run_ui(
                RawInput {
                    events: vec![event],
                    ..Default::default()
                },
                |ui| {
                    editor.draw(ui, &mut d, physical, &mut extensions);
                },
            );
            output.textures_delta.clear();
            assert!(editor.pressed.contains(&Key::A));
            assert_eq!(
                editor.edit.as_ref().unwrap().recording.as_ref().unwrap()[0],
                expected
            );
            assert!(rx.try_recv().is_err());
        }
    }
}

impl Edit {
    fn new(bindings: &Keymap, key: &str, index: Option<usize>) -> Self {
        let b = index.map_or_else(
            || Binding {
                id: model::next_id(bindings),
                command: "midi.note".into(),
                args: json!({"note":60}),
                physical: true,
                key: key.into(),
                ..Default::default()
            },
            |i| bindings[i].clone(),
        );
        Self {
            index,
            args: if b.args.is_null() {
                String::new()
            } else {
                b.args.to_string()
            },
            b,
            recording: None,
        }
    }

    fn record(&mut self, ui: &mut Ui, zh: bool) {
        let Some(steps) = &mut self.recording else {
            return;
        };
        let mut cancel = false;
        for stroke in actions::strokes(ui.ctx(), self.b.physical) {
            if stroke.rsplit('+').next() == Some("escape") {
                cancel = true;
                break;
            }
            if steps.len() < 8 {
                steps.push(stroke);
            }
        }
        ui.horizontal_wrapped(|ui| {
            ui.label(tr(zh, "Recording keys"));
            ui.monospace(steps.join(" "));
            if ui
                .add_enabled(!steps.is_empty(), Button::new(tr(zh, "Use keys")))
                .clicked()
            {
                self.b.key = steps.join(" ");
                cancel = true;
            }
            if ui.button(tr(zh, "Cancel")).clicked() {
                cancel = true;
            }
        });
        if cancel {
            self.recording = None;
        }
    }

    fn draw(
        &mut self,
        ui: &mut Ui,
        bindings: &mut Keymap,
        commands: &[(String, String)],
        targets: &[(String, String)],
        zh: bool,
        midi: &Midi,
        keyboard: &mut Keyboard,
    ) -> bool {
        let t = |s: &str| tr(zh, s);
        if self.recording.is_some() {
            self.record(ui, zh);
            return false;
        }
        let b = &mut self.b;
        ui.horizontal_wrapped(|ui| {
            ui.add(
                TextEdit::singleline(&mut b.key)
                    .desired_width(128.)
                    .hint_text("ctrl+k ctrl+s"),
            );
            ui.selectable_value(&mut b.physical, true, t("Physical"));
            ui.selectable_value(&mut b.physical, false, t("Logical"));
            if ui.button(t("Record")).clicked() {
                self.recording = Some(vec![]);
            }
            ui.checkbox(&mut b.enabled, t("Enabled"));
        });
        let name = commands.iter().find(|(id, _)| *id == b.command);
        ui.horizontal_wrapped(|ui| {
            ComboBox::from_id_salt("action")
                .width(162.)
                .selected_text(name.map_or(&b.command, |(_, n)| n))
                .show_ui(ui, |ui| {
                    for (id, title) in commands {
                        if ui
                            .selectable_value(&mut b.command, id.clone(), title)
                            .on_hover_text(id)
                            .changed()
                        {
                            self.args = example(id);
                        }
                    }
                });
            for (trigger, name) in [
                (Trigger::Press, "Press"),
                (Trigger::Release, "Release"),
                (Trigger::Hold, "Hold"),
            ] {
                ui.selectable_value(&mut b.trigger, trigger, t(name));
            }
            ui.label(t("Priority"));
            ui.add(DragValue::new(&mut b.priority));
        });
        ui.horizontal(|ui| {
            ui.label(t("Arguments"));
            if matches!(
                b.command.as_str(),
                "layer.activate" | "layer.toggle" | "layer.push" | "layer.hold"
            ) {
                let args = serde_json::from_str::<Value>(&self.args).unwrap_or_default();
                let name = targets.iter().find(|(id, _)| args["layer"] == *id);
                ComboBox::from_id_salt("switch")
                    .width(95.)
                    .selected_text(
                        name.map_or_else(|| t("Choose a layer"), |(_, name)| name.clone()),
                    )
                    .show_ui(ui, |ui| {
                        for (id, name) in targets {
                            if ui
                                .selectable_label(args["layer"] == *id, name)
                                .on_hover_text(id)
                                .clicked()
                            {
                                self.args = json!({"layer":id}).to_string();
                            }
                        }
                    });
            }
            ui.add(
                TextEdit::singleline(&mut self.args)
                    .code_editor()
                    .desired_width(f32::INFINITY)
                    .hint_text("{}"),
            );
        });
        ui.horizontal_wrapped(|ui| {
            ui.label("when");
            ui.add(TextEdit::singleline(&mut b.when).desired_width(180.));
            ui.label(t("Label"));
            ui.add(TextEdit::singleline(&mut b.label).desired_width(90.));
            let mut color = b.color.unwrap_or([120, 140, 170]);
            if ui.color_edit_button_srgb(&mut color).changed() {
                b.color = Some(color);
            }
            if b.color.is_some() && ui.small_button("×").clicked() {
                b.color = None;
            }
        });
        let valid = (|| {
            b.args = if self.args.trim().is_empty() {
                Value::Null
            } else {
                serde_json::from_str(&self.args).map_err(|e| e.to_string())?
            };
            check_binding(b)
        })();
        let warning = ui.visuals().warn_fg_color;
        if name.is_none() {
            ui.colored_label(warning, t("Command unavailable"));
        }
        if let Err(error) = &valid {
            ui.colored_label(warning, error);
        }
        if let Some((_, other)) = bindings.iter().enumerate().find(|(i, other)| {
            Some(*i) != self.index
                && other.enabled
                && b.enabled
                && (other.trigger == Trigger::Release) == (b.trigger == Trigger::Release)
                && actions::normalize(&other.key) == actions::normalize(&b.key)
        }) {
            ui.colored_label(
                warning,
                format!("{}   {}", t("Also assigned to"), other.command),
            );
        }
        let mut done = false;
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(valid.is_ok(), Button::new(t("Apply")))
                .clicked()
            {
                if let Some(i) = self.index {
                    bindings[i] = b.clone();
                } else {
                    bindings.push(b.clone());
                }
                done = true;
            }
            if matches!(b.command.as_str(), "midi.note" | "midi.note_on")
                && ui
                    .add_enabled(
                        valid.is_ok() && midi.valid() && midi.pitch(&b.args).is_some(),
                        Button::new(t("Audition")),
                    )
                    .clicked()
            {
                keyboard.audition(midi, b);
            }
            if let Some(i) = self.index {
                if ui.button(t("Duplicate binding")).clicked() {
                    self.index = None;
                    b.id = model::next_id(bindings);
                }
                if ui.button(t("Remove")).clicked() {
                    bindings.remove(i);
                    done = true;
                }
            }
            if ui.button(t("Cancel")).clicked() {
                done = true;
            }
            ui.weak(&b.id);
        });
        done
    }
}
