use crate::arrangement::{Canvas, Tool};
use crate::layout::Panel;
use egui::{Context, Event, Key, Modifiers};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use velto_protocol::{Document, Status, conditions};

use Action::*;
mod clipboard_keys;
pub use clipboard_keys::ClipboardKeys;
pub use velto_protocol::keyboard::actions::{
    Action, Binding, CATALOG, Keymap, TapHold, Trigger, resolve,
};
#[cfg(test)]
use velto_protocol::keyboard::keys as defaults;
pub use velto_protocol::keyboard::normalize;

pub(crate) fn reset_loop_range() -> Value {
    json!({"op":"set_transport","loop_start":0,"loop_end":0})
}

pub(crate) fn has_current_track(doc: &Document, state: &Status) -> bool {
    let (Some(project), Some(id)) = (&doc.project, &state.track) else {
        return false;
    };
    project.tracks.iter().any(|t| &t.id == id)
}

pub(crate) fn can_silence_track(view: &Value) -> bool {
    // Mouse binding resolution projects only condition keys. Dispatch always
    // checks the actual track ID against the current document again.
    view["trackSelected"] == true && view["canSilenceTrack"] != false
}

pub(crate) fn clear_mute_solo(doc: &Document) -> Option<Value> {
    let project = doc.project.as_ref()?;
    if doc.error.is_some() || !project.tracks.iter().any(|t| t.mute || t.solo) {
        return None;
    }
    Some(
        json!({"op":"execute_action","id":ClearMuteSolo.id(),"origin":"gui","revision":doc.revision}),
    )
}

pub fn toggle_panel(action: Action) -> Option<Panel> {
    Some(match action {
        ToggleArrangement => Panel::Arrangement,
        TogglePiano => Panel::Piano,
        ToggleMixer => Panel::Mixer,
        ToggleSteps => Panel::Steps,
        ToggleInspector => Panel::Inspector,
        ToggleBrowser => Panel::Browser,
        _ => return None,
    })
}

pub fn panel(action: Action) -> Option<Panel> {
    Some(match action {
        Piano => Panel::Piano,
        Curves => Panel::Curves,
        SessionView => Panel::SessionView,
        Score => Panel::Score,
        Mixer => Panel::Mixer,
        Steps => Panel::Steps,
        Source => Panel::Source,
        Api => Panel::Api,
        Inspector => Panel::Inspector,
        Browser => Panel::Browser,
        Resources => Panel::Resources,
        _ => return toggle_panel(action),
    })
}

/// Both dispatch and hints use the eligible bindings in layer order. Normalize
/// the working copy only, preserving the user's spelling in the editor.
pub struct Shortcuts(Vec<Keymap>);

impl Shortcuts {
    pub fn new(mut groups: Vec<Keymap>, context: &Value) -> Self {
        for group in &mut groups {
            group.retain_mut(|b| {
                if !b.enabled || conditions::evaluate(&b.when, context) != Ok(true) {
                    return false;
                }
                let Ok(key) = velto_protocol::keyboard::binding_key(b) else {
                    return false;
                };
                b.key = key;
                true
            });
        }
        Self(groups)
    }

    pub fn hints(&self) -> Hints {
        let mut hints = Hints::default();
        self.for_each_winner(|winner| {
            let keys = hints.0.entry(winner.command.clone()).or_default();
            if keys.last() != Some(&winner.key) {
                keys.push(winner.key.clone());
            }
        });
        hints
    }

    pub fn dialog(&self) -> Self {
        let close = CloseLastFloatingWindow.id();
        self.restricted(|command| command == close || command == SearchSettings.id())
    }

    pub(crate) fn restricted(&self, allow: impl Fn(&str) -> bool) -> Self {
        // Resolve conflicts before restricting the window's command set.
        let mut keys = Vec::new();
        self.for_each_winner(|b| {
            if allow(&b.command) {
                keys.push(b.clone());
            }
        });
        Self(vec![keys])
    }

    pub(crate) fn for_each_winner(&self, mut visit: impl FnMut(&Binding)) {
        // The first layer matching a stroke owns all its continuations.
        let mut taken = HashSet::new();
        for group in &self.0 {
            let mut sequences = HashMap::<&str, Matches>::new();
            let mut prefixes = HashSet::new();
            for b in group {
                let key = b.key.as_str();
                if taken.contains(key.split_whitespace().next().unwrap()) {
                    continue;
                }
                for (i, _) in key.match_indices(' ') {
                    prefixes.insert(&key[..i]);
                }
                sequences.entry(key).or_default().include(b);
            }
            for b in group {
                let key = b.key.as_str();
                taken.insert(key.split_whitespace().next().unwrap());
                if !prefixes.contains(key)
                    && let Some(m) = sequences.remove(key)
                {
                    for winner in m.winners() {
                        visit(winner);
                    }
                }
            }
        }
    }
}

