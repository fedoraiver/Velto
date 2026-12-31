use super::*;
use serde_json::json;

#[test]
fn close_last_floating_window_is_a_single_reserved_press_in_all_factory_maps() {
    let action = crate::keyboard::actions::Action::CloseLastFloatingWindow;
    assert_eq!(action.id(), "velto.close_last_floating_window");
    let mut maps = Presets::default();
    assert_eq!(builtins().len(), 9);
    for preset in builtins() {
        // Switching can retain layer shortcuts from the previous layout.
        // Reset must restore the effective defaults including those shortcuts.
        let defaults = maps.switch(&preset.id, false).unwrap();
        let mut keys = defaults.clone();
        let mut matched = keys
            .iter_mut()
            .filter(|b| b.key == "escape" || b.command == action.id());
        let row = matched.next().unwrap();
        assert_eq!(row.id, format!("{}.close_last_floating_window", preset.id));
        assert_eq!(row.key, "escape");
        assert_eq!(row.command, action.id());
        assert_eq!(row.when, "windowFocus && !textInputFocus && !terminalFocus");
        assert_eq!(row.trigger, Trigger::Press);
        assert!(row.enabled && row.tap_hold.is_none());
        assert!(matched.next().is_none());
        row.key = "Ctrl+K Ctrl+J".into();
        row.when = "panel == mixer".into();
        maps.capture(&keys).unwrap();
        assert_eq!(reload(&maps).current().unwrap(), keys);
        keys.retain(|b| b.command != action.id());
        maps.capture(&keys).unwrap();
        assert_eq!(reload(&maps).current().unwrap(), keys);
        maps.capture(&vec![]).unwrap();
        assert!(reload(&maps).current().unwrap().is_empty());
        assert_eq!(maps.reset(None).unwrap(), defaults);
    }
}

#[test]
fn close_last_floating_window_rejects_escape_sequences_and_extra_edges() {
    let cmd = crate::keyboard::actions::Action::CloseLastFloatingWindow.id();
    let check = |value| {
        let binding: Binding = serde_json::from_value(value).unwrap();
        check_binding(&binding)
    };
    assert!(check(json!({"command":cmd, "key":"Escape"})).is_ok());
    assert!(check(json!({"command":cmd, "key":"ctrl+k ctrl+j"})).is_ok());
    for bad in [
        json!({"command":"velto.play","key":"Escape"}),
        json!({"command":"user.test","key":"eScApE"}),
        json!({"command":cmd,"key":"ctrl+escape"}),
        json!({"command":cmd,"key":"escape x"}),
        json!({"command":cmd,"key":"ctrl+k escape"}),
        json!({"command":cmd,"key":"escape","trigger":"release"}),
        json!({"command":cmd,"key":"f11","trigger":"hold"}),
        json!({"command":cmd,"key":"escape","tap_hold":{"layer":"lead"}}),
        json!({"command":cmd,"key":"escape","args":{"target":"main"}}),
    ] {
        assert!(check(bad.clone()).is_err(), "{bad}");
        let layer = serde_json::from_value(json!({"id":"lead","bindings":[bad]})).unwrap();
        assert!(crate::keyboard::validate(&vec![], &[layer]).is_err());
    }
}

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
    assert!(preview.conflicts.is_empty());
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
fn preview_excludes_the_five_disjoint_fl_studio_pairs_without_removing_bindings() {
    let mut maps = Presets::default();
    let preview = maps.preview("fl_studio", false).unwrap();
    assert_eq!(maps.switch("fl_studio", false).unwrap(), preview.keys);
    for (key, count) in [("ctrl+m", 2), ("delete", 3), ("ctrl+a", 2)] {
        let rows: Vec<_> = preview.keys.iter().filter(|b| b.key == key).collect();
        assert_eq!(rows.len(), count, "{key}");
        for panel in ["piano", "arrangement", "curves", "mixer"] {
            let context = json!({
                "panel": panel, "pianoRollFocus": panel == "piano",
                "arrangementFocus": panel == "arrangement", "windowFocus": true,
                "textInputFocus": false, "terminalFocus": false, "notesSelected": true,
                "clipSelected": true, "hasProject": true
            });
            let active: Vec<_> = rows
                .iter()
                .filter(|b| crate::conditions::evaluate(&b.when, &context).unwrap())
                .map(|b| b.command.as_str())
                .collect();
            let expected = match (key, panel) {
                ("ctrl+m", "piano") => Some("velto.import_midi"),
                ("ctrl+m", _) => Some("velto.click"),
                ("delete", "piano") => Some("note.delete"),
                ("delete", "arrangement") => Some("clip.delete"),
                ("delete", "curves") => Some("curve.delete"),
                ("ctrl+a", "piano") => Some("velto.select_all"),
                ("ctrl+a", "curves") => Some("curve.select_all"),
                _ => None,
            };
            assert_eq!(active, expected.as_slice(), "{key} in {panel}");
        }
        assert!(
            !preview.conflicts.iter().any(|c| {
                rows.iter().any(|b| b.id == c.binding) && rows.iter().any(|b| b.id == c.other)
            }),
            "{key}: {:?}",
            preview.conflicts
        );
    }
}

