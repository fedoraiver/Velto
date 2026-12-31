//! Fake egui input and engine replies. There is no native clipboard or socket.
use super::*;
use crate::arrangement::tests::document;
use egui::{Event, Modifiers, RawInput};
use velto_protocol::keyboard::{actions::NOTE_CLIPBOARD, presets::builtins};

fn key(key: Key, pressed: bool) -> Event {
    Event::Key {
        key,
        pressed,
        physical_key: Some(key),
        repeat: false,
        modifiers: Modifiers::CTRL,
    }
}

fn send(s: &mut Studio, doc: &Document, mut events: Vec<Event>) -> Option<Value> {
    events.insert(0, Event::ModifiersChanged(Modifiers::CTRL));
    dispatch(s, doc, events)
}

fn dispatch(s: &mut Studio, doc: &Document, events: Vec<Event>) -> Option<Value> {
    let ctx = Context::default();
    let mut request = None;
    let mut output = ctx.run_ui(
        RawInput {
            events,
            ..Default::default()
        },
        |ui| {
            s.views.clear();
            s.views
                .push(json!({"window":"main","panel":"arrangement","windowFocus":false}));
            if let Some(action) = s.shortcut(ui.ctx(), doc, Panel::Piano, "detached:piano") {
                request = s.execute(action, doc, ui.ctx());
            }
        },
    );
    output.textures_delta.clear();
    assert!(output.platform_output.commands.is_empty());
    request
}

#[test]
fn macos_command_paste_recovers_only_a_local_missing_press() {
    let (doc, state) = document();
    let mut studio = Studio {
        state,
        ..Default::default()
    };
    studio.state.beat = 5.25;
    studio.canvas.select_all(&doc, &studio.state);
    let cmd = Modifiers::MAC_CMD | Modifiers::COMMAND;
    let native = |key, pressed| Event::Key {
        key,
        physical_key: Some(key),
        modifiers: cmd,
        pressed,
        repeat: false,
    };
    let send = |s: &mut Studio, mut events: Vec<Event>| {
        events.insert(0, Event::ModifiersChanged(cmd));
        dispatch(s, &doc, events)
    };
    let release = || native(Key::V, false);
    let data = json!({"version":1,"notes":[{"offset":0.0,"length":1.0,"midi":66,"velocity":94}]});
    let copy = send(&mut studio, vec![Event::Copy]).unwrap();
    assert_eq!(copy["id"], "note.copy");
    assert_eq!(
        studio.receive_notes(&json!({"ok":true,"result":{"clipboard":data}})),
        Some(1)
    );
    studio.canvas.deselect("piano");
    let expected = json!({"op":"execute_action","origin":"gui","id":"note.paste",
        "revision":doc.revision,"selection":{"track":"keys","clip":"test-clip"},
        "arguments":{"beat":5.25,"clipboard":data}});

    // A modifier snapshot alone may come from a different focused window.
    assert_eq!(send(&mut studio, vec![release()]), None);
    for side in [Key::SuperLeft, Key::SuperRight] {
        assert_eq!(send(&mut studio, vec![native(side, true)]), None);
        assert_eq!(send(&mut studio, vec![release()]).unwrap(), expected);
        let text = Event::Paste("untrusted native text".into());
        assert_eq!(send(&mut studio, vec![text]).unwrap(), expected);
        assert_eq!(send(&mut studio, vec![release()]), None);
        assert_eq!(send(&mut studio, vec![native(side, false)]), None);
        assert_eq!(send(&mut studio, vec![release()]), None);
    }
    let down = || native(Key::SuperLeft, true);
    assert_eq!(send(&mut studio, vec![down()]), None);
    assert_eq!(send(&mut studio, vec![Event::WindowFocused(false)]), None);
    assert_eq!(send(&mut studio, vec![release()]), None);

    let row = studio
        .desktop
        .keys
        .iter_mut()
        .find(|b| b.command == "note.paste")
        .unwrap();
    row.key = "ctrl+k ctrl+v".into();
    studio.desktop = Desktop::load(json!(studio.desktop)).unwrap();
    assert_eq!(send(&mut studio, vec![down(), release()]), None);
    assert_eq!(
        send(
            &mut studio,
            vec![native(Key::K, true), native(Key::K, false)]
        ),
        None
    );
    assert_eq!(send(&mut studio, vec![release()]).unwrap(), expected);
    assert_eq!(studio.extensions.hints.action(PasteNotes), "ctrl+k ctrl+v");
    studio.desktop.keys.clear();
    studio.desktop = Desktop::load(json!(studio.desktop)).unwrap();
    assert_eq!(send(&mut studio, vec![down(), release()]), None);
    assert!(studio.extensions.hints.action(PasteNotes).is_empty());
}