#[derive(Default)]
pub struct Hints(HashMap<String, Vec<String>>);

impl Hints {
    pub fn command(&self, id: &str) -> String {
        self.0
            .get(id)
            .map(|keys| keys.join(" / "))
            .unwrap_or_default()
    }

    pub fn action(&self, action: Action) -> String {
        self.command(action.id())
    }

    pub fn panel(&self, p: Panel) -> String {
        CATALOG
            .iter()
            .find(|(a, _, id)| panel(*a) == Some(p) && self.0.contains_key(*id))
            .map(|(a, _, _)| self.action(*a))
            .unwrap_or_default()
    }

    pub fn tooltip(&self, id: &str, title: impl Into<String>) -> String {
        let title = title.into();
        let keys = self.command(id);
        if keys.is_empty() {
            title
        } else {
            format!("{title}   {keys}")
        }
    }
}

// Press and hold compete for the same edge. A tap-hold also owns key-up.
#[derive(Default)]
struct Matches<'a> {
    down: Option<&'a Binding>,
    release: Option<&'a Binding>,
}

impl<'a> Matches<'a> {
    fn include(&mut self, b: &'a Binding) {
        let edge = if b.trigger == Trigger::Release {
            &mut self.release
        } else {
            &mut self.down
        };
        if edge.is_none_or(|prior| b.priority >= prior.priority) {
            *edge = Some(b);
        }
    }

    fn winners(self) -> impl Iterator<Item = &'a Binding> {
        let release = self
            .release
            .filter(|_| self.down.is_none_or(|b| b.tap_hold.is_none()));
        self.down.into_iter().chain(release)
    }
}
pub fn toolbar() -> Vec<Action> {
    vec![Undo, Redo, AddTrack, Select, Draw, Erase, Fit, Quantize]
}
pub fn chord(key: Key, m: Modifiers) -> String {
    format!(
        "{}{}{}{}",
        if m.command || m.ctrl { "ctrl+" } else { "" },
        if m.alt { "alt+" } else { "" },
        if m.shift { "shift+" } else { "" },
        key.name().to_ascii_lowercase()
    )
}
pub fn is_modifier(key: Key) -> bool {
    matches!(
        key,
        Key::ControlLeft
            | Key::ControlRight
            | Key::ShiftLeft
            | Key::ShiftRight
            | Key::AltLeft
            | Key::AltRight
            | Key::SuperLeft
            | Key::SuperRight
    )
}

pub fn strokes(ctx: &Context, physical: bool) -> Vec<String> {
    ctx.input(|i| {
        i.events
            .iter()
            .filter_map(|e| match e {
                Event::Key {
                    key,
                    physical_key,
                    modifiers,
                    pressed: true,
                    repeat: false,
                    ..
                } if !is_modifier(*key) => Some(chord(
                    if physical {
                        physical_key.unwrap_or(*key)
                    } else {
                        *key
                    },
                    *modifiers,
                )),
                _ => None,
            })
            .collect()
    })
}
pub fn context(
    ctx: &Context,
    doc: &Document,
    s: &Status,
    panel: &str,
    window: &str,
    canvas: &Canvas,
    desktop: &crate::preferences::Desktop,
) -> Value {
    let text = ctx.egui_wants_keyboard_input();
    let focused = ctx.input(|i| i.focused);
    let tool = match canvas.tool {
        Tool::Select => "select",
        Tool::Draw => "draw",
        Tool::Erase => "erase",
    };
    let bypass = desktop.gestures.bypass_snap(ctx.input(|i| i.modifiers));
    let mode = desktop.snap_mode;
    let selection = canvas.clip_selection(doc, s);
    let snap = mode.effective(bypass) != velto_protocol::time_snap::SnapMode::Continuous
        && (panel != "curves" || desktop.curves.time_snapping());
    json!({"windowFocus":focused,"window":window,"panel":panel,"textInputFocus":text,
        "terminalFocus":false,"mouseTarget":"","pianoRollFocus":panel=="piano","arrangementFocus":panel=="arrangement",
        "notesSelected":if panel == "piano" { !canvas.note_targets(doc,s).is_empty() } else { canvas.selected_note(doc,s).is_some() },
        "clipSelected":selection.focused_track.is_some(),
        "canDeselectClip":selection.can_deselect(),
        "canSilenceTrack":selection.focused_track.is_some() || has_current_track(doc, s),
        "trackSelected":s.track.is_some(),"playing":s.playing,"hasProject":doc.project.is_some(),"tool":tool,
        "grid":desktop.grid,"snap_mode":mode,"snap":snap,"snap_bypassed":bypass})
}

