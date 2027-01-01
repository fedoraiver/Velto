//! Exercise the real egui controls and WebSocket worker against the isolated
//! engines created by the Python integration tests.
use super::*;
use crate::{Remote, Studio};
use std::time::{Duration, Instant};
use velto_protocol::Client;

pub(crate) fn wait_for(studio: &mut Studio, remote: &Remote, ready: impl Fn(&Studio) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(6);
    loop {
        studio.receive(&Context::default(), remote);
        if ready(studio) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "Timed out. {:?} {}",
            studio.offline,
            studio.notice
        );
        std::thread::sleep(Duration::from_millis(12));
    }
}

pub(crate) fn click(ctx: &Context, studio: &mut Studio, port: u16, label: &str) -> Option<Value> {
    let mut request = None;
    let mut frame = |events| {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1320., 840.))),
            events,
            ..Default::default()
        };
        let mut output = ctx.run_ui(input, |ui| {
            if let Some(r) = studio.draw(ui, port) {
                request = Some(r);
            }
        });
        output.textures_delta.clear();
        output
    };
    for _ in 0..5 {
        let _ = frame(vec![]);
    }
    let output = frame(vec![]);
    let pos = output
        .shapes
        .iter()
        .find_map(|s| match &s.shape {
            Shape::Text(t) if t.galley.text() == label => {
                Some(t.pos + t.galley.rect.center().to_vec2())
            }
            _ => None,
        })
        .unwrap_or_else(|| panic!("Missing UI control {label}"));
    for pressed in [true, false] {
        let _ = frame(vec![
            egui::Event::PointerMoved(pos),
            egui::Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            },
        ]);
    }
    request
}

fn press(
    ctx: &Context,
    studio: &mut Studio,
    port: u16,
    key: Key,
    modifiers: Modifiers,
) -> Option<Value> {
    let mut request = None;
    for pressed in [true, false] {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1320., 840.))),
            focused: true,
            events: vec![egui::Event::Key {
                key,
                physical_key: Some(key),
                pressed,
                repeat: false,
                modifiers,
            }],
            ..Default::default()
        };
        let mut output = ctx.run_ui(input, |ui| {
            if let Some(cmd) = studio.draw(ui, port) {
                assert!(request.replace(cmd).is_none());
            }
        });
        output.textures_delta.clear();
    }
    request
}

#[test]
fn automatic_backup_settings_submit_only_the_local_policy() {
    let mut studio = Studio {
        doc: Some(Box::new(Document {
            file: "draft.velto".into(),
            revision: 41,
            source: String::new(),
            error: Some("Invalid project".into()),
            project: None,
        })),
        ..Default::default()
    };
    let ctx = Context::default();
    studio.settings.open = true;
    assert!(click(&ctx, &mut studio, 0, "Backups and History").is_none());
    assert!(click(&ctx, &mut studio, 0, "Automatic backups").is_none());
    assert_eq!(
        click(&ctx, &mut studio, 0, "Apply backup settings"),
        Some(json!({
            "op":"set_settings","backups":{"enabled":false,"keep":10,"interval_seconds":300}
        }))
    );
}

