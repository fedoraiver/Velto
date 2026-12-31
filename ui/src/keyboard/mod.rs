//! Keyboard layers and physical key ownership live in the viewport that
//! received the down event. Only the output worker ever owns a socket.
mod editor;
mod gestures;
use velto_protocol::keyboard::{self as model, mapping};
mod output;
mod piano;
pub(crate) use piano::PianoInput;
mod recording;
#[cfg(test)]
mod tests;

use crate::{
    actions::{Binding, Keymap, Trigger},
    preferences::Desktop,
    tr,
};
pub use editor::Editor;
use egui::{Key, Ui};
pub use model::check_args;
use model::check_binding;
use model::{BASE, COMMANDS, Fallback, Midi};
pub use model::{Layer, identify, keys, layers, validate};
use output::Output;
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    time::{Duration, Instant},
};
use velto_protocol::{conditions, live::MidiAction};

#[derive(Default)]
pub struct Keyboard {
    windows: HashMap<String, Window>,
    sender: Sender,
}

#[derive(Default)]
struct Sender {
    output: Option<Output>,
    serial: u64,
}

#[derive(Default)]
struct Window {
    stack: Vec<Entry>,
    held: HashMap<Key, Held>,
    midi: HashMap<String, Midi>,
    previews: Vec<(Instant, Voice)>,
    piano: Option<piano::Press>,
    latched: bool,
}

struct Entry {
    id: String,
    mode: Mode,
}

#[derive(PartialEq, Eq)]
enum Mode {
    Persistent,
    Held(Key),
    Once,
}

#[derive(Default)]
struct Held {
    voice: Option<Voice>,
    release: Option<Binding>,
    tap: Option<gestures::Tap>,
    once_layer: Option<String>,
}

struct Voice {
    source: &'static str,
    id: String,
    epoch: u64,
    pitches: Vec<u8>,
    release: bool,
}

impl Sender {
    fn start(
        &mut self,
        window: &str,
        midi: &Midi,
        action: MidiAction,
        args: &Value,
    ) -> Option<Voice> {
        self.start_from("keyboard", window, midi, action, args)
    }

    fn start_from(
        &mut self,
        source: &'static str,
        window: &str,
        midi: &Midi,
        action: MidiAction,
        args: &Value,
    ) -> Option<Voice> {
        let output = self.output.as_mut()?;
        let epoch = output.epoch();
        self.serial += 1;
        let id = format!("{epoch}-{}", self.serial);
        let input = midi.input(action, args, window, &id).ok()?;
        let mut message = json!(input);
        message["source"] = json!(source);
        message.as_object_mut().unwrap().retain(|_, v| !v.is_null());
        message["op"] = json!("midi_input");
        output.send(epoch, message).then(|| Voice {
            source,
            id,
            epoch,
            pitches: input.pitches().to_vec(),
            release: input.held(),
        })
    }

    fn stop(&mut self, window: &str, voice: Voice) {
        if !voice.release {
            return;
        }
        if let Some(output) = &mut self.output {
            output.send(
                voice.epoch,
                json!({"op":"midi_input","action":"note_off","source":voice.source,
                "window":window,"trigger_id":voice.id}),
            );
        }
    }
    fn panic(&mut self, window: &str) {
        if let Some(output) = &mut self.output {
            output.send(
                output.epoch(),
                json!({"op":"midi_input","action":"panic","source":"keyboard","window":window}),
            );
        }
    }
}

impl Window {
    fn owns_input(&self) -> bool {
        self.latched
            || !self.stack.is_empty()
            || !self.held.is_empty()
            || !self.previews.is_empty()
            || self.piano.is_some()
    }