pub fn enabled(context: &Value) -> bool {
    context["windowFocus"] == true
        && context["textInputFocus"] == false
        && context["terminalFocus"] == false
}

#[cfg(test)]
pub fn lookup(keys: &Keymap, key: &str, context: &Value) -> Option<String> {
    let mut chords = Chords::default();
    let mut command = None;
    for (i, stroke) in key.split_whitespace().enumerate() {
        if i > 0 && chords.waiting().is_none() {
            return None;
        }
        command = chords.dispatch(keys, context, 0., Some(stroke));
    }
    command
}

#[derive(Default)]
pub struct Chords {
    pending: HashMap<String, Pending>,
}
struct Pending {
    prefix: String,
    panel: String,
    last: f64,
    candidates: Vec<Binding>,
}

impl Chords {
    pub fn clear(&mut self) {
        self.pending.clear();
    }
    #[cfg(test)]
    pub fn waiting(&self) -> Option<&str> {
        self.pending.values().map(|p| p.prefix.as_str()).next()
    }
    pub fn prefix(&self, window: &str) -> Option<&str> {
        self.pending.get(window).map(|p| p.prefix.as_str())
    }
    pub fn waiting_in(&self, window: &str) -> bool {
        self.pending.contains_key(window)
    }
    pub fn cancel(&mut self, window: &str) {
        self.pending.remove(window);
    }

    pub fn tick(&mut self, context: &Value, time: f64) {
        let Some(window) = context["window"].as_str() else {
            return;
        };
        if !enabled(context) {
            self.cancel(window);
            return;
        }
        self.pending
            .retain(|k, p| k == window && context["panel"] == p.panel && time - p.last < 2.);
    }

    // Groups run from the top layer down. Once a prefix is accepted, a
    // continuation can only narrow the original candidates.
    pub fn press(
        &mut self,
        shortcuts: &Shortcuts,
        context: &Value,
        time: f64,
        logical: &str,
        physical: &str,
    ) -> Option<Keymap> {
        let window = context["window"].as_str()?;
        let prior = self.pending.remove(window);
        if prior.is_some() && logical == "escape" {
            return Some(vec![]);
        }
        let step = prior
            .as_ref()
            .map_or(0, |p| p.prefix.split_whitespace().count());
        for group in &shortcuts.0 {
            let mut longer = vec![];
            let mut exact = Matches::default();
            for b in group {
                if prior.as_ref().is_some_and(|p| !p.candidates.contains(b)) {
                    continue;
                }
                let mut keys = b.key.split_whitespace();
                if keys.nth(step) != Some(if b.physical { physical } else { logical }) {
                    continue;
                }
                if keys.next().is_some() {
                    longer.push(b.clone())
                } else {
                    exact.include(b)
                }
            }
            if !longer.is_empty() {
                let prefix = prior
                    .as_ref()
                    .map_or_else(|| logical.to_owned(), |p| format!("{} {logical}", p.prefix));
                self.pending.insert(
                    window.to_owned(),
                    Pending {
                        prefix,
                        panel: context["panel"].as_str()?.into(),
                        last: time,
                        candidates: longer,
                    },
                );
                return Some(vec![]);
            }
            if exact.down.is_some() || exact.release.is_some() {
                return Some(exact.winners().cloned().collect());
            }
        }
        prior.map(|_| vec![])
    }