#[test]
fn detached_shortcuts_share_only_successful_local_results() {
    let (doc, state) = document();
    let mut s = Studio {
        state,
        ..Default::default()
    };
    s.state.beat = 5.25;
    let paste = || {
        vec![
            Event::Paste("untrusted native text".into()),
            key(Key::V, false),
        ]
    };
    assert_eq!(send(&mut s, &doc, vec![Event::Cut]), None);
    assert_eq!(send(&mut s, &doc, paste()), None);
    s.canvas.select_all(&doc, &s.state);
    let copy = send(&mut s, &doc, vec![Event::Copy]).unwrap();
    assert_eq!(copy["id"], "note.copy");
    assert_eq!(
        copy["selection"],
        json!({"track":"keys","clip":"test-clip","note_ids":["note-0","note-1"]})
    );
    assert_eq!(copy["revision"], doc.revision);
    assert!(s.note_clipboard.is_none());
    let data = json!({"version":1,"notes":[{"offset":0.0,"length":1.0,"midi":66,"velocity":94}]});
    assert_eq!(
        s.receive_notes(&json!({"ok":true,"result":{"clipboard":data}})),
        Some(1)
    );
    let cut = send(&mut s, &doc, vec![Event::Cut]).unwrap();
    assert_eq!(cut["id"], "note.cut");
    assert_eq!(cut["selection"], copy["selection"]);
    assert_eq!(
        s.receive_notes(&json!({"ok":false,"result":{"clipboard":data}})),
        None
    );
    assert_eq!(
        s.receive_notes(&json!({"ok":true,"result":{"clipboard":{"version":2,"notes":[]}}})),
        None
    );
    s.canvas.deselect("piano");
    let result = send(&mut s, &doc, paste()).unwrap();
    assert_eq!(result["id"], "note.paste");
    assert_eq!(result["arguments"], json!({"beat":5.25,"clipboard":data}));
    assert_eq!(
        result["selection"],
        json!({"track":"keys","clip":"test-clip"})
    );
    assert!(!result.to_string().contains("untrusted"));
    s.views[1]["range"] = json!({"start":6.0,"end":6.5});
    assert_eq!(
        s.note_request(PasteNotes, &doc).unwrap()["arguments"]["beat"],
        6.
    );
    for key in ["textInputFocus", "terminalFocus"] {
        s.views[1][key] = json!(true);
        assert!(s.note_request(PasteNotes, &doc).is_none());
        s.views[1][key] = json!(false);
    }
    s.views[0]["windowFocus"] = json!(true);
    assert!(s.note_request(PasteNotes, &doc).is_none());
    s.views[1]["windowFocus"] = json!(false);
    assert!(s.note_request(PasteNotes, &doc).is_none());
    assert!(!json!(s.desktop).to_string().contains("untrusted"));
}