#[test]
fn recovery_menu_uses_snapshot_ids_and_keeps_unsaved_drafts() {
    let mut studio = Studio {
        doc: Some(Box::new(Document {
            file: "broken.velto".into(),
            revision: 31,
            source: "broken".into(),
            error: Some("Invalid project".into()),
            project: None,
        })),
        ..Default::default()
    };
    studio.draft.dirty = true;
    studio.desktop.titlebar =
        serde_json::from_value(serde_json::json!({"compact_menu":false})).unwrap();
    let ctx = Context::default();
    assert!(click(&ctx, &mut studio, 0, "File").is_none());
    assert_eq!(
        click(&ctx, &mut studio, 0, "Recover backup"),
        Some(json!({"op":"list_backups"}))
    );
    studio.backups = Some(vec![velto_protocol::BackupInfo {
        file: "saved.velto".into(),
        project_id: "example".into(),
        id: "0123456789abcdef0123456789abcdef".into(),
        revision: 12,
        id_persisted: true,
        created_ms: u64::MAX,
    }]);
    assert!(click(&ctx, &mut studio, 0, "saved.velto  ·  0 min ago  ·  #12").is_none());
    studio.file_path = "fresh.veltopack".into();
    studio.file_revision = 30;
    assert!(click(&ctx, &mut studio, 0, "Save recovered copy").is_none());
    studio.file_revision = 31;
    assert_eq!(
        click(&ctx, &mut studio, 0, "Save recovered copy"),
        Some(json!({
            "op":"recover_backup","id":"0123456789abcdef0123456789abcdef",
            "path":"fresh.veltopack", "revision":31
        }))
    );
    assert!(studio.draft.dirty);
    assert_eq!(studio.doc.unwrap().file, "broken.velto");
}

#[test]
fn save_project_id_uses_the_visible_revision_and_guards_drafts() {
    let mut studio = Studio {
        doc: Some(Box::new(Document {
            file: "legacy.velto".into(),
            revision: 73,
            source: String::new(),
            error: None,
            project: Some(velto_protocol::Project {
                media: vec![],
                time_map: Default::default(),
                track_groups: Vec::new(),
                instrument_parts: Vec::new(),
                mix_snapshots: Vec::new(),
                parameter_macros: Vec::new(),
                modulation: Default::default(),
                vcas: Vec::new(),
                curves: Default::default(),
                id: "temporary".into(),
                id_persisted: false,
                title: "Legacy".into(),
                tempo: 120.,
                meter: (4, 4),
                bars: 8,
                sections: vec![],
                tracks: vec![],
            }),
        })),
        ..Default::default()
    };
    let save = |studio: &mut Studio| {
        let ctx = Context::default();
        let doc = studio.doc.clone().unwrap();
        studio.execute(crate::Action::PersistProjectId, &doc, &ctx)
    };
    studio.draft.dirty = true;
    assert!(save(&mut studio).is_none());
    studio.draft.dirty = false;
    assert_eq!(
        save(&mut studio),
        Some(json!({"op":"persist_project_id","revision":73}))
    );
    studio
        .doc
        .as_mut()
        .unwrap()
        .project
        .as_mut()
        .unwrap()
        .id_persisted = true;
    assert!(save(&mut studio).is_none());
}

