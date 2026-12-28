use super::*;

fn activate(d: &mut Desktop, id: &str, keep: bool) {
    let mut maps = d.keymaps.clone();
    maps.capture(&d.keys).unwrap();
    let preview = maps.preview(id, keep).unwrap();
    let next = maps.switch(id, keep).unwrap();
    assert_eq!(next, preview.keys);
    install(d, maps, next).unwrap();
}

#[test]
fn bundled_keymaps_resolve_to_live_commands_and_round_trip() {
    let catalog = presets::builtins();
    assert_eq!(catalog.len(), 9);
    let mut d = Desktop::default();
    for preset in catalog {
        let exported = serde_json::to_string(preset).unwrap();
        assert_eq!(presets::parse(&exported).unwrap(), *preset);
        activate(&mut d, &preset.id, false);
        for b in &preset.keys {
            assert!(
                actions::resolve(&b.command).is_some() || COMMANDS.contains(&b.command.as_str()),
                "{}: {}",
                preset.id,
                b.command
            );
            check_binding(b).unwrap();
        }
        let restored = Desktop::load(json!(d)).unwrap();
        assert_eq!(restored.keys, d.keys);
        assert_eq!(restored.keymaps.active, preset.id);
    }
}

#[test]
fn saved_delta_preserves_removals_chords_conditions_and_layer_choices() {
    let mut d = Desktop::default();
    let layers = d.layers.clone();
    let both = d.keymaps.preview("fl_studio", true).unwrap();
    assert!(
        both.conflicts
            .iter()
            .any(|c| c.binding == "switch-drums" || c.other == "switch-drums")
    );
    activate(&mut d, "fl_studio", false);
    assert_eq!(d.keys.iter().filter(|b| b.key == "f9").count(), 1);
    let original = d.keys.clone();
    d.keymaps
        .clone_as("fl_studio", "mine", "My Studio", true)
        .unwrap();
    activate(&mut d, "mine", false);
    let mixer = d
        .keys
        .iter_mut()
        .find(|b| b.command == "velto.toggle_mixer")
        .unwrap();
    assert_eq!(mixer.key, "f9");
    mixer.key = "ctrl+f10".into();
    let removed = d.keys.remove(0);
    for (id, when, command) in [
        ("first", "pianoRollFocus && !textInputFocus", "user.one"),
        ("second", "arrangementFocus && !textInputFocus", "user.two"),
    ] {
        d.keys.push(Binding {
            id: id.into(),
            key: "ctrl+k ctrl+s".into(),
            when: when.into(),
            command: command.into(),
            ..Default::default()
        });
    }
    let edited = d.keys.clone();
    activate(&mut d, "cubase", false);
    activate(&mut d, "mine", false);
    let mut d = Desktop::load(json!(d)).unwrap();
    assert_eq!(d.keys, edited);
    assert_eq!(d.layers, layers);
    let patch = d.keymaps.export("mine", false).unwrap();
    assert_eq!(patch.base.as_ref().unwrap().id, "fl_studio");
    assert!(patch.removed.contains(&removed.id));
    assert!(patch.keys.len() < original.len());
    let mut fresh = Desktop::default();
    fresh
        .keymaps
        .save(presets::parse(&serde_json::to_string(&patch).unwrap()).unwrap())
        .unwrap();
    activate(&mut fresh, "mine", false);
    assert_eq!(fresh.keys, edited);
    d.keys = d.keymaps.reset(Some(&removed.id)).unwrap();
    assert!(d.keys.contains(&removed));
    assert!(d.keys.iter().any(|b| b.key == "ctrl+f10"));
    assert_eq!(
        presets::builtins()
            .iter()
            .find(|p| p.id == "fl_studio")
            .unwrap()
            .keys,
        original
            .iter()
            .filter(|b| b.id.starts_with("fl_studio."))
            .cloned()
            .collect::<Vec<_>>()
    );
}

#[test]
fn empty_maps_and_unavailable_actions_survive_without_granting_access() {
    let mut d = Desktop::load(json!({"keys":[]})).unwrap();
    activate(&mut d, "live", false);
    activate(&mut d, "velto", false);
    assert!(d.keys.is_empty());
    let mut p = Preset::new("custom", "Custom");
    p.keys.push(Binding {
        id: "item".into(),
        command: "user.unavailable".into(),
        key: "a".into(),
        when: "!misspelledFocus".into(),
        ..Default::default()
    });
    let old = d.keymaps.clone();
    assert!(d.keymaps.save(p.clone()).unwrap_err().contains("item"));
    assert_eq!(old, d.keymaps);
    p.keys[0].when = "!textInputFocus".into();
    d.keymaps.save(p).unwrap();
    activate(&mut d, "custom", false);
    let mut d = Desktop::load(json!(d)).unwrap();
    assert!(d.keys.iter().any(|b| b.command == "user.unavailable"));
    assert!(
        !Extensions::default()
            .commands(false)
            .iter()
            .any(|(id, _)| id == "user.unavailable")
    );
    d.keys.clear();
    activate(&mut d, "velto", false);
    activate(&mut d, "custom", false);
    assert!(Desktop::load(json!(d)).unwrap().keys.is_empty());
}