#[test]
fn native_event_translation_honors_rebinding_empty_settings_and_text_input() {
    let (doc, state) = document();
    let mut s = Studio {
        state,
        ..Default::default()
    };
    s.canvas.select_all(&doc, &s.state);
    let data = json!({"version":1,"notes":[{"offset":0.0,"length":1.0,"midi":66,"velocity":94}]});
    assert_eq!(
        s.receive_notes(&json!({"ok":true,"result":{"clipboard":data}})),
        Some(1)
    );
    // egui-winit may omit Event::Paste entirely when the system has no text.
    let empty = || vec![key(Key::ControlLeft, true), key(Key::V, false)];
    assert_eq!(send(&mut s, &doc, empty()).unwrap()["id"], "note.paste");
    s.desktop
        .keys
        .iter_mut()
        .find(|b| b.command == "note.copy")
        .unwrap()
        .key = "ctrl+k ctrl+j".into();
    assert_eq!(send(&mut s, &doc, vec![Event::Copy]), None);
    let chord = vec![key(Key::K, true), key(Key::K, false), key(Key::J, true)];
    assert_eq!(send(&mut s, &doc, chord).unwrap()["id"], "note.copy");
    assert_eq!(s.extensions.hints.action(CopyNotes), "ctrl+k ctrl+j");
    let before = json!(s.desktop);
    s.desktop = Desktop::load(before).unwrap();
    let binding = s
        .desktop
        .keys
        .iter_mut()
        .find(|b| b.command == "note.copy")
        .unwrap();
    assert_eq!(binding.key, "ctrl+k ctrl+j");
    binding.key = "ctrl+x".into();
    binding.priority = 100;
    assert_eq!(
        send(&mut s, &doc, vec![Event::Cut]).unwrap()["id"],
        "note.copy"
    );
    assert_eq!(s.extensions.hints.action(CopyNotes), "ctrl+x");
    assert!(s.extensions.hints.action(CutNotes).is_empty());
    s.desktop = Desktop::load(json!({"keys":[],"unrelated":"kept"})).unwrap();
    assert_eq!(send(&mut s, &doc, empty()), None);
    assert_eq!(send(&mut s, &doc, vec![Event::Cut]), None);
    assert!(s.extensions.hints.action(CutNotes).is_empty());
    assert!(s.desktop.keys.is_empty());
    assert_eq!(s.desktop.extra["unrelated"], "kept");
    s.desktop = Desktop::default();
    let mut view = s.views[1].clone();
    for field in ["textInputFocus", "terminalFocus"] {
        view[field] = json!(true);
        let ctx = Context::default();
        let events = vec![
            Event::ModifiersChanged(Modifiers::CTRL),
            Event::Copy,
            Event::Cut,
            Event::Paste("native".into()),
        ];
        let mut output = ctx.run_ui(
            RawInput {
                events: events.clone(),
                ..Default::default()
            },
            |ui| {
                assert_eq!(s.extensions.shortcut(ui.ctx(), &s.desktop, &view), None);
                assert_eq!(ui.input(|i| i.events.clone()), events);
            },
        );
        output.textures_delta.clear();
        view[field] = json!(false);
        // A release after returning from text input cannot paste notes.
        assert!(send(&mut s, &doc, vec![key(Key::V, false)]).is_none());
    }
}

#[test]
fn every_bundled_preset_scopes_copy_and_cut_to_notes_and_paste_to_a_clip() {
    for map in builtins() {
        for (&action, key) in NOTE_CLIPBOARD.iter().zip(["ctrl+c", "ctrl+x", "ctrl+v"]) {
            let mut view = json!({"window":"main","windowFocus":true,"panel":"piano",
                "pianoRollFocus":true,"textInputFocus":false,"terminalFocus":false,
                "hasProject":true,"notesSelected":true,"clipSelected":true});
            assert_eq!(actions::resolve(action.id()), Some(action));
            assert_ne!(tr(true, action.name()), action.name());
            assert_eq!(
                actions::lookup(&map.keys, key, &view).as_deref(),
                Some(action.id()),
                "{}",
                map.name
            );
            for guard in [
                "windowFocus",
                "textInputFocus",
                "terminalFocus",
                "pianoRollFocus",
                if action == PasteNotes {
                    "clipSelected"
                } else {
                    "notesSelected"
                },
            ] {
                let old = view[guard].as_bool().unwrap();
                view[guard] = json!(!old);
                assert!(
                    actions::lookup(&map.keys, key, &view).is_none(),
                    "{} {guard}",
                    map.name
                );
                view[guard] = json!(old);
            }
        }
    }
    assert_eq!(Copy.id(), "velto.copy");
}
