//! The desktop sends effective bindings to its parent. Input never comes back.
use crate::{
    Studio,
    actions::{self, Action, Trigger},
};
use egui::Context;
use std::{io, sync::mpsc, thread};
use velto_protocol::keyboard::editor::{self, DesktopReply, History, Query, Shortcut};

#[cfg(test)]
mod tests;

pub(crate) struct DesktopPipe {
    requests: mpsc::Receiver<Query>,
    replies: mpsc::SyncSender<Vec<Shortcut>>,
}

pub(crate) fn identify(challenge: u128) {
    // Hold stdout across the entire frame, including the length prefix. The
    // editor worker may be returning a shortcut map during a reconnect.
    let _ = editor::write(
        &mut io::stdout().lock(),
        &DesktopReply::Connected(challenge),
    );
}

pub(crate) fn identify_midi(challenge: u128) -> bool {
    editor::write(
        &mut io::stdout().lock(),
        &DesktopReply::MidiConnected(challenge),
    )
    .is_ok()
}

impl DesktopPipe {
    pub(crate) fn connect() -> Self {
        let (tx, requests) = mpsc::sync_channel(1);
        let (replies, rx) = mpsc::sync_channel(1);
        thread::spawn(move || {
            let mut input = io::stdin();
            while let Ok(query) = editor::read(&mut input) {
                if tx.send(query).is_err() {
                    break;
                }
                let Ok(map) = rx.recv() else { break };
                if editor::write(&mut io::stdout().lock(), &DesktopReply::Bindings(map)).is_err() {
                    break;
                }
            }
        });
        Self { requests, replies }
    }

    pub(crate) fn poll(&self, ctx: &Context, studio: &Studio) {
        if let Ok(query) = self.requests.try_recv() {
            let _ = self.replies.try_send(bindings(ctx, studio, &query));
        }
    }
}

fn bindings(ctx: &Context, s: &Studio, q: &Query) -> Vec<Shortcut> {
    let Some(doc) = s.doc.as_ref() else {
        return vec![];
    };
    if s.offline.is_some()
        || doc.error.is_some()
        || doc.project.is_none()
        || doc.revision != q.revision
        || s.desktop_id != Some(q.desktop)
        || s.settings.error.is_some()
        || s.in_flight.is_some()
        || s.saved.as_ref() != Some(&s.desktop)
        || s.state.track != q.track
        || s.state.clip != q.clip
        || s.state.playing != q.playing
        || s.settings.open
        || s.panel_editor.open
        || s.file_action.is_some()
        || s.extensions.pending.is_some()
        || egui::Popup::is_any_open(ctx)
        || ctx.input(|i| i.viewport().close_requested())
    {
        return vec![];
    }
    let window = format!("plugin.{}.{}", q.instance, q.generation);
    let mut context = actions::context(
        ctx,
        doc,
        &s.state,
        "plugin_editor",
        &window,
        &s.canvas,
        &s.desktop,
    );
    // The engine requests a map only for the focused native frame. The egui
    // window itself is normally inactive and may still have a text selection.
    context["windowFocus"] = true.into();
    if !actions::enabled(&context) {
        return vec![];
    }
    let buttons = s
        .desktop
        .panel_shortcuts(&s.extensions.registry, &context)
        .into_iter()
        .map(|(b, _)| b)
        .collect();
    let (keys, _) = s.extensions.shortcuts(&s.desktop, &context, &buttons);
    let mut map = vec![];
    keys.for_each_winner(|b| {
        if b.trigger != Trigger::Press || b.tap_hold.is_some() {
            return;
        }
        let action = match actions::resolve(&b.command) {
            // Native frames can only issue engine operations. Do not let a
            // projected binding skip a local step or revive a discarded redo.
            Some(Action::Undo) if q.can_undo && s.project_history_available(Action::Undo) => {
                History::Undo
            }
            Some(Action::Redo) if q.can_redo && s.project_history_available(Action::Redo) => {
                History::Redo
            }
            _ => return,
        };
        let mut steps = [0; 8];
        for (step, key) in steps.iter_mut().zip(b.key.split_whitespace()) {
            let Some(code) = stroke(key, b.physical) else {
                return;
            };
            *step = code;
        }
        map.push(Shortcut { action, steps });
    });
    if map.len() > editor::MAX_SHORTCUTS {
        map.clear();
    }
    map
}

// The Windows frame compares these codes locally. Never substitute a logical
// key for an unsupported physical position or drop an unknown chord step.
fn stroke(key: &str, physical: bool) -> Option<u32> {
    let mut modifiers = 0;
    let mut parts = key.split('+');
    let name = parts.next_back()?;
    for part in parts {
        modifiers |= match part {
            "ctrl" => 1,
            "alt" => 2,
            "shift" => 4,
            _ => return None,
        };
    }
    let code = if physical {
        scan(name)? | 0x200
    } else {
        virtual_key(name)?
    };
    Some((modifiers << 10) | code)
}

pub(crate) fn virtual_key(name: &str) -> Option<u32> {
    Some(match name {
        "backspace" => 0x08,
        "tab" => 0x09,
        "enter" => 0x0d,
        "space" => 0x20,
        "pageup" => 0x21,
        "pagedown" => 0x22,
        "end" => 0x23,
        "home" => 0x24,
        "left" => 0x25,
        "up" => 0x26,
        "right" => 0x27,
        "down" => 0x28,
        "insert" => 0x2d,
        "delete" => 0x2e,
        _ if name.len() == 1 && name.as_bytes()[0].is_ascii_alphanumeric() => {
            name.as_bytes()[0].to_ascii_uppercase().into()
        }
        _ => {
            0x6f + name
                .strip_prefix('f')?
                .parse::<u32>()
                .ok()
                .filter(|n| (1..=24).contains(n))?
        }
    })
}

fn scan(name: &str) -> Option<u32> {
    if name.len() == 1 {
        for (start, row) in [
            (0x02, "1234567890"),
            (0x10, "qwertyuiop"),
            (0x1e, "asdfghjkl"),
            (0x2c, "zxcvbnm"),
        ] {
            if let Some(i) = row.find(name) {
                return Some(start + i as u32);
            }
        }
    }
    Some(match name {
        "backspace" => 0x0e,
        "tab" => 0x0f,
        "enter" => 0x1c,
        "space" => 0x39,
        "pageup" => 0x149,
        "pagedown" => 0x151,
        "end" => 0x14f,
        "home" => 0x147,
        "left" => 0x14b,
        "up" => 0x148,
        "right" => 0x14d,
        "down" => 0x150,
        "insert" => 0x152,
        "delete" => 0x153,
        "f11" => 0x57,
        "f12" => 0x58,
        _ => {
            0x3a + name
                .strip_prefix('f')?
                .parse::<u32>()
                .ok()
                .filter(|n| (1..=10).contains(n))?
        }
    })
}
