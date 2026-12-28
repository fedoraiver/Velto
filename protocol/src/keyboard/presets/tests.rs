use super::*;
use serde_json::json;

fn example() -> Preset {
    parse(r#"{
        "schema":1,"id":"fl_fixture","name":"FL Studio","version":1,
        "platform":"Windows","reference":"Test fixture",
        "keys":[
            {"id":"arrange","key":"f5","command":"velto.toggle_arrangement","when":"panel == arrangement"},
            {"id":"piano","key":"f5","command":"velto.piano","when":"panel == piano"},
            {"id":"mixer","key":"f9","command":"velto.mixer"}
        ]
    }"#).unwrap()
}

fn reload(s: &Presets) -> Presets {
    let restored: Presets = serde_json::from_str(&serde_json::to_string(s).unwrap()).unwrap();
    restored.validate().unwrap();
    restored
}

#[test]
fn clone_edit_remove_share_and_upgrade() {
    let mut s = Presets::default();
    s.save(example()).unwrap();
    s.switch("fl_fixture", false).unwrap();
    let preview = s.preview("fl_fixture", false).unwrap();
    assert!(preview.conflicts.iter().any(|c| c.reason == "conditional"));
    assert_eq!(preview.sources["arrange"], "fl_fixture");
    s.clone_as("fl_fixture", "mine", "My shortcuts", true)
        .unwrap();
    let mut keys = s.switch("mine", false).unwrap();
    keys[0].key = "Ctrl+K Ctrl+A".into();
    keys[0].physical = true;
    keys.remove(1);
    s.capture(&keys).unwrap();
    let share = s.export("mine", false).unwrap();
    assert_eq!(share.removed, ["piano"]);
    assert_eq!(share.keys, [keys[0].clone()]);
    assert_eq!(share.base.as_ref().unwrap().version, 1);
    let mut peer = Presets::default();
    let mut updated = example();
    updated.version += 1;
    updated.keys[0].key = "f4".into();
    updated.keys[2].key = "f3".into();
    peer.save(updated).unwrap();
    peer.save(parse(&serde_json::to_string(&share).unwrap()).unwrap())
        .unwrap();
    let edited = peer.switch("mine", false).unwrap();
    assert_eq!(edited[0], keys[0]);
    assert_eq!(edited[1].key, "f3");
    assert!(!edited.iter().any(|b| b.id == "piano"));
    let mut restored = reload(&s);
    assert_eq!(restored.current().unwrap(), keys);
    assert!(
        restored
            .reset(Some("piano"))
            .unwrap()
            .iter()
            .any(|b| b.id == "piano")
    );
    assert_eq!(restored.reset(None).unwrap()[0].key, "f5");
}

#[test]
fn empty_disabled_reordered_and_missing_are_distinct() {
    let mut s: Presets = serde_json::from_value(json!({})).unwrap();
    assert_eq!(s.current().unwrap(), super::super::keys());
    s.capture(&vec![]).unwrap();
    s.save(example()).unwrap();
    s.switch("fl_fixture", true).unwrap();
    let mut keys = s.current().unwrap();
    keys[0].enabled = false;
    keys.reverse();
    s.capture(&keys).unwrap();
    s.clone_as("fl_fixture", "copy", "Copy", true).unwrap();
    assert_eq!(s.switch("copy", true).unwrap(), keys);
    assert!(reload(&s).switch(FACTORY_ID, true).unwrap().is_empty());
    s.capture(&vec![]).unwrap();
    let mut update = example();
    update.version = 2;
    update.keys.push(super::super::keys()[0].clone());
    s.save(update).unwrap();
    assert!(reload(&s).current().unwrap().is_empty());
    assert!(s.export("copy", false).unwrap().clear);
    assert_eq!(s.reset(Some("piano")).unwrap().len(), 1);
    assert_eq!(s.reset(None).unwrap().len(), 4);
}

#[test]
fn preview_retains_switches_and_script_chords_without_changing_settings() {
    let mut s = Presets::default();
    let mut keys = s.current().unwrap();
    let script = Binding {
        id: "macro".into(),
        command: "user.pick".into(),
        key: "ctrl+k ctrl+p".into(),
        args: json!({"name":"lead"}),
        trigger: Trigger::Release,
        priority: 19,
        when: "windowFocus && !textInputFocus".into(),
        ..Default::default()
    };
    keys.push(script.clone());
    s.capture(&keys).unwrap();
    s.save(example()).unwrap();
    let before = s.clone();
    let p = s.preview("fl_fixture", true).unwrap();
    assert!(p.keys.contains(&script));
    assert!(
        p.conflicts
            .iter()
            .any(|c| c.binding == "switch-drums" && c.other == "mixer")
    );
    assert_eq!(s, before);
    let pilot = s.switch("fl_fixture", false).unwrap();
    assert!(pilot.contains(&script));
    assert!(!pilot.iter().any(|b| b.id == "switch-drums"));
    assert_eq!(reload(&s).switch("fl_fixture", true).unwrap(), p.keys);
    assert_eq!(s.switch(FACTORY_ID, true).unwrap(), keys);
}

#[test]
fn switching_layouts_keeps_masked_layers_but_leaves_preset_commands_behind() {
    let mut s = Presets::default();
    let original = s.current().unwrap();
    s.switch("fl_studio", false).unwrap();
    let mut s = reload(&s);
    for id in ["reaper", "pro_tools"] {
        let keys = s.switch(id, true).unwrap();
        assert!(keys.iter().any(|row| row.id == "switch-drums"));
        assert!(keys.iter().any(|row| row.command == "midi.panic"));
        assert_eq!(s.switch(FACTORY_ID, true).unwrap(), original);
    }
    let mut keys = s.switch("fl_studio", true).unwrap();
    keys.retain(|row| row.id != "switch-drums");
    s.capture(&keys).unwrap();
    s.switch("reaper", true).unwrap();
    assert_eq!(s.switch("fl_studio", true).unwrap(), keys);
}

#[test]
fn diagnostics_identify_invalid_rows_and_cycles_roll_back() {
    let mut s = Presets::default();
    let mut p = example();
    p.keys[0].when = "!terminalFoucs".into();
    let error = parse(&serde_json::to_string(&p).unwrap()).unwrap_err();
    for word in ["keys[0]", "arrange", "when", "terminalFoucs"] {
        assert!(error.contains(word), "{error}");
    }
    p.keys[0].when.clear();
    p.keys[0].id.clear();
    assert!(s.save(p).is_err());
    s.save(example()).unwrap();
    s.clone_as("fl_fixture", "copy", "Copy", true).unwrap();
    let before = s.clone();
    let mut cycle = example();
    cycle.base = Some(Base {
        id: "copy".into(),
        version: 1,
    });
    assert!(s.save(cycle).unwrap_err().contains("cycle"));
    assert_eq!(s, before);
    assert!(s.rename(FACTORY_ID, "User").is_err());
    assert_eq!(s, before);
}
