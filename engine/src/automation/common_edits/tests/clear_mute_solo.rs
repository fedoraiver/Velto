use super::*;

const ID: &str = "velto.clear_mute_solo";

fn mix(extra_tracks: usize) -> (tempfile::TempDir, Session) {
    let mut source = String::from(
        "velto 1\ntitle \"Mix\"\ntempo 120\nmeter 4/4\nbars 2\n\
         track keys \"Keys\"\n  output bus\n  clip A 1:1 motif\nend\n\
         track pad \"Pad\"\n  mute\ttrue// M\n  solo true // S\n  send room pre bus -9\nend\n",
    );
    for i in 0..extra_tracks {
        source.push_str(&format!("track t{i} \"Layer\"\n  mute true\nend\n"));
    }
    source.push_str(
        "track bus \"Bus\"\n  gain -4\n  solo true\nend\n\
         pattern motif 1\n  note 1:1 62 0.5 90 id first\nend\nfinish",
    );
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("mix.velto");
    std::fs::write(&path, source.replace('\n', "\r\n")).unwrap();
    let session = Session::open(path, dir.path().join("settings.json"));
    assert!(session.doc.error.is_none(), "{:?}", session.doc.error);
    (dir, session)
}

#[test]
fn clears_the_full_track_limit_and_bus_with_one_undo_and_no_empty_step() {
    let (_dir, mut s) = mix(1021);
    let original = s.doc.source.clone();
    let rev = s.doc.revision;
    let request = json!({"op":"execute_action","id":ID,"origin":"cli","revision":rev,
        "selection":{"track":"keys","clip":"A"}});
    let result = run(&mut s, request.clone()).unwrap();
    assert_eq!(result["count"], 1023);
    assert_eq!(result["changed"], true);
    assert_eq!(s.doc.revision, rev + 1);
    assert_eq!(s.doc.source, original.replace("true", "false"));
    assert!(
        s.project()
            .unwrap()
            .tracks
            .iter()
            .all(|t| !t.mute && !t.solo)
    );
    assert_eq!(s.state.track.as_deref(), Some("keys"));
    assert_eq!(s.state.clip.as_deref(), Some("A"));
    assert_eq!(s.undo.len(), 1);
    assert_eq!(s.undo[0].name, Action::ClearMuteSolo.name());
    assert_eq!(run(&mut s, request).unwrap_err().0, "conflict");

    let noop = run(
        &mut s,
        json!({"op":"execute_action","origin":"mcp","id":ID}),
    )
    .unwrap();
    assert_eq!(noop["changed"], false);
    assert_eq!(noop["count"], 0);
    assert!(noop.get("change_id").is_none());
    assert_eq!(s.doc.revision, rev + 1);
    assert_eq!(s.undo.len(), 1);
    run(&mut s, json!({"op":"undo","revision":rev+1})).unwrap();
    assert_eq!(s.doc.source, original);
    assert!(s.undo.is_empty());
    assert_eq!(s.redo.len(), 1);
}

#[test]
fn discovers_the_action_and_rejects_arguments_stale_views_and_disk_conflicts() {
    let (_dir, mut s) = mix(0);
    let info = s.automation.describe(ID, true).unwrap();
    assert_eq!(info["name"], Action::ClearMuteSolo.name());
    assert_eq!(info["when"], "hasProject");
    assert_eq!(info["undo"], "single");
    assert!(
        s.automation
            .mcp_tools()
            .as_array()
            .unwrap()
            .iter()
            .any(|tool| { tool["name"] == ID && tool["inputSchema"] == info["inputSchema"] })
    );
    let rev = s.doc.revision;
    let original = s.doc.source.clone();
    let request = json!({"op":"execute_action","origin":"gui","id":ID,"revision":rev});
    let mut bad = request.clone();
    bad["arguments"] = json!({"track":"keys"});
    assert_eq!(run(&mut s, bad).unwrap_err().0, "invalid");
    let mut stale = request.clone();
    stale["ui"] = json!({"window":"main","revision":rev-1});
    assert_eq!(run(&mut s, stale).unwrap_err().0, "conflict");
    s.doc.error = Some("Invalid external edit".into());
    assert_eq!(run(&mut s, request.clone()).unwrap_err().0, "invalid");
    s.doc.error = None;
    let external = original.replace("gain -4", "gain -6");
    std::fs::write(&s.path, &external).unwrap();
    assert_eq!(run(&mut s, request).unwrap_err().0, "conflict");
    assert_eq!(std::fs::read_to_string(&s.path).unwrap(), external);
    assert_eq!(s.doc.source, original);
    assert_eq!(s.doc.revision, rev);
    assert!(s.undo.is_empty());
}

