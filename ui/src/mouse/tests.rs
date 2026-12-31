use super::*;
use crate::layout::{Op, Panel};
use egui::{Event, RawInput, Rect, Sense, pos2, vec2};

#[test]
fn settings_use_presets_only_for_missing_mouse_bindings() {
    let mut desktop = Desktop::load(json!({"gestures":{"double_click_draw":false}})).unwrap();
    assert_eq!(desktop.mouse_bindings, mouse::defaults());
    desktop.mouse_bindings.clear();
    let restored = Desktop::load(serde_json::to_value(desktop).unwrap()).unwrap();
    assert!(restored.mouse_bindings.is_empty());
    let explicit = json!({"mouse_bindings":[{"key":"shift+left","command":"clip.create_at_pointer",
        "when":"mouseTarget == empty_lane","priority":5}]});
    let desktop = Desktop::load(explicit).unwrap();
    assert_eq!(desktop.mouse_bindings.len(), 1);
    assert_eq!(desktop.mouse_bindings[0].priority, 5);
    assert_eq!(desktop.mouse_bindings[0].key, "shift+left");
    assert_eq!(
        Desktop::load(serde_json::to_value(&desktop).unwrap())
            .unwrap()
            .mouse_bindings,
        desktop.mouse_bindings
    );
}

#[test]
fn ruler_upgrade_changes_only_unedited_factory_rows_in_builtin_presets() {
    for id in ["velto", "fl_studio"] {
        let mut d = Desktop::default();
        d.mouse_bindings = d.keymaps.switch_mouse(id).unwrap();
        let defaults = d.mouse_bindings.clone();
        let i = defaults
            .iter()
            .position(|b| b.id == "arrangement-ruler")
            .unwrap();
        d.mouse_bindings[i].when = "mouseTarget == arrangement_ruler".into();
        let legacy = d.clone();
        assert_eq!(Desktop::load(json!(d)).unwrap().mouse_bindings, defaults);
        // The same condition set deliberately in the editor is a user edit.
        d.keymaps.capture_mouse(&d.mouse_bindings).unwrap();
        assert_eq!(
            Desktop::load(json!(d)).unwrap().mouse_bindings,
            d.mouse_bindings
        );
        for change in [
            "removed", "cleared", "key", "disabled", "priority", "command", "when",
        ] {
            let mut d = legacy.clone();
            let row = &mut d.mouse_bindings[i];
            match change {
                "removed" => {
                    d.mouse_bindings.remove(i);
                }
                "cleared" => d.mouse_bindings.clear(),
                "key" => row.key = "alt+right".into(),
                "disabled" => row.enabled = false,
                "priority" => row.priority = 1,
                "command" => row.command = Action::Deselect.id().into(),
                "when" => row.when.push_str(" && arrangementFocus"),
                _ => unreachable!(),
            }
            let restored = Desktop::load(json!(d)).unwrap();
            assert_eq!(restored.mouse_bindings, d.mouse_bindings, "{id} {change}");
            assert_eq!(restored.keymaps.current_mouse().unwrap(), d.mouse_bindings);
        }
    }
}

// A bare input region is enough to exercise egui click counting without a
// native window, rendering backend, live session or audio device.
fn clicks(studio: &mut Studio, target: Target, objects: &[&str]) -> Vec<(bool, Option<Action>)> {
    button_clicks(studio, target, objects, PointerButton::Primary)
}

fn button_clicks(
    studio: &mut Studio,
    target: Target,
    objects: &[&str],
    button: PointerButton,
) -> Vec<(bool, Option<Action>)> {
    let ctx = Context::default();
    let (doc, _) = crate::arrangement::tests::document();
    let panel = if target == Target::Note {
        "piano"
    } else {
        "arrangement"
    };
    let view = json!({"window":format!("detached:{panel}"),"panel":panel,"revision":3,
        "windowFocus":true,"textInputFocus":false,"terminalFocus":false,"tool":"select"});
    studio.views = vec![view.clone()];
    let mut results = vec![];
    let pos = pos2(42., 43.);
    let mut frame = |object: &str, pressed: Option<bool>| {
        let mut input = RawInput {
            focused: true,
            ..Default::default()
        };
        input.events.push(Event::PointerMoved(pos));
        if let Some(pressed) = pressed {
            input.events.push(Event::PointerButton {
                pos,
                button,
                pressed,
                modifiers: egui::Modifiers::NONE,
            });
        }
        let mut output = ctx.run_ui(input, |ui| {
            prepare(&ctx, &studio.desktop, &studio.extensions, &view, false);
            let r = ui.interact(
                Rect::from_center_size(pos, vec2(44., 44.)),
                Id::new("clip"),
                Sense::click_and_drag(),
            );
            let local = hit(
                &r,
                target,
                object,
                if target == Target::Note {
                    json!({"clip_uid":"a","track":"keys","note_id":object})
                } else {
                    json!({"clip_uid":object,"track":"keys"})
                },
            );
            let mut action = None;
            studio.finish_mouse(&ctx, &doc, &mut action, None);
            if pressed == Some(false) {
                results.push((local, action));
            }
        });
        output.textures_delta.clear();
    };
    frame("", None);
    for &object in objects {
        frame(object, Some(true));
        frame(object, Some(false));
    }
    results
}

