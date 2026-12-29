use super::*;

fn activate(d: &mut Desktop, id: &str, keep: bool) {
    let mut maps = d.keymaps.clone();
    maps.capture(&d.keys).unwrap();
    let preview = maps.preview(id, keep).unwrap();
    let next = maps.switch(id, keep).unwrap();
    assert_eq!(next, preview.keys);
    install(d, maps).unwrap();
}

fn switch_input(d: &mut Desktop, id: &str, scope: Scope) {
    let maps = capture(d).unwrap();
    let keys = if scope == Scope::Mouse {
        d.keys.clone()
    } else {
        maps.preview(id, false).unwrap().keys
    };
    let mouse = if scope == Scope::Keyboard {
        d.mouse_bindings.clone()
    } else {
        maps.preview_mouse(id).unwrap().keys
    };
    apply(d, maps, id, false, scope).unwrap();
    assert_eq!(d.keys, keys);
    assert_eq!(d.mouse_bindings, mouse);
    assert_eq!(d.keymaps.current().unwrap(), keys);
    assert_eq!(d.keymaps.current_mouse().unwrap(), mouse);
}

#[test]
fn mouse_typing_keeps_invalid_drafts_out_of_saved_settings() {
    let ctx = Context::default();
    let mut d = Desktop::default();
    let original = d.clone();
    let mut extensions = Extensions::default();
    let mut editor = Editor::default();
    let mut rows = d.mouse_bindings.clone();
    rows[0].key = "ctrl+".into();
    editor.mouse_draft = Some(rows);
    let mut frame = |editor: &mut Editor, d: &mut Desktop| {
        let mut output = ctx.run_ui(RawInput::default(), |ui| {
            editor.draw_mouse(ui, d, false, &mut extensions);
        });
        output.textures_delta.clear();
    };
    frame(&mut editor, &mut d);
    assert!(d == original);
    let draft = editor.mouse_draft.as_mut().unwrap();
    draft[0].key = "ctrl+right".into();
    draft.remove(1);
    let edited = draft.clone();
    frame(&mut editor, &mut d);
    assert!(editor.mouse_draft.is_none());
    assert_eq!(d.mouse_bindings, edited);
    assert_eq!(d.keymaps.current_mouse().unwrap(), edited);
    assert_eq!(Desktop::load(json!(d)).unwrap().mouse_bindings, edited);
}

#[test]
fn import_preview_is_inert_and_mouse_only_apply_preserves_keyboard_and_trust() {
    let ctx = Context::default();
    let mut d = Desktop::default();
    let original = d.clone();
    let mut p = Preset::new(presets::FACTORY_ID, "Imported");
    let mut row = d.mouse_bindings[0].clone();
    row.command = "user.unavailable".into();
    row.key = "double_right".into();
    p.mouse = Some(vec![row.clone()]);
    let mut panel = Panel {
        import: Some(json!(p).to_string()),
        ..Default::default()
    };
    let commands = Extensions::default().commands(false);
    let click = |panel: &mut Panel, d: &mut Desktop, label: &str| {
        let mut applied = None;
        crate::preferences::click_input(&ctx, label, |ui| {
            if let Some(scope) = panel.body(ui, d, &commands, false, false).unwrap() {
                applied = Some(scope);
            }
        });
        applied
    };
    assert_eq!(click(&mut panel, &mut d, "Preview import"), None);
    assert!(d == original);
    let id = panel.pending.as_ref().unwrap().id.clone();
    assert_ne!(id, presets::FACTORY_ID);
    assert_eq!(
        click(&mut panel, &mut d, "Apply mouse only"),
        Some(Scope::Mouse)
    );
    assert_eq!(d.keymaps.active_mouse(), id);
    assert_eq!(d.mouse_bindings, vec![row]);
    assert_eq!(d.keymaps.active, original.keymaps.active);
    assert_eq!(d.keys, original.keys);
    assert_eq!(d.layers, original.layers);
    assert!(d.placements == original.placements);
    let restored = Desktop::load(json!(d)).unwrap();
    assert_eq!(restored.keymaps, d.keymaps);
    assert_eq!(restored.mouse_bindings, d.mouse_bindings);
    assert_eq!(restored.keys, d.keys);
}

#[test]
fn independent_switches_preserve_edits_and_explicit_clears_across_restarts() {
    let mut d = Desktop::default();
    let original = d.mouse_bindings.clone();
    let mut p = Preset::new("other", "Other");
    p.mouse = Some(vec![original[0].clone()]);
    d.keymaps.save(p).unwrap();
    d.mouse_bindings[0].key = "ctrl+right".into();
    let removed = d.mouse_bindings.remove(1);
    let edited = d.mouse_bindings.clone();
    switch_input(&mut d, "other", Scope::Keyboard);
    assert_eq!(d.keymaps.active_mouse(), presets::FACTORY_ID);
    assert_eq!(d.mouse_bindings, edited);
    switch_input(&mut d, "other", Scope::Mouse);
    assert_eq!(d.mouse_bindings, original[..1]);
    d.mouse_bindings.clear();
    switch_input(&mut d, presets::FACTORY_ID, Scope::Both);
    assert_eq!(d.mouse_bindings, edited);
    let mut d = Desktop::load(json!(d)).unwrap();
    let mut maps = capture(&d).unwrap();
    maps.reset_mouse(Some(&removed.id)).unwrap();
    install(&mut d, maps).unwrap();
    assert!(d.mouse_bindings.contains(&removed));
    assert_eq!(d.mouse_bindings[0].key, "ctrl+right");
    switch_input(&mut d, "other", Scope::Mouse);
    assert!(d.mouse_bindings.is_empty());
    assert_eq!(d.keymaps.active, presets::FACTORY_ID);
    let saved = json!(d);
    assert_eq!(saved["mouse_bindings"], json!([]));
    let mut d = Desktop::load(saved).unwrap();
    assert!(d.mouse_bindings.is_empty());
    let snapshot = combined(&d, "snapshot", "Snapshot");
    let mut maps = capture(&d).unwrap();
    maps.save(snapshot).unwrap();
    maps.clone_as("snapshot", "linked", "Linked", true).unwrap();
    let export = maps.export("linked", true).unwrap();
    let imported = presets::parse(&json!(export).to_string()).unwrap();
    assert_eq!(imported.mouse, Some(vec![]));
    assert_eq!(imported.keys, d.keys);
    maps.reset_mouse(None).unwrap();
    install(&mut d, maps).unwrap();
    assert_eq!(d.mouse_bindings, original[..1]);
}

#[test]
fn keyboard_only_import_keeps_mouse_and_failed_switch_cannot_install_either_half() {
    let mut d = Desktop::default();
    d.mouse_bindings.truncate(1);
    let mouse = d.mouse_bindings.clone();
    let keyboard =
        presets::parse(r#"{"schema":1,"id":"keys","name":"Keyboard","version":1,"keys":[]}"#)
            .unwrap();
    d.keymaps.save(keyboard).unwrap();
    switch_input(&mut d, "keys", Scope::Both);
    assert_eq!(d.mouse_bindings, mouse);
    let before = d.clone();
    let mut maps = capture(&d).unwrap();
    let mut bad = Preset::new("broken", "Broken");
    bad.mouse = Some(vec![]);
    bad.keys.push(Binding {
        id: "missing-layer".into(),
        key: "a".into(),
        command: "layer.oneshot".into(),
        args: json!({"layer":"missing-layer"}),
        ..Default::default()
    });
    maps.save(bad).unwrap();
    assert!(apply(&mut d, maps, "broken", false, Scope::Both).is_err());
    assert!(d == before);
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
