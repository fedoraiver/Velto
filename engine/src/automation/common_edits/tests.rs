use super::*;

mod clear_mute_solo;
mod note_clipboard;

fn project() -> (tempfile::TempDir, Session) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("edit.velto");
    // The first quarter beat intersects one note on each selected track.
    let source = r#"velto 1
title "Selection scope"
tempo 120
meter 4/4
bars 2
track keys "Keys"
  clip Ripple 1:1 motif
end
track pad "Pad"
  clip Mist 1:1 motif
end
track other "Other"
  clip Spare 1:1 motif
end
pattern motif 1
  note 1:1 62 0.5 90 id first
  note 1:2 65 0.5 80 id later
end
finish"#;
    std::fs::write(&path, source).unwrap();
    let session = Session::open(path, dir.path().join("settings.json"));
    (dir, session)
}

fn run(s: &mut Session, request: Value) -> Outcome<Value> {
    s.execute(serde_json::from_value(request).unwrap())
}

#[test]
fn discover_all_actions_and_address_only_current_desktop_views() {
    let (_dir, mut s) = project();
    let catalog = run(&mut s, json!({"op":"describe"})).unwrap();
    for &action in WORKSPACE_ACTIONS.iter().chain(SELECTION_EDITS) {
        let info = s.automation.describe(action.id(), true).unwrap();
        assert_eq!(info["name"], action.name());
        assert!(
            catalog["extensions"]
                .as_array()
                .unwrap()
                .iter()
                .any(|a| a["name"] == action.id())
        );
        assert!(registry::check_args(&info["inputSchema"], &json!({"key":"j"})).is_err());
    }
    let rev = s.doc.revision;
    let request =
        json!({"op":"execute_action","id":"velto.toggle_mixer","window":"detached:piano"});
    assert_eq!(run(&mut s, request.clone()).unwrap_err().0, "unavailable");
    for (revision, text, allowed) in [
        (rev - 1, false, false),
        (rev, true, false),
        (rev, false, true),
    ] {
        s.automation
            .sync(
                json!({"window":"detached:piano","panel":"piano","revision":revision,
            "textInputFocus":text,"windowFocus":true}),
                None,
                None,
                rev,
                None,
            )
            .unwrap();
        let result = run(&mut s, request.clone());
        assert_eq!(result.is_ok(), allowed);
        if let Ok(event) = result {
            assert_eq!(event["window"], "detached:piano");
            assert_eq!(event["id"], Action::ToggleMixer.id());
        }
    }
    assert_eq!(s.doc.revision, rev);
}

#[test]
fn wrapper_binding_preview_keeps_valid_instance_targets() {
    let (_dir, mut s) = project();
    let id = Action::WrapperParameters.id();
    let preset = json!({"schema":1,"id":"wrapper","name":"Wrapper","version":1,
    "keys":[{"id":"keys","key":"ctrl+k ctrl+j","command":id,"when":"hasProject","args":{"instance":"fx"}}],
    "mouse":[
        {"id":"slot","key":"left","command":id,"when":"mouseTarget == plugin_device","args":{"instance":"fx"}},
        {"id":"private","key":"right","command":id,"args":{"hwnd":1}}
    ]});
    let preview = run(
        &mut s,
        json!({"op":"get_keymaps","preset":preset,"command":id}),
    )
    .unwrap();
    assert_eq!(preview["unavailable"], json!([]));
    assert_eq!(preview["mouse_unavailable"], json!(["private"]));
    assert_eq!(
        preview["preview"]["keys"][0]["args"],
        json!({"instance":"fx"})
    );
}

#[test]
fn wrapper_actions_check_script_grants_and_reject_private_arguments() {
    let (_dir, mut s) = project();
    let rev = s.doc.revision;
    let view =
        json!({"window":"main","windowFocus":true,"panel":"mixer","track":"keys","revision":rev});
    s.automation.sync(view, None, None, rev, None).unwrap();
    let permissions = ["actions.invoke", "ui.write", "windows.control"];
    for action in WORKSPACE_ACTIONS.iter().filter(|a| a.is_wrapper()) {
        let info = s.automation.describe(action.id(), true).unwrap();
        assert_eq!(info["permissions"], json!(permissions));
        assert_eq!(info["undo"], "session");
        let request = |args: Value| {
            json!({"op":"execute_action","origin":"mcp",
            "id":action.id(),"arguments":args,"window":"main","revision":rev})
        };
        for args in [
            json!({"instance":""}),
            json!({"instance":"fx","generation":7}),
            json!({"hwnd":12}),
            json!({"command":"open"}),
        ] {
            assert_eq!(run(&mut s, request(args)).unwrap_err().0, "invalid");
        }
        let args = json!({"instance":"fx"});
        assert_eq!(
            run(&mut s, request(args.clone())).unwrap_err().0,
            "unavailable"
        );
        for omitted in 0..=permissions.len() {
            let mut grants = permissions.to_vec();
            if omitted < grants.len() {
                grants.remove(omitted);
            }
            let info = json!({"id":"user.wrapper","kind":"script","permissions":grants});
            let mut task = Task {
                targets: None,
                worker: None,
                armed_connection: None,
                catalog: 1,
                stop_epoch: 0,
                cause: s.automation.action_cause("cli", &info).unwrap(),
                status: json!({"base_revision":rev}),
                trigger: Trigger {
                    window: Some("main".into()),
                    sample: None,
                },
                info,
            };
            let mut reply = json!({"edits":[],"actions":[{"id":action.id(),"arguments":args}]});
            let error = s.complete(&mut task, &mut reply).unwrap_err();
            assert_eq!(
                error.0,
                if omitted < permissions.len() {
                    "denied"
                } else {
                    "unavailable"
                }
            );
        }
    }
    assert_eq!(s.doc.revision, rev);
    assert!(s.undo.is_empty());
}

