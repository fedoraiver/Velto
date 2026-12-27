//! The engine owns the trusted action registry. UI preferences only reference IDs.
use crate::{
    actions::{self, Action, Binding, Chords, Keymap},
    preferences::Desktop,
    tr,
};
use egui::*;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use velto_protocol::conditions;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Placement {
    pub menu: bool,
    pub toolbar: bool,
    pub context: bool,
    pub use_default_shortcut: bool,
}

impl Default for Placement {
    fn default() -> Self {
        Self {
            menu: true,
            toolbar: false,
            context: false,
            use_default_shortcut: true,
        }
    }
}

#[derive(Default)]
pub struct Extensions {
    pub registry: Vec<Value>,
    pub pending: Option<Value>,
    pub tasks: Vec<Value>,
    arguments: BTreeMap<String, String>,
    chords: Chords,
    search: String,
    message: String,
    filter: String,
}

fn text<'a>(a: &'a Value, k: &str) -> &'a str {
    a[k].as_str().unwrap_or_default()
}
fn installed(a: &Value) -> bool {
    matches!(text(a, "kind"), "script" | "macro") && text(a, "id").starts_with("user.")
}
pub(crate) fn defaults_for(action: &Value) -> Value {
    let mut values = json!({});
    if let Some(props) = action["inputSchema"]["properties"].as_object() {
        for (name, prop) in props {
            if let Some(value) = prop.get("default") {
                values[name] = value.clone();
            }
        }
    }
    for c in action["panel"]["controls"].as_array().into_iter().flatten() {
        if let Some(key) = c["key"].as_str()
            && values.get(key).is_none()
        {
            values[key] = c
                .get("default")
                .cloned()
                .unwrap_or_else(|| match text(c, "kind") {
                    "slider" => json!(c["min"].as_f64().unwrap_or(0.)),
                    "toggle" => json!(false),
                    _ => json!(""),
                });
        }
    }
    values
}

impl Extensions {
    pub fn waiting(&self) -> Option<&str> {
        self.chords.waiting()
    }
    pub fn clear_pending(&mut self) {
        self.chords.clear();
    }
    pub fn queue(&mut self, id: &str) {
        if let Some(a) = self.registry.iter().find(|a| text(a, "id") == id) {
            let parsed = self
                .arguments
                .get(id)
                .map_or_else(|| Ok(defaults_for(a)), |v| serde_json::from_str(v));
            match parsed {
                Ok(arguments) if arguments.is_object() => {
                    self.pending = Some(json!({"id":id,"arguments":arguments}));
                    self.message.clear();
                }
                _ => self.message = "Expected a JSON object".into(),
            }
        }
    }
    fn bindings(&self, d: &Desktop, context: &Value) -> Keymap {
        let mut bindings = Vec::new();
        for a in self.registry.iter().filter(|a| installed(a)) {
            let command = text(a, "id");
            if text(a, "shortcut").is_empty()
                || !d
                    .placements
                    .get(command)
                    .cloned()
                    .unwrap_or_default()
                    .use_default_shortcut
            {
                continue;
            }
            bindings.push(Binding {
                command: command.to_owned(),
                key: text(a, "shortcut").to_owned(),
                when: text(a, "when").into(),
            });
        }
        for b in &d.keys {
            if let Some(a) = self.registry.iter().find(|a| text(a, "id") == b.command) {
                // A binding may narrow an installed command's condition but
                // cannot override it, even with malformed parentheses.
                if conditions::evaluate(text(a, "when"), context) != Ok(true) {
                    continue;
                }
            } else if actions::resolve(&b.command).is_none() {
                continue;
            }
            bindings.push(b.clone());
        }
        bindings
    }
    pub fn shortcut(&mut self, ctx: &Context, d: &Desktop, context: &Value) -> Option<Action> {
        let time = ctx.input(|i| i.time);
        self.chords.dispatch(&Vec::new(), context, time, None);
        let strokes = actions::strokes(ctx);
        if strokes.is_empty() {
            return None;
        }
        let mut keys = self.bindings(d, context);
        let buttons = d.panel_shortcuts(&self.registry, context);
        keys.extend(buttons.iter().map(|(b, _)| b.clone()));
        for key in strokes {
            if key.rsplit('+').next() == Some("escape")
                && self.waiting().is_some()
                && context["windowFocus"] == true
            {
                ctx.input_mut(|i| {
                    i.events.retain(|e| {
                        !matches!(
                            e,
                            Event::Key {
                                key: Key::Escape,
                                pressed: true,
                                ..
                            }
                        )
                    })
                });
                self.clear_pending();
                return None;
            }
            if let Some(command) = self.chords.dispatch(&keys, context, time, Some(&key)) {
                if let Some((_, button)) = buttons.into_iter().find(|(b, _)| b.command == command) {
                    return button.dispatch(self, context);
                }
                if let Some(action) = actions::resolve(&command) {
                    return Some(action);
                }
                self.queue(&command);
                return None;
            }
        }
        None
    }

