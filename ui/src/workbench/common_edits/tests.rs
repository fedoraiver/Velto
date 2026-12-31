use super::*;
use crate::arrangement::tests::document;

#[test]
fn clear_mute_solo_ignores_focus_and_skips_empty_or_invalid_projects() {
    let (mut doc, state) = document();
    let mut studio = Studio {
        state,
        ..Default::default()
    };
    let ctx = Context::default();
    assert_eq!(
        actions::resolve("velto.clear_mute_solo"),
        Some(ClearMuteSolo)
    );
    assert_ne!(tr(true, ClearMuteSolo.name()), ClearMuteSolo.name());
    assert!(studio.execute(ClearMuteSolo, &doc, &ctx).is_none());
    let expected = json!({"op":"execute_action","origin":"gui",
        "id":"velto.clear_mute_solo","revision":doc.revision});
    for mute in [true, false] {
        let other = &mut doc.project.as_mut().unwrap().tracks[1];
        other.mute = mute;
        other.solo = !mute;
        assert_eq!(actions::clear_mute_solo(&doc).as_ref(), Some(&expected));
        assert_eq!(
            studio
                .execute_at(ClearMuteSolo, &doc, &ctx, Some(&Status::default()))
                .as_ref(),
            Some(&expected)
        );
    }
    assert_eq!(studio.state.track.as_deref(), Some("keys"));
    assert_eq!(studio.state.clip.as_deref(), Some("a"));
    assert!(!studio.workspace_event(&Default::default(), &expected));
    doc.error = Some("Invalid source".into());
    assert!(studio.execute(ClearMuteSolo, &doc, &ctx).is_none());
    doc.error = None;
    doc.project = None;
    assert!(studio.execute(ClearMuteSolo, &doc, &ctx).is_none());
}

#[test]
fn wrapper_commands_wait_for_an_engine_target_in_the_focused_window() {
    let (doc, state) = document();
    let mut studio = Studio {
        state,
        views: vec![json!({"window":"detached:mixer","panel":"mixer","windowFocus":true})],
        ..Default::default()
    };
    for action in [
        WrapperParameters,
        WrapperNative,
        WrapperStandalone,
        WrapperClose,
    ] {
        let request = studio.execute(action, &doc, &Context::default()).unwrap();
        assert_eq!(
            request,
            json!({"op":"execute_action","id":action.id(),"origin":"gui",
            "revision":doc.revision,"window":"detached:mixer","arguments":{}})
        );
    }
    assert_eq!(
        wrapper_target(&json!({"instance":"fx","generation":9})),
        Some(("fx", 9))
    );
    for args in [
        json!({"instance":"fx"}),
        json!({"instance":"fx","generation":0}),
        json!({"instance":"fx","generation":9,"hwnd":1}),
        json!({"instance":"bad id","generation":9}),
    ] {
        assert!(wrapper_target(&args).is_none());
    }
}

#[test]
fn bindings_dispatch_only_with_focus_and_keep_the_old_show_commands() {
    let (doc, state) = document();
    let mut studio = Studio {
        state,
        ..Default::default()
    };
    let ctx = Context::default();
    let view = json!({"window":"main","panel":"arrangement","windowFocus":true,
        "textInputFocus":false,"terminalFocus":false});
    for &action in WORKSPACE_ACTIONS.iter().chain(SELECTION_EDITS) {
        assert_eq!(actions::resolve(action.id()), Some(action));
        assert_ne!(tr(true, action.name()), action.name());
        let keys = vec![actions::Binding {
            key: "ctrl+k j".into(),
            command: action.id().into(),
            when: "windowFocus".into(),
            ..Default::default()
        }];
        assert_eq!(
            actions::lookup(&keys, "ctrl+k j", &view).as_deref(),
            Some(action.id())
        );
        let mut text = view.clone();
        text["textInputFocus"] = json!(true);
        assert_eq!(actions::lookup(&keys, "ctrl+k j", &text), None);
        assert_eq!(actions::lookup(&vec![], "ctrl+k j", &view), None);
    }
    for (action, p) in [
        (ToggleArrangement, Panel::Arrangement),
        (TogglePiano, Panel::Piano),
        (ToggleSteps, Panel::Steps),
        (ToggleMixer, Panel::Mixer),
        (ToggleBrowser, Panel::Browser),
        (ToggleInspector, Panel::Inspector),
    ] {
        studio.desktop.workspace = Default::default();
        if !studio.desktop.workspace.active(p) {
            studio.execute(action, &doc, &ctx);
            assert!(studio.desktop.workspace.active(p));
        }
        studio.execute(action, &doc, &ctx);
        assert!(!studio.desktop.workspace.visible(p));
        studio.execute(action, &doc, &ctx);
        assert!(studio.desktop.workspace.active(p));
        studio.desktop.workspace.apply(Op::Hide(p));
        studio.desktop.workspace.disabled.push(p);
        studio.execute(action, &doc, &ctx);
        assert!(!studio.desktop.workspace.visible(p));
    }
    studio.desktop.workspace = Default::default();
    studio.execute(Piano, &doc, &ctx);
    assert!(studio.desktop.workspace.active(Panel::Piano));
}