    fn active<'a>(&self, d: &'a Desktop, context: &Value) -> Option<&'a Layer> {
        self.stack
            .iter()
            .rev()
            .take_while(|e| e.id != BASE)
            .find_map(|entry| {
                d.layers.iter().find(|l| {
                    l.id == entry.id && conditions::evaluate(&l.when, context) == Ok(true)
                })
            })
    }

    fn activate(&mut self, target: &str) {
        self.stack.clear();
        if target != BASE {
            self.stack.push(Entry {
                id: target.into(),
                mode: Mode::Persistent,
            });
        }
    }

    fn switch(&mut self, d: &Desktop, b: &Binding, key: Key, context: &Value) {
        let command = b.command.as_str();
        if command == "layer.pop" {
            self.stack.pop();
            return;
        }
        let available = |l: &&Layer| conditions::evaluate(&l.when, context) == Ok(true);
        let target = if matches!(command, "layer.next" | "layer.previous") {
            let ids: Vec<_> = std::iter::once(BASE)
                .chain(d.layers.iter().filter(available).map(|l| l.id.as_str()))
                .collect();
            let index = ids
                .iter()
                .position(|id| self.stack.last().is_some_and(|e| e.id == *id))
                .unwrap_or(0);
            ids[(index
                + if command == "layer.next" {
                    1
                } else {
                    ids.len() - 1
                })
                % ids.len()]
        } else {
            b.args["layer"].as_str().unwrap_or(BASE)
        };
        if target != BASE && !d.layers.iter().any(|l| l.id == target) {
            return;
        }
        let mode = if command == "layer.oneshot" {
            self.stack.retain(|e| e.mode != Mode::Once);
            Mode::Once
        } else if command == "layer.hold" || b.trigger == Trigger::Hold {
            Mode::Held(key)
        } else {
            if target == BASE {
                self.stack.clear();
                return;
            }
            if command == "layer.toggle" && self.stack.last().is_some_and(|e| e.id == target) {
                self.stack.pop();
                return;
            }
            if command != "layer.push" && command != "layer.toggle" {
                self.activate(target);
                return;
            }
            Mode::Persistent
        };
        if self.stack.len() < 64 {
            self.stack.push(Entry {
                id: target.into(),
                mode,
            });
        }
    }

    fn panic(&mut self, sender: &mut Sender, window: &str) {
        self.release_piano(sender, window);
        sender.panic(window);
        self.previews.clear();
        self.latched = false;
        for held in self.held.values_mut() {
            held.voice = None;
        }
    }

    fn cancel(&mut self, sender: &mut Sender, window: &str) {
        self.release_piano(sender, window);
        if self.latched
            || !self.previews.is_empty()
            || self.held.values().any(|h| h.voice.is_some())
        {
            self.panic(sender, window);
        }
        self.held.clear();
        self.stack.retain(|e| e.mode == Mode::Persistent);
    }

    fn preview(&mut self, voice: Voice) {
        self.previews
            .push((Instant::now() + Duration::from_millis(220), voice));
    }
}

impl Keyboard {
    pub fn connect(&mut self, port: u16, private: bool) {
        self.sender.output = Some(Output::start(port, private));
    }
    pub fn error(&self) -> Option<&String> {
        self.sender.output.as_ref()?.error.as_ref()
    }
    pub fn poll(&mut self) {
        let Some(output) = &mut self.sender.output else {
            return;
        };
        output.poll();
        let epoch = output.epoch();
        for (name, window) in &mut self.windows {
            for held in window.held.values_mut() {
                if held.voice.as_ref().is_some_and(|v| v.epoch != epoch) {
                    held.voice = None;
                }
            }
            let now = Instant::now();
            while window
                .previews
                .first()
                .is_some_and(|(deadline, _)| *deadline <= now)
            {
                let (_, voice) = window.previews.remove(0);
                self.sender.stop(name, voice);
            }
        }
    }
    pub fn reload(&mut self) {
        if let Some(output) = &self.sender.output {
            output.abort();
        }
        self.windows.clear();
    }
    pub fn cancel(&mut self, window: &str) {
        if let Some(w) = self.windows.get_mut(window) {
            w.cancel(&mut self.sender, window);
        }
    }
    pub fn suspend(&mut self, window: &str) {
        if self
            .windows
            .get(window)
            .is_some_and(|w| w.latched || !w.held.is_empty() || w.has_once() || w.piano.is_some())
        {
            self.cancel(window);
        }
    }
    pub fn retain_windows(&mut self, d: &Desktop) {
        self.windows.retain(|name, w| {
            if name == "main"
                || d.workspace
                    .windows
                    .iter()
                    .any(|window| format!("detached:{}", window.panel.id()) == *name)
            {
                return true;
            }
            w.cancel(&mut self.sender, name);
            false
        });
    }
    pub fn reset(&mut self, window: &str) -> bool {
        if let Some(mut w) = self.windows.remove(window) {
            let active = w.owns_input();
            w.cancel(&mut self.sender, window);
            return active;
        }
        false
    }
    pub(crate) fn owns_input(&self, window: &str) -> bool {
        self.windows.get(window).is_some_and(Window::owns_input)
    }
    pub fn activate(&mut self, d: &Desktop, window: &str, layer: &str) {
        if layer == BASE || d.layers.iter().any(|l| l.id == layer) {
            self.windows
                .entry(window.into())
                .or_default()
                .activate(layer);
        }
    }

