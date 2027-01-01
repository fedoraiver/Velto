use super::mapping::{Layout as KeyLayout, Mapping, ROOTS, Scale};
use super::*;
use crate::{
    actions::{self, TapHold},
    extensions::Extensions,
};
use egui::*;
use serde::{Deserialize, Serialize};

mod presets;

#[derive(Serialize, Deserialize)]
struct Config {
    keys: Keymap,
    layers: Vec<Layer>,
}

fn binding_title(b: &Binding, command: &str) -> String {
    let mut title = command.to_owned();
    if b.command.starts_with("layer.")
        && let Some(layer) = b.args["layer"].as_str()
    {
        title.push_str(&format!(" → {layer}"));
    }
    if let Some(hold) = &b.tap_hold {
        title.push_str(&format!(" / layer.hold → {}", hold.layer));
    }
    title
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

    fn targets(&self, zh: bool) -> Vec<(String, String)> {
        std::iter::once((BASE.to_owned(), tr(zh, "Default")))
            .chain(self.layers.iter().map(|l| (l.id.clone(), l.title().into())))
            .collect()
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
        let cleanup = |b: &mut Binding| {
            if b.tap_hold.as_ref().is_some_and(|tap| tap.layer == id) {
                b.tap_hold = None;
            }
            !(b.command.starts_with("layer.") && b.args["layer"] == id)
        };
        self.keys.retain_mut(cleanup);
        for l in &mut self.layers {
            if l.extends.as_ref() == Some(&id) {
                l.extends = None;
            }
            l.bindings.retain_mut(cleanup);
        }
    }

    fn import(text: &str) -> Result<Self, String> {
        let mut file: Self = serde_json::from_str(text).map_err(|e| e.to_string())?;
        validate(&file.keys, &file.layers)?;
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
    presets: presets::Panel,
    mouse_draft: Option<Keymap>,
    pub destinations: Vec<(String, String)>,
    config: Option<Config>,
    selected: Option<usize>,
    edit: Option<Edit>,
    search: String,
    reveal: Option<Reveal>,
    json: Option<String>,
    message: String,
    pressed: HashSet<Key>,
}

enum Reveal {
    Command { id: String, layer: String },
    Bindings,
    Layer,
}

struct Edit {
    index: Option<usize>,
    b: Binding,
    args: String,
    recording: Option<Recording>,
}

#[derive(Default)]
struct Recording {
    steps: Vec<String>,
    clipboard: actions::ClipboardKeys,
}

impl Editor {
    pub(crate) fn reveal_setting(&mut self, item: &str, layer: Option<&str>) {
        self.reveal = match item {
            "keys" => Some(Reveal::Bindings),
            "layers" => Some(Reveal::Layer),
            _ => item.strip_prefix("action:").map(|id| Reveal::Command {
                id: id.to_owned(),
                layer: layer.unwrap_or(BASE).to_owned(),
            }),
        };
    }

    pub(crate) fn has_draft(&self, desktop: &Desktop) -> bool {
        self.edit.is_some()
            || self.json.is_some()
            || self.mouse_draft.is_some()
            || self.presets.has_draft()
            || self.config.as_ref().is_some_and(|config| {
                config.keys != desktop.keys || config.layers != desktop.layers
            })
    }

    pub(crate) fn recording(&self) -> bool {
        self.edit
            .as_ref()
            .is_some_and(|edit| edit.recording.is_some())
    }

    pub fn cancel(&mut self) {
        self.reveal = None;
        if let Some(edit) = &mut self.edit {
            edit.recording = None;
        }
        self.pressed.clear();
    }

    fn select(&mut self, index: Option<usize>) {
        self.reveal = None;
        self.selected = index;
        self.edit = None;
        self.message.clear();
        self.search.clear();
    }

    pub fn draw_presets(
        &mut self,
        ui: &mut Ui,
        d: &mut Desktop,
        zh: bool,
        extensions: &mut Extensions,
        mouse_page: bool,
    ) {
        if let Some(scope) = self.presets.draw(ui, d, extensions, zh, mouse_page) {
            if scope != presets::Scope::Mouse {
                self.select(None);
                self.json = None;
                self.pressed.clear();
                self.config = None;
            }
            if scope != presets::Scope::Keyboard {
                self.mouse_draft = None;
            }
            extensions.keyboard.reload();
            extensions.clear_pending();
        }
    }

    pub fn draw_mouse(
        &mut self,
        ui: &mut Ui,
        d: &mut Desktop,
        zh: bool,
        extensions: &mut Extensions,
    ) {
        // A gesture or condition can be incomplete while typing. Only publish
        // rows that can also be saved in the active preset.
        let mut rows = self
            .mouse_draft
            .take()
            .unwrap_or_else(|| d.mouse_bindings.clone());
        crate::mouse::editor(ui, &mut rows, extensions, zh);
        if rows == d.mouse_bindings {
            return;
        }
        let mut maps = d.keymaps.clone();
        if let Err(error) = maps.capture_mouse(&rows) {
            ui.colored_label(d.theme.warning, error);
            if !ui.button(tr(zh, "Discard mouse edits")).clicked() {
                self.mouse_draft = Some(rows);
            }
            return;
        }
        d.mouse_bindings = rows;
        d.keymaps = maps;
        extensions.keyboard.reload();
        extensions.clear_pending();
    }

    pub fn draw(&mut self, ui: &mut Ui, d: &mut Desktop, zh: bool, extensions: &mut Extensions) {
        let mut config = self.config.take().unwrap_or_else(|| Config::read(d));
        let t = |s: &str| tr(zh, s);
        let mut reveal = self.reveal.take();
        if let Some(target) = &reveal {
            // An open binding draft owns its index in the selected layer.
            // Never retarget that index to the same row in another layer.
            let layer = match target {
                Reveal::Command { layer, .. } => config.layers.iter().position(|l| l.id == *layer),
                Reveal::Bindings => None,
                Reveal::Layer => self
                    .selected
                    .or_else(|| (!config.layers.is_empty()).then_some(0)),
            };
            if self.edit.is_some() && layer != self.selected {
                self.reveal = reveal.take();
            } else {
                self.selected = layer;
                match target {
                    Reveal::Command { id, .. } => self.search.clone_from(id),
                    Reveal::Bindings => self.search.clear(),
                    Reveal::Layer => {}
                }
            }
        }
        let reveal_search = matches!(reveal, Some(Reveal::Command { .. }));
        let reveal_bindings = matches!(reveal, Some(Reveal::Bindings));
        let reveal_layer = matches!(reveal, Some(Reveal::Layer));
        let mut commands = extensions.commands(zh);
        commands.extend(COMMANDS.iter().map(|c| (c.to_string(), c.to_string())));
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
                d.keymaps = presets::factory(&d.keymaps);
                self.presets = Default::default();
                config = Config {
                    keys: keys(),
                    layers: layers(),
                };
                self.select(None);
            }
        });
        if let Some(i) = self.selected {
            ui.push_id(config.layers[i].id.clone(), |ui| {
                CollapsingHeader::new(t("Layer settings"))
                    .open(reveal_layer.then_some(true))
                    .show(ui, |ui| {
                        layer_settings(ui, &mut config.layers, i, zh, &self.destinations)
                    });
                mapping_settings(ui, &mut config.layers[i], zh);
            });
        } else {
            ui.weak(t(
                "Select a key to edit its bindings. Choose a layer command to switch layers.",
            ));
        }
        ui.separator();
        let bindings = config.bindings(self.selected);
        let midi = self
            .selected
            .map(|i| config.layers[i].midi.clone())
            .unwrap_or_default();
        let mapped = self
            .selected
            .and_then(|i| config.layers[i].mapping.as_ref())
            .filter(|m| m.validate().is_ok())
            .map_or_else(Vec::new, Mapping::bindings);
        if let Some(note) = self.grid(ui, bindings, &mapped, d, zh)
            && midi.valid()
        {
            extensions.keyboard.audition(&midi, &note);
        }
        ui.horizontal_wrapped(|ui| {
            if ui.button(t("Add binding")).clicked() {
                let mut edit = Edit::new(bindings, "", None);
                if commands.iter().any(|(id, _)| id == &self.search) {
                    edit.b.command.clone_from(&self.search);
                    edit.args = example(&self.search, &config.targets(zh));
                }
                self.edit = Some(edit);
            }
            let search = ui.add(
                TextEdit::singleline(&mut self.search)
                    .desired_width(150.)
                    .hint_text(t("Find an action")),
            );
            if reveal_search || reveal_bindings {
                search.scroll_to_me(Some(egui::Align::Center));
            }
            if reveal_search {
                search.request_focus();
            }
            ui.collapsing(t("Context keys"), |ui| {
                ui.monospace(conditions::KEYS.join(", "));
            });
        });
        if !self.search.is_empty() {
            self.list(ui, bindings, &commands);
        } else {
            CollapsingHeader::new(format!("{} ({})", t("All bindings"), bindings.len()))
                .open(reveal_bindings.then_some(true))
                .show(ui, |ui| self.list(ui, bindings, &commands));
        }
        if let Some(edit) = &mut self.edit {
            let targets = config.targets(zh);
            let bindings = self
                .selected
                .map_or(&mut config.keys, |i| &mut config.layers[i].bindings);
            ui.separator();
            if self.reveal.is_some() {
                ui.colored_label(
                    d.theme.warning,
                    t("Apply or cancel the current binding edit before switching layers."),
                );
            }
            if edit.draw(
                ui,
                bindings,
                BindingChoices {
                    commands: &commands,
                    targets: &targets,
                },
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
            ui.label(t(
                "Importing bindings does not run scripts or grant permissions.",
            ));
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
        if let Err(error) = validate(&config.keys, &config.layers) {
            ui.colored_label(d.theme.warning, error);
        } else if config.layers != d.layers || config.keys != d.keys {
            if let Err(error) = d.keymaps.capture(&config.keys) {
                ui.colored_label(d.theme.warning, error);
                self.config = Some(config);
                return;
            }
            d.layers.clone_from(&config.layers);
            d.keys.clone_from(&config.keys);
            extensions.keyboard.reload();
            extensions.clear_pending();
        }
        self.config = Some(config);
    }

    fn list(&mut self, ui: &mut Ui, bindings: &Keymap, commands: &[(String, String)]) {
        let term = self.search.to_lowercase();
        let exact = commands.iter().any(|(id, _)| id == &self.search);
        ScrollArea::vertical()
            .id_salt(("bindings", self.selected, &self.search))
            .max_height(135.)
            .show(ui, |ui| {
                for (i, b) in bindings.iter().enumerate() {
                    let name = commands
                        .iter()
                        .find(|(id, _)| *id == b.command)
                        .map_or(&b.command, |(_, n)| n);
                    let name = binding_title(b, name);
                    let label = format!("{}    {}    {}   {}", b.key, name, b.label, b.when);
                    if exact && b.command != self.search {
                        continue;
                    }
                    if !exact
                        && !format!("{label} {} {}", b.command, b.id)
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

    fn grid(
        &mut self,
        ui: &mut Ui,
        bindings: &Keymap,
        mapped: &Keymap,
        d: &Desktop,
        zh: bool,
    ) -> Option<Binding> {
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
                (0., "Escape F1 F2 F3 F4 F5 F6 F7 F8 F9 F10 F11 F12"),
                (0., "1 2 3 4 5 6 7 8 9 0 Minus Equals"),
                (0.4, "Q W E R T Y U I O P OpenBracket CloseBracket"),
                (0.7, "A S D F G H J K L Semicolon Quote"),
                (1.1, "Z X C V B N M Comma Period Slash"),
                (3.2, "Space"),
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
                        let generated = mapped.iter().find(|b| b.key.eq_ignore_ascii_case(key));
                        let explicit = index.map(|i| &bindings[i]);
                        let override_binding = explicit.filter(|b| b.enabled);
                        let b = override_binding.or(generated).or(explicit);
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
                            } else if binding.tap_hold.is_some() {
                                label.push_str(&format!("\n{}", tr(zh, "Tap-Hold")));
                            } else if binding.command == "layer.oneshot" {
                                label.push_str("\n1×");
                            }
                        }
                        let mut button = Button::new(RichText::new(label).size(11.)).wrap();
                        if let Some(b) = b.filter(|b| b.enabled) {
                            let base = if override_binding.is_none() {
                                d.theme.success
                            } else {
                                d.theme.accent
                            };
                            let color =
                                b.color.map_or(base, |[r, g, b]| Color32::from_rgb(r, g, b));
                            button = button.fill(color.gamma_multiply(0.35));
                        }
                        if pressed {
                            button = button.fill(d.theme.accent);
                        }
                        if selected {
                            button = button.stroke(Stroke::new(1.5, d.theme.accent));
                        }
                        let key_width = if key == "Space" { width * 6. } else { width };
                        let response = ui.add_sized([key_width, 31.], button);
                        if let Some(b) = b.filter(|b| {
                            b.enabled && matches!(b.command.as_str(), "midi.note" | "midi.note_on")
                        }) {
                            if response.hovered() {
                                crate::cursor::mark(
                                    ui,
                                    response.rect,
                                    crate::cursor::Kind::Audition,
                                );
                            }
                            if response.secondary_clicked() {
                                audition = Some(b.clone());
                            }
                            let pitch = b.args["note"]
                                .as_u64()
                                .filter(|&n| n <= 127)
                                .map_or_else(String::new, |n| mapping::note_name(n as u8));
                            response.clone().on_hover_text(format!(
                                "{} {} · {}",
                                b.command,
                                pitch,
                                tr(zh, "Right-click to audition")
                            ));
                        } else {
                            response.clone().on_hover_text(
                                b.map_or_else(|| key.to_owned(), |b| binding_title(b, &b.command)),
                            );
                        }
                        if response.clicked() {
                            let mut edit = Edit::new(bindings, &key.to_lowercase(), index);
                            if index.is_none()
                                && let Some(note) = generated
                            {
                                edit.b.args = note.args.clone();
                                edit.args = note.args.to_string();
                            }
                            self.edit = Some(edit);
                        }
                    }
                });
            }
        });
        audition
    }
}