#[test]
fn preview_rechecks_edited_chords_and_respects_an_explicit_clear() {
    let mut maps = Presets::default();
    maps.save(example()).unwrap();
    let mut keys = maps.switch("fl_fixture", false).unwrap();
    keys.truncate(2);
    keys[0].key = "Ctrl+K".into();
    keys[1].key = "ctrl+k ctrl+a".into();
    keys[1].when = "pianoRollFocus".into();
    maps.capture(&keys).unwrap();
    assert!(
        maps.preview("fl_fixture", false)
            .unwrap()
            .conflicts
            .is_empty()
    );

    keys[1].when = "pianoRollFocus || clipSelected".into();
    maps.capture(&keys).unwrap();
    let mut restored = reload(&maps);
    let preview = restored.preview("fl_fixture", false).unwrap();
    assert_eq!(preview.keys, keys);
    assert_eq!(preview.conflicts.len(), 1);
    assert_eq!(preview.conflicts[0].reason, "chord_prefix");
    assert_eq!(restored, maps);
    restored.capture(&vec![]).unwrap();
    let empty = reload(&restored).preview("fl_fixture", false).unwrap();
    assert!(empty.keys.is_empty() && empty.conflicts.is_empty());
}

#[test]
fn conflicts_keep_overlaps_unknowns_and_reason_precedence() {
    let mut keys = example().keys;
    keys.truncate(2);
    keys[0].when = "pianoRollFocus && notesSelected".into();
    keys[1].when = "panel == 'piano' && clipSelected".into();
    assert_eq!(conflicts(&keys)[0].reason, "conditional");
    keys[1].physical = true;
    assert_eq!(conflicts(&keys)[0].reason, "physical_logical");
    keys[1].when = "panel != piano".into();
    assert!(conflicts(&keys).is_empty());
    keys[1].physical = false;
    keys[1].when = "arrangementFocus && missing".into();
    assert_eq!(conflicts(&keys)[0].reason, "conditional");
    keys[1].when = keys[0].when.clone();
    assert_eq!(conflicts(&keys)[0].reason, "last_row");
    keys[1].priority = 5;
    assert_eq!(conflicts(&keys)[0].reason, "priority");
    keys[1].trigger = Trigger::Release;
    assert!(conflicts(&keys).is_empty());
    keys[1].trigger = Trigger::Press;
    keys[0].enabled = false;
    assert!(conflicts(&keys).is_empty());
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

fn combined() -> Preset {
    let mut p = example();
    p.mouse = Some(crate::mouse::defaults());
    p
}

#[test]
fn keyboard_only_inherited_and_explicitly_empty_mouse_definitions_are_distinct() {
    let mut maps: Presets = serde_json::from_value(json!({"active":"velto","edits":{}})).unwrap();
    let mut custom = maps.current_mouse().unwrap();
    custom[0].key = "alt+left".into();
    maps.capture_mouse(&custom).unwrap();
    maps.save(example()).unwrap();
    maps.switch("fl_fixture", false).unwrap();
    assert_eq!(maps.switch_mouse("fl_fixture").unwrap(), custom);
    assert_eq!(maps.active_mouse(), FACTORY_ID);
    assert_eq!(
        maps.preview_mouse("fl_fixture").unwrap().sources[&custom[0].id],
        "user"
    );
    maps.clone_as("fl_fixture", "mixed", "Mixed", true).unwrap();
    let mut inherited = Preset::new("derived", "Derived");
    inherited.base = Some(maps.definition(FACTORY_ID).unwrap().as_base());
    maps.save(inherited.clone()).unwrap();
    assert_eq!(
        maps.switch_mouse("derived").unwrap(),
        crate::mouse::defaults()
    );
    assert_eq!(maps.active, "fl_fixture");
    inherited.mouse = Some(vec![]);
    maps.save(inherited).unwrap();
    assert!(maps.current_mouse().unwrap().is_empty());
    assert_eq!(reload(&maps).switch_mouse("mixed").unwrap(), custom);
    let shared = maps.export("derived", false).unwrap();
    assert!(shared.mouse_clear);
    let flat = maps.export("derived", true).unwrap();
    assert_eq!(flat.mouse, Some(vec![]));
    assert!(flat.base.is_none());
}

#[test]
fn replacing_a_mouse_definition_can_restore_inheritance() {
    let mut maps = Presets::default();
    let mut preset = Preset::new("derived", "Derived");
    preset.base = Some(maps.definition(FACTORY_ID).unwrap().as_base());
    preset.mouse = Some(vec![]);
    maps.save(preset.clone()).unwrap();
    assert!(maps.switch_mouse("derived").unwrap().is_empty());

    preset.mouse = None;
    maps.save(preset.clone()).unwrap();
    assert_eq!(maps.current_mouse().unwrap(), crate::mouse::defaults());

    // Removing the only remaining source of the active mouse map is invalid.
    preset.base = None;
    let before = maps.clone();
    assert!(maps.save(preset).is_err());
    assert_eq!(maps, before);
}

#[test]
fn mouse_deltas_preserve_order_sources_and_removals_after_updates() {
    let mut maps = Presets::default();
    maps.save(combined()).unwrap();
    let mut rows = maps.switch_mouse("fl_fixture").unwrap();
    let removed = rows.remove(1);
    rows.reverse();
    maps.capture_mouse(&rows).unwrap();
    maps.clone_as("fl_fixture", "mine", "My mouse", true)
        .unwrap();
    let patch = maps.export("mine", false).unwrap();
    assert!(patch.mouse.is_none());
    assert_eq!(patch.mouse_removed, [removed.id.clone()]);
    assert_eq!(patch.mouse_order.len(), rows.len());
    let mut peer = Presets::default();
    peer.save(combined()).unwrap();
    peer.save(parse(&serde_json::to_string(&patch).unwrap()).unwrap())
        .unwrap();
    assert_eq!(peer.switch_mouse("mine").unwrap(), rows);
    rows[0].key = "Shift+Left".into();
    rows[1].enabled = false;
    peer.capture_mouse(&rows).unwrap();
    peer.rename("mine", "My setup").unwrap();
    let view = peer.preview_mouse("mine").unwrap();
    assert_eq!(view.sources[&rows[0].id], "user");
    assert_eq!(view.sources[&rows[2].id], "fl_fixture");
    let mut newer = combined();
    newer.version += 1;
    let mut extra = removed.clone();
    extra.id = "extra".into();
    newer.mouse.as_mut().unwrap().push(extra.clone());
    peer.save(newer).unwrap();
    rows.push(extra);
    assert_eq!(reload(&peer).current_mouse().unwrap(), rows);
    let share = peer.export("mine", false).unwrap();
    assert_eq!(share.mouse.unwrap(), rows[..2]);
    assert_eq!(share.mouse_removed, [removed.id]);
    peer.capture_mouse(&vec![]).unwrap();
    let mut peer = reload(&peer);
    assert!(peer.export("mine", false).unwrap().mouse_clear);
    assert_eq!(peer.reset_mouse(Some(&rows[0].id)).unwrap().len(), 1);
    assert_eq!(peer.reset_mouse(None).unwrap().len(), rows.len());
}

#[test]
fn mouse_conflicts_follow_first_click_and_reject_invalid_imports_atomically() {
    let mut p = combined();
    let rows = p.mouse.as_mut().unwrap();
    rows.truncate(2);
    let mut alt = rows[0].clone();
    alt.id = "other".into();
    alt.key = "left".into();
    alt.priority = 1;
    rows.push(alt);
    let mut maps = Presets::default();
    maps.save(p.clone()).unwrap();
    let view = maps.preview_mouse(&p.id).unwrap();
    assert_eq!(view.conflicts.len(), 1);
    assert_eq!(view.conflicts[0].reason, "priority");
    p.mouse.as_mut().unwrap()[2].enabled = false;
    maps.save(p.clone()).unwrap();
    assert!(maps.preview_mouse(&p.id).unwrap().conflicts.is_empty());
    let before = maps.clone();
    for (field, bad) in [
        ("key", json!("left+left")),
        ("when", json!("badContext")),
        ("id", json!("")),
        ("physical", json!(true)),
        ("trigger", json!("hold")),
        ("args", json!({"unsupported":1})),
        ("priority", json!("bad")),
    ] {
        let mut value = json!(p);
        value["mouse"][2][field] = bad;
        let error = parse(&value.to_string()).unwrap_err();
        assert!(error.contains("mouse[2]"), "{error}");
    }
    let rows = p.mouse.as_mut().unwrap();
    rows.push(rows[0].clone());
    assert!(maps.save(p).is_err());
    assert_eq!(maps, before);
}
