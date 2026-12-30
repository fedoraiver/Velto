//! Exercise desktop input and ordered engine replies without starting a session.
use super::*;
use crate::{Desktop, Panel, arrangement::tests::document};
use egui::{Context, Event, Key, Modifiers, RawInput};

fn fixture() -> (Studio, Document) {
    let (mut doc, mut state) = document();
    doc.file = "Original.veltopack".into();
    state.can_undo = true;
    state.can_redo = true;
    let mut studio = Studio {
        doc: Some(Box::new(doc.clone())),
        state,
        ..Default::default()
    };
    studio.collection.set_package(json!({
        "path":doc.file,"managed":true,"dirty":true,
        "draft":{"workspace":"shared","can_save":true}
    }));
    (studio, doc)
}

fn shortcut(studio: &mut Studio, doc: &Document, keys: &[Key], shift: bool) -> Option<Value> {
    let modifiers = Modifiers {
        shift,
        ..Modifiers::CTRL
    };
    let mut events = vec![Event::ModifiersChanged(modifiers)];
    for &key in keys {
        for pressed in [true, false] {
            events.push(Event::Key {
                key,
                physical_key: Some(key),
                pressed,
                repeat: false,
                modifiers,
            });
        }
    }
    let mut request = None;
    let mut output = Context::default().run_ui(
        RawInput {
            events,
            focused: true,
            ..Default::default()
        },
        |ui| {
            studio.views.clear();
            if let Some(action) = studio.shortcut(ui.ctx(), doc, Panel::Piano, "detached:piano") {
                request = studio.execute(action, doc, ui.ctx());
            }
        },
    );
    output.textures_delta.clear();
    request
}

#[test]
fn save_actions_preserve_chords_legacy_copy_bindings_and_empty_settings() {
    let (mut studio, doc) = fixture();
    let save = json!({"op":"save_package","revision":doc.revision});
    assert_eq!(
        shortcut(&mut studio, &doc, &[Key::S], false),
        Some(save.clone())
    );
    assert!(studio.file_action.is_none());
    assert_eq!(studio.extensions.hints.action(Action::Save), "ctrl+s");
    assert_eq!(shortcut(&mut studio, &doc, &[Key::S], true), None);
    assert_eq!(studio.file_action, Some(Action::Collect));
    assert!(studio.collection.output == Output::SaveAs);
    studio.file_action = None;
    let custom = json!({"keys":[
        {"id":"velto.copy","key":"ctrl+shift+s","command":"velto.copy","when":"windowFocus"},
        {"id":"mine","key":"ctrl+k ctrl+s","command":"velto.save","when":"pianoRollFocus"}
    ]});
    for settings in [custom, json!({"keys":[]})] {
        let desktop = Desktop::load(settings).unwrap();
        studio.desktop = Desktop::load(json!(desktop)).unwrap();
        assert_eq!(studio.desktop.keys, desktop.keys);
        assert_eq!(shortcut(&mut studio, &doc, &[Key::S], false), None);
        assert!(studio.extensions.hints.action(Action::SaveAs).is_empty());
        if desktop.keys.is_empty() {
            assert_eq!(shortcut(&mut studio, &doc, &[Key::S], true), None);
            assert!(studio.file_action.is_none());
            assert!(studio.extensions.hints.action(Action::Save).is_empty());
            assert!(studio.extensions.hints.action(Action::Copy).is_empty());
        } else {
            assert_eq!(
                studio.extensions.hints.action(Action::Save),
                "ctrl+k ctrl+s"
            );
            assert_eq!(studio.extensions.hints.action(Action::Copy), "ctrl+shift+s");
            assert_eq!(
                shortcut(&mut studio, &doc, &[Key::K, Key::S], false),
                Some(save.clone())
            );
            assert_eq!(shortcut(&mut studio, &doc, &[Key::S], true), None);
            assert!(studio.collection.output == Output::Copy);
            studio.file_action = None;
        }
    }
}

