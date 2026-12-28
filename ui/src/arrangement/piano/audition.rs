use super::{Part, Target, Timeline, Tool, create_note, hit, keys};
use crate::{keyboard::PianoInput, layout::Panel, widgets::pointer_cancelled};
use egui::{Event, PointerButton, Ui};
use velto_protocol::{Clip, keyboard::Midi};

pub(super) fn pointer(
    ui: &Ui,
    t: &Timeline,
    clip: &Clip,
    tool: Tool,
    edits: bool,
) -> Option<PianoInput> {
    let (pressed, down) = ui.input(|i| {
        if pointer_cancelled(i) || !t.response.enabled() {
            return None;
        }
        let pressed = i.pointer.primary_pressed();
        let down = i.pointer.primary_down();
        if !down && !pressed {
            return None;
        }
        Some((pressed, down))
    })?;
    // Both edges of a short click may be delivered in one frame.
    let origin = t.press.or_else(|| t.gesture.map(|g| g.origin))?;
    let mut frame = PianoInput::new(ui, Panel::Piano);
    frame.start = pressed;
    frame.end = !down;
    match hit(t, clip, origin) {
        Target::Key(_) => {
            let velocity = Midi::default().velocity;
            ui.input(|i| {
                let mut held = !pressed;
                for event in &i.events {
                    let pos = match event {
                        Event::PointerButton {
                            pos,
                            pressed,
                            button: PointerButton::Primary,
                            ..
                        } => {
                            held = *pressed;
                            if !held {
                                break;
                            }
                            *pos
                        }
                        Event::PointerMoved(pos) if held => *pos,
                        _ => continue,
                    };
                    let note = keys::hit(t, pos).map(|pitch| (pitch, velocity));
                    if frame.notes.last() != Some(&note) {
                        frame.notes.push(note);
                    }
                }
                if frame.notes.is_empty() {
                    frame.notes.push(
                        i.pointer
                            .interact_pos()
                            .and_then(|p| keys::hit(t, p))
                            .map(|pitch| (pitch, velocity)),
                    );
                }
            });
        }
        Target::Space if edits && tool == Tool::Draw => {
            let note = create_note(t, origin, origin);
            frame.notes.push(Some((note.midi, note.velocity)));
        }
        Target::Note(index, part) if edits && (tool != Tool::Erase || part == Part::Velocity) => {
            let note = &clip.notes[index];
            frame.notes.push(Some((note.midi, note.velocity)));
        }
        _ => return None,
    }
    Some(frame)
}