    pub fn context_actions(&self, d: &Desktop) -> Vec<(String, String)> {
        self.registry
            .iter()
            .filter(|a| installed(a) && d.placements.get(text(a, "id")).is_some_and(|p| p.context))
            .map(|a| (text(a, "id").into(), text(a, "name").into()))
            .collect()
    }
    pub fn toolbar(&mut self, ui: &mut Ui, d: &Desktop, _zh: bool) {
        let mut run = None;
        for a in self.registry.iter().filter(|a| installed(a)) {
            let id = text(a, "id");
            if d.placements.get(id).is_some_and(|p| p.toolbar)
                && ui
                    .button(text(a, "name"))
                    .on_hover_text(text(a, "description"))
                    .clicked()
            {
                run = Some(id.to_owned());
            }
        }
        if let Some(id) = run {
            self.queue(&id);
        }
    }
    pub fn menu(&mut self, ui: &mut Ui, d: &Desktop, zh: bool) {
        let mut run = None;
        ui.add(
            TextEdit::singleline(&mut self.search)
                .hint_text(tr(zh, "Find an action"))
                .desired_width(215.),
        );
        let term = self.search.to_lowercase();
        let mut found = false;
        ScrollArea::vertical().max_height(330.).show(ui, |ui| {
            for a in self.registry.iter().filter(|a| installed(a)) {
                let id = text(a, "id");
                if !d.placements.get(id).cloned().unwrap_or_default().menu {
                    continue;
                }
                let name = text(a, "name");
                if !format!("{id} {name} {}", text(a, "category"))
                    .to_lowercase()
                    .contains(&term)
                {
                    continue;
                }
                found = true;
                let key = d.keys.iter().rev().find(|b| b.command == id).map_or_else(
                    || {
                        if d.placements
                            .get(id)
                            .is_some_and(|p| !p.use_default_shortcut)
                        {
                            ""
                        } else {
                            text(a, "shortcut")
                        }
                    },
                    |b| b.key.as_str(),
                );
                if ui
                    .add(Button::new(name).shortcut_text(key))
                    .on_hover_text(format!("{id}\n{}", text(a, "description")))
                    .clicked()
                {
                    run = Some(id.to_owned());
                    ui.close();
                }
            }
            if !found {
                ui.weak(tr(zh, "No matching actions"));
            }
        });
        if let Some(id) = run {
            self.queue(&id);
        }
    }