fn mapping_settings(ui: &mut Ui, layer: &mut Layer, zh: bool) {
    let t = |s: &str| tr(zh, s);
    let mut enabled = layer.mapping.is_some();
    if ui.checkbox(&mut enabled, t("Scale mapping")).changed() {
        layer.mapping = enabled.then(Mapping::default);
    }
    let Some(m) = &mut layer.mapping else { return };
    ui.horizontal_wrapped(|ui| {
        ComboBox::from_id_salt("scale")
            .width(110.)
            .selected_text(t(m.scale.name()))
            .show_ui(ui, |ui| {
                for scale in Scale::ALL {
                    ui.selectable_value(&mut m.scale, scale, t(scale.name()));
                }
            });
        ui.label(t("Root"));
        ComboBox::from_id_salt("root")
            .width(38.)
            .selected_text(ROOTS[usize::from(m.root)])
            .show_ui(ui, |ui| {
                for (i, root) in ROOTS.iter().enumerate() {
                    ui.selectable_value(&mut m.root, i as u8, *root);
                }
            });
        ui.label(t("Starting octave"));
        ui.add(DragValue::new(&mut m.octave).range(-1..=9));
        ComboBox::from_id_salt("key_order")
            .width(95.)
            .selected_text(t(m.layout.name()))
            .show_ui(ui, |ui| {
                for layout in KeyLayout::ALL {
                    let prior = m.order().to_string();
                    if ui
                        .selectable_value(&mut m.layout, layout, t(layout.name()))
                        .changed()
                        && layout == KeyLayout::Custom
                        && m.keys.is_empty()
                    {
                        m.keys = prior;
                    }
                }
            });
    });
    if m.layout == KeyLayout::Custom {
        ui.add(
            TextEdit::singleline(&mut m.keys)
                .desired_width(f32::INFINITY)
                .hint_text(t("Physical keys separated by spaces")),
        );
    } else {
        ui.monospace(m.order().to_ascii_uppercase());
    }
    ui.weak(t(
        "Select a scale key to override it. Remove the binding to restore the scale.",
    ));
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
        ui.label(t("Target"));
        if let Some(targets) = &mut m.targets {
            let mut remove = None;
            for (i, target) in targets.iter_mut().enumerate() {
                ui.add(TextEdit::singleline(target).desired_width(117.));
                if ui.small_button("−").on_hover_text(t("Remove")).clicked() {
                    remove = Some(i);
                }
            }
            if let Some(i) = remove {
                targets.remove(i);
                if targets.len() <= 1 {
                    m.target = targets.pop().unwrap_or_else(|| "selected_track".into());
                    m.targets = None;
                }
            }
        } else {
            ui.add(TextEdit::singleline(&mut m.target).desired_width(117.));
        }
        if ui
            .small_button("+")
            .on_hover_text(t("Add target"))
            .clicked()
        {
            let targets = m
                .targets
                .get_or_insert_with(|| vec![std::mem::take(&mut m.target)]);
            targets.push(String::new());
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

fn suggested_layer(targets: &[(String, String)]) -> &str {
    targets
        .iter()
        .find(|(id, _)| id != BASE)
        .map_or(BASE, |(id, _)| id.as_str())
}

fn example(command: &str, targets: &[(String, String)]) -> String {
    match command {
        "layer.activate" | "layer.toggle" | "layer.hold" | "layer.push" | "layer.oneshot" => {
            return json!({"layer":suggested_layer(targets)}).to_string();
        }
        "midi.note" | "midi.note_on" | "midi.note_off" => r#"{"note":60}"#,
        "midi.chord" => r#"{"notes":[60,64,67]}"#,
        "midi.cc" => r#"{"controller":11,"value":96,"release_value":127}"#,
        "midi.program_change" => r#"{"program":0}"#,
        "midi.pitch_bend" => r#"{"value":2048}"#,
        "midi.aftertouch" => r#"{"value":64}"#,
        "midi.octave" | "midi.transpose" | "midi.velocity" | "midi.channel" => r#"{"delta":1}"#,
        "midi.target" => r#"{"target":"selected_track"}"#,
        _ => "",
    }
    .into()
}

struct BindingChoices<'a> {
    commands: &'a [(String, String)],
    targets: &'a [(String, String)],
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
        let Some(Recording { steps, clipboard }) = &mut self.recording else {
            return;
        };
        // The recorder owns its gesture independently of any piano roll.
        let editing = ui.ctx().text_edit_focused();
        let active = ui.input_mut(|input| {
            let active = !editing
                && input.focused
                && !input
                    .events
                    .iter()
                    .any(|e| matches!(e, Event::WindowFocused(false)));
            clipboard.translate(input, "settings", active);
            active
        });
        let mut cancel = false;
        if active {
            for stroke in actions::strokes(ui.ctx(), self.b.physical) {
                if stroke.rsplit('+').next() == Some("escape") {
                    cancel = true;
                    break;
                }
                if steps.len() < 8 {
                    steps.push(stroke);
                }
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
        BindingChoices { commands, targets }: BindingChoices<'_>,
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
                    .hint_text(t("Key sequence")),
            );
            ui.selectable_value(&mut b.physical, true, t("Physical"));
            ui.selectable_value(&mut b.physical, false, t("Logical"));
            if ui.button(t("Record")).clicked() {
                self.recording = Some(Recording::default());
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
                            self.args = example(id, targets);
                        }
                    }
                });
            for (trigger, name) in [
                (Trigger::Press, "Press"),
                (Trigger::Release, "Release"),
                (Trigger::Hold, "Hold"),
            ] {
                if ui
                    .selectable_label(b.tap_hold.is_none() && b.trigger == trigger, t(name))
                    .clicked()
                {
                    b.tap_hold = None;
                    b.trigger = trigger;
                }
            }
            if ui
                .selectable_label(b.tap_hold.is_some(), t("Tap-Hold"))
                .clicked()
            {
                b.trigger = Trigger::Press;
                b.tap_hold.get_or_insert_with(|| TapHold {
                    layer: suggested_layer(targets).into(),
                    ..Default::default()
                });
            }
            ui.label(t("Priority"));
            ui.add(DragValue::new(&mut b.priority));
        });
        if let Some(tap) = &mut b.tap_hold {
            ui.horizontal_wrapped(|ui| {
                ui.label(t("Tap runs the command. Hold for"));
                ComboBox::from_id_salt("hold_layer")
                    .width(90.)
                    .selected_text(
                        targets
                            .iter()
                            .find(|(id, _)| id == &tap.layer)
                            .map_or_else(|| t("Choose a layer"), |(_, name)| name.clone()),
                    )
                    .show_ui(ui, |ui| {
                        for (id, name) in targets {
                            ui.selectable_value(&mut tap.layer, id.clone(), name)
                                .on_hover_text(id);
                        }
                    });
                ui.label(t("Threshold"));
                ui.add(
                    DragValue::new(&mut tap.threshold_ms)
                        .range(1..=5000)
                        .suffix(" ms"),
                );
                ui.checkbox(&mut tap.on_other_key, t("Hold on another key press"));
            });
        }
        ui.horizontal(|ui| {
            ui.label(t("Arguments"));
            if matches!(b.command.as_str(), "midi.note" | "midi.note_on")
                && let Ok(mut args) = serde_json::from_str::<Value>(&self.args)
                && let Some(mut note) = args["note"].as_u64().filter(|&n| n <= 127)
            {
                if ui.add(DragValue::new(&mut note).range(0..=127)).changed() {
                    args["note"] = json!(note);
                    self.args = args.to_string();
                }
                ui.monospace(mapping::note_name(note as u8));
            }
            if matches!(
                b.command.as_str(),
                "layer.activate" | "layer.toggle" | "layer.push" | "layer.hold" | "layer.oneshot"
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
            check_binding(b)?;
            model::check_targets(b, |id| targets.iter().any(|(target, _)| target == id))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_search_reveals_the_matching_layer_without_retargeting_a_draft() {
        let mut editor = Editor::default();
        let mut desktop = Desktop::default();
        let mut extensions = Extensions::default();
        let ctx = Context::default();
        let mut draw = |editor: &mut Editor| {
            let mut out = ctx.run_ui(RawInput::default(), |ui| {
                editor.draw(ui, &mut desktop, false, &mut extensions)
            });
            out.textures_delta.clear();
        };
        editor.reveal_setting("action:velto.save", Some(BASE));
        draw(&mut editor);
        assert_eq!(editor.search, actions::Action::Save.id());
        let config = editor.config.as_ref().unwrap();
        let layer = config.layers[0].id.clone();
        let before = config.keys[0].clone();
        editor.edit = Some(Edit::new(&config.keys, "", Some(0)));
        editor.reveal_setting("action:midi.note", Some(&layer));
        draw(&mut editor);
        assert_eq!(editor.selected, None);
        assert_eq!(editor.edit.as_ref().unwrap().b, before);
        assert_eq!(editor.search, actions::Action::Save.id());
        editor.edit = None;
        draw(&mut editor);
        assert_eq!(editor.selected, Some(0));
        assert_eq!(editor.search, "midi.note");
        editor.reveal_setting("keys", None);
        draw(&mut editor);
        assert_eq!(editor.selected, None);
        assert!(editor.search.is_empty());
        assert!(desktop == Desktop::default());
        assert!(extensions.pending.is_none());
    }

    #[test]
    fn settings_search_add_binding_uses_the_requested_unbound_action_only_on_click() {
        let mut editor = Editor::default();
        let mut desktop = Desktop::load(json!({"keys":[],"layers":[]})).unwrap();
        let mut extensions = Extensions::default();
        let ctx = Context::default();
        editor.reveal_setting("action:velto.save", None);
        crate::preferences::click_input(&ctx, "Add binding", |ui| {
            editor.draw(ui, &mut desktop, false, &mut extensions)
        });
        let edit = editor.edit.as_ref().unwrap();
        assert_eq!(edit.b.command, actions::Action::Save.id());
        assert!(edit.args.is_empty());
        assert!(desktop.keys.is_empty());
        assert!(desktop.keymaps.current().unwrap().is_empty());
        assert!(extensions.pending.is_none());
    }

    #[test]
    fn close_last_floating_window_does_not_capture_the_recorders_cancel_key() {
        let mut studio = crate::Studio::default();
        let (doc, _) = crate::arrangement::tests::document();
        studio.doc = Some(Box::new(doc));
        let ctx = Context::default();
        studio.settings.open = true;
        assert!(
            crate::editor::live_tests::click(&ctx, &mut studio, 0, "Keyboard & Mouse").is_none()
        );
        let mut edit = Edit::new(&studio.desktop.keys, "f12", None);
        edit.recording = Some(Recording::default());
        studio.settings.keyboard.edit = Some(edit);
        crate::floating::tests::escape(&ctx, &mut studio);
        assert!(!studio.settings.keyboard.recording());
        assert!(studio.settings.open);
        assert_eq!(studio.settings.keyboard.edit.as_ref().unwrap().b.key, "f12");
        crate::floating::tests::escape(&ctx, &mut studio);
        assert!(studio.settings.open);
    }

    #[test]
    fn keyboard_guide_configuration_roundtrips_and_layer_deletion_preserves_the_tap() {
        let guide = include_str!("../../../docs/keyboard.md");
        let text = guide
            .split_once("```json")
            .unwrap()
            .1
            .split_once("```")
            .unwrap()
            .0;
        let mut cfg = Config::import(text).unwrap();
        let d = Desktop::load(json!(cfg)).unwrap();
        assert_eq!(d.layers, cfg.layers);
        assert_eq!(d.keys, cfg.keys);
        assert_eq!(
            d.layers[0].mapping.as_ref().unwrap().bindings()[0].args["note"],
            50
        );
        assert_eq!(d.keys[2].tap_hold.as_ref().unwrap().threshold_ms, 200);
        cfg.remove(0);
        assert_eq!(cfg.keys.len(), 2);
        assert_eq!(cfg.keys[0].command, "velto.play");
        assert!(cfg.keys[0].tap_hold.is_none());
        assert!(Config::import(&json!(cfg).to_string()).is_ok());
    }

    #[test]
    fn import_and_desktop_loading_reject_invalid_scale_and_gesture_settings() {
        let reject = |config: Value| {
            assert!(Config::import(&config.to_string()).is_err(), "{config}");
            assert!(Desktop::load(config.clone()).is_err(), "{config}");
        };
        for mapping in [
            json!({"root":12}),
            json!({"octave":-2}),
            json!({"scale":"unknown"}),
            json!({"layout":"custom","keys":""}),
            json!({"layout":"custom","keys":"a A"}),
            json!({"layout":"custom","keys":"escape"}),
            json!({"layout":"custom","keys":"ctrl+s"}),
        ] {
            reject(json!({"keys":[],"layers":[{"id":"lead","mapping":mapping}]}));
        }
        for b in [
            json!({"key":"a","command":"layer.oneshot","args":{"layer":"missing"}}),
            json!({"key":"a","command":"velto.play","tap_hold":{"layer":"missing"}}),
            json!({"key":"a","command":"velto.play","tap_hold":{"threshold_ms":0}}),
            json!({"key":"a","command":"velto.play","tap_hold":{"threshold_ms":5001}}),
            json!({"key":"a","command":"velto.play","tap_hold":{},"trigger":"release"}),
            json!({"key":"escape","command":"velto.play","tap_hold":{}}),
        ] {
            reject(json!({"keys":[b],"layers":[{"id":"piano"}]}));
        }
    }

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
    fn diagram_edits_a_generated_note_and_opts_space_into_tap_hold() {
        let mut editor = Editor::default();
        let mut desktop = Desktop::default();
        let mut extensions = Extensions::default();
        let ctx = Context::default();
        let mut click = |editor: &mut Editor, label: &str| {
            let mut frame = |events| {
                let mut output = ctx.run_ui(
                    RawInput {
                        events,
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(600., 1100.))),
                        ..Default::default()
                    },
                    |ui| editor.draw(ui, &mut desktop, false, &mut extensions),
                );
                output.textures_delta.clear();
                output.shapes
            };
            frame(vec![]);
            let pos = frame(vec![])
                .iter()
                .find_map(|s| match &s.shape {
                    Shape::Text(text) if text.galley.text() == label => {
                        Some(text.pos + text.galley.rect.center().to_vec2())
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("Missing control '{label}'"));
            for pressed in [true, false] {
                frame(vec![
                    Event::PointerMoved(pos),
                    Event::PointerButton {
                        pos,
                        button: PointerButton::Primary,
                        pressed,
                        modifiers: Modifiers::NONE,
                    },
                ]);
            }
        };
        click(&mut editor, Key::Space.symbol_or_name());
        click(&mut editor, "Tap-Hold");
        click(&mut editor, "Hold on another key press");
        click(&mut editor, "Apply");
        editor.select(Some(0));
        click(&mut editor, "S\n62");
        let draft = editor.edit.as_mut().unwrap();
        assert!(draft.index.is_none());
        assert_eq!(draft.b.args["note"], 62);
        draft.args = json!({"note":77}).to_string();
        click(&mut editor, "Apply");
        let saved = Desktop::load(json!(desktop)).unwrap();
        let note = saved.layers[0].bindings.last().unwrap();
        assert_eq!(note.key, "s");
        assert_eq!(note.args["note"], 77);
        assert!(note.physical);
        let space = saved.keys.iter().find(|b| b.key == "space").unwrap();
        assert_eq!(space.command, "velto.play");
        assert!(!space.tap_hold.as_ref().unwrap().on_other_key);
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
    fn macos_command_recording_uses_native_clipboard_strokes_without_pasting_text() {
        let ctx = Context::default();
        let mut edit = Edit::new(&Desktop::default().keys, "f12", None);
        edit.recording = Some(Recording::default());
        let cmd = Modifiers::MAC_CMD | Modifiers::COMMAND;
        let key = |key, pressed| Event::Key {
            key,
            physical_key: Some(key),
            modifiers: cmd,
            pressed,
            repeat: false,
        };
        for events in [
            vec![
                key(Key::SuperLeft, true),
                Event::ModifiersChanged(cmd),
                Event::Copy,
                key(Key::C, false),
            ],
            vec![Event::Cut, key(Key::X, false)],
            vec![Event::Paste("ignored".into()), key(Key::V, false)],
            vec![key(Key::V, false), key(Key::V, false)],
        ] {
            ctx.run_ui(
                RawInput {
                    events,
                    ..Default::default()
                },
                |ui| edit.record(ui, false),
            )
            .drop_without_applying_deltas();
        }
        assert_eq!(edit.b.key, "f12");
        crate::preferences::click_input(&ctx, "Use keys", |ui| edit.record(ui, false));
        assert_eq!(edit.b.key, "ctrl+c ctrl+x ctrl+v ctrl+v ctrl+v");
        assert!(edit.recording.is_none());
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
            edit.recording = Some(Recording::default());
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
            let recording = editor.edit.as_ref().unwrap().recording.as_ref().unwrap();
            assert_eq!(recording.steps[0], expected);
            assert!(rx.try_recv().is_err());
        }
    }
}