#[test]
fn scripts_require_each_grant_and_preview_the_same_global_edits_without_targets() {
    let (_dir, mut s) = mix(0);
    let rev = s.doc.revision;
    let grants = ["actions.invoke", "project.read", "project.write"];
    let mut invoke = |permissions: &[&str], revision: u64, preview: bool| {
        let info = json!({"id":"user.clear","kind":"script","permissions":permissions});
        let mut task = Task {
            targets: None,
            worker: None,
            armed_connection: None,
            catalog: 1,
            stop_epoch: 0,
            cause: s.automation.action_cause("cli", &info).unwrap(),
            status: json!({"base_revision":revision,"preview":preview}),
            trigger: Trigger {
                window: None,
                sample: None,
            },
            info,
        };
        let mut reply = json!({"edits":[],"actions":[{"id":ID,"arguments":{}}]});
        s.complete(&mut task, &mut reply).map(|()| task.status)
    };
    for omitted in 0..grants.len() {
        let mut reduced = grants.to_vec();
        reduced.remove(omitted);
        assert_eq!(invoke(&reduced, rev, false).unwrap_err().0, "denied");
    }
    assert_eq!(invoke(&grants, rev - 1, false).unwrap_err().0, "conflict");
    assert_eq!(
        invoke(&grants, rev, true).unwrap()["edits"],
        json!([
            {"op":"set_track","track":"pad","mute":false,"solo":false},
            {"op":"set_track","track":"bus","mute":false,"solo":false}
        ])
    );
    invoke(&grants, rev, false).unwrap();
    invoke(&grants, rev + 1, false).unwrap();
    assert_eq!(s.doc.revision, rev + 1);
    assert_eq!(s.undo.len(), 1);
    assert!(
        s.project()
            .unwrap()
            .tracks
            .iter()
            .all(|t| !t.mute && !t.solo)
    );
}

#[test]
fn consecutive_clears_preserve_order_and_unknown_tracks_abort_the_whole_batch() {
    let (_dir, mut s) = mix(0);
    let rev = s.doc.revision;
    let original = s.doc.source.clone();
    let clear = |track: &str| json!({"op":"set_track","track":track,"mute":false,"solo":false});
    let mut edits = vec![
        clear("pad"),
        clear("pad"),
        json!({"op":"set_track","track":"pad","mute":false,"solo":false,"pan":0.25}),
        json!({"op":"set_track","track":"pad","solo":true}),
        clear("bus"),
    ];
    let preview = s.transaction(rev, edits.clone(), true).unwrap();
    let tracks = &preview["project"]["tracks"];
    assert_eq!(preview["count"], edits.len());
    assert_eq!(tracks[1]["pan"], 0.25);
    assert_eq!(tracks[1]["solo"], true);
    assert_eq!(tracks[2]["solo"], false);
    edits.push(clear("unknown"));
    assert_eq!(s.transaction(rev, edits, false).unwrap_err().0, "invalid");
    assert_eq!(s.doc.revision, rev);
    assert_eq!(std::fs::read_to_string(&s.path).unwrap(), original);
    assert!(s.undo.is_empty());
}