    pub fn settings(&mut self, ui: &mut Ui, d: &mut Desktop, zh: bool) -> Option<Value> {
        let mut cmd = None;
        let mut run = None;
        let mut count = 0;
        ui.label(tr(zh, "Only actions installed by the engine can run."));
        for a in self.registry.iter().filter(|a| installed(a)) {
            count += 1;
            let id = text(a, "id");
            let name = text(a, "name");
            ui.push_id(id, |ui| {
                CollapsingHeader::new(format!("{name}   /   {id}"))
                    .default_open(count == 1)
                    .show(ui, |ui| {
                        ui.label(text(a, "description"));
                        ui.weak(format!("{}   /   {}", text(a, "kind"), a["permissions"]));
                        if !text(a, "when").is_empty() {
                            ui.monospace(format!("when  {}", text(a, "when")));
                        }
                        let p = d.placements.entry(id.into()).or_default();
                        ui.horizontal_wrapped(|ui| {
                            ui.checkbox(&mut p.menu, tr(zh, "Menu"));
                            ui.checkbox(&mut p.toolbar, tr(zh, "Toolbar"));
                            ui.checkbox(&mut p.context, tr(zh, "Context menu"));
                            if !text(a, "shortcut").is_empty() {
                                ui.checkbox(
                                    &mut p.use_default_shortcut,
                                    format!("{}   {}", tr(zh, "Use default"), text(a, "shortcut")),
                                );
                            }
                        });
                        let raw = self
                            .arguments
                            .entry(id.into())
                            .or_insert_with(|| defaults_for(a).to_string());
                        if let Ok(mut values) = serde_json::from_str::<Value>(raw)
                            && values.is_object()
                        {
                            let before = values.clone();
                            if let Some(title) = a["panel"]["title"].as_str() {
                                ui.strong(title);
                            }
                            for c in a["panel"]["controls"]
                                .as_array()
                                .into_iter()
                                .flatten()
                                .take(64)
                            {
                                let Some(key) = c["key"].as_str() else {
                                    continue;
                                };
                                let label = c["label"].as_str().unwrap_or(key);
                                ui.push_id(key, |ui| match text(c, "kind") {
                                    "slider" => {
                                        let min = c["min"].as_f64().unwrap_or(0.);
                                        let max = c["max"].as_f64().unwrap_or(1.);
                                        let mut x = values[key].as_f64().unwrap_or(min);
                                        let integer = a["inputSchema"]["properties"][key]["type"]
                                            == "integer";
                                        let slider = Slider::new(&mut x, min..=max).text(label);
                                        if ui
                                            .add(if integer { slider.integer() } else { slider })
                                            .changed()
                                        {
                                            values[key] = if integer {
                                                json!(x.round() as i64)
                                            } else {
                                                json!(x)
                                            };
                                        }
                                    }
                                    "toggle" => {
                                        let mut value = values[key].as_bool().unwrap_or(false);
                                        if ui.checkbox(&mut value, label).changed() {
                                            values[key] = json!(value);
                                        }
                                    }
                                    "text" => {
                                        let mut value = text(&values, key).to_owned();
                                        ui.label(label);
                                        if ui.text_edit_singleline(&mut value).changed() {
                                            values[key] = json!(value);
                                        }
                                    }
                                    _ => (),
                                });
                            }
                            if values != before {
                                *raw = values.to_string();
                            }
                        }
                        ui.horizontal(|ui| {
                            ui.label(tr(zh, "Arguments"));
                            ui.add(TextEdit::singleline(raw).code_editor().desired_width(210.));
                            let valid =
                                serde_json::from_str::<Value>(raw).is_ok_and(|v| v.is_object());
                            if ui.add_enabled(valid, Button::new(tr(zh, "Run"))).clicked() {
                                run = Some(id.to_owned());
                            }
                        });
                    });
            });
        }
        if count == 0 {
            ui.weak(tr(zh, "No installed scripts or macros"));
        }
        if let Some(id) = run {
            self.queue(&id);
        }
        if !self.message.is_empty() {
            ui.colored_label(d.theme.warning, &self.message);
        }
        ui.separator();
        ui.horizontal(|ui| {
            ui.strong(tr(zh, "Jobs and logs"));
            if ui.button(tr(zh, "Refresh")).clicked() {
                cmd = Some(json!({"op":"get_actions_status"}));
            }
        });
        for task in self.tasks.iter().rev().take(64) {
            ui.push_id(task["job"].as_u64().unwrap_or_default(), |ui| {
                ui.horizontal(|ui| {
                    ui.label(format!(
                        "#{}   {}   {}",
                        task["job"],
                        text(task, "id"),
                        text(task, "state")
                    ));
                    if task["state"] == "running" && ui.button(tr(zh, "Cancel")).clicked() {
                        cmd = Some(json!({"op":"cancel_action","job":task["job"]}));
                    }
                });
                if let Some(error) = task["error"].as_str() {
                    ui.colored_label(d.theme.warning, error);
                }
                for log in task["logs"].as_array().into_iter().flatten().take(100) {
                    ui.monospace(log.as_str().unwrap_or_default());
                }
                if !task["result"].is_null() {
                    ui.monospace(task["result"].to_string());
                }
            });
        }
        cmd
    }