#[test]
fn toggling_a_detached_window_preserves_its_placement_across_reload() {
    let mut desktop = Desktop::default();
    desktop.keys.clear();
    desktop.workspace.apply(Op::Maximize(Panel::Piano));
    assert!(desktop.workspace.toggle(Panel::Arrangement));
    desktop.workspace.apply(Op::Detach(Panel::Mixer));
    desktop.workspace.windows[0].pinned = true;
    desktop.workspace.windows[0].pos = Some(pos2(140., 190.));
    let saved = desktop.workspace.windows[0].clone();
    assert!(!desktop.workspace.toggle(Panel::Mixer));
    assert!(desktop.workspace.windows.is_empty());
    desktop.grid = 0.125;
    desktop.snap_mode = velto_protocol::time_snap::SnapMode::Magnetic;
    desktop.toggle_snap();
    assert_eq!(
        desktop.snap_mode,
        velto_protocol::time_snap::SnapMode::Continuous
    );
    assert_eq!(desktop.grid, 0.125);
    let mut desktop = Desktop::load(json!(desktop)).unwrap();
    assert!(desktop.workspace.toggle(Panel::Mixer));
    assert!(desktop.workspace.windows == vec![saved]);
    desktop.toggle_snap();
    assert_eq!(
        desktop.snap_mode,
        velto_protocol::time_snap::SnapMode::Magnetic
    );
    assert_eq!(desktop.grid, 0.125);
    assert!(desktop.keys.is_empty());
}

#[test]
fn focused_window_controls_the_target_and_ui_events_cannot_write_projects() {
    let (doc, state) = document();
    let mut s = Studio {
        state,
        doc: Some(Box::new(doc.clone())),
        ..Default::default()
    };
    let ctx = Context::default();
    s.canvas.select_all(&doc, &s.state);
    s.views = vec![
        json!({"window":"main","panel":"arrangement","windowFocus":false}),
        json!({"window":"detached:piano","panel":"piano","windowFocus":true}),
    ];
    let cmd = s.execute(OctaveUp, &doc, &ctx).unwrap();
    assert_eq!(cmd["op"], "execute_action");
    assert_eq!(cmd["revision"], doc.revision);
    assert_eq!(cmd["selection"]["note_ids"], json!(["note-0", "note-1"]));
    s.execute(Deselect, &doc, &ctx);
    assert!(s.execute(OctaveDown, &doc, &ctx).is_none());
    assert!(s.execute(Delete, &doc, &ctx).is_none());
    assert!(s.execute(Up, &doc, &ctx).is_none());
    s.views[0]["windowFocus"] = json!(true);
    s.views[1]["windowFocus"] = json!(false);
    let clip = s.execute(OctaveDown, &doc, &ctx).unwrap();
    assert_eq!(
        clip["selection"],
        json!({"track":"keys","clip":"test-clip"})
    );
    assert_eq!(
        s.execute(Deselect, &doc, &ctx),
        Some(json!({"op":"select","track":"keys"}))
    );
    for action in [ToggleMute, ToggleSolo] {
        assert_eq!(
            s.execute(action, &doc, &ctx).unwrap()["selection"],
            json!({"track":"keys"})
        );
    }
    let event = |action: Action, rev: u64| json!({"id":action.id(),"revision":rev,"window":"main","panel":"arrangement"});
    assert!(!s.workspace_event(&Default::default(), &event(ToggleMute, doc.revision)));
    assert!(s.workspace_event(&Default::default(), &event(ToggleDraw, doc.revision - 1)));
    assert_eq!(s.canvas.tool, Tool::Select);
    assert!(s.workspace_event(&Default::default(), &event(ToggleDraw, doc.revision)));
    assert_eq!(s.canvas.tool, Tool::Draw);
    s.execute(ToggleDraw, &doc, &ctx);
    assert_eq!(s.canvas.tool, Tool::Select);
}

#[test]
fn settings_search_binding_and_hint_follow_the_effective_map() {
    let (doc, state) = document();
    let mut studio = Studio {
        state,
        ..Default::default()
    };
    let ctx = Context::default();
    let view = json!({"window":"main","panel":"arrangement","windowFocus":true,
        "textInputFocus":false,"terminalFocus":false});
    let original = studio.desktop.clone();
    let resolve = |desktop: &Desktop| {
        actions::Shortcuts::new(vec![desktop.keys.clone()], &view)
            .hints()
            .action(SearchSettings)
    };
    assert_eq!(resolve(&studio.desktop), "ctrl+shift+f");
    assert!(studio.execute(SearchSettings, &doc, &ctx).is_none());
    assert!(studio.settings.open && studio.desktop == original);
    let b = studio
        .desktop
        .keys
        .iter_mut()
        .find(|b| b.command == SearchSettings.id())
        .unwrap();
    b.key = "ctrl+k shift+f".into();
    assert_eq!(resolve(&studio.desktop), "ctrl+k shift+f");
    studio.desktop.keys.clear();
    let restored = Desktop::load(serde_json::to_value(&studio.desktop).unwrap()).unwrap();
    assert_eq!(resolve(&restored), "");
}
