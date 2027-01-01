use super::*;

#[test]
fn collect_project_requires_every_grant_and_a_separate_confirmed_call() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("project.velto");
    std::fs::write(&path, "velto 1\ntitle \"Project\"\ntempo 120\nmeter 4/4\nbars 4\ntrack t \"Track\"\nend\nfinish\n").unwrap();
    let mut s = Session::open(path, dir.path().join("settings.json"));
    let all = [
        "files.write",
        "project.read",
        "media.read",
        "plugins.read",
        "files.read",
        "actions.invoke",
    ];
    assert_eq!(
        s.automation
            .describe("velto.collect_project", true)
            .unwrap()["permissions"],
        json!(all)
    );
    let mut run = |permissions: &[&str], preview: bool, calls: Value| {
        let info = json!({"id":"user.copy","kind":"script","permissions":permissions,"expose_to_mcp":false});
        let mut task = Task {
            targets: None,
            armed_connection: None,
            worker: None,
            status: json!({"base_revision":s.doc.revision,"preview":preview}),
            cause: s.automation.action_cause("cli", &info).unwrap(),
            info,
            trigger: Trigger {
                window: None,
                sample: None,
            },
            catalog: 1,
            stop_epoch: 0,
        };
        s.complete(&mut task, &mut json!({"edits":[],"actions":calls}))
            .map(|_| task.status)
    };
    let mut action = json!([{"id":"velto.collect_project","arguments":{"path":"Copy"}}]);
    for i in 0..all.len() {
        let mut missing = all.to_vec();
        missing.remove(i);
        assert_eq!(
            run(&missing, false, action.clone()).unwrap_err().0,
            "denied"
        );
    }
    assert_eq!(run(&all, true, action.clone()).unwrap_err().0, "invalid");
    assert_eq!(
        run(&all, false, json!([action[0], action[0]]))
            .unwrap_err()
            .0,
        "invalid"
    );
    let mut stale = action.clone();
    stale[0]["arguments"]["revision"] = json!(0);
    assert_eq!(run(&all, false, stale).unwrap_err().0, "conflict");
    let plan = run(&all, false, action.clone()).unwrap();
    assert_eq!(plan["collection"]["created"], false);
    assert!(!dir.path().join("Copy").exists());
    action[0]["arguments"]["preview_id"] = plan["collection"]["preview_id"].clone();
    assert_eq!(
        run(&all, false, action).unwrap()["collection"]["created"],
        true
    );
    assert!(dir.path().join("Copy/project.velto").is_file());
    assert!(s.undo.is_empty());
}

#[test]
fn media_page_metadata_requires_all_read_grants_before_lookup() {
    use scripts::events::{ReadQuery, Request};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("permissions.velto");
    std::fs::write(&path, crate::package::sketch_source()).unwrap();
    let mut session = Session::open(path, dir.path().join("settings.json"));
    let revision = session.doc.revision;
    let args = json!({"revision":revision,"clip_uid":"unknown","start":0,"end":1,"columns":32});
    let mut read = |permissions: &[&str]| {
        let (reply, rx) = std::sync::mpsc::sync_channel(1);
        events::serve(
            &mut session,
            &json!({"permissions":permissions}),
            &json!(revision),
            Request {
                query: ReadQuery::MediaPeaks(serde_json::from_value(args.clone()).unwrap()),
                reply,
            },
        );
        rx.try_recv().unwrap()["error"]["message"].clone()
    };
    let direct = ["project.read", "files.read", "media.read"];
    for i in 0..direct.len() {
        let mut grants = direct.to_vec();
        grants.remove(i);
        assert_eq!(read(&grants), denied().1);
    }
    assert_eq!(read(&direct), "Unknown clip UID.");
    let action = session
        .automation
        .describe("velto.read_media_peaks", true)
        .unwrap();
    let all = ["media.read", "project.read", "files.read", "actions.invoke"];
    assert_eq!(action["permissions"], json!(all));
    assert_eq!(action["undo"], "none");
    let mut invoke = |permissions: &[&str], preview: bool| {
        let info = json!({"id":"user.read","kind":"script","permissions":permissions});
        let mut task = Task {
            targets: None,
            worker: None,
            armed_connection: None,
            status: json!({"base_revision":revision,"preview":preview}),
            cause: session.automation.action_cause("cli", &info).unwrap(),
            info,
            trigger: Trigger {
                window: None,
                sample: None,
            },
            catalog: 1,
            stop_epoch: 0,
        };
        session
            .complete(
                &mut task,
                &mut json!({"edits":[], "actions":[
                    {"id":"velto.read_media_peaks","arguments":args}
                ]}),
            )
            .unwrap_err()
    };
    for i in 0..all.len() {
        let mut grants = all.to_vec();
        grants.remove(i);
        assert_eq!(invoke(&grants, false).0, "denied");
    }
    assert_eq!(invoke(&all, true).0, "invalid");
    assert_eq!(invoke(&all, false).1, "Unknown clip UID.");
}

