use super::*;
use serde_json::json;

fn view() -> Value {
    json!({"window":"detached:arrangement","windowFocus":true,"textInputFocus":false,
        "terminalFocus":false,"panel":"arrangement","tool":"select"})
}

#[test]
fn every_factory_command_has_exactly_one_target_and_respects_clearing() {
    let keys = defaults();
    assert_eq!(keys.len(), CATALOG.len());
    for &(target, _, command, _) in CATALOG {
        let (row, gesture) =
            resolve(&keys, &view(), target, Modifiers::default(), |_, _| false).unwrap();
        assert_eq!(row.command, command);
        assert!(gesture.double);
        assert_eq!(local(command), Some(target));
        assert!(resolve(&vec![], &view(), target, Modifiers::default(), |_, _| true).is_none());
    }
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
    assert!(parse("ctrl+right").is_none());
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