#[test]
fn right_click_counting_is_scoped_to_the_note_and_the_effective_binding() {
    let mut s = Studio::default();
    s.desktop.mouse_bindings = vec![Binding {
        key: "right".into(),
        command: "note.delete_at_pointer".into(),
        when: "mouseTarget == note".into(),
        ..Default::default()
    }];
    let secondary = |s: &mut Studio, ids: &[&str]| {
        button_clicks(s, Target::Note, ids, PointerButton::Secondary)
    };
    assert_eq!(
        secondary(&mut s, &["a", "a"]),
        [(true, None), (false, None)]
    );
    assert_eq!(secondary(&mut s, &["a", "b", "c"]), [(true, None); 3]);
    assert_eq!(clicks(&mut s, Target::Note, &["a"]), [(false, None)]);
    s.desktop.mouse_bindings[0].key = "double_right".into();
    assert_eq!(secondary(&mut s, &["a", "b"]), [(false, None); 2]);
    assert_eq!(
        secondary(&mut s, &["a", "b", "b"]),
        [(false, None), (false, None), (true, None)]
    );
    assert_eq!(
        secondary(&mut s, &["a", "a"]),
        [(false, None), (true, None)]
    );
    s.desktop.mouse_bindings[0].enabled = false;
    assert_eq!(secondary(&mut s, &["a", "a"]), [(false, None); 2]);
}

#[test]
fn right_click_scripts_receive_the_hit_note_only_while_trusted() {
    let mut s = Studio::default();
    s.desktop.mouse_bindings = vec![Binding {
        key: "right".into(),
        command: "user.pick".into(),
        when: "mouseTarget == note".into(),
        args: json!({"n":2}),
        ..Default::default()
    }];
    s.extensions.registry = vec![json!({"kind":"script","id":"user.pick","trusted":true,
        "when":"window == detached:piano && mouseTarget == note","inputSchema":{"type":"object",
        "properties":{"n":{"type":"integer"}},"required":["n"]}})];
    button_clicks(&mut s, Target::Note, &["n1"], PointerButton::Secondary);
    let cmd = s.extension_request().unwrap();
    assert_eq!(cmd["window"], "detached:piano");
    assert_eq!(cmd["ui"]["mouseTarget"], "note");
    assert_eq!(cmd["ui"]["mouse"]["note_id"], "n1");
    assert_eq!(cmd["input"]["source"], "pointer");
    s.extensions.registry[0]["trusted"] = json!(false);
    button_clicks(&mut s, Target::Note, &["n2"], PointerButton::Secondary);
    assert!(s.extension_request().is_none());
}

#[test]
fn double_click_requires_the_same_object_and_honors_disabled_rows() {
    let mut s = Studio::default();
    assert_eq!(
        clicks(&mut s, Target::MidiClip, &["a", "b"]),
        [(false, None); 2]
    );
    assert_eq!(
        clicks(&mut s, Target::MidiClip, &["a", "a"]),
        [(false, None), (true, Some(Action::Piano))]
    );
    assert_eq!(
        clicks(&mut s, Target::MediaClip, &["m", "m"]),
        [(false, None), (true, Some(Action::Inspector))]
    );
    assert_eq!(s.clip_editor.reveal.as_deref(), Some("m"));
    s.desktop.mouse_bindings.clear();
    assert_eq!(
        clicks(&mut s, Target::MidiClip, &["a", "a"]),
        [(false, None); 2]
    );
}

#[test]
fn wrapper_mouse_binding_uses_the_hit_instance_unless_explicitly_targeted() {
    let mut studio = Studio::default();
    let action = Action::WrapperParameters;
    studio
        .views
        .push(json!({"window":"main","revision":3,"hasProject":true}));
    studio.extensions.registry.push(
        json!({"id":action.id(),"kind":"builtin","when":"hasProject",
        "inputSchema":{"type":"object","properties":{"instance":{"type":"string"}}}}),
    );
    let (doc, _) = crate::arrangement::tests::document();
    let ctx = Context::default();
    for (args, expected) in [(Value::Null, "hit"), (json!({"instance":"other"}), "other")] {
        let run = Invocation {
            window: "main".into(),
            target: Target::PluginDevice,
            binding: Binding {
                command: action.id().into(),
                args,
                ..Default::default()
            },
            object: json!({"track":"keys","instance":"hit"}),
        };
        let id = state(&ctx);
        ctx.data_mut(|d| d.get_temp_mut_or_default::<Window>(id).queued = Some(run));
        studio.finish_mouse(&ctx, &doc, &mut None, None);
        let cmd = studio.extension_request().unwrap();
        assert_eq!(cmd["id"], action.id());
        assert_eq!(cmd["arguments"], json!({"instance":expected}));
    }
}