#[test]
fn verified_desktop_input_cannot_pass_private_recording_authority_to_a_script_task() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("test.velto");
    std::fs::write(
        &path,
        "velto 1\ntitle \"Test\"\ntempo 120\nmeter 4/4\nbars 1\nfinish\n",
    )
    .unwrap();
    let mut s = Session::open(path, dir.path().join("settings.json"));
    s.input_owner = Some(7);
    s.connection = Some(7);
    s.trusted_device_request = true;
    assert!(s.recording_allowed());
    assert_eq!(s.script_input_owner(), None);
    s.trusted_device_request = false;
    assert_eq!(s.script_input_owner(), None);
    s.allow_audio_input(true);
    assert_eq!(s.script_input_owner(), Some(7));
    assert!(!s.recording_allowed());
    s.allow_audio_recording(true);
    assert!(s.recording_allowed());
    s.connection = Some(8);
    assert_eq!(s.script_input_owner(), None);
}

#[test]
fn take_actions_require_explicit_grants_an_armed_connection_and_no_preview() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("project.velto");
    std::fs::write(&path, "velto 1\ntitle \"Project\"\ntempo 120\nmeter 4/4\nbars 4\ntrack t \"Track\"\nend\nfinish\n").unwrap();
    let mut s = Session::open(path, dir.path().join("settings.json"));
    s.input_owner = Some(7);
    let all = [
        "audio.record",
        "audio.input",
        "devices.read",
        "project.write",
        "files.write",
        "actions.invoke",
    ];
    let descriptor = s
        .automation
        .describe("velto.audio_recording", true)
        .unwrap();
    assert_eq!(descriptor["permissions"], json!(all));
    let mut run = |permissions: &[&str], preview: bool, armed_connection| {
        let info = json!({"id":"user.take","kind":"script","permissions":permissions,"expose_to_mcp":false});
        let mut task = Task {
            targets: None,
            worker: None,
            armed_connection,
            status: json!({"base_revision":s.doc.revision,"preview":preview}),
            cause: s.automation.action_cause("cli", &info).unwrap(),
            info,
            trigger: Trigger {
                window: None,
                sample: None,
            },
            catalog: 1,
            stop_epoch: 0,
        };
        s.complete(
            &mut task,
            &mut json!({"edits":[],"actions":[
            {"id":"velto.audio_recording","arguments":{"action":"status"}}]}),
        )
        .map(|_| task.status)
    };
    for missing in all {
        let grants = all
            .into_iter()
            .filter(|g| *g != missing)
            .collect::<Vec<_>>();
        assert_eq!(run(&grants, false, Some(7)).unwrap_err().0, "denied");
    }
    assert_eq!(run(&all, true, Some(7)).unwrap_err().0, "invalid");
    assert_eq!(run(&all, false, None).unwrap_err().0, "denied");
    assert_eq!(run(&all, false, Some(8)).unwrap_err().0, "denied");
    let report = run(&all, false, Some(7)).unwrap();
    assert_eq!(report["recording"]["owns_input"], true);
    assert_eq!(report["recording"]["allowed"], false);
    assert!(s.connection.is_none());
    assert!(s.undo.is_empty());
}

