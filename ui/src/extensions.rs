//! The engine owns the trusted action registry. UI preferences only reference IDs.
use crate::{
    actions::{self, Action, Binding, Chords, Hints, Keymap, Shortcuts},
    keyboard::Keyboard,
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
    scope: ShortcutScope,
    clipboard_keys: actions::ClipboardKeys,
    pub hints: Hints,
    pub keyboard: Keyboard,
    search: String,
    message: String,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum ShortcutScope {
    #[default]
    Desktop,
    Dialog,
    NoClose,
}

fn text<'a>(a: &'a Value, k: &str) -> &'a str {
    a[k].as_str().unwrap_or_default()
}
pub(crate) fn registered(a: &Value) -> bool {
    let id = text(a, "id");
    a["trusted"] != false
        && a["enabled"] != false
        && match text(a, "kind") {
            "script" | "macro" => id.starts_with("user."),
            "builtin" => !id.is_empty() && !id.starts_with("user."),
            _ => false,
        }
}
fn installed(a: &Value) -> bool {
    matches!(text(a, "kind"), "script" | "macro") && registered(a)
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
    pub(crate) fn shortcut_scope(&mut self, scope: ShortcutScope) {
        if (self.scope == ShortcutScope::Dialog) != (scope == ShortcutScope::Dialog) {
            self.clear_pending();
        }
        self.scope = scope;
    }

    #[cfg(test)]
    pub fn waiting(&self) -> Option<&str> {
        self.chords.waiting()
    }
    pub fn prefix(&self, window: &str) -> Option<&str> {
        self.chords.prefix(window)
    }
    pub fn pending_label(&self, window: &str, zh: bool) -> Option<String> {
        let prefix = self.prefix(window)?;
        Some(format!(
            "{prefix} ...     {}  {}",
            Key::Escape.symbol_or_name(),
            tr(zh, "Cancel")
        ))
    }
    pub fn activate_layer(&mut self, d: &Desktop, window: &str, layer: &str) {
        self.chords.cancel(window);
        self.keyboard.activate(d, window, layer);
    }
    pub fn clear_pending(&mut self) {
        self.chords.clear();
        self.clipboard_keys = Default::default();
        self.hints = Hints::default();
    }
    pub(crate) fn arguments_for(&self, a: &Value) -> Option<Value> {
        self.arguments
            .get(text(a, "id"))
            .map_or_else(|| Some(defaults_for(a)), |v| serde_json::from_str(v).ok())
            .filter(Value::is_object)
    }
    pub fn queue(&mut self, id: &str) {
        if let Some(a) = self
            .registry
            .iter()
            .find(|a| text(a, "id") == id && registered(a))
        {
            match self.arguments_for(a) {
                Some(arguments) => {
                    self.pending = Some(json!({"id":id,"arguments":arguments}));
                    self.message.clear();
                }
                _ => self.message = "Expected a JSON object".into(),
            }
        }
    }
    fn allowed(&self, b: &Binding, context: &Value) -> bool {
        if !b.enabled || crate::keyboard::check_args(b).is_err() {
            return false;
        }
        // A binding with a track argument must never silently target the whole project.
        if b.args.as_object().is_some_and(|args| !args.is_empty())
            && b.command == Action::ClearMuteSolo.id()
        {
            return false;
        }
        if Keyboard::local(&b.command) {
            return true;
        }
        self.available(&b.command, context)
    }

    pub(crate) fn available(&self, command: &str, context: &Value) -> bool {
        if command == Action::StopTrackSounds.id() && !actions::can_silence_track(context) {
            return false;
        }
        if context["arrangementFocus"] == true
            && context["canDeselectClip"] == false
            && command == Action::Deselect.id()
        {
            return false;
        }
        if let Some(a) = self.registry.iter().find(|a| text(a, "id") == command) {
            // A binding may narrow an installed command's condition, never replace it.
            registered(a)
                && a.get("when").is_none_or(|rule| {
                    rule.as_str()
                        .is_some_and(|s| conditions::evaluate(s, context) == Ok(true))
                })
        } else {
            actions::resolve(command).is_some_and(|action| action != Action::TapTempo)
        }
    }

    pub(crate) fn default_shortcuts(&self, d: &Desktop) -> Keymap {
        let mut bindings = Vec::new();
        for a in self.registry.iter().filter(|a| installed(a)) {
            let command = text(a, "id");
            if text(a, "shortcut").is_empty()
                || a.get("when").is_some_and(|v| !v.is_string())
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
                command: command.into(),
                key: text(a, "shortcut").into(),
                when: text(a, "when").into(),
                ..Default::default()
            });
        }
        bindings
    }

    fn bindings(&self, d: &Desktop, context: &Value, group: &Keymap) -> Keymap {
        let mut bindings = if std::ptr::eq(group, &d.keys) {
            self.default_shortcuts(d)
        } else {
            Vec::new()
        };
        bindings.extend(
            group
                .iter()
                .filter(|b| {
                    self.allowed(b, context)
                        && actions::resolve(&b.command)
                            .and_then(actions::panel)
                            .is_none_or(|p| !d.workspace.disabled.contains(&p))
                })
                .cloned(),
        );
        bindings
    }

    pub(crate) fn shortcuts(
        &self,
        d: &Desktop,
        context: &Value,
        buttons: &Keymap,
    ) -> (Shortcuts, bool) {
        let (groups, block) = self.keyboard.groups(d, context, |group| {
            let mut keys = self.bindings(d, context, group);
            if std::ptr::eq(group, &d.keys) {
                keys.extend_from_slice(buttons);
            }
            keys
        });
        let keys = Shortcuts::new(groups, context);
        match self.scope {
            ShortcutScope::Dialog => (keys.dialog(), false),
            ShortcutScope::NoClose => {
                let close = Action::CloseLastFloatingWindow.id();
                (keys.restricted(|command| command != close), block)
            }
            ShortcutScope::Desktop => (keys, block),
        }
    }

    pub fn blur(&mut self, window: &str) {
        self.chords.cancel(window);
        self.keyboard.cancel(window);
        self.clipboard_keys.cancel(window);
    }

    pub fn shortcut(&mut self, ctx: &Context, d: &Desktop, context: &Value) -> Option<Action> {
        self.hints = Hints::default();
        let window = context["window"].as_str()?;
        let time = ctx.input(|i| i.time);
        let continuing = self.chords.waiting_in(window);
        self.chords.tick(context, time);
        if continuing && !self.chords.waiting_in(window) {
            self.keyboard.finish_once(window);
        }
        if !actions::enabled(context)
            || ctx.input(|i| {
                i.viewport().close_requested()
                    || i.events
                        .iter()
                        .any(|e| matches!(e, Event::WindowFocused(false)))
            })
        {
            self.blur(window);
            return None;
        }
        let buttons = d.panel_shortcuts(&self.registry, context);
        let button_keys = buttons.iter().map(|(b, _)| b.clone()).collect();
        self.keyboard.advance_holds(d, context, time, false);
        let mut action = None;
        ctx.input_mut(|input| {
            if self.scope != ShortcutScope::Dialog {
                self.clipboard_keys
                    .translate(input, window, context["pianoRollFocus"] == true);
            }
            input.events.retain(|event| {
                let Event::Key {
                    key,
                    physical_key,
                    modifiers,
                    pressed,
                    repeat,
                    ..
                } = event
                else {
                    return true;
                };
                if actions::is_modifier(*key) {
                    return true;
                }
                let physical = physical_key.unwrap_or(*key);
                let binding = if !pressed {
                    if !self.keyboard.held(window, physical) {
                        return true;
                    }
                    self.keyboard.up(d, context, physical)
                } else if *repeat || self.keyboard.held(window, physical) {
                    return !self.keyboard.held(window, physical);
                } else {
                    if *key == Key::Escape {
                        if self.chords.waiting_in(window) {
                            self.chords.cancel(window);
                            self.keyboard.finish_once(window);
                            return false;
                        }
                        if self.keyboard.reset(window) {
                            return false;
                        }
                    }
                    self.keyboard.advance_holds(d, context, time, true);
                    let (keys, block) = self.shortcuts(d, context, &button_keys);
                    let Some(matches) = self.chords.press(
                        &keys,
                        context,
                        time,
                        &actions::chord(*key, *modifiers),
                        &actions::chord(physical, *modifiers),
                    ) else {
                        self.keyboard.finish_once(window);
                        return !block;
                    };
                    if self.chords.waiting_in(window) {
                        return false;
                    }
                    self.keyboard.down(d, context, physical, matches, time)
                };
                if let Some(b) = binding {
                    if let Some((_, button)) = buttons.iter().find(|(k, _)| k.command == b.command)
                    {
                        action = button.dispatch(self, context);
                    } else if !self.allowed(&b, context) {
                        return false;
                    } else if let Some(local) = actions::resolve(&b.command)
                        && (!local.is_wrapper() || b.args.is_null())
                    {
                        action = Some(local);
                    } else if b.args.is_null() {
                        self.queue(&b.command);
                    } else {
                        self.pending = Some(json!({"id":b.command,"arguments":b.args}));
                    }
                }
                false
            });
        });
        if let Some(delay) = self.keyboard.next_hold(window, time) {
            ctx.request_repaint_after(delay);
        }
        // A down, release or tap-hold may have changed the active layer.
        self.hints = self.shortcuts(d, context, &button_keys).0.hints();
        action
    }

    pub fn context_actions(&self, d: &Desktop) -> Vec<(String, String)> {
        self.registry
            .iter()
            .filter(|a| installed(a) && d.placements.get(text(a, "id")).is_some_and(|p| p.context))
            .map(|a| (text(a, "id").into(), text(a, "name").into()))
            .collect()
    }
    pub fn toolbar<'a>(&'a self, d: &'a Desktop) -> impl Iterator<Item = &'a Value> {
        self.registry
            .iter()
            .filter(|a| installed(a) && d.placements.get(text(a, "id")).is_some_and(|p| p.toolbar))
    }
    pub fn menu(&mut self, ui: &mut Ui, d: &Desktop, zh: bool) {
        let mut run = None;
        crate::widgets::text_field(
            ui,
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
                if ui
                    .add(Button::new(name).shortcut_text(self.hints.command(id)))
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

    pub fn commands(&self, zh: bool) -> Vec<(String, String)> {
        actions::CATALOG
            .iter()
            .map(|(a, n, _)| (a.id().into(), tr(zh, n)))
            .chain(
                self.registry
                    .iter()
                    .filter(|a| registered(a) && actions::resolve(text(a, "id")).is_none())
                    .map(|a| (text(a, "id").into(), text(a, "name").into())),
            )
            .collect()
    }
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
            ..Default::default()
        });
        d.keys.push(Binding {
            key: "ctrl+k ctrl+m".into(),
            command: "velto.mixer".into(),
            when: String::new(),
            ..Default::default()
        });
        (e, d)
    }

    #[test]
    fn silence_shortcuts_follow_factory_scope_rebinding_and_removal() {
        let mut e = Extensions::default();
        let mut d = Desktop::default();
        let all = Action::StopSounds;
        let track = Action::StopTrackSounds;
        let ctrl = |k| key(k, true, true, false);
        let period = || vec![ctrl(Key::Period)];
        assert_eq!(dispatch(&mut e, &d, &input(), period()), Some(all));
        assert_eq!(e.hints.action(all), "ctrl+period");
        assert!(e.hints.action(track).is_empty());
        assert_eq!(e.hints.action(Action::Play), "space");
        assert_eq!(e.hints.action(Action::Stop), "home");
        for field in ["terminalFocus", "textInputFocus"] {
            let mut view = input();
            view[field] = json!(true);
            assert_eq!(dispatch(&mut e, &d, &view, period()), None);
        }
        for a in [all, track] {
            let mut row = Binding {
                id: "mine".into(),
                key: "Ctrl+K Ctrl+J".into(),
                command: a.id().into(),
                when: "pianoRollFocus".into(),
                ..Default::default()
            };
            let chord = || vec![ctrl(Key::K), ctrl(Key::J)];
            d = Desktop::load(json!({"keys":[row]})).unwrap();
            assert_eq!(dispatch(&mut e, &d, &input(), period()), None);
            assert_eq!(dispatch(&mut e, &d, &input(), chord()), Some(a));
            assert_eq!(e.hints.action(a), "ctrl+k ctrl+j");
            let mut view = input();
            view["trackSelected"] = json!(false);
            assert_eq!(
                dispatch(&mut e, &d, &view, chord()),
                (a == all).then_some(all)
            );
            assert!(e.hints.action(track).is_empty());
            row.args = json!({"track":"keys"});
            d.keys = vec![row];
            assert_eq!(dispatch(&mut e, &d, &input(), chord()), None);
            assert!(e.hints.action(a).is_empty());
        }
        let cleared = Desktop::load(json!({"keys":[]})).unwrap();
        assert_eq!(dispatch(&mut e, &cleared, &input(), period()), None);
        assert!(e.hints.action(all).is_empty());
        assert!(e.pending.is_none());
    }

    #[test]
    fn clear_mute_solo_uses_only_the_effective_chord_and_survives_removal() {
        let mut e = Extensions::default();
        let mut d = Desktop::default();
        let action = Action::ClearMuteSolo;
        assert!(d.keys.iter().all(|b| b.command != action.id()));
        e.registry
            .push(json!({"id":action.id(),"kind":"builtin","when":"hasProject"}));
        d.keys = vec![Binding {
            id: "clear-mix".into(),
            key: "Ctrl+K Ctrl+J".into(),
            command: action.id().into(),
            when: "pianoRollFocus".into(),
            ..Default::default()
        }];
        let mut saved = Desktop::load(json!(d)).unwrap();
        assert_eq!(saved.keys, d.keys);
        let chord = || {
            vec![
                key(Key::K, true, true, false),
                key(Key::J, true, true, false),
            ]
        };
        for field in ["hasProject", "pianoRollFocus", "windowFocus"] {
            let mut view = input();
            view[field] = json!(false);
            assert_eq!(dispatch(&mut e, &saved, &view, chord()), None);
            assert_eq!(e.hints.action(action), "");
        }
        assert_eq!(dispatch(&mut e, &saved, &input(), chord()), Some(action));
        assert_eq!(e.hints.action(action), "ctrl+k ctrl+j");
        saved.keys[0].args = json!({"track":"keys"});
        assert_eq!(dispatch(&mut e, &saved, &input(), chord()), None);
        assert_eq!(e.hints.action(action), "");
        saved.keys.clear();
        let cleared = Desktop::load(json!(saved)).unwrap();
        assert!(cleared.keys.is_empty());
        assert_eq!(dispatch(&mut e, &cleared, &input(), chord()), None);
        assert_eq!(e.hints.action(action), "");
        assert!(e.pending.is_none());
    }

    #[test]
    fn wrapper_chords_preserve_instance_arguments_and_drop_invalid_hints() {
        let mut e = Extensions::default();
        let mut d = Desktop::default();
        let a = Action::WrapperParameters;
        e.registry
            .push(json!({"id":a.id(),"kind":"builtin","when":"hasProject"}));
        d.keys = vec![Binding {
            key: "ctrl+k ctrl+j".into(),
            command: a.id().into(),
            when: "pianoRollFocus".into(),
            args: json!({"instance":"fx"}),
            ..Default::default()
        }];
        let chord = || {
            vec![
                key(Key::K, true, true, false),
                key(Key::J, true, true, false),
            ]
        };
        assert_eq!(dispatch(&mut e, &d, &input(), chord()), None);
        assert_eq!(
            e.pending.take().unwrap(),
            json!({"id":a.id(),"arguments":{"instance":"fx"}})
        );
        assert_eq!(e.hints.action(a), "ctrl+k ctrl+j");
        d.keys[0].args["hwnd"] = json!(1);
        assert!(dispatch(&mut e, &d, &input(), chord()).is_none());
        assert!(e.pending.is_none());
        assert_eq!(e.hints.action(a), "");
    }

    #[test]
    fn every_desktop_command_and_panel_follows_the_current_window_bindings() {
        let mut e = Extensions::default();
        let mut d = Desktop::default();
        let mut view = input();
        view["window"] = json!("detached:piano");
        let ctrl = |k| key(k, true, true, false);
        e.registry.push(json!({
            "id":velto_protocol::TAP_TEMPO, "kind":"builtin", "when":"hasProject"
        }));
        for &(a, _, _) in actions::CATALOG {
            d.keys = vec![Binding {
                key: "Ctrl+K Ctrl+J".into(),
                command: a.id().into(),
                when: "window == 'detached:piano' && pianoRollFocus".into(),
                ..Default::default()
            }];
            assert_eq!(dispatch(&mut e, &d, &input(), vec![ctrl(Key::K)]), None);
            assert_eq!(e.hints.action(a), "");
            assert_eq!(e.prefix("main"), None);
            assert_eq!(dispatch(&mut e, &d, &view, vec![ctrl(Key::K)]), None);
            assert_eq!(e.prefix("detached:piano"), Some("ctrl+k"), "{}", a.id());
            assert_eq!(e.prefix("main"), None);
            assert_eq!(e.hints.action(a), "ctrl+k ctrl+j");
            if let Some(p) = actions::panel(a) {
                assert_eq!(e.hints.panel(p), "ctrl+k ctrl+j");
            }
            assert_eq!(dispatch(&mut e, &d, &view, vec![ctrl(Key::J)]), Some(a));
            d.keys.clear();
            assert_eq!(
                dispatch(&mut e, &d, &view, vec![ctrl(Key::K), ctrl(Key::J)]),
                None
            );
            assert_eq!(e.hints.tooltip(a.id(), a.name()), a.name());
            assert!(e.pending.is_none());
        }
    }

    #[test]
    fn hints_follow_layer_precedence_prefixes_conditions_and_release_ownership() {
        let mut e = Extensions::default();
        let mut d = Desktop {
            keys: serde_json::from_value(json!([
                {"key":"f7","command":"layer.hold","args":{"layer":"mix"}},
                {"key":"j","command":"velto.mixer"},
                {"key":"q w","command":"velto.mixer"},
                {"key":"j k","command":"velto.piano","when":"notesSelected"},
                {"key":"u","command":"velto.mixer","enabled":false},
                {"key":"u","command":"velto.mixer","when":"!misspelled"},
                {"key":"a","command":"velto.mixer","priority":1},
                {"key":"a","command":"velto.piano","priority":1},
                {"key":"a","command":"velto.mixer","trigger":"release"},
                {"key":"s","command":"velto.mixer","tap_hold":{"layer":"mix"}},
                {"key":"s","command":"velto.piano","trigger":"release"}
            ]))
            .unwrap(),
            layers: serde_json::from_value(json!([{"id":"mix","bindings":[
                {"key":"q e","command":"velto.browser"}
            ]}]))
            .unwrap(),
            ..Default::default()
        };
        let mut view = input();
        let down = |k| key(k, false, true, false);
        let up = |k| key(k, false, false, false);
        assert_eq!(
            dispatch(&mut e, &d, &view, vec![down(Key::A)]),
            Some(Action::Piano)
        );
        assert_eq!(e.hints.action(Action::Mixer), "q w / a / s");
        assert_eq!(e.hints.action(Action::Piano), "j k / a");
        assert_eq!(
            dispatch(&mut e, &d, &view, vec![up(Key::A)]),
            Some(Action::Mixer)
        );
        assert_eq!(dispatch(&mut e, &d, &view, vec![down(Key::F7)]), None);
        assert_eq!(e.hints.action(Action::Mixer), "a / s");
        assert_eq!(e.hints.action(Action::Browser), "q e");
        assert_eq!(
            dispatch(&mut e, &d, &view, vec![down(Key::Q), down(Key::W)]),
            None
        );
        view["notesSelected"] = json!(false);
        dispatch(&mut e, &d, &view, vec![up(Key::F7)]);
        assert_eq!(e.hints.action(Action::Mixer), "j / q w / a / s");
        assert_eq!(e.hints.action(Action::Browser), "");
        d.workspace
            .apply(crate::layout::Op::Hide(crate::Panel::Mixer));
        d.workspace.disabled.push(crate::Panel::Mixer);
        assert_eq!(dispatch(&mut e, &d, &view, vec![down(Key::J)]), None);
        assert_eq!(e.hints.action(Action::Mixer), "");
    }

    #[test]
    fn manifest_and_custom_shortcuts_share_conditions_and_revocation() {
        let (mut e, mut d) = setup();
        let id = "user.humanize_notes";
        let c = input();
        let ctrl = |k| key(k, true, true, false);
        d.keys.push(Binding {
            command: id.into(),
            key: "ctrl+h".into(),
            ..Default::default()
        });
        dispatch(&mut e, &d, &c, vec![]);
        assert_eq!(e.hints.command(id), "ctrl+k ctrl+s / ctrl+h");
        d.placements
            .entry(id.into())
            .or_default()
            .use_default_shortcut = false;
        dispatch(&mut e, &d, &c, vec![ctrl(Key::K), ctrl(Key::S)]);
        assert_eq!(e.hints.command(id), "ctrl+h");
        assert!(e.pending.is_none());
        dispatch(&mut e, &d, &c, vec![ctrl(Key::H)]);
        assert_eq!(e.pending.take().unwrap()["id"], id);
        d.placements.clear();
        for flag in ["enabled", "trusted"] {
            dispatch(&mut e, &d, &c, vec![ctrl(Key::K)]);
            e.registry[0][flag] = json!(false);
            dispatch(&mut e, &d, &c, vec![ctrl(Key::S), ctrl(Key::H)]);
            assert!(e.pending.is_none());
            assert_eq!(e.hints.command(id), "");
            e.registry[0][flag] = json!(true);
        }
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
            ..Default::default()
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
                ..Default::default()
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
            id: "custom-humanize".into(),
            key: "ctrl+k ctrl+h".into(),
            command: "user.humanize_notes".into(),
            when: "!terminalFocus && notesSelected".into(),
            ..Default::default()
        });
        crate::keyboard::identify(&mut d.keys).unwrap();
        let restored = Desktop::load(serde_json::to_value(&d).unwrap()).unwrap();
        assert_eq!(restored.keys, d.keys);
        assert_eq!(restored.placements, d.placements);
        assert_eq!(e.context_actions(&restored).len(), 1);
        assert_eq!(
            actions::lookup(
                &e.bindings(&restored, &input(), &restored.keys),
                "ctrl+k ctrl+s",
                &input()
            ),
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