    pub fn keys(
        &mut self,
        ui: &mut Ui,
        d: &mut Desktop,
        zh: bool,
        capture: &mut Option<Recording>,
    ) {
        if let Some(recording) = capture {
            let mut cancel = false;
            for stroke in actions::strokes(ui.ctx()) {
                if stroke == "escape" {
                    cancel = true;
                    break;
                }
                if recording.steps.len() < 8 {
                    recording.steps.push(stroke);
                }
            }
            ui.horizontal_wrapped(|ui| {
                ui.label(tr(zh, "Recording keys"));
                ui.monospace(recording.steps.join(" "));
                if ui
                    .add_enabled(!recording.steps.is_empty(), Button::new(tr(zh, "Apply")))
                    .clicked()
                {
                    if let Some(b) = d.keys.get_mut(recording.row) {
                        b.key = recording.steps.join(" ");
                    }
                    cancel = true;
                }
                if ui.button(tr(zh, "Cancel")).clicked() {
                    cancel = true;
                }
            });
            if cancel {
                *capture = None;
            }
            return;
        }
        ui.label(tr(
            zh,
            "Use spaces between chords. Longer sequences win, then the last matching binding.",
        ));
        ui.collapsing(tr(zh, "Context keys"), |ui| {
            ui.monospace(conditions::KEYS.join(", "));
            ui.monospace("pianoRollFocus && notesSelected && !textInputFocus");
        });
        ui.horizontal_wrapped(|ui| {
            ui.add(
                TextEdit::singleline(&mut self.filter)
                    .hint_text(tr(zh, "Find an action"))
                    .desired_width(135.),
            );
            if ui.button(tr(zh, "Add binding")).clicked() {
                d.keys.push(Binding {
                    key: String::new(),
                    command: Action::Play.id().into(),
                    when: "windowFocus && !textInputFocus".into(),
                });
                self.filter.clear();
            }
            if ui.button(tr(zh, "Reset shortcuts")).clicked() {
                d.keys = actions::defaults();
            }
        });
        let names: Vec<_> = actions::CATALOG
            .iter()
            .map(|(a, n, _)| (a.id(), tr(zh, n)))
            .chain(
                self.registry
                    .iter()
                    .filter(|a| actions::resolve(text(a, "id")).is_none())
                    .map(|a| (text(a, "id"), text(a, "name").to_owned())),
            )
            .collect();
        let term = self.filter.to_lowercase();
        let mut remove = None;
        let mut clone = None;
        let mut swap = None;
        let size = d.keys.len();
        for (i, b) in d.keys.iter_mut().enumerate() {
            let name = names
                .iter()
                .find(|(id, _)| *id == b.command)
                .map_or_else(|| b.command.clone(), |(_, n)| n.clone());
            if !format!("{name} {} {} {}", b.command, b.key, b.when)
                .to_lowercase()
                .contains(&term)
            {
                continue;
            }
            ui.push_id(i, |ui| {
                ui.separator();
                ui.horizontal_wrapped(|ui| {
                    ComboBox::from_id_salt("command")
                        .width(140.)
                        .selected_text(name)
                        .show_ui(ui, |ui| {
                            for (id, title) in &names {
                                ui.selectable_value(&mut b.command, (*id).to_owned(), title)
                                    .on_hover_text(*id);
                            }
                        });
                    ui.add(
                        TextEdit::singleline(&mut b.key)
                            .desired_width(130.)
                            .hint_text("ctrl+k ctrl+s"),
                    );
                    if ui.small_button(tr(zh, "Record")).clicked() {
                        *capture = Some(Recording {
                            row: i,
                            steps: Vec::new(),
                        });
                    }
                    if ui
                        .small_button("+")
                        .on_hover_text(tr(zh, "Duplicate binding"))
                        .clicked()
                    {
                        clone = Some(i);
                    }
                    if ui.add_enabled(i > 0, Button::new("↑")).clicked() {
                        swap = Some((i, i - 1));
                    }
                    if ui.add_enabled(i + 1 < size, Button::new("↓")).clicked() {
                        swap = Some((i, i + 1));
                    }
                    if ui.small_button("×").clicked() {
                        remove = Some(i);
                    }
                });
                ui.horizontal(|ui| {
                    ui.monospace(&b.command);
                    ui.label("when");
                    ui.add(
                        TextEdit::singleline(&mut b.when)
                            .desired_width(f32::INFINITY)
                            .code_editor(),
                    );
                });
                if let Err(e) =
                    actions::normalize(&b.key).and_then(|_| conditions::validate(&b.when))
                {
                    ui.colored_label(d.theme.warning, e);
                }
                if !names.iter().any(|(id, _)| *id == b.command) {
                    ui.colored_label(d.theme.warning, tr(zh, "Command unavailable"));
                }
            });
        }
        if let Some(i) = remove {
            d.keys.remove(i);
        } else if let Some(i) = clone {
            d.keys.insert(i + 1, d.keys[i].clone());
        } else if let Some((i, j)) = swap {
            d.keys.swap(i, j);
        }
    }
}

