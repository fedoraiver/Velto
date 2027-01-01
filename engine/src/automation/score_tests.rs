//! Exercise completed worker messages without launching a worker or installing a manifest.
use super::*;

#[test]
fn score_files_are_never_script_or_transaction_leaves() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("fixture.velto");
    let source =
        "velto 1\ntitle \"Test\"\ntempo 120\nmeter 4/4\nbars 1\ntrack a \"A\"\nend\nfinish";
    std::fs::write(&path, source).unwrap();
    let mut session = Session::open(path.clone(), dir.path().join("settings.json"));
    let revision = session.doc.revision;
    for (op, args) in [
        ("preview_music_xml", json!({"path":"part.xml"})),
        (
            "import_music_xml",
            json!({"path":"part.xml","fingerprint":"a".repeat(64)}),
        ),
        ("export_music_xml", json!({"path":"copy.xml"})),
        ("export_score_print", json!({"path":"part.html"})),
    ] {
        let id = format!("velto.{op}");
        let action = session.automation.describe(&id, true).unwrap();
        assert_eq!(action["handler"], op);
        assert!(action["inputSchema"]["properties"]["revision"].is_object());
        assert_eq!(
            action["undo"],
            match op {
                "import_music_xml" => "single",
                "preview_music_xml" => "none",
                _ => "external",
            }
        );
        let edit = crate::model::command(op, args.clone()).unwrap();
        for preview in [false, true] {
            let info = json!({"id":"user.score","kind":"script","permissions":[
                "actions.invoke","project.read","project.write","files.read","files.write"
            ]});
            let mut task = Task {
                targets: None,
                worker: None,
                armed_connection: None,
                status: json!({"base_revision":revision,"preview":preview}),
                cause: session.automation.action_cause("gui", &info).unwrap(),
                info,
                trigger: Trigger {
                    window: None,
                    sample: None,
                },
                catalog: 1,
                stop_epoch: 0,
            };
            let mut reply = json!({"edits":[],"actions":[{"id":id,"arguments":args}]});
            assert_eq!(
                session.complete(&mut task, &mut reply).unwrap_err().0,
                "denied"
            );
            assert!(
                session
                    .transaction(revision, vec![edit.clone()], preview)
                    .is_err()
            );
            let nested = json!({"op":"execute_action","id":id,"arguments":args});
            assert!(
                session
                    .transaction(revision, vec![nested], preview)
                    .is_err()
            );
        }
        let injected = json!({"op":"execute_action","id":id,"arguments":{"op":"get"}});
        assert!(
            session
                .execute(serde_json::from_value(injected).unwrap())
                .is_err()
        );
    }
    assert_eq!(session.doc.revision, revision);
    assert!(session.undo.is_empty());
    assert_eq!(std::fs::read_to_string(path).unwrap(), source);
    assert!(!dir.path().join("copy.xml").exists());
    assert!(!dir.path().join("part.html").exists());
}
