use super::*;
use serde_json::json;

fn view() -> Value {
    json!({"window":"detached:arrangement","windowFocus":true,"textInputFocus":false,
        "terminalFocus":false,"panel":"arrangement","tool":"select"})
}

#[test]
fn every_factory_command_has_exactly_one_target_and_respects_clearing() {
    let keys = defaults();
    for key in &keys {
        let target = CATALOG.iter().find(|row| row.2 == key.command).unwrap().0;
        assert_eq!(CATALOG.iter().filter(|row| row.2 == key.command).count(), 1);
        let (row, gesture) = resolve(&keys, &view(), target, Modifiers::default(), |b, _| {
            b.command == "velto.reset_loop_range"
        })
        .unwrap();
        assert_eq!(row, key);
        assert!(gesture.double);
        assert_eq!(gesture.button, Button::Left);
    }
    for &(target, _, command, _) in CATALOG {
        assert_eq!(local(command), (!target.is_ruler()).then_some(target));
        assert!(resolve(&vec![], &view(), target, Modifiers::default(), |_, _| true).is_none());
    }
}

#[test]
fn every_preset_binds_only_the_loop_band_and_can_clear_or_restore_it() {
    let mut maps = crate::keyboard::presets::Presets::default();
    for preset in crate::keyboard::presets::builtins() {
        let keys = maps.switch_mouse(&preset.id).unwrap();
        let winner = |context: &Value, allowed: bool| {
            resolve(
                &keys,
                context,
                ArrangementLoopBand,
                Modifiers::default(),
                |b, _| allowed && b.command == "velto.reset_loop_range",
            )
        };
        let context = view();
        let (row, gesture) = winner(&context, true).unwrap();
        assert_eq!(row.id, "arrangement-ruler", "{}", preset.id);
        assert!(gesture.double);
        assert!(winner(&context, false).is_none());
        assert_eq!(row.when, "mouseTarget == arrangement_loop_band");
        assert!(
            resolve(
                &keys,
                &context,
                ArrangementRuler,
                Modifiers::default(),
                |_, _| true
            )
            .is_none()
        );
        assert!(
            !maps
                .preview_mouse(&preset.id)
                .unwrap()
                .conflicts
                .iter()
                .any(|c| { c.binding == row.id || c.other == row.id })
        );
        let without = keys.iter().filter(|b| b.id != row.id).cloned().collect();
        maps.capture_mouse(&without).unwrap();
        assert_eq!(maps.switch_mouse(&preset.id).unwrap(), without);
        assert_eq!(maps.reset_mouse(Some(&row.id)).unwrap(), keys);
        maps.capture_mouse(&vec![]).unwrap();
        assert!(maps.switch_mouse(&preset.id).unwrap().is_empty());
        assert_eq!(maps.reset_mouse(None).unwrap(), keys);
    }
    assert_eq!(local("velto.deselect"), None);
}

#[test]
fn a_single_winner_owns_both_click_counts_and_each_modifier_set() {
    let mut keys = defaults();
    let mut custom = Binding {
        command: "user.open".into(),
        key: "left".into(),
        when: "window == detached:arrangement && mouseTarget == midi_clip".into(),
        ..Default::default()
    };
    let winner = |keys: &Keymap, modifiers, allowed| {
        resolve(keys, &view(), MidiClip, modifiers, |_, _| allowed).map(|(b, _)| b.command.clone())
    };
    let normal = Modifiers::default();
    keys.push(custom.clone());
    assert_eq!(winner(&keys, normal, true).as_deref(), Some("user.open"));
    assert_eq!(
        winner(&keys, normal, false).as_deref(),
        Some("clip.open_piano")
    );
    keys.last_mut().unwrap().priority = -1;
    assert_eq!(
        winner(&keys, normal, true).as_deref(),
        Some("clip.open_piano")
    );
    custom.key = "alt+Double_Left".to_owned();
    keys.push(custom);
    let alt = Modifiers {
        alt: true,
        ..normal
    };
    assert_eq!(winner(&keys, alt, true).as_deref(), Some("user.open"));
    keys.last_mut().unwrap().when = "!unknownCondition".into();
    assert!(winner(&keys, alt, true).is_none());
    assert!(parse("alt+alt+left").is_none());
    assert!(parse("ctrl+right+left").is_none());
    assert!(parse("right+double_right").is_none());
    assert!(parse("ctrl+cmd+right").is_none());
    assert_eq!(
        parse("cmd+ALT+Shift+Double_Right"),
        Some(Gesture {
            button: Button::Right,
            modifiers: Modifiers {
                ctrl: true,
                alt: true,
                shift: true
            },
            double: true,
        })
    );
}

#[test]
fn note_clicks_respect_button_tool_window_and_local_ownership() {
    let mut view = view();
    view["window"] = json!("detached:piano");
    view["panel"] = json!("piano");
    let rows: Keymap = serde_json::from_value(json!([
        {"key":"right","command":"note.delete_at_pointer",
         "when":"mouseTarget == note && (tool == select || tool == draw)"},
        {"key":"double_left","command":"user.pick","priority":3},
        {"key":"shift+right","command":"note.delete_at_pointer","when":"window == detached:piano"},
        {"key":"double_right","command":"user.pick","when":"tool == draw"}
    ]))
    .unwrap();
    let resolve_at = |v: &Value, target, button, shift, trusted| {
        resolve_button(
            &rows,
            v,
            target,
            button,
            Modifiers {
                shift,
                ..Default::default()
            },
            |b, context| trusted && b.command == "user.pick" && context["mouseTarget"] == "note",
        )
        .map(|(b, g)| (b.command.as_str(), g.double))
    };
    let delete = Some(("note.delete_at_pointer", false));
    assert_eq!(resolve_at(&view, Note, Button::Right, false, true), delete);
    assert_eq!(resolve_at(&view, Note, Button::Right, true, true), delete);
    assert_eq!(
        resolve_at(&view, Note, Button::Left, false, true),
        Some(("user.pick", true))
    );
    for target in [MidiClip, EmptyRoll, PianoKey] {
        assert_eq!(resolve_at(&view, target, Button::Right, true, true), None);
    }
    view["window"] = json!("main");
    assert_eq!(resolve_at(&view, Note, Button::Right, true, true), None);
    view["tool"] = json!("draw");
    assert_eq!(
        resolve_at(&view, Note, Button::Right, false, true),
        Some(("user.pick", true))
    );
    assert_eq!(resolve_at(&view, Note, Button::Right, false, false), delete);
    view["tool"] = json!("erase");
    assert_eq!(resolve_at(&view, Note, Button::Right, false, true), None);
    view["tool"] = json!("select");
    view["textInputFocus"] = json!(true);
    assert_eq!(resolve_at(&view, Note, Button::Right, false, true), None);
}

#[test]
fn input_focus_and_wrong_objects_veto_even_unconditional_rows() {
    let mut keys = defaults();
    keys.retain(|b| local(&b.command) == Some(MidiClip));
    keys[0].when.clear();
    let resolve_at =
        |target, v: &Value| resolve(&keys, v, target, Modifiers::default(), |_, _| true);
    assert!(resolve_at(MediaClip, &view()).is_none());
    for (key, value) in [
        ("textInputFocus", true),
        ("windowFocus", false),
        ("terminalFocus", true),
    ] {
        let mut v = view();
        v[key] = json!(value);
        assert!(resolve_at(MidiClip, &v).is_none());
    }
}