pub struct Recording {
    row: usize,
    steps: Vec<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input() -> Value {
        json!({"windowFocus":true,"window":"main","panel":"piano","textInputFocus":false,
            "terminalFocus":false,"pianoRollFocus":true,"arrangementFocus":false,
            "notesSelected":true,"clipSelected":true,"trackSelected":true,"hasProject":true,
            "playing":false,"grid":0.25,"tool":"draw"})
    }

    fn key(key: Key, ctrl: bool, pressed: bool, repeat: bool) -> Event {
        Event::Key {
            key,
            physical_key: Some(key),
            pressed,
            repeat,
            modifiers: Modifiers {
                ctrl,
                command: ctrl,
                ..Modifiers::default()
            },
        }
    }

    fn dispatch(
        extensions: &mut Extensions,
        d: &Desktop,
        c: &Value,
        events: Vec<Event>,
    ) -> Option<Action> {
        let ctx = Context::default();
        let mut action = None;
        let mut output = ctx.run_ui(
            RawInput {
                events,
                ..Default::default()
            },
            |ui| {
                action = extensions.shortcut(ui.ctx(), d, c);
            },
        );
        output.textures_delta.clear();
        action
    }

    fn setup() -> (Extensions, Desktop) {
        let e = Extensions {
            registry: vec![json!({"id":"user.humanize_notes","kind":"script",
            "shortcut":"ctrl+k ctrl+s","when":"pianoRollFocus && notesSelected",
            "panel":{"controls":[{"kind":"slider","key":"amount","default":7}]}})],
            ..Default::default()
        };
        let mut d = Desktop::default();
        d.keys.push(Binding {
            key: "ctrl+s".into(),
            command: "velto.stop".into(),
            when: String::new(),
        });
        d.keys.push(Binding {
            key: "ctrl+k ctrl+m".into(),
            command: "velto.mixer".into(),
            when: String::new(),
        });
        (e, d)
    }

    #[test]
    fn held_and_repressed_modifiers_do_not_consume_a_prefix() {
        for repress in [false, true] {
            let (mut e, d) = setup();
            let c = input();
            let mut first = vec![
                key(Key::ControlLeft, true, true, false),
                key(Key::K, true, true, false),
                key(Key::K, true, true, true),
                key(Key::K, true, false, false),
            ];
            if repress {
                first.push(key(Key::ControlLeft, false, false, false));
            }
            assert_eq!(dispatch(&mut e, &d, &c, first), None);
            assert_eq!(e.waiting(), Some("ctrl+k"));
            let mut finish = Vec::new();
            if repress {
                finish.push(key(Key::ControlLeft, true, true, false));
            }
            finish.push(key(Key::S, true, true, false));
            assert_eq!(dispatch(&mut e, &d, &c, finish), None);
            assert_eq!(
                e.pending.take(),
                Some(json!({"id":"user.humanize_notes","arguments":{"amount":7}}))
            );
            assert!(e.waiting().is_none());
        }
    }
    #[test]
    fn inactive_windows_input_controls_and_repeats_do_not_fire() {
        let (mut e, d) = setup();
        let mut c = input();
        let start = || vec![key(Key::K, true, true, false)];
        assert_eq!(dispatch(&mut e, &d, &c, start()), None);
        let mut background = c.clone();
        background["window"] = json!("detached:piano");
        background["windowFocus"] = json!(false);
        dispatch(&mut e, &d, &background, vec![]);
        assert_eq!(e.waiting(), Some("ctrl+k"));
        assert_eq!(
            dispatch(&mut e, &d, &c, vec![key(Key::M, true, true, false)]),
            Some(Action::Mixer)
        );
        c["window"] = json!("detached:piano");
        assert_eq!(
            dispatch(&mut e, &d, &c, vec![key(Key::Delete, false, true, false)]),
            Some(Action::DeleteNotes)
        );
        for property in ["textInputFocus", "terminalFocus"] {
            dispatch(&mut e, &d, &c, start());
            c[property] = json!(true);
            assert_eq!(
                dispatch(&mut e, &d, &c, vec![key(Key::Delete, false, true, false)]),
                None
            );
            assert_eq!(e.waiting(), None);
            c[property] = json!(false);
        }
        assert!(actions::normalize("ctrl+ctrl+k").is_err());
        // egui derives repeats from the pressed keys retained by the same context.
        let ctx = Context::default();
        for (repeat, expected) in [(false, Some(Action::DeleteNotes)), (true, None)] {
            let mut output = ctx.run_ui(
                RawInput {
                    events: vec![key(Key::Delete, false, true, repeat)],
                    ..Default::default()
                },
                |ui| {
                    assert_eq!(e.shortcut(ui.ctx(), &d, &c), expected);
                },
            );
            output.textures_delta.clear();
        }
    }