    pub fn snapshot(&self, d: &Desktop, view: &Value) -> Value {
        let window = view["window"].as_str().and_then(|id| self.windows.get(id));
        let layer = window.and_then(|w| w.active(d, view));
        let active = layer.map_or(BASE, |l| &l.id);
        let stack: Vec<_> = window
            .into_iter()
            .flat_map(|w| w.stack.iter().map(|e| e.id.as_str()))
            .collect();
        let defaults = Midi::default();
        let midi = window
            .and_then(|w| w.midi.get(active))
            .or_else(|| layer.map(|l| &l.midi))
            .unwrap_or(&defaults);
        json!({"active_layer":active,"stack":stack,"midi":midi})
    }

    pub fn status(
        &mut self,
        ui: &mut Ui,
        d: &Desktop,
        view: &Value,
        zh: bool,
        hints: &crate::actions::Hints,
    ) {
        let window = view["window"].as_str().unwrap_or("main");
        let layer = self.windows.get(window).and_then(|w| w.active(d, view));
        let mut name = layer.map_or_else(
            || tr(zh, "Default"),
            |l| format!("{} {}", l.icon, l.title()).trim().to_owned(),
        );
        if let Some(w) = self.windows.get(window) {
            if let Some(l) = layer
                && let Some(mapping) = &l.mapping
            {
                let midi = w.midi.get(&l.id).unwrap_or(&l.midi);
                let pitch = mapping.tonic() + midi.octave * 12 + midi.transpose;
                if (0..=127).contains(&pitch) {
                    name.push_str(&format!(
                        " · {} {}",
                        mapping::note_name(pitch as u8),
                        tr(zh, mapping.scale.name())
                    ));
                }
            }
            if w.has_once() {
                name.push_str(&format!(" · {}", tr(zh, "Once")));
            }
            if w.held.values().any(|h| h.tap.is_some()) {
                name.push_str(&format!(" · {}…", tr(zh, "Tap-Hold")));
            }
        }
        if ui
            .small_button(name)
            .on_hover_text(hints.tooltip("layer.reset", tr(zh, "Reset layer and release notes")))
            .clicked()
        {
            self.reset(window);
        }
    }
    pub fn local(command: &str) -> bool {
        COMMANDS.contains(&command)
    }

    // Explicit parents precede stack fallback. A block consumes unmatched
    // events, while passthrough leaves them available to egui.
    pub fn groups(
        &self,
        d: &Desktop,
        context: &Value,
        resolve: impl Fn(&Keymap) -> Keymap,
    ) -> (Vec<Keymap>, bool) {
        let mut groups = vec![];
        let mut visited = HashSet::new();
        if let Some(w) = context["window"].as_str().and_then(|s| self.windows.get(s)) {
            for entry in w.stack.iter().rev() {
                let mut next = Some(entry.id.as_str());
                while let Some(id) = next {
                    if id == BASE {
                        groups.push(resolve(&d.keys));
                        return (groups, false);
                    }
                    let Some(layer) = d.layers.iter().find(|l| l.id == id) else {
                        break;
                    };
                    if !visited.insert(id) || conditions::evaluate(&layer.when, context) != Ok(true)
                    {
                        break;
                    }
                    let mut keys = layer
                        .mapping
                        .as_ref()
                        .map_or_else(Vec::new, |m| m.bindings());
                    keys.extend(resolve(&layer.bindings));
                    groups.push(keys);
                    match layer.fallback {
                        Fallback::Block => return (groups, true),
                        Fallback::Passthrough => return (groups, false),
                        Fallback::Inherit => next = layer.extends.as_deref(),
                    }
                }
            }
        }
        groups.push(resolve(&d.keys));
        (groups, false)
    }

