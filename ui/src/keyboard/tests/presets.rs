use super::*;

fn switch(r: &mut Rig, id: &str, keep: bool) {
    let maps = &mut r.desktop.keymaps;
    maps.capture(&r.desktop.keys).unwrap();
    r.desktop.keys = maps.switch(id, keep).unwrap();
    let epoch = r.e.keyboard.sender.output.as_ref().unwrap().epoch();
    r.e.keyboard.reload();
    // Reload wakes the previous connection so it can release its triggers.
    let (old, _, wake) = r.messages.try_recv().unwrap();
    assert_eq!(old, epoch);
    assert_eq!(wake, Value::Null);
    assert_ne!(r.e.keyboard.sender.output.as_ref().unwrap().epoch(), old);
    r.e.clear_pending();
}

fn stroke(r: &mut Rig, k: Key, mods: Modifiers) -> Option<Action> {
    let mut events = vec![press(k), release(k)];
    for event in &mut events {
        if let Event::Key { modifiers, .. } = event {
            *modifiers = mods;
        }
    }
    r.frame(events).0
}

#[test]
fn desktop_presets_release_layers_and_resolve_rebound_hints_after_restart() {
    let mut r = Rig::new(16);
    r.view["pianoRollFocus"] = json!(true);
    r.view["arrangementFocus"] = json!(false);
    r.view["hasProject"] = json!(true);
    switch(&mut r, "fl_studio", true);
    assert_eq!(r.frame(vec![press(Key::F9)]).0, None);
    assert_eq!(r.active(), "drums");
    switch(&mut r, "fl_studio", false);
    assert_eq!(r.active(), BASE);
    assert_eq!(r.frame(vec![release(Key::F9)]).0, None);
    for (k, a) in [
        (Key::F5, Action::ToggleArrangement),
        (Key::F7, Action::TogglePiano),
        (Key::F9, Action::ToggleMixer),
    ] {
        assert_eq!(stroke(&mut r, k, Modifiers::NONE), Some(a));
    }
    r.desktop
        .keymaps
        .clone_as("fl_studio", "custom", "Private", true)
        .unwrap();
    switch(&mut r, "custom", false);
    let action = Action::ToggleMixer;
    r.desktop
        .keys
        .iter_mut()
        .find(|b| b.command == action.id())
        .unwrap()
        .key = "ctrl+f11".into();
    r.desktop
        .keys
        .retain(|b| b.command != Action::TogglePiano.id());
    switch(&mut r, "cubase", false);
    assert_eq!(
        stroke(&mut r, Key::J, Modifiers::NONE),
        Some(Action::ToggleSnap)
    );
    switch(&mut r, "custom", false);
    r.desktop = Desktop::load(json!(r.desktop)).unwrap();
    assert_eq!(stroke(&mut r, Key::F9, Modifiers::NONE), None);
    assert_eq!(stroke(&mut r, Key::F7, Modifiers::NONE), None);
    assert_eq!(stroke(&mut r, Key::F11, Modifiers::CTRL), Some(action));
    assert_eq!(r.e.hints.command(action.id()), "ctrl+f11");
    assert_eq!(r.e.hints.panel(crate::layout::Panel::Mixer), "ctrl+f11");
    assert_eq!(r.active(), BASE);
    r.empty();
}

#[test]
fn desktop_presets_split_once_per_focused_editor_and_leave_text_alone() {
    let mut r = Rig::new(16);
    r.view["clipSelected"] = json!(true);
    r.view["notesSelected"] = json!(true);
    r.view["hasProject"] = json!(true);
    r.view["arrangementFocus"] = json!(true);
    r.view["pianoRollFocus"] = json!(false);
    r.view["panel"] = json!("arrangement");
    switch(&mut r, "cubase", false);
    assert_eq!(
        stroke(&mut r, Key::X, Modifiers::ALT),
        Some(Action::SplitClip)
    );
    switch(&mut r, "live", false);
    assert_eq!(
        stroke(&mut r, Key::E, Modifiers::CTRL),
        Some(Action::SplitClip)
    );
    assert!(r.e.hints.action(Action::SplitNotes).is_empty());
    r.view["window"] = json!("detached:piano");
    r.view["panel"] = json!("piano");
    r.view["pianoRollFocus"] = json!(true);
    r.view["arrangementFocus"] = json!(false);
    assert_eq!(
        stroke(&mut r, Key::E, Modifiers::CTRL),
        Some(Action::SplitNotes)
    );
    assert!(r.e.hints.action(Action::SplitClip).is_empty());
    assert_eq!(
        stroke(&mut r, Key::B, Modifiers::NONE),
        Some(Action::ToggleDraw)
    );
    r.view["textInputFocus"] = json!(true);
    assert_eq!(stroke(&mut r, Key::E, Modifiers::CTRL), None);
    assert_eq!(stroke(&mut r, Key::B, Modifiers::NONE), None);
    r.empty();
}