#[test]
fn desktop_selection_follows_the_editor_unless_a_caller_supplies_targets() {
    let (_dir, s) = project();
    let p = s.project().unwrap();
    let clip = &p.tracks[0].clips[0];
    let mut view = json!({"revision":s.doc.revision,"panel":"piano",
        "track":"keys","clip":"Ripple","note_ids":[clip.notes[0].id],
        "range":{"start":0,"end":0.25}});
    let edits = |view: &Value, selection: Option<Value>| {
        s.edit_targets(None, Some(view.clone()), selection, Some(s.doc.revision))
            .unwrap()
            .edits(p, Action::OctaveUp)
    };
    assert_eq!(edits(&view, None).unwrap()[0]["op"], "edit_note");
    view["panel"] = json!("arrangement");
    assert_eq!(edits(&view, None).unwrap()[0]["op"], "edit_clip");
    view["tracks"] = json!(["keys"]);
    view["clip_uids"] = json!([clip.uid]);
    assert_eq!(edits(&view, None).unwrap()[0]["op"], "edit_note");
    view["panel"] = json!("piano");
    assert!(edits(&view, None).is_err());
    let explicit = json!({"track":"pad","clip":"Mist"});
    assert_eq!(edits(&view, Some(explicit)).unwrap()[0]["track"], "pad");
}

#[test]
fn multi_track_mix_and_octave_edits_are_single_revision_checked_transactions() {
    let (_dir, mut s) = project();
    let original = s.doc.source.clone();
    for id in [
        "velto.toggle_mute",
        "velto.toggle_solo",
        "velto.octave_up",
        "velto.octave_down",
    ] {
        let rev = s.doc.revision;
        let mut selection = json!({"tracks":["keys","pad"]});
        let notes = id.contains("octave");
        if notes {
            selection["range"] = json!({"start":0,"end":0.25});
        }
        let before = s.project().unwrap().tracks[0].clips[0].notes[0].midi;
        let request = json!({"op":"execute_action","id":id,"revision":rev,"selection":selection});
        run(&mut s, request.clone()).unwrap();
        let tracks = &s.project().unwrap().tracks;
        match id {
            "velto.toggle_mute" => assert!(tracks[0].mute && tracks[1].mute && !tracks[2].mute),
            "velto.toggle_solo" => assert!(tracks[0].solo && tracks[1].solo && !tracks[2].solo),
            _ => {
                let shifted = if id.ends_with("_up") {
                    before + 12
                } else {
                    before - 12
                };
                for track in &tracks[..2] {
                    let notes = &track.clips[0].notes;
                    assert_eq!(notes[0].midi, shifted);
                    assert_eq!(notes[1].midi, 65);
                }
                assert_eq!(tracks[2].clips[0].notes[0].midi, before);
            }
        }
        assert_eq!(run(&mut s, request).unwrap_err().0, "conflict");
        let revision = s.doc.revision;
        run(&mut s, json!({"op":"undo","revision":revision})).unwrap();
        assert_eq!(s.doc.source, original);
    }
}

#[test]
fn empty_note_selection_and_out_of_range_pitches_never_modify_a_clip() {
    let (_dir, mut s) = project();
    let request = |revision| {
        json!({"op":"execute_action","id":"velto.octave_up",
        "revision":revision,"selection":{"track":"keys","clip":"Ripple"}})
    };
    let rev = s.doc.revision;
    let mut empty = request(rev);
    empty["selection"]["note_ids"] = json!([]);
    assert!(run(&mut s, empty).is_err());
    assert_eq!(s.doc.revision, rev);
    let mut failed = false;
    for _ in 0..11 {
        let before = s.doc.source.clone();
        let revision = s.doc.revision;
        if run(&mut s, request(revision)).is_err() {
            assert_eq!(s.doc.source, before);
            assert_eq!(s.doc.revision, revision);
            failed = true;
            break;
        }
    }
    assert!(failed && s.doc.revision > rev);
}

#[test]
fn script_invocations_keep_the_original_targets_and_check_every_grant() {
    let (_dir, mut s) = project();
    let rev = s.doc.revision;
    let original = json!({"track":"pad"});
    let mut invoke =
        |grants: &[&str]| {
            let info = json!({"id":"user.switch","kind":"script","permissions":grants});
            let targets = s
                .edit_targets(None, None, Some(original.clone()), Some(rev))
                .unwrap();
            let mut task = Task {
                targets: Some(targets),
                worker: None,
                armed_connection: None,
                catalog: 1,
                stop_epoch: 0,
                cause: s.automation.action_cause("cli", &info).unwrap(),
                status: json!({"base_revision":rev,"preview":true}),
                trigger: Trigger {
                    window: None,
                    sample: None,
                },
                info,
            };
            s.complete(&mut task,&mut json!({"edits":[],"actions":[
            {"id":"velto.toggle_mute","arguments":{}},{"id":"velto.toggle_solo","arguments":{}}
        ]})).map(|_|task.status["edits"].clone())
        };
    for i in 0..EDIT_GRANTS.len() {
        let mut grants = EDIT_GRANTS.to_vec();
        grants.remove(i);
        assert_eq!(invoke(&grants).unwrap_err().0, "denied");
    }
    let edits = invoke(EDIT_GRANTS).unwrap();
    assert_eq!(edits[0]["track"], "pad");
    assert_eq!(edits[1]["solo"], true);
    assert_eq!(s.doc.revision, rev);
}