    pub fn held(&self, window: &str, key: Key) -> bool {
        self.windows
            .get(window)
            .is_some_and(|w| w.held.contains_key(&key))
    }
    pub fn down(
        &mut self,
        d: &Desktop,
        context: &Value,
        key: Key,
        mut matches: Keymap,
        time: f64,
    ) -> Option<Binding> {
        let window = context["window"].as_str()?;
        let w = self.windows.entry(window.into()).or_default();
        if w.held.contains_key(&key) {
            return None;
        }
        // Consume before running the command so a new one-shot can rearm.
        // Keep the original MIDI defaults for deferred taps and releases.
        let once_layer = w.has_once().then(|| {
            let id = w.active(d, context).map_or(BASE, |l| &l.id).to_owned();
            w.finish_once();
            id
        });
        let release = matches
            .iter()
            .rposition(|b| b.trigger == Trigger::Release)
            .map(|i| matches.remove(i));
        let mut down = matches
            .into_iter()
            .rev()
            .find(|b| b.trigger != Trigger::Release);
        if let Some(settings) = down.as_mut().and_then(|b| b.tap_hold.take()) {
            // Tap-Hold owns both edges, including any competing release.
            let held = w.held.entry(key).or_default();
            held.once_layer = once_layer;
            held.tap = Some(gestures::Tap {
                deadline: time + f64::from(settings.threshold_ms) / 1000.,
                binding: down?,
                settings,
            });
            return None;
        }
        // An explicit paired note_off is fulfilled by the captured voice.
        // Never reinterpret it as a pitch-wide stop after a failed attack,
        // a panic, or a connection change.
        if let Some(b) = release
            && !(b.command == "midi.note_off"
                && down
                    .as_ref()
                    .is_some_and(|d| model::performance(&d.command).is_some()))
        {
            let held = w.held.entry(key).or_default();
            held.once_layer.clone_from(&once_layer);
            held.release = Some(b);
        }
        self.run(d, context, key, down?, once_layer.as_deref())
    }
    pub fn up(&mut self, d: &Desktop, context: &Value, key: Key) -> Option<Binding> {
        let window = context["window"].as_str()?;
        let w = self.windows.get_mut(window)?;
        let held = w.held.remove(&key)?;
        w.stack.retain(|e| e.mode != Mode::Held(key));
        if let Some(voice) = held.voice {
            self.sender.stop(window, voice);
        }
        let release = if let Some(tap) = held.tap {
            tap.release(context)?
        } else {
            held.release?
        };
        self.run(d, context, key, release, held.once_layer.as_deref())
    }

    fn run(
        &mut self,
        d: &Desktop,
        context: &Value,
        key: Key,
        b: Binding,
        once_layer: Option<&str>,
    ) -> Option<Binding> {
        if !Self::local(&b.command) {
            return Some(b);
        }
        let window = context["window"].as_str()?;
        let w = self.windows.entry(window.into()).or_default();
        let command = b.command.as_str();
        if command == "layer.reset" {
            self.reset(window);
        } else if command.starts_with("layer.") {
            w.switch(d, &b, key, context);
            if w.stack.iter().any(|e| e.mode == Mode::Held(key)) {
                w.held.entry(key).or_default();
            }
        } else if command == "midi.panic" {
            w.panic(&mut self.sender, window);
        } else {
            let layer = match once_layer {
                Some(id) => d.layers.iter().find(|l| l.id == id),
                None => w.active(d, context),
            };
            let midi = w
                .midi
                .entry(layer.map_or(BASE, |l| &l.id).into())
                .or_insert_with(|| layer.map(|l| l.midi.clone()).unwrap_or_default());
            if let Some(action) = model::performance(command) {
                if let Some(voice) = self.sender.start(window, midi, action, &b.args) {
                    w.latched |= matches!(action, MidiAction::Cc | MidiAction::ProgramChange);
                    if b.trigger == Trigger::Release {
                        if voice.release {
                            w.preview(voice);
                        }
                    } else {
                        w.held.entry(key).or_default().voice = Some(voice);
                    }
                }
            } else if command == "midi.note_off" {
                let pitch = midi.pitch(&b.args);
                for held in w.held.values_mut() {
                    if held.voice.as_ref().is_some_and(|v| {
                        !v.pitches.is_empty()
                            && (b.args.get("note").is_none()
                                || pitch.is_some_and(|n| v.pitches.contains(&n)))
                    }) {
                        self.sender.stop(window, held.voice.take().unwrap());
                    }
                }
            } else {
                midi.change(command, &b.args);
            }
        }
        None
    }

    fn audition(&mut self, midi: &Midi, b: &Binding) {
        if check_binding(b).is_ok()
            && let Some(voice) = self.sender.start("main", midi, MidiAction::NoteOn, &b.args)
        {
            self.windows
                .entry("main".into())
                .or_default()
                .preview(voice);
        }
    }
}
