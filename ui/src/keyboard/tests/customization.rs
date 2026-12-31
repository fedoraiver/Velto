use super::*;

fn restart(r: &mut Rig) {
    let settings = serde_json::to_vec(&r.desktop).unwrap();
    *r = Rig::new(16);
    r.desktop = Desktop::load(serde_json::from_slice(&settings).unwrap()).unwrap();
}

#[test]
fn close_last_floating_window_follows_effective_keys_and_yields_to_input_owners() {
    let mut r = Rig::new(8);
    let close = Action::CloseLastFloatingWindow;
    for guard in ["textInputFocus", "terminalFocus", "windowFocus"] {
        r.view[guard] = json!(guard != "windowFocus");
        assert_eq!(
            r.frame(vec![press(Key::Escape), release(Key::Escape)]).0,
            None
        );
        r.view[guard] = json!(guard == "windowFocus");
    }
    assert_eq!(
        r.frame(vec![press(Key::Escape), release(Key::Escape)]).0,
        Some(close)
    );
    assert_eq!(r.e.hints.action(close), "escape");
    r.bind(json!({"key":"f12 f11","command":"velto.stop"}));
    r.frame(vec![press(Key::F12), release(Key::F12)]);
    assert!(r.e.waiting().is_some());
    assert_eq!(
        r.frame(vec![press(Key::Escape), release(Key::Escape)]).0,
        None
    );
    assert!(r.e.waiting().is_none());
    r.frame(vec![press(Key::F8), release(Key::F8)]);
    assert_eq!(r.active(), "piano");
    assert_eq!(
        r.frame(vec![press(Key::Escape), release(Key::Escape)]).0,
        None
    );
    assert_eq!(r.active(), BASE);
    r.desktop.keys.retain(|b| b.command != close.id());
    r.bind(json!({"key":"f10 f11","command":close.id(),"when":"notesSelected"}));
    restart(&mut r);
    assert_eq!(r.frame(vec![press(Key::Escape)]).0, None);
    assert!(r.e.hints.action(close).is_empty());
    r.view["notesSelected"] = json!(true);
    assert_eq!(r.frame(vec![press(Key::F10), release(Key::F10)]).0, None);
    assert_eq!(
        r.frame(vec![press(Key::F11), release(Key::F11)]).0,
        Some(close)
    );
    assert_eq!(r.e.hints.action(close), "f10 f11");
    r.bind(json!({"key":"f10 f11","command":"velto.stop","priority":2}));
    assert_eq!(
        r.frame(vec![press(Key::F10), press(Key::F11)]).0,
        Some(Action::Stop)
    );
    assert!(r.e.hints.action(close).is_empty());
    r.desktop.keys.clear();
    restart(&mut r);
    for key in [Key::Escape, Key::F10, Key::F11] {
        assert_eq!(r.frame(vec![press(key), release(key)]).0, None);
    }
    assert!(r.e.hints.action(close).is_empty());
    r.empty();
}

#[test]
fn close_last_floating_window_respects_registry_trust_and_conditions() {
    let mut r = Rig::new(8);
    let close = Action::CloseLastFloatingWindow;
    r.e.registry = vec![json!({"id":close.id(),"kind":"builtin","when":"notesSelected"})];
    assert_eq!(
        r.frame(vec![press(Key::Escape), release(Key::Escape)]).0,
        None
    );
    assert!(r.e.hints.action(close).is_empty());
    r.view["notesSelected"] = json!(true);
    assert_eq!(
        r.frame(vec![press(Key::Escape), release(Key::Escape)]).0,
        Some(close)
    );
    for invalid in [
        json!({"id":close.id(),"kind":"builtin","enabled":false}),
        json!({"id":close.id(),"kind":"script","trusted":true}),
        json!({"id":close.id(),"kind":"builtin","trusted":false}),
    ] {
        r.e.registry = vec![invalid];
        assert_eq!(
            r.frame(vec![press(Key::Escape), release(Key::Escape)]).0,
            None
        );
        assert!(r.e.hints.action(close).is_empty());
        assert!(r.e.pending.is_none());
    }
    r.empty();
}