#[test]
fn save_actions_file_menu_shows_the_rebound_chord_and_saves_in_one_click() {
    use egui::{PointerButton, Pos2, Rect, Shape, vec2};
    let (mut studio, doc) = fixture();
    let ctx = Context::default();
    ctx.global_style_mut(|style| style.animation_time = 0.);
    studio.desktop = Desktop::load(json!({"keys":[
        {"id":"mine","key":"ctrl+k ctrl+j","command":"velto.save","when":"windowFocus"}
    ]}))
    .unwrap();
    let mut request = None;
    let mut frame = |events| {
        let mut out = ctx.run_ui(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1200., 840.))),
                focused: true,
                events,
                ..Default::default()
            },
            |ui| {
                studio.views.clear();
                assert!(
                    studio
                        .shortcut(ui.ctx(), &doc, Panel::Arrangement, "main")
                        .is_none()
                );
                ui.horizontal(|ui| {
                    if let Some(a) = studio.main_menus(ui, &doc, studio.desktop.theme.base) {
                        assert_eq!(a, Action::Save);
                        assert!(request.is_none());
                        request = studio.execute(a, &doc, ui.ctx());
                    }
                });
            },
        );
        out.textures_delta.clear();
        out.shapes
            .into_iter()
            .filter_map(|shape| match shape.shape {
                Shape::Text(t) => Some((
                    t.galley.text().to_owned(),
                    t.pos + t.galley.rect.center().to_vec2(),
                )),
                _ => None,
            })
            .collect::<std::collections::HashMap<_, _>>()
    };
    let pointer = |pos, pressed| {
        vec![
            Event::PointerMoved(pos),
            Event::PointerButton {
                pos,
                pressed,
                button: PointerButton::Primary,
                modifiers: Modifiers::NONE,
            },
        ]
    };
    frame(vec![]);
    let file = frame(vec![])["File"];
    frame(pointer(file, true));
    frame(pointer(file, false));
    frame(vec![]);
    frame(vec![]);
    let labels = frame(vec![]);
    for action in [
        Action::Save,
        Action::SaveAs,
        Action::Copy,
        Action::SaveTemplate,
    ] {
        assert!(labels.contains_key(action.name()));
        assert_ne!(tr(true, action.name()), action.name());
    }
    assert!(!labels.contains_key(Action::PersistProjectId.name()));
    assert!(labels.contains_key("ctrl+k ctrl+j"));
    assert!(!labels.contains_key("ctrl+s") && !labels.contains_key("ctrl+shift+s"));
    let save = labels["Save"];
    frame(pointer(save, true));
    frame(pointer(save, false));
    assert_eq!(
        request,
        Some(json!({"op":"save_package","revision":doc.revision}))
    );
    assert!(studio.file_action.is_none());
}

#[test]
fn save_actions_guard_drafts_and_permissions_and_wait_for_dirty_sync() {
    let (mut studio, doc) = fixture();
    let ctx = Context::default();
    let original = studio.collection.package.clone();
    studio.draft.dirty = true;
    for action in [Action::Save, Action::SaveAs, Action::Copy] {
        assert_eq!(studio.execute(action, &doc, &ctx), None);
        assert!(studio.error && studio.draft.dirty && studio.file_action.is_none());
        assert!(studio.notice.contains("source draft"));
    }
    studio.draft.dirty = false;
    for denied in [json!(false), Value::Null] {
        studio.collection.package["draft"]["can_save"] = denied;
        assert_eq!(shortcut(&mut studio, &doc, &[Key::S], false), None);
        assert!(studio.error && studio.notice.contains("permission"));
        assert!(studio.file_action.is_none());
    }
    // An isolated workspace can still request a separate package. The engine
    // checks file permissions independently from publication to the original.
    assert!(studio.execute(Action::Copy, &doc, &ctx).is_none());
    assert_eq!(studio.file_action.take(), Some(Action::Collect));
    studio.collection.set_package(original.clone());
    for success in [false, true] {
        let command = studio.execute(Action::Save, &doc, &ctx).unwrap();
        studio.collection.sent(&command);
        assert!(studio.execute(Action::Save, &doc, &ctx).is_none());
        let reply = if success {
            json!({"ok":true,"result":{"saved":true,"path":doc.file,"revision":doc.revision}})
        } else {
            json!({"ok":false,"error":"Conflict"})
        };
        studio.collection_reply("save_package", &reply);
        assert_eq!(
            studio.collection_notice("save_package", &reply).is_some(),
            success
        );
        assert_eq!(studio.collection.package, original);
        assert!(studio.state.can_undo && studio.state.can_redo);
        assert!(!studio.collection.pending && studio.file_action.is_none());
    }
    let mut synced = original;
    synced["dirty"] = json!(false);
    studio.collection.set_package(synced);
    assert_eq!(studio.collection.package["dirty"], false);
    // The first Save must also work on an otherwise clean project without a persisted ID.
    assert!(!doc.project.as_ref().unwrap().id_persisted);
    assert_eq!(
        studio.execute(Action::Save, &doc, &ctx).unwrap()["op"],
        "save_package"
    );
}