#[test]
fn media_permissions_separate_project_edits_from_explicit_file_checks() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("project.velto");
    std::fs::write(&path, "velto 1\ntitle \"Project\"\ntempo 120\nmeter 4/4\nbars 4\ntrack t \"Track\"\nend\nfinish\n").unwrap();
    let mut session = Session::open(path, dir.path().join("settings.json"));
    let mut run = |permissions: &[&str], preview: bool, calls: Value| {
        let info = json!({"id":"user.media","kind":"script","permissions":permissions,"expose_to_mcp":false});
        let mut task = Task {
            targets: None,
            armed_connection: None,
            worker: None,
            status: json!({"base_revision":session.doc.revision,"preview":preview}),
            cause: session.automation.action_cause("cli", &info).unwrap(),
            info,
            trigger: Trigger {
                window: None,
                sample: None,
            },
            catalog: 1,
            stop_epoch: 0,
        };
        session
            .complete(&mut task, &mut json!({"edits":[],"actions":calls}))
            .map(|_| task.status)
    };
    let add = json!([{"id":"velto.edit_media","arguments":{"action":"add","id":"vox","path":"absent.mock"}}]);
    assert_eq!(
        run(&["project.read"], false, add.clone()).unwrap_err().0,
        "denied"
    );
    assert!(run(&["project.write"], true, add.clone()).unwrap()["edits"].is_array());
    run(&["project.write"], false, add).unwrap();
    let check = json!([{"id":"velto.check_media","arguments":{}}]);
    for permissions in [
        ["project.read", "actions.invoke"],
        ["media.read", "actions.invoke"],
        ["media.read", "project.read"],
    ] {
        assert_eq!(
            run(&permissions, false, check.clone()).unwrap_err().0,
            "denied"
        );
    }
    let all = ["media.read", "actions.invoke", "project.read"];
    assert_eq!(run(&all, true, check.clone()).unwrap_err().0, "invalid");
    let report = run(&all, false, check).unwrap();
    assert_eq!(
        report["media"]["items"],
        json!([{"id":"vox","state":"missing"}])
    );
    let load = json!([{"id":"velto.prepare_media","arguments":{"action":"load","id":"vox","path":"absent.mock"}}]);
    let grants = ["media.read", "project.read", "files.read", "actions.invoke"];
    for i in 0..grants.len() {
        let mut missing = grants.to_vec();
        missing.remove(i);
        assert_eq!(run(&missing, false, load.clone()).unwrap_err().0, "denied");
    }
    assert_eq!(run(&grants, true, load.clone()).unwrap_err().0, "invalid");
    assert!(run(&grants, false, load).is_err());
    let consolidate = json!([{"id":"velto.consolidate","arguments":{
        "clips":["t:absent"], "start":0, "end":4, "path":"joined.wav"}}]);
    let required = [
        "project.read",
        "project.write",
        "files.read",
        "files.write",
        "media.read",
        "exports.write",
        "actions.invoke",
    ];
    for i in 0..required.len() {
        let mut missing = required.to_vec();
        missing.remove(i);
        assert_eq!(
            run(&missing, false, consolidate.clone()).unwrap_err().0,
            "denied"
        );
    }
    assert_eq!(
        run(&required, true, consolidate.clone()).unwrap_err().0,
        "invalid"
    );
    let mut stale = consolidate.clone();
    stale[0]["arguments"]["revision"] = json!(0);
    assert_eq!(run(&required, false, stale).unwrap_err().0, "conflict");
    let mixed = json!([consolidate[0], consolidate[0]]);
    assert_eq!(run(&required, false, mixed).unwrap_err().0, "invalid");
    for (id, grants, args) in [
        ("velto.freeze_track", &required[..], json!({"track":"t"})),
        (
            "velto.thaw_track",
            &["actions.invoke", "project.read", "project.write"][..],
            json!({"track":"t"}),
        ),
    ] {
        let call = json!([{"id":id,"arguments":args}]);
        for i in 0..grants.len() {
            let mut missing = grants.to_vec();
            missing.remove(i);
            assert_eq!(run(&missing, false, call.clone()).unwrap_err().0, "denied");
        }
        assert_eq!(run(grants, true, call.clone()).unwrap_err().0, "invalid");
        assert_eq!(
            run(grants, false, json!([call[0], call[0]])).unwrap_err().0,
            "invalid"
        );
        let mut stale = call;
        stale[0]["arguments"]["revision"] = json!(0);
        assert_eq!(run(grants, false, stale).unwrap_err().0, "conflict");
    }
    assert!(
        run(&required, false, consolidate)
            .unwrap_err()
            .1
            .contains("Unknown media clip UID")
    );
    let unload = json!([{"id":"velto.prepare_media","arguments":{"action":"unload","id":"vox"}}]);
    assert_eq!(
        run(&grants, false, unload).unwrap()["media"]["prepared"],
        false
    );
    let reuse = json!([{"id":"velto.reuse_resource","arguments":{"id":"media:vox","track":"t"}}]);
    let permissions = ["project.read", "project.write", "actions.invoke"];
    for missing in [
        ["project.read", "actions.invoke"],
        ["project.write", "actions.invoke"],
        ["project.read", "project.write"],
    ] {
        assert_eq!(run(&missing, false, reuse.clone()).unwrap_err().0, "denied");
    }
    assert_eq!(
        run(&permissions, true, reuse.clone()).unwrap_err().0,
        "denied"
    );
    let result = run(&permissions, false, reuse).unwrap();
    assert!(result.get("media").is_none());
    assert_eq!(session.undo.len(), 2);
    assert_eq!(session.project().unwrap().tracks[0].clips.len(), 1);
}