#[test]
#[ignore = "python tools/template_tests.py --gui supplies a private engine"]
fn live_template_menu() {
    let port = std::env::var("VELTO_TEMPLATE_PORT")
        .unwrap()
        .parse()
        .unwrap();
    let remote = Remote::start(port);
    let mut studio = Studio::default();
    let ctx = Context::default();
    wait_for(&mut studio, &remote, |s| s.doc.is_some());
    let doc = studio.doc.as_ref().unwrap();
    let revision = doc.revision;
    let project = doc.project.as_ref().unwrap();
    let id = project.id.clone();
    let source = doc.source.clone();
    let menu = |studio: &mut Studio, item| {
        studio.desktop.titlebar =
            serde_json::from_value(serde_json::json!({"compact_menu":false})).unwrap();
        assert!(click(&ctx, studio, port, "File").is_none());
        click(&ctx, studio, port, item)
    };
    assert!(menu(&mut studio, "New project").is_none());
    assert_eq!(studio.file_action, Some(crate::Action::New));
    assert!(press(&ctx, &mut studio, port, Key::Escape, Modifiers::NONE).is_none());
    assert!(studio.file_action.is_none());
    assert!(menu(&mut studio, "Save as template").is_none());
    studio.file_id = "Menu fixture".into();
    studio.draft.dirty = true;
    assert!(click(&ctx, &mut studio, port, "Save template").is_none());
    studio.draft.dirty = false;
    let save = click(&ctx, &mut studio, port, "Save template").unwrap();
    assert_eq!(
        save,
        json!({"op":"save_template","id":"Menu fixture","revision":revision})
    );
    remote.send(save).unwrap();
    wait_for(&mut studio, &remote, |s| s.notice == "Template saved");
    for cancel in [true, false] {
        let list = menu(&mut studio, "New from template").unwrap();
        assert_eq!(list, json!({"op":"list_templates"}));
        remote.send(list).unwrap();
        wait_for(&mut studio, &remote, |s| s.template_ids.is_some());
        assert!(click(&ctx, &mut studio, port, "Menu fixture").is_none());
        assert_eq!(studio.file_id, "Menu fixture");
        studio.file_path = "menu.veltopack".into();
        if cancel {
            studio.file_revision -= 1;
            assert!(click(&ctx, &mut studio, port, "Create project").is_none());
            assert!(press(&ctx, &mut studio, port, Key::Escape, Modifiers::NONE).is_none());
            assert!(studio.file_action.is_none());
            assert_eq!(studio.doc.as_ref().unwrap().revision, revision);
        }
    }
    let create = click(&ctx, &mut studio, port, "Create project").unwrap();
    assert_eq!(
        create,
        json!({"op":"new_from_template","id":"Menu fixture","revision":revision,"path":"menu.veltopack"})
    );
    // Do not let a simulated GUI open a real Manager desktop. The response
    // and its independent session are covered by the project picker tests.
    let doc = studio.doc.as_ref().unwrap();
    assert_eq!(doc.revision, revision);
    assert_eq!(doc.project.as_ref().unwrap().id, id);
    assert_eq!(doc.source, source);
}