#[test]
fn single_click_edit_uses_the_hit_placement_and_leaves_session_selection_alone() {
    let mut studio = Studio::default();
    studio.state.track = Some("other".into());
    studio.views.push(json!({"window":"main","revision":3}));
    let (doc, _) = crate::arrangement::tests::document();
    let ctx = Context::default();
    let run = Invocation {
        window: "main".into(),
        target: Target::MidiClip,
        binding: Binding {
            command: Action::DeleteClip.id().into(),
            ..Default::default()
        },
        object: json!({"track":"keys","clip":"a","clip_uid":"test-clip"}),
    };
    let id = state(&ctx);
    ctx.data_mut(|d| d.get_temp_mut_or_default::<Window>(id).queued = Some(run));
    let request = studio.finish_mouse(&ctx, &doc, &mut None, None).unwrap();
    assert_eq!(
        request,
        json!({"op":"edit_clip","revision":3,"action":"delete","track":"keys","clip":"a"})
    );
    assert_eq!(studio.state.track.as_deref(), Some("other"));
}

#[test]
fn mouse_edits_use_the_hit_track_and_clip_before_the_selection_reply() {
    let mut studio = Studio::default();
    studio.state.track = Some("other".into());
    studio.state.beat = 5.;
    studio
        .views
        .push(json!({"window":"main","panel":"piano","windowFocus":true,"revision":3}));
    let (doc, _) = crate::arrangement::tests::document();
    let ctx = Context::default();
    for action in [
        Action::ToggleMute,
        Action::ToggleSolo,
        Action::OctaveUp,
        Action::SplitClip,
    ] {
        let run = Invocation {
            window: "main".into(),
            target: Target::MidiClip,
            binding: Binding {
                command: action.id().into(),
                ..Default::default()
            },
            object: json!({"track":"keys","clip":"a","clip_uid":"test-clip"}),
        };
        let id = state(&ctx);
        ctx.data_mut(|d| d.get_temp_mut_or_default::<Window>(id).queued = Some(run));
        let request = studio.finish_mouse(&ctx, &doc, &mut None, None).unwrap();
        if action == Action::SplitClip {
            assert_eq!(request["edits"][0]["clip"], "test-clip");
            assert_eq!(request["edits"][0]["at"], 5.);
        } else {
            assert_eq!(request["selection"]["track"], "keys");
            if action == Action::OctaveUp {
                assert_eq!(request["selection"]["clip"], "test-clip");
            }
        }
        assert_eq!(studio.state.track.as_deref(), Some("other"));
    }
}

#[test]
fn opening_a_detached_editor_focuses_it_without_docking_or_duplicating_it() {
    let mut studio = Studio::default();
    let (doc, _) = crate::arrangement::tests::document();
    let ctx = Context::default();
    ctx.set_embed_viewports(false);
    studio.desktop.workspace.apply(Op::Detach(Panel::Piano));
    let mut output = ctx.run_ui(RawInput::default(), |ui| {
        assert!(studio.execute(Action::Piano, &doc, ui.ctx()).is_none());
    });
    output.textures_delta.clear();
    assert_eq!(studio.focus, Some(Panel::Piano));
    assert_eq!(studio.desktop.workspace.windows.len(), 1);
    assert_eq!(output.viewport_output.len(), 1);
    assert!(output.viewport_output.contains_key(&egui::ViewportId::ROOT));
}

#[test]
fn trusted_action_receives_exact_pointer_and_window_and_revocation_takes_effect() {
    let mut s = Studio::default();
    s.desktop.mouse_bindings = vec![Binding {
        id: "pick".into(),
        key: "left".into(),
        command: "user.pick".into(),
        when: "mouseTarget == midi_clip".into(),
        args: json!({"n":2}),
        ..Default::default()
    }];
    s.extensions.registry = vec![json!({"kind":"script","id":"user.pick","trusted":true,
        "when":"window == detached:arrangement","inputSchema":{"type":"object",
        "properties":{"n":{"type":"integer"}},"required":["n"]}})];
    clicks(&mut s, Target::MidiClip, &["target"]);
    let request = s.extension_request().unwrap();
    assert_eq!(request["window"], "detached:arrangement");
    assert_eq!(request["ui"]["mouse"]["clip_uid"], "target");
    assert_eq!(request["ui"]["mouseTarget"], "midi_clip");
    assert_eq!(request["arguments"]["n"], 2);
    assert_eq!(request["input"]["source"], "pointer");
    s.extensions.registry[0]["trusted"] = json!(false);
    clicks(&mut s, Target::MidiClip, &["target"]);
    assert!(s.extension_request().is_none());
}