#[test]
fn factory_keys_are_editable_and_clearing_them_survives_restart() {
    let mut r = Rig::new(16);
    for b in &mut r.desktop.keys {
        match b.id.as_str() {
            "switch-piano" => {
                b.key = "f10 f11".into();
                b.when = "notesSelected".into();
                b.args = json!({"layer":"drums"});
            }
            "switch-drums" => {
                b.key = "f12".into();
                b.args = json!({"layer":"piano"});
            }
            _ => (),
        }
    }
    restart(&mut r);
    r.frame(vec![press(Key::F8), release(Key::F8), press(Key::F9)]);
    assert_eq!(r.active(), BASE);
    r.frame(vec![release(Key::F9), press(Key::F10), release(Key::F10)]);
    assert!(r.e.waiting().is_none());
    r.view["notesSelected"] = json!(true);
    r.frame(vec![press(Key::F10), release(Key::F10)]);
    assert_eq!(r.e.waiting(), Some("f10"));
    r.frame(vec![
        press(Key::Escape),
        release(Key::Escape),
        press(Key::F11),
        release(Key::F11),
    ]);
    assert_eq!(r.active(), BASE);
    r.frame(vec![
        press(Key::F10),
        release(Key::F10),
        press(Key::F11),
        release(Key::F11),
    ]);
    assert_eq!(r.active(), "drums");
    r.frame(vec![press(Key::F12), press(Key::A)]);
    assert_eq!(r.active(), "piano");
    let note = r.read();
    assert_eq!(note["note"], 60);
    r.frame(vec![release(Key::F12), release(Key::A)]);
    assert_eq!(r.active(), "drums");
    assert_eq!(r.read()["trigger_id"], note["trigger_id"]);
    r.desktop.keys.clear();
    restart(&mut r);
    assert!(r.desktop.keys.is_empty());
    for key in [Key::F8, Key::F9, Key::F10, Key::F11, Key::F12, Key::Space] {
        let (action, remaining) = r.frame(vec![press(key)]);
        assert!(action.is_none());
        assert_eq!(remaining.len(), 1);
        assert_eq!(r.active(), BASE);
        r.frame(vec![release(key)]);
    }
    r.empty();
    r.desktop.layers.clear();
    restart(&mut r);
    assert!(r.desktop.keys.is_empty() && r.desktop.layers.is_empty());
}

#[test]
fn custom_layer_names_and_trigger_modes_work_without_factory_layers() {
    let mut r = Rig::new(16);
    r.desktop = Desktop::load(json!({
        "keys":[
            {"key":"f10","command":"layer.toggle","trigger":"release","args":{"layer":"custom"}},
            {"key":"f12","command":"layer.activate","trigger":"hold","args":{"layer":"custom"}}
        ],
        "layers":[{"id":"custom","bindings":[{"key":"v","command":"midi.note","args":{"note":77}}]}]
    }))
    .unwrap();
    restart(&mut r);
    r.frame(vec![press(Key::F10)]);
    assert_eq!(r.active(), BASE);
    r.frame(vec![release(Key::F10)]);
    assert_eq!(r.active(), "custom");
    r.frame(vec![press(Key::F10), release(Key::F10)]);
    assert_eq!(r.active(), BASE);
    r.frame(vec![press(Key::F12), press(Key::V)]);
    assert_eq!(r.read()["note"], 77);
    r.view["windowFocus"] = json!(false);
    r.frame(vec![]);
    assert_eq!(r.active(), BASE);
    assert_eq!(r.read()["action"], "panic");
    r.view["windowFocus"] = json!(true);
    r.frame(vec![release(Key::V), release(Key::F12)]);
    r.empty();
}

#[test]
#[ignore = "tools/e2e.py supplies the settings read back from two fresh engines"]
fn reopened_desktops_match_effective_shortcuts() {
    let snapshots: [Value; 2] =
        serde_json::from_str(&std::env::var("VELTO_SAVED_BINDINGS").unwrap()).unwrap();
    for (i, saved) in snapshots.into_iter().enumerate() {
        let mut r = Rig::new(4);
        r.desktop = Desktop::load(saved).unwrap();
        assert_eq!(r.desktop.theme.zoom_percent, 125);
        r.view["window"] = json!("detached-piano");
        for key in [Key::F8, Key::F9] {
            r.frame(vec![press(key)]);
            assert_eq!(r.active(), BASE);
            r.frame(vec![release(key)]);
        }
        assert_eq!(r.e.hints.action(Action::Mixer), "");
        r.view["notesSelected"] = json!(true);
        r.frame(vec![]);
        assert_eq!(
            r.e.hints.action(Action::Mixer),
            if i == 0 { "f10 f11" } else { "" }
        );
        r.frame(vec![
            press(Key::F10),
            release(Key::F10),
            press(Key::Escape),
            release(Key::Escape),
        ]);
        assert!(r.e.waiting().is_none());
        assert!(
            r.frame(vec![press(Key::F11), release(Key::F11)])
                .0
                .is_none()
        );
        r.frame(vec![press(Key::F10), release(Key::F10)]);
        let action = r.frame(vec![press(Key::F11), release(Key::F11)]).0;
        assert_eq!(action, (i == 0).then_some(Action::Mixer));
        r.frame(vec![press(Key::F12)]);
        assert_eq!(r.active(), if i == 0 { "custom" } else { BASE });
        r.frame(vec![Event::WindowFocused(false)]);
        assert_eq!(r.active(), BASE);
    }
}
