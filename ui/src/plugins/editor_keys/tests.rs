use super::*;
use crate::actions::Binding;
use serde_json::json;

fn fixture() -> (Studio, Query) {
    let mut s = Studio {
        doc: Some(Box::new(
            serde_json::from_value(json!({
                "file":"mock.velto","revision":42,"source":"",
                "project":{"id":"p","id_persisted":true,"title":"Mock","tempo":120.,
                    "meter":[4,4],"bars":1,"sections":[],"tracks":[]}
            }))
            .unwrap(),
        )),
        desktop_id: Some(12),
        ..Default::default()
    };
    s.state.can_undo = true;
    s.state.can_redo = true;
    s.desktop.keys = vec![Binding {
        key: "Control+K Ctrl+Y".into(),
        command: "velto.undo".into(),
        when: "panel == plugin_editor && windowFocus && !textInputFocus && !playing".into(),
        ..Default::default()
    }];
    s.saved = Some(s.desktop.clone());
    (
        s,
        Query {
            instance: "fx".into(),
            generation: 5,
            revision: 42,
            desktop: 12,
            track: None,
            clip: None,
            playing: false,
            can_undo: true,
            can_redo: true,
        },
    )
}

#[test]
fn desktop_projects_only_winning_history_presses_and_preserves_the_source() {
    let (mut s, mut q) = fixture();
    let ctx = Context::default();
    let expected = Shortcut {
        action: History::Undo,
        steps: [0x44b, 0x459, 0, 0, 0, 0, 0, 0],
    };
    assert_eq!(bindings(&ctx, &s, &q), [expected.clone()]);
    assert_eq!(s.desktop.keys[0].key, "Control+K Ctrl+Y");
    q.can_undo = false;
    assert!(bindings(&ctx, &s, &q).is_empty());
    q.can_undo = true;
    q.playing = true;
    s.state.playing = true;
    assert!(bindings(&ctx, &s, &q).is_empty());
    q.playing = false;
    s.state.playing = false;
    s.desktop.keys.push(Binding {
        key: "ctrl+k ctrl+y".into(),
        command: "velto.settings".into(),
        priority: 1,
        ..Default::default()
    });
    s.saved = Some(s.desktop.clone());
    assert!(bindings(&ctx, &s, &q).is_empty());
    s.desktop.keys[1].key = "ctrl+k ctrl+y f3".into();
    s.saved = Some(s.desktop.clone());
    assert!(bindings(&ctx, &s, &q).is_empty());
    s.desktop.keys[1].enabled = false;
    s.saved = Some(s.desktop.clone());
    assert_eq!(bindings(&ctx, &s, &q), [expected]);
    s.extensions.registry = vec![json!({"kind":"builtin","id":"velto.undo","trusted":false})];
    assert!(bindings(&ctx, &s, &q).is_empty());
    s.extensions.registry.clear();
    s.desktop.keys[0].trigger = Trigger::Release;
    s.saved = Some(s.desktop.clone());
    assert!(bindings(&ctx, &s, &q).is_empty());
}

#[test]
fn editor_bindings_never_skip_local_grid_steps_or_revive_a_discarded_branch() {
    let (mut s, mut q) = fixture();
    let ctx = Context::default();
    s.state.undo_id = Some(38);
    s.state.redo_id = Some(40);
    let doc = s.doc.take().unwrap();
    assert!(s.execute(Action::ToggleSnap, &doc, &ctx).is_none());
    s.doc = Some(doc);
    s.saved = Some(s.desktop.clone());
    assert!(bindings(&ctx, &s, &q).is_empty());
    s.desktop.keys[0].command = Action::Redo.id().into();
    s.saved = Some(s.desktop.clone());
    assert!(bindings(&ctx, &s, &q).is_empty());
    s.desktop.keys[0].command = Action::Undo.id().into();
    s.saved = Some(s.desktop.clone());
    q.revision += 1;
    s.doc.as_mut().unwrap().revision = q.revision;
    s.state.undo_id = Some(q.revision);
    assert_eq!(bindings(&ctx, &s, &q).len(), 1);
}

#[test]
fn local_text_focus_and_popups_veto_native_bindings() {
    let (s, q) = fixture();
    let ctx = Context::default();
    let mut output = ctx.run_ui(Default::default(), |ui| {
        let mut text = String::new();
        let field = ui.text_edit_singleline(&mut text);
        field.request_focus();
        assert!(ctx.egui_wants_keyboard_input());
        assert!(bindings(&ctx, &s, &q).is_empty());
        field.surrender_focus();
        assert_eq!(bindings(&ctx, &s, &q).len(), 1);
        egui::Popup::open_id(&ctx, egui::Id::new("menu"));
        assert!(bindings(&ctx, &s, &q).is_empty());
    });
    output.textures_delta.clear();
}

#[test]
fn desktop_suspends_on_modal_stale_settings_and_disconnect_without_fallback() {
    let (mut s, mut q) = fixture();
    let ctx = Context::default();
    s.settings.open = true;
    assert!(bindings(&ctx, &s, &q).is_empty());
    s.settings.open = false;
    q.desktop += 1;
    assert!(bindings(&ctx, &s, &q).is_empty());
    q.desktop -= 1;
    q.revision += 1;
    assert!(bindings(&ctx, &s, &q).is_empty());
    q.revision -= 1;
    s.desktop.keys[0].key = "Alt+A".into();
    s.desktop.keys[0].physical = true;
    s.desktop.keys[0].command = "velto.redo".into();
    assert!(bindings(&ctx, &s, &q).is_empty());
    s.saved = Some(s.desktop.clone());
    assert_eq!(
        bindings(&ctx, &s, &q),
        [Shortcut {
            action: History::Redo,
            steps: [0xa1e, 0, 0, 0, 0, 0, 0, 0]
        }]
    );
    s.offline = Some("Disconnected".into());
    assert!(bindings(&ctx, &s, &q).is_empty());
    s.offline = None;
    s.desktop.keys.clear();
    s.saved = Some(s.desktop.clone());
    assert!(bindings(&ctx, &s, &q).is_empty());
}

#[test]
fn editor_redo_uses_only_the_saved_bindings_after_reload() {
    let (mut s, q) = fixture();
    s.desktop = Default::default();
    let ctx = Context::default();
    let check = |s: &mut Studio, expected: &[&str]| {
        s.desktop = crate::preferences::Desktop::load(json!(s.desktop)).unwrap();
        s.saved = Some(s.desktop.clone());
        let mut actual: Vec<_> = bindings(&ctx, s, &q)
            .into_iter()
            .filter(|binding| binding.action == History::Redo)
            .map(|binding| binding.steps)
            .collect();
        let mut expected: Vec<_> = expected
            .iter()
            .map(|key| [stroke(key, false).unwrap(), 0, 0, 0, 0, 0, 0, 0])
            .collect();
        actual.sort_unstable();
        expected.sort_unstable();
        assert_eq!(actual, expected);
    };
    check(&mut s, &["ctrl+shift+z", "ctrl+y"]);
    s.desktop.keys.retain(|key| key.key != "ctrl+y");
    check(&mut s, &["ctrl+shift+z"]);
    s.desktop
        .keys
        .iter_mut()
        .find(|key| key.command == "velto.redo")
        .unwrap()
        .key = "alt+u".into();
    check(&mut s, &["alt+u"]);
    s.desktop.keys.clear();
    check(&mut s, &[]);
    assert!(bindings(&ctx, &s, &q).is_empty());
}
