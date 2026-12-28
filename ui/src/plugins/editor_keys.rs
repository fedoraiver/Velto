//! Private input only. Neither a sync snapshot nor an API operation supplies
//! keystrokes. Leave the receiver disconnected until the desktop authenticates.
use crate::{
    Document, Status,
    actions::{self, Action, Chords, Trigger},
    arrangement::Canvas,
    extensions::Extensions,
    preferences::Desktop,
};
use egui::{Context, Key, Modifiers};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{collections::HashMap, sync::mpsc::Receiver};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Stroke {
    seq: u64,
    vk: u32,
    scan: u32,
    ctrl: bool,
    alt: bool,
    shift: bool,
    meta: bool,
    repeat: bool,
    text_input: bool,
}

struct Packet {
    instance: String,
    generation: u64,
    revision: u64,
    stroke: Stroke,
}

#[derive(Default)]
struct View {
    generation: u64,
    focused: bool,
    seq: Option<u64>,
}

#[derive(Default)]
pub(crate) struct Keys {
    input: Option<Receiver<Packet>>,
    revision: Option<u64>,
    views: HashMap<String, View>,
    chords: Chords,
}

impl Keys {
    pub(super) fn observe(&mut self, status: &Value) {
        let old = std::mem::take(&mut self.views);
        let revision = status["revision"].as_u64();
        if self.revision != revision {
            self.chords.clear();
        }
        self.revision = revision;
        if let Some(views) = status["editors"].as_object() {
            for (instance, view) in views {
                let Some(generation) = view["generation"].as_u64() else {
                    continue;
                };
                if view["editor_open"] != true {
                    continue;
                }
                let seq = old
                    .get(instance)
                    .filter(|v| v.generation == generation)
                    .and_then(|v| v.seq);
                let focused = view["editor_focused"] == true && view["text_input"] == false;
                self.views.insert(
                    instance.clone(),
                    View {
                        generation,
                        focused,
                        seq,
                    },
                );
            }
        }
        for (id, view) in old {
            if self
                .views
                .get(&id)
                .is_none_or(|v| !v.focused || v.generation != view.generation)
            {
                self.chords
                    .cancel(&format!("plugin.{id}.{}", view.generation));
            }
        }
    }

    pub(crate) fn next(
        &mut self,
        ctx: &Context,
        doc: &Document,
        state: &Status,
        canvas: &Canvas,
        d: &Desktop,
        extensions: &Extensions,
    ) -> Option<Action> {
        let packet = self.input.as_ref()?.try_recv().ok()?;
        if doc.revision != packet.revision || doc.error.is_some() {
            return None;
        }
        let window = format!("plugin.{}.{}", packet.instance, packet.generation);
        let mut context =
            actions::context(ctx, doc, state, "plugin_editor", &window, canvas, d.grid);
        context["windowFocus"] = json!(true);
        self.route(packet, context, ctx.input(|i| i.time), d, extensions)
    }

    fn route(
        &mut self,
        packet: Packet,
        context: Value,
        time: f64,
        d: &Desktop,
        extensions: &Extensions,
    ) -> Option<Action> {
        let view = self.views.get_mut(&packet.instance)?;
        let key = packet.stroke;
        if view.generation != packet.generation
            || self.revision != Some(packet.revision)
            || view.seq.is_some_and(|seq| key.seq <= seq)
        {
            return None;
        }
        view.seq = Some(key.seq);
        if !view.focused || key.text_input || !actions::enabled(&context) {
            self.chords.clear();
            return None;
        }
        if key.repeat || key.meta {
            return None;
        }
        let modifiers = Modifiers {
            ctrl: key.ctrl,
            shift: key.shift,
            alt: key.alt,
            ..Default::default()
        };
        let logical = virtual_key(key.vk)
            .map(|k| actions::chord(k, modifiers))
            .unwrap_or_default();
        let physical = physical_key(key.scan)
            .map(|k| actions::chord(k, modifiers))
            .unwrap_or_default();
        let buttons = d
            .panel_shortcuts(&extensions.registry, &context)
            .into_iter()
            .map(|(b, _)| b)
            .collect();
        let (shortcuts, _) = extensions.shortcuts(d, &context, &buttons);
        self.chords.tick(&context, time);
        let bindings = self
            .chords
            .press(&shortcuts, &context, time, &logical, &physical)?;
        let b = bindings
            .iter()
            .find(|b| b.trigger == Trigger::Press && b.tap_hold.is_none())?;
        // Never turn a plugin message into a script, live key or arbitrary API call.
        actions::resolve(&b.command).filter(|a| matches!(a, Action::Undo | Action::Redo))
    }
}