    #[cfg(test)]
    fn dispatch(
        &mut self,
        keys: &Keymap,
        context: &Value,
        time: f64,
        stroke: Option<&str>,
    ) -> Option<String> {
        self.tick(context, time);
        if !enabled(context) {
            return None;
        }
        let key = normalize(stroke?).ok()?;
        self.press(
            &Shortcuts::new(vec![keys.clone()], context),
            context,
            time,
            &key,
            &key,
        )?
        .pop()
        .map(|b| b.command)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn example() -> Value {
        json!({"windowFocus":true,"window":"main","panel":"piano","textInputFocus":false,"terminalFocus":false,
            "pianoRollFocus":true,"arrangementFocus":false,"notesSelected":true,"clipSelected":true})
    }
    fn test_keys() -> Keymap {
        [
            ("ctrl+k", "short", ""),
            ("ctrl+s", "save", ""),
            ("ctrl+k ctrl+s", "settings", "notesSelected"),
            ("CTRL+K Ctrl+M", "mixer", ""),
            ("ctrl+k ctrl+s", "override", "notesSelected"),
        ]
        .into_iter()
        .map(|(key, command, when)| Binding {
            key: key.into(),
            command: command.into(),
            when: when.into(),
            ..Default::default()
        })
        .collect()
    }
    #[test]
    fn distinct_delete_commands_respect_focus_and_invalid_context() {
        let mut c = example();
        let keys = defaults();
        for b in &keys {
            normalize(&b.key).unwrap();
            conditions::validate(&b.when).unwrap();
            assert!(resolve(&b.command).is_some() || crate::keyboard::Keyboard::local(&b.command));
        }
        assert_eq!(lookup(&keys, "Delete", &c).as_deref(), Some("note.delete"));
        c["pianoRollFocus"] = json!(false);
        c["arrangementFocus"] = json!(true);
        assert_eq!(lookup(&keys, "delete", &c).as_deref(), Some("clip.delete"));
        c["textInputFocus"] = json!(true);
        assert_eq!(lookup(&keys, "delete", &c), None);
        assert_eq!(deserialize(&keys), keys);
    }
    fn deserialize(keys: &Keymap) -> Keymap {
        serde_json::from_str(&serde_json::to_string(keys).unwrap()).unwrap()
    }
    #[test]
    fn fl_focus_partitions_dispatch_to_one_action_per_key() {
        let desktop = crate::Desktop::default();
        let keys = desktop.keymaps.preview("fl_studio", false).unwrap().keys;
        for (panel, m, delete, all) in [
            (
                "piano",
                "velto.import_midi",
                "note.delete",
                Some("velto.select_all"),
            ),
            ("arrangement", "velto.click", "clip.delete", None),
            (
                "curves",
                "velto.click",
                "curve.delete",
                Some("curve.select_all"),
            ),
        ] {
            let mut c = example();
            c["panel"] = json!(panel);
            c["hasProject"] = json!(true);
            c["arrangementFocus"] = json!(panel == "arrangement");
            c["pianoRollFocus"] = json!(panel == "piano");
            for (key, id) in [
                ("ctrl+m", Some(m)),
                ("delete", Some(delete)),
                ("ctrl+a", all),
            ] {
                assert_eq!(lookup(&keys, key, &c).as_deref(), id, "{panel} {key}");
            }
        }
    }
    #[test]
    fn save_actions_use_the_same_effective_bindings_for_hints_and_dispatch() {
        for map in velto_protocol::keyboard::presets::builtins() {
            let mut view = example();
            let hints = Shortcuts::new(vec![map.keys.clone()], &view).hints();
            for (key, action) in [("ctrl+s", Save), ("ctrl+shift+s", SaveAs)] {
                assert_eq!(resolve(action.id()), Some(action));
                assert_eq!(hints.action(action), key, "{}", map.name);
                assert_eq!(lookup(&map.keys, key, &view).as_deref(), Some(action.id()));
                for guard in ["windowFocus", "textInputFocus", "terminalFocus"] {
                    let old = view[guard].as_bool().unwrap();
                    view[guard] = json!(!old);
                    assert_eq!(lookup(&map.keys, key, &view), None);
                    assert!(
                        Shortcuts::new(vec![map.keys.clone()], &view)
                            .hints()
                            .action(action)
                            .is_empty()
                    );
                    view[guard] = json!(old);
                }
            }
            assert!(hints.action(Copy).is_empty());
            assert!(!map.keys.iter().any(|binding| binding.command == Copy.id()));
        }
    }

    #[test]
    fn longer_prefix_wins_and_continuation_is_consumed_once() {
        let mut state = Chords::default();
        let keys = test_keys();
        let c = example();
        for (key, expected) in [
            ("Ctrl+S", Some("override")),
            ("ctrl+m", Some("mixer")),
            ("Delete", None),
            ("Escape", None),
        ] {
            assert_eq!(state.dispatch(&keys, &c, 1., Some("ctrl+k")), None);
            assert_eq!(state.waiting(), Some("ctrl+k"));
            assert_eq!(
                state.dispatch(&keys, &c, 1.5, Some(key)).as_deref(),
                expected
            );
            assert!(state.waiting().is_none());
        }
    }
    #[test]
    fn pending_sequences_recheck_context_and_cancel_on_focus_or_timeout() {
        let mut state = Chords::default();
        let keys = test_keys();
        let mut c = example();
        state.dispatch(&keys, &c, 1., Some("ctrl+k"));
        c["notesSelected"] = json!(false);
        assert_eq!(state.dispatch(&keys, &c, 1.1, Some("ctrl+s")), None);
        state.dispatch(&keys, &c, 2., Some("ctrl+k"));
        state.dispatch(&keys, &c, 4.5, None);
        assert!(state.waiting().is_none());
        state.dispatch(&keys, &c, 5., Some("ctrl+k"));
        c["window"] = json!("detached:piano");
        state.dispatch(&keys, &c, 5.1, None);
        assert!(state.waiting().is_none());
        assert_eq!(
            state.dispatch(&keys, &c, 5.2, Some("ctrl+s")).as_deref(),
            Some("save")
        );
    }
}
