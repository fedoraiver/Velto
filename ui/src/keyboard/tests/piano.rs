//! Headless pointer events and the actual outgoing MIDI packets.
use super::*;
use crate::{
    actions::Hints,
    arrangement::{Canvas, Tool, tests::document},
    theme::Theme,
};
use egui::{PointerButton, Pos2, Rect, vec2};
use velto_protocol::{
    Document, Status,
    live::{AUDITION_SOURCE, MidiInput},
};

struct Roll {
    rig: Rig,
    canvas: Canvas,
    ctx: Context,
    doc: Document,
    status: Status,
    origin: Pos2,
}

fn button(pos: Pos2, pressed: bool) -> Event {
    Event::PointerButton {
        pos,
        pressed,
        button: PointerButton::Primary,
        modifiers: Modifiers::NONE,
    }
}

impl Roll {
    fn new() -> Self {
        let (mut doc, status) = document();
        doc.project.as_mut().unwrap().tracks[0].midi_channel = Some(7);
        let mut roll = Self {
            rig: Rig::new(64),
            canvas: Canvas::default(),
            ctx: Context::default(),
            doc,
            status,
            origin: Pos2::ZERO,
        };
        roll.frame(vec![]);
        roll.frame(vec![]);
        roll
    }

    fn frame(&mut self, events: Vec<Event>) -> Option<Value> {
        let mut command = None;
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(900., 330.))),
            events,
            ..Default::default()
        };
        let mut output = self.ctx.run_ui(input, |ui| {
            crate::mouse::prepare(
                ui.ctx(),
                &self.rig.desktop,
                &self.rig.e,
                &self.rig.view,
                false,
            );
            let bounds = ui.available_rect_before_wrap();
            self.origin = bounds.min
                + vec2(
                    0.,
                    22. + (bounds.height() * 0.82 - 26. - crate::zoom::BAR) * 0.5,
                );
            command = self.canvas.piano(
                ui,
                &self.doc,
                &self.status,
                false,
                &mut Theme::default(),
                0.25,
                &Hints::default(),
            );
            self.rig.e.keyboard.piano_frame(
                &self.doc,
                &self.status,
                self.canvas.piano_input.take(),
            );
        });
        output.textures_delta.clear();
        command
    }

    fn press(&mut self, pos: Pos2) {
        assert!(
            self.frame(vec![Event::PointerMoved(pos), button(pos, true)])
                .is_none()
        );
    }

    fn on(&self, midi: u8, velocity: u8) -> Value {
        let mut packet = self.rig.read();
        assert_eq!(packet["op"], "midi_input");
        assert_eq!(packet["action"], "note_on");
        assert_eq!(packet["target"], "keys");
        assert_eq!(packet["source"], AUDITION_SOURCE);
        assert_eq!(packet["channel"], 7);
        assert_eq!(packet["note"], midi);
        assert_eq!(packet["velocity"], velocity);
        packet.as_object_mut().unwrap().remove("op");
        serde_json::from_value::<MidiInput>(packet.clone())
            .unwrap()
            .validate()
            .unwrap();
        packet
    }

    fn off(&self, on: &Value) {
        assert_eq!(
            self.rig.read(),
            json!({"op":"midi_input","action":"note_off",
            "source":AUDITION_SOURCE,"window":on["window"],"trigger_id":on["trigger_id"]})
        );
    }
}

#[test]
fn piano_key_presses_have_constant_velocity_and_no_edit() {
    let mut roll = Roll::new();
    for x in [6., 56.] {
        let p = roll.origin + vec2(x, 0.);
        roll.press(p);
        let on = roll.on(60, 100);
        assert_eq!(on["window"], "main");
        assert!(roll.frame(vec![]).is_none());
        roll.rig.empty();
        assert!(roll.frame(vec![button(p, false)]).is_none());
        roll.off(&on);
        roll.rig.empty();
    }
    assert_eq!(roll.doc.revision, 3);
}

#[test]
fn piano_selection_uses_the_effective_gesture_without_changing_audition() {
    for gesture in [None, Some("left"), Some("double_left")] {
        let mut roll = Roll::new();
        if let Some(gesture) = gesture {
            roll.rig
                .desktop
                .mouse_bindings
                .iter_mut()
                .find(|b| b.command == "piano.select_pitch")
                .unwrap()
                .key = gesture.into();
        } else {
            roll.rig.desktop.mouse_bindings.clear();
        }
        let p = roll.origin + vec2(10., 0.);
        for count in 1..=2 {
            roll.press(p);
            let on = roll.on(60, 100);
            assert!(roll.frame(vec![button(p, false)]).is_none());
            roll.off(&on);
            let selected = gesture == Some("left") || (gesture.is_some() && count == 2);
            assert_eq!(
                roll.canvas.selected_note(&roll.doc, &roll.status).is_some(),
                selected
            );
        }
        roll.rig.empty();
    }
}