fn shortcut_roundtrip(studio: &mut Studio, port: u16, remote: &Remote) {
    let ctx = Context::default();
    let ctrl = Modifiers {
        ctrl: true,
        command: true,
        ..Default::default()
    };
    let hotkey = Modifiers { alt: true, ..ctrl };
    let source = studio.doc.as_ref().unwrap().source.clone();
    let revision = studio.doc.as_ref().unwrap().revision;
    let velocity = |s: &Studio| {
        s.doc.as_ref().unwrap().project.as_ref().unwrap().tracks[0].clips[0].notes[0].velocity
    };
    let before = velocity(studio);
    assert!(press(&ctx, studio, port, Key::F2, Modifiers::NONE).is_none());
    assert!(press(&ctx, studio, port, Key::A, ctrl).is_none());
    assert!(
        studio
            .canvas
            .selected_note(studio.doc.as_ref().unwrap(), &studio.state)
            .is_some()
    );
    studio.desktop.keys.push(crate::actions::Binding {
        key: "ctrl+k ctrl+s".into(),
        command: "user.humanize_notes".into(),
        when: "pianoRollFocus && notesSelected".into(),
        ..Default::default()
    });
    assert!(press(&ctx, studio, port, Key::K, ctrl).is_none());
    assert_eq!(studio.extensions.waiting(), Some("ctrl+k"));
    assert!(press(&ctx, studio, port, Key::Escape, Modifiers::NONE).is_none());
    assert!(studio.extensions.waiting().is_none());
    let save = press(&ctx, studio, port, Key::S, ctrl);
    assert!(save.is_none_or(|cmd| cmd["op"] == "save_package"));
    assert!(press(&ctx, studio, port, Key::K, ctrl).is_none());
    let chord = press(&ctx, studio, port, Key::S, ctrl).unwrap();
    assert_eq!(chord["id"], "user.humanize_notes");
    studio.desktop.keys.pop();
    let cmd = press(&ctx, studio, port, Key::H, hotkey).unwrap();
    assert_eq!(cmd["op"], "execute_action");
    assert_eq!(cmd["id"], chord["id"]);
    assert_eq!(cmd["ui"]["note_ids"].as_array().unwrap().len(), 1);
    studio.canvas.clear_note_selection();
    remote.send(cmd).unwrap();
    wait_for(studio, remote, |s| {
        s.doc.as_ref().unwrap().revision != revision
    });
    assert_ne!(velocity(studio), before);
    assert_eq!(studio.doc.as_ref().unwrap().revision, revision + 1);
    let undo = press(&ctx, studio, port, Key::Z, ctrl).unwrap();
    assert_eq!(undo["op"], "undo");
    remote.send(undo).unwrap();
    wait_for(studio, remote, |s| s.doc.as_ref().unwrap().source == source);
    assert_eq!(studio.doc.as_ref().unwrap().revision, revision + 2);
    assert_eq!(velocity(studio), before);
}
#[test]
#[ignore = "python tools/e2e.py --gui starts a private engine and supplies the port"]
fn live_gui_parity() {
    let port = std::env::var("VELTO_TEST_PORT").unwrap().parse().unwrap();
    let mut direct = Client::connect(port).unwrap();
    let remote = Remote::start(port);
    let mut studio = Studio::default();
    wait_for(&mut studio, &remote, |s| s.doc.is_some());
    let manifest = direct.request(json!({"op":"describe"})).unwrap();
    assert_eq!(
        &studio.palette.tools,
        manifest["result"]["tools"].as_array().unwrap()
    );
    assert!(!studio.settings.zh);
    let no_audio = std::env::var("VELTO_TEST_NO_AUDIO").as_deref() == Ok("1");
    for (index, tool) in studio.palette.tools.clone().iter().enumerate() {
        if no_audio
            && !matches!(
                tool["name"].as_str(),
                Some(
                    "get"
                        | "query"
                        | "edit_note"
                        | "transaction"
                        | "execute_action"
                        | "set_settings"
                )
            )
        {
            continue;
        }
        let mut args = template(tool, studio.doc.as_ref().unwrap(), &studio.state);
        args["unexpected_arg"] = json!(true);
        studio.palette.index = index;
        studio.palette.args = args.to_string();
        let cmd = studio.palette.request().unwrap();
        assert_eq!(cmd["op"], tool["name"]);
        let expected = direct.request(cmd.clone()).unwrap();
        assert_eq!(expected["code"], "bad_request");
        studio.palette.output.clear();
        remote.send(cmd).unwrap();
        wait_for(&mut studio, &remote, |s| !s.palette.output.is_empty());
        assert_eq!(
            serde_json::from_str::<Value>(&studio.palette.output).unwrap(),
            expected
        );
    }
    shortcut_roundtrip(&mut studio, port, &remote);
    let ctx = Context::default();
    crate::style(&ctx);
    assert!(click(&ctx, &mut studio, port, "Settings").is_none());
    assert!(studio.settings.open);
    let settings = click(
        &ctx,
        &mut studio,
        port,
        &crate::tr(true, "Simplified Chinese"),
    )
    .unwrap();
    assert_eq!(settings, json!({"op":"set_settings","language":"zh"}));
    remote.send(settings).unwrap();
    wait_for(&mut studio, &remote, |s| s.settings.zh);
    assert_eq!(
        json!(studio.palette.tools),
        direct.request(json!({"op":"describe"})).unwrap()["result"]["tools"]
    );
    studio.settings.open = false;
    let actions = crate::tr(true, "Actions");
    assert!(click(&ctx, &mut studio, port, &actions).is_none());
    assert!(studio.desktop.workspace.active(crate::layout::Panel::Api));
    if no_audio {
        crate::custom_panels::tests::live_panel_taps(&mut direct);
        return;
    }
    studio.palette.index = studio
        .palette
        .tools
        .iter()
        .position(|t| t["name"] == "seek")
        .unwrap();
    studio.palette.initialized = true;
    studio.palette.args = json!({"beat":1.5}).to_string();
    let request = click(&ctx, &mut studio, port, &crate::tr(true, "Run")).unwrap();
    assert_eq!(request, json!({"op":"seek","beat":1.5}));
    remote.send(request).unwrap();
    wait_for(&mut studio, &remote, |s| s.state.beat == 1.5);
}
