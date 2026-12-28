//! Pointer auditions use the live MIDI queue. Only a new press can acquire a
//! voice, so a held pointer cannot restart it after cancellation or reconnect.
use super::{Keyboard, Midi, MidiAction, Sender, Voice, Window};
use crate::{arrangement::selected, layout::Panel};
use egui::{Ui, ViewportId};
use serde_json::{Value, json};
use std::time::{Duration, Instant};
use velto_protocol::{Document, Status, live::AUDITION_SOURCE};

type Note = (u8, u8);

pub(crate) struct PianoInput {
    window: String,
    pub start: bool,
    pub end: bool,
    pub notes: Vec<Option<Note>>,
    timed: bool,
}

impl PianoInput {
    pub fn new(ui: &Ui, panel: Panel) -> Self {
        Self {
            window: if ui.ctx().viewport_id() == ViewportId::ROOT {
                "main".into()
            } else {
                format!("detached:{}", panel.id())
            },
            start: true,
            end: false,
            notes: Vec::new(),
            timed: panel == Panel::Inspector,
        }
    }

    pub fn edit(&mut self, note: &velto_protocol::Note, request: &Value) {
        let pitch = request["midi"].as_u64().map_or(note.midi, |v| v as u8);
        let velocity = request["velocity"]
            .as_u64()
            .map_or(note.velocity, |v| v as u8);
        self.notes.clear();
        self.notes.push(Some((pitch, velocity)));
    }
}

pub(super) struct Press {
    track: String,
    clip: String,
    revision: u64,
    epoch: u64,
    deadline: Option<Instant>,
    voice: Option<(Note, Voice)>,
}

impl Window {
    pub(super) fn release_piano(&mut self, sender: &mut Sender, window: &str) {
        if let Some((_, voice)) = self.piano.take().and_then(|p| p.voice) {
            sender.stop(window, voice);
        }
    }
}

impl Keyboard {
    // Called once after all docked and detached panels. A hidden piano roll
    // has no pointer sample, which also ends a drag interrupted by docking.
    pub(crate) fn piano_frame(
        &mut self,
        doc: &Document,
        status: &Status,
        input: Option<PianoInput>,
    ) {
        let selection = selected(doc, status).filter(|(_, c)| c.media.is_none());
        let epoch = self.sender.output.as_ref().map(|out| out.epoch());
        for (name, window) in &mut self.windows {
            let Some(press) = window.piano.as_ref() else {
                continue;
            };
            let current = selection
                .is_some_and(|(track, clip)| track.id == press.track && clip.uid == press.clip)
                && Some(press.epoch) == epoch;
            let held = match press.deadline {
                Some(until) => input.is_none() && Instant::now() < until,
                None => {
                    doc.revision == press.revision
                        && input
                            .as_ref()
                            .is_some_and(|i| !i.start && i.window == *name)
                }
            };
            if !current || !held {
                window.release_piano(&mut self.sender, name);
            }
        }
        let (Some(input), Some((track, clip)), Some(epoch)) = (input, selection, epoch) else {
            return;
        };
        let name = &input.window;
        let window = self.windows.entry(name.clone()).or_default();
        if input.start {
            window.piano = Some(Press {
                track: track.id.clone(),
                clip: clip.uid.clone(),
                revision: doc.revision,
                epoch,
                deadline: input
                    .timed
                    .then(|| Instant::now() + Duration::from_millis(220)),
                voice: None,
            });
        }
        let Some(press) = &mut window.piano else {
            return;
        };
        for next in input.notes {
            if press.voice.as_ref().map(|(note, _)| *note) == next {
                continue;
            }
            if let Some((_, voice)) = press.voice.take() {
                self.sender.stop(name, voice);
            }
            if let Some((pitch, velocity)) = next {
                let midi = Midi {
                    target: press.track.clone(),
                    channel: track.midi_channel.unwrap_or(1),
                    velocity,
                    ..Default::default()
                };
                if self
                    .sender
                    .output
                    .as_ref()
                    .is_none_or(|out| out.epoch() != epoch)
                {
                    window.piano = None;
                    return;
                }
                let Some(voice) = self.sender.start_from(
                    AUDITION_SOURCE,
                    name,
                    &midi,
                    MidiAction::NoteOn,
                    &json!({"note":pitch}),
                ) else {
                    window.piano = None;
                    return;
                };
                press.voice = Some(((pitch, velocity), voice));
            }
        }
        if input.end {
            window.release_piano(&mut self.sender, name);
        }
    }
}