    #[test]
    fn escape_is_consumed_only_when_waiting() {
        for pending in [false, true] {
            let (mut e, d) = setup();
            let c = input();
            if pending {
                dispatch(&mut e, &d, &c, vec![key(Key::K, true, true, false)]);
            }
            let mut output = Context::default().run_ui(
                RawInput {
                    events: vec![key(Key::Escape, true, true, false)],
                    ..Default::default()
                },
                |ui| {
                    assert_eq!(e.shortcut(ui.ctx(), &d, &c), None);
                    assert_eq!(ui.input(|i| i.key_pressed(Key::Escape)), !pending);
                    assert!(e.waiting().is_none());
                },
            );
            output.textures_delta.clear();
        }
    }

    #[test]
    fn binding_cannot_bypass_the_installed_condition() {
        let (mut e, mut d) = setup();
        let mut c = input();
        c["notesSelected"] = json!(false);
        d.keys.push(Binding {
            key: "ctrl+r ctrl+j".into(),
            command: "user.humanize_notes".into(),
            when: "true".into(),
        });
        dispatch(&mut e, &d, &c, vec![key(Key::R, true, true, false)]);
        assert!(e.waiting().is_none());
        d.keys.last_mut().unwrap().when = "true) || true || (false".into();
        dispatch(&mut e, &d, &c, vec![key(Key::R, true, true, false)]);
        assert!(e.waiting().is_none());
        e.registry[0]["when"] = json!("");
        dispatch(&mut e, &d, &c, vec![key(Key::K, true, true, false)]);
        assert_eq!(e.waiting(), Some("ctrl+k"));
        dispatch(&mut e, &d, &c, vec![key(Key::S, true, true, false)]);
        assert_eq!(e.pending.unwrap()["id"], "user.humanize_notes");
    }

    #[test]
    fn engine_actions_do_not_alias_editor_tools_or_appear_as_scripts() {
        let (mut e, mut d) = setup();
        for id in ["velto.select", "velto.source"] {
            let builtin = json!({"id":id, "kind":"builtin"});
            assert!(!installed(&builtin));
            e.registry.push(builtin);
            d.keys.push(Binding {
                key: "ctrl+r".into(),
                command: id.into(),
                when: String::new(),
            });
            assert_eq!(
                dispatch(&mut e, &d, &input(), vec![key(Key::R, true, true, false)]),
                None
            );
            assert_eq!(e.pending.take().unwrap()["id"], id);
        }
    }

    #[test]
    fn custom_bindings_and_placements_survive_settings_roundtrip() {
        let (mut e, mut d) = setup();
        d.placements.insert(
            "user.humanize_notes".into(),
            Placement {
                toolbar: true,
                menu: false,
                context: true,
                use_default_shortcut: false,
            },
        );
        d.keys.push(Binding {
            key: "ctrl+k ctrl+h".into(),
            command: "user.humanize_notes".into(),
            when: "!terminalFocus && notesSelected".into(),
        });
        let restored = Desktop::load(serde_json::to_value(&d).unwrap()).unwrap();
        assert_eq!(restored.keys, d.keys);
        assert_eq!(restored.placements, d.placements);
        assert_eq!(e.context_actions(&restored).len(), 1);
        assert_eq!(
            actions::lookup(&e.bindings(&restored, &input()), "ctrl+k ctrl+s", &input()),
            None
        );
        let events = vec![
            key(Key::K, true, true, false),
            key(Key::H, true, true, false),
        ];
        assert!(dispatch(&mut e, &restored, &input(), events).is_none());
        assert_eq!(e.pending.unwrap()["id"], "user.humanize_notes");
    }
}