fn virtual_key(vk: u32) -> Option<Key> {
    match vk {
        0x30..=0x39 | 0x41..=0x5a => Key::from_name(&char::from_u32(vk)?.to_string()),
        0x70..=0x87 => Key::from_name(&format!("F{}", vk - 0x6f)),
        0x08 => Some(Key::Backspace),
        0x09 => Some(Key::Tab),
        0x0d => Some(Key::Enter),
        0x1b => Some(Key::Escape),
        0x20 => Some(Key::Space),
        0x21 => Some(Key::PageUp),
        0x22 => Some(Key::PageDown),
        0x23 => Some(Key::End),
        0x24 => Some(Key::Home),
        0x25 => Some(Key::ArrowLeft),
        0x26 => Some(Key::ArrowUp),
        0x27 => Some(Key::ArrowRight),
        0x28 => Some(Key::ArrowDown),
        0x2d => Some(Key::Insert),
        0x2e => Some(Key::Delete),
        _ => None,
    }
}

// The host reports Windows scan codes. Unknown positions cannot match a
// physical binding just because their layout-dependent names happen to match.
fn physical_key(scan: u32) -> Option<Key> {
    let (start, row) = match scan {
        0x02..=0x0b => (0x02, b"1234567890".as_slice()),
        0x10..=0x19 => (0x10, b"QWERTYUIOP".as_slice()),
        0x1e..=0x26 => (0x1e, b"ASDFGHJKL".as_slice()),
        0x2c..=0x32 => (0x2c, b"ZXCVBNM".as_slice()),
        _ => return None,
    };
    virtual_key(row[(scan - start) as usize].into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn private_input_checks_focused_generation_sequence_and_effective_chords() {
        let mut keys = Keys::default();
        let extensions = Extensions::default();
        let mut d = Desktop::default();
        d.keys = vec![actions::Binding {
            key: "ctrl+k ctrl+y".into(),
            command: "velto.undo".into(),
            when: "panel == plugin_editor && !textInputFocus".into(),
            ..Default::default()
        }];
        let status = |focused| {
            json!({"revision":42,"editors":{"fx":{"editor_open":true,"generation":5,
            "editor_focused":focused,"text_input":false}}})
        };
        keys.observe(&status(true));
        let stroke = |keys: &mut Keys, d: &Desktop, seq, generation, vk: u8, text| {
            let packet = Packet {
                instance: "fx".into(),
                generation,
                revision: 42,
                stroke: Stroke {
                    seq,
                    vk: vk.into(),
                    scan: 0,
                    ctrl: true,
                    alt: false,
                    shift: false,
                    meta: false,
                    repeat: false,
                    text_input: text,
                },
            };
            keys.route(
                packet,
                json!({"window":"plugin.fx.5","panel":"plugin_editor","windowFocus":true,
                "textInputFocus":false,"terminalFocus":false}),
                0.5,
                d,
                &extensions,
            )
        };
        assert_eq!(stroke(&mut keys, &d, 1, 5, b'K', false), None);
        assert_eq!(stroke(&mut keys, &d, 2, 5, b'Y', false), Some(Action::Undo));
        assert_eq!(stroke(&mut keys, &d, 3, 5, b'K', false), None);
        assert_eq!(stroke(&mut keys, &d, 3, 5, b'Y', false), None);
        assert_eq!(stroke(&mut keys, &d, 4, 6, b'Y', false), None);
        assert_eq!(stroke(&mut keys, &d, 4, 5, b'Y', true), None);
        assert_eq!(stroke(&mut keys, &d, 5, 5, b'Y', false), None);
        assert_eq!(stroke(&mut keys, &d, 6, 5, b'K', false), None);
        keys.observe(&status(false));
        keys.observe(&status(true));
        assert_eq!(stroke(&mut keys, &d, 7, 5, b'Y', false), None);
        d.keys.clear();
        assert_eq!(stroke(&mut keys, &d, 8, 5, b'K', false), None);
        assert_eq!(stroke(&mut keys, &d, 9, 5, b'Y', false), None);
        keys.observe(&Value::Null);
        assert!(keys.views.is_empty());
    }
}