fn submitted(output: Output) -> (Studio, Value) {
    let (mut studio, doc) = fixture();
    studio.begin_collection(&doc, output);
    studio.file_path = "Next".into();
    let path = if cfg!(windows) {
        r"C:\Tour\Next.veltopack"
    } else {
        "/Tour/Next.veltopack"
    };
    let mut result = json!({"revision":doc.revision,"path":"Next.veltopack","project":path,
        "preview_id":"reviewed","media_mode":"copy","created":false,"files":[],"media_bytes":0});
    for confirmed in [false, true] {
        let cmd = studio
            .collection
            .request(doc.revision, &studio.file_path)
            .unwrap();
        assert_eq!(cmd.get("preview_id").is_some(), confirmed);
        studio.collection.staged = Some(cmd.clone());
        studio.collection.sent(&cmd);
        if !confirmed {
            assert_eq!(
                studio.finish_collection("pack_project", &json!({"ok":true,"result":result})),
                None
            );
        }
    }
    result["created"] = json!(true);
    result["project_id"] = json!("independent");
    (studio, json!({"ok":true,"result":result}))
}

#[test]
fn save_as_hands_off_the_confirmed_package_once_and_copy_never_switches() {
    for output in [Output::SaveAs, Output::Copy] {
        let (mut studio, reply) = submitted(output);
        let package = studio.collection.package.clone();
        let project = reply["result"]["project"].as_str().unwrap();
        let expected = (output == Output::SaveAs).then_some((project, "independent"));
        assert_eq!(studio.finish_collection("pack_project", &reply), expected);
        assert_eq!(studio.finish_collection("pack_project", &reply), None);
        assert!(!studio.collection.pending && studio.file_action.is_none());
        assert_eq!(studio.collection.package, package);
        assert!(studio.state.can_undo && studio.state.can_redo);
    }
}

#[test]
fn save_as_rejects_changed_sources_destinations_tokens_and_unrelated_replies() {
    for (field, value) in [
        ("created", json!(false)),
        ("path", json!("Other.veltopack")),
        ("project", json!("Other.veltopack")),
        ("project_id", json!("example")),
        ("project_id", Value::Null),
        ("revision", json!(7)),
        ("preview_id", json!("other")),
        ("media_mode", json!("symlink")),
    ] {
        let (mut studio, mut reply) = submitted(Output::SaveAs);
        reply["result"][field] = value;
        assert_eq!(
            studio.finish_collection("pack_project", &reply),
            None,
            "{field}"
        );
    }
    for case in [
        "closed", "draft", "changed", "access", "failed", "palette", "offline",
    ] {
        let (mut studio, mut reply) = submitted(Output::SaveAs);
        match case {
            "closed" => studio.file_action = None,
            "draft" => studio.draft.dirty = true,
            "changed" => studio.doc.as_mut().unwrap().project.as_mut().unwrap().id = "other".into(),
            "access" => studio.collection.preview.as_mut().unwrap()["package_access"] = json!([]),
            "failed" => reply["ok"] = json!(false),
            "palette" => studio.collection.sent.push_front(None),
            "offline" => studio.collection.disconnect(),
            _ => unreachable!(),
        }
        assert_eq!(
            studio.finish_collection("pack_project", &reply),
            None,
            "{case}"
        );
        if case == "palette" {
            assert!(studio.collection.pending);
            assert!(studio.finish_collection("pack_project", &reply).is_some());
        } else if !matches!(case, "failed" | "offline") {
            assert!(
                studio
                    .collection_notice("pack_project", &reply)
                    .unwrap()
                    .contains("not opened")
            );
        }
        assert!(studio.state.can_undo && studio.state.can_redo);
    }
}