impl Session {
    pub(in crate::session) fn simulate_media_action(
        &mut self,
        action: &str,
        arguments: Value,
    ) -> Outcome<Value> {
        let descriptor = self.automation.describe(action, true)?;
        assert_eq!(
            descriptor["undo"],
            if action == "velto.thaw_track" {
                "single"
            } else {
                "single_on_commit"
            }
        );
        let info = json!({"id":"user.join","kind":"script","permissions":descriptor["permissions"],
            "expose_to_mcp":false});
        let mut task = Task {
            targets: None,
            armed_connection: None,
            worker: None,
            status: json!({"base_revision":self.doc.revision,"preview":false}),
            cause: self.automation.action_cause("cli", &info)?,
            info,
            trigger: Trigger {
                window: None,
                sample: None,
            },
            catalog: 1,
            stop_epoch: 0,
        };
        self.complete(
            &mut task,
            &mut json!({"edits":[],"actions":[
                {"id":action,"arguments":arguments}
            ]}),
        )?;
        Ok(task.status)
    }
}

#[test]
fn transient_script_reads_and_actions_require_each_grant_before_lookup() {
    use scripts::events::{ReadQuery, Request};
    let dir = tempfile::tempdir().unwrap();
    let mut session = Session::empty(
        dir.path().join("absent.velto"),
        crate::settings::SettingsStore::passive(dir.path().join("unused.json")),
        crate::reload::Watcher::passive(),
    );
    let text = "velto 1\ntitle \"Read\"\ntempo 120\nmeter 4/4\nbars 1\ntrack t \"T\"\nend\nfinish";
    session.doc.project = Some(crate::format::parse(text).unwrap());
    session.doc.source = text.into();
    let revision = session.doc.revision;
    let args =
        json!({"revision":revision,"clip_uid":"absent","threshold_dbfs":-24,"media_generation":0});
    let id = "velto.read_media_transients";
    let action = session.automation.describe(id, true).unwrap();
    let all = ["media.read", "project.read", "files.read", "actions.invoke"];
    assert_eq!(action["permissions"], json!(all));
    assert_eq!(action["undo"], "none");
    assert_eq!(
        action["inputSchema"]["properties"]["threshold_dbfs"]["minimum"].as_f64(),
        Some(-72.)
    );
    let required = action["inputSchema"]["required"].as_array().unwrap();
    for key in ["revision", "media_generation", "clip_uid", "threshold_dbfs"] {
        assert!(required.iter().any(|field| field == key));
    }
    assert!(!required.iter().any(|field| field == "offset_frames"));
    for omitted in 0..=all.len() {
        let mut permissions = all.to_vec();
        if omitted < all.len() {
            permissions.remove(omitted);
        }
        let info = json!({"id":"user.read","kind":"script","permissions":permissions});
        let (reply, rx) = std::sync::mpsc::sync_channel(1);
        events::serve(
            &mut session,
            &info,
            &json!(revision),
            Request {
                query: ReadQuery::MediaTransients(serde_json::from_value(args.clone()).unwrap()),
                reply,
            },
        );
        let message = rx.try_recv().unwrap()["error"]["message"].clone();
        if omitted < 3 {
            assert_eq!(message, denied().1);
        } else {
            assert_eq!(message, "Unknown clip UID.");
        }
        let mut task = Task {
            targets: None,
            worker: None,
            armed_connection: None,
            status: json!({"base_revision":revision,"preview":false}),
            cause: session.automation.action_cause("cli", &info).unwrap(),
            info,
            trigger: Trigger {
                window: None,
                sample: None,
            },
            catalog: 1,
            stop_epoch: 0,
        };
        let call = json!({"id":id,"arguments":args});
        let mut reply = json!({"edits":[], "actions":[call]});
        let error = session.complete(&mut task, &mut reply.clone()).unwrap_err();
        if omitted < all.len() {
            assert_eq!(error.0, "denied");
            continue;
        }
        assert_eq!(error.1, "Unknown clip UID.");
        task.status["preview"] = json!(true);
        assert_eq!(
            session
                .complete(&mut task, &mut reply.clone())
                .unwrap_err()
                .0,
            "invalid"
        );
        task.status["preview"] = json!(false);
        reply["actions"][0]["arguments"]["revision"] = json!(revision - 1);
        assert_eq!(
            session.complete(&mut task, &mut reply).unwrap_err().0,
            "conflict"
        );
        let mut mixed = json!({"edits":[], "actions":[call,call]});
        assert_eq!(
            session.complete(&mut task, &mut mixed).unwrap_err().0,
            "invalid"
        );
    }
    assert_eq!(session.doc.revision, revision);
    assert!(session.undo.is_empty() && session.redo.is_empty());
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
}