#[test]
fn piano_slide_releases_each_trigger_before_the_next_attack() {
    let mut roll = Roll::new();
    let c = roll.origin + vec2(12., 0.);
    let sharp = c - vec2(0., Theme::default().piano_row);
    let tip = sharp + vec2(40., -2.);
    roll.press(c);
    let first = roll.on(60, 100);
    roll.frame(vec![Event::PointerMoved(sharp), Event::PointerMoved(tip)]);
    roll.off(&first);
    let second = roll.on(61, 100);
    roll.off(&second);
    let third = roll.on(62, 100);
    assert_ne!(first["trigger_id"], third["trigger_id"]);
    roll.frame(vec![Event::PointerMoved(tip + vec2(80., 0.))]);
    roll.off(&third);
    roll.frame(vec![Event::PointerMoved(c)]);
    let last = roll.on(60, 100);
    assert!(roll.frame(vec![button(c, false)]).is_none());
    roll.off(&last);
    roll.rig.empty();
}

#[test]
fn piano_preview_cancels_on_blur_pointer_loss_switch_or_hidden_panel() {
    for case in 0..6 {
        let mut roll = Roll::new();
        let c = roll.origin + vec2(8., 0.);
        roll.press(c);
        let on = roll.on(60, 100);
        match case {
            0 => {
                roll.frame(vec![Event::WindowFocused(false)]);
            }
            1 => {
                roll.frame(vec![Event::PointerGone]);
            }
            2 => {
                roll.status.track = Some("other".into());
                roll.frame(vec![]);
            }
            3 => roll
                .rig
                .e
                .keyboard
                .piano_frame(&roll.doc, &roll.status, None),
            4 => roll.rig.e.keyboard.cancel("main"),
            _ => {
                roll.doc.revision += 1;
                roll.frame(vec![]);
            }
        }
        roll.off(&on);
        roll.frame(vec![Event::PointerMoved(c - vec2(0., 12.))]);
        roll.frame(vec![button(c, false)]);
        roll.rig.empty();
    }
}

#[test]
fn piano_window_close_and_reconnect_never_retarget_a_held_trigger() {
    let mut roll = Roll::new();
    let mut sample = None;
    let mut output = Context::default().run_ui(RawInput::default(), |ui| {
        let panel = crate::layout::Panel::Piano;
        let rect = ui.available_rect_before_wrap();
        let content = crate::detached::content(ui, panel, rect);
        let mut contact = PianoInput::new(&content, panel);
        contact.notes.push(Some((60, 100)));
        sample = Some(contact);
    });
    output.textures_delta.clear();
    roll.rig
        .e
        .keyboard
        .piano_frame(&roll.doc, &roll.status, sample);
    let on = roll.on(60, 100);
    assert_eq!(on["window"], "detached:piano");
    roll.rig.e.keyboard.retain_windows(&roll.rig.desktop);
    roll.off(&on);
    let c = roll.origin + vec2(10., 0.);
    roll.press(c);
    roll.on(60, 100);
    roll.rig.e.keyboard.sender.output.as_ref().unwrap().abort();
    assert_eq!(roll.rig.read(), Value::Null);
    roll.frame(vec![Event::PointerMoved(c - vec2(0., 16.))]);
    roll.frame(vec![button(c, false)]);
    roll.rig.empty();
}

#[test]
fn piano_edit_preview_uses_the_drawn_or_moved_note_without_extra_commands() {
    let mut roll = Roll::new();
    let note = roll.origin + vec2(90., 0.);
    roll.press(note);
    roll.frame(vec![button(note, false)]);
    roll.rig.empty();
    roll.canvas.gestures.audition_edits = true;
    let up = note - vec2(0., Theme::default().piano_row);
    roll.press(note);
    let on = roll.on(60, 96);
    assert!(roll.frame(vec![Event::PointerMoved(up)]).is_none());
    roll.off(&on);
    let moved = roll.on(61, 96);
    let edit = roll.frame(vec![button(up, false)]).unwrap();
    assert_eq!(edit["midi"], moved["note"]);
    roll.off(&moved);
    roll.canvas.tool = Tool::Draw;
    let empty = roll.origin + vec2(620., 0.);
    roll.press(empty);
    let drawn = roll.on(60, 96);
    let add = roll.frame(vec![button(empty, false)]).unwrap();
    assert_eq!(add["action"], "add");
    assert_eq!(add["velocity"], drawn["velocity"]);
    roll.off(&drawn);
    roll.rig.empty();
}
