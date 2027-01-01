use super::*;
use crate::api::Command;

const PROJECT: &str = r#"velto 1 id unchanged
title "Example <score> & parts"
tempo 96
meter 4/4
bars 3
meter_point seven 2 7/8 groups 2+2+3
meter_point three 3 3/4
track keys "Keys & bells"
  clip a 1:2 phrase transpose 1
end
pattern phrase beats 12
  note 1:1 C4+E4 0.5 1
  note 1:3.5 F#4 9 127
  note 2:1.25 C5 0.25 74
end
track bass "Bass"
  clip b 2:1 low repeat 2
end
pattern low beats 2
  note 1:1 0 1 62
end
finish
"#;

const XML: &str = r#"<?xml version="1.0"?>
<!DOCTYPE score-partwise PUBLIC "-//Recordare//DTD MusicXML 4.0 Partwise//EN" "partwise.dtd">
<score-partwise version="4.0">
<part-list><score-part id="P"><part-name>Clarinet</part-name></score-part></part-list>
<part id="P"><measure number="1">
<attributes><divisions>6</divisions><time><beats>6</beats><beat-type>8</beat-type></time>
<transpose><chromatic>-2</chromatic></transpose></attributes>
<note dynamics="100"><pitch><step>D</step><alter>-1</alter><octave>4</octave></pitch><duration>3</duration></note>
<note><chord/><pitch><step>F</step><octave>4</octave></pitch><duration>3</duration></note>
<note><rest/><duration>6</duration></note>
<backup><duration>9</duration></backup><forward><duration>12</duration></forward>
<note><pitch><step>C</step><octave>5</octave></pitch><duration>6</duration><voice>2</voice></note>
</measure></part></score-partwise>"#;

fn notes(p: &Project) -> Vec<(usize, u8, u8, f64, f64)> {
    let mut out = Vec::new();
    for (i, track) in p.tracks.iter().enumerate() {
        for clip in &track.clips {
            for n in &clip.notes {
                out.push((i, n.midi, n.velocity, clip.start + n.start, n.length));
            }
        }
    }
    out.sort_by(|a, b| a.partial_cmp(b).unwrap());
    out
}

#[test]
fn score_music_xml_round_trip_keeps_variable_meter_ties_voices_and_occurrences() {
    let project = format::parse(PROJECT).unwrap();
    let xml = export::encode(&project).unwrap();
    assert!(xml.contains("<tie type=\"start\"/>"));
    assert!(xml.contains("<tied type=\"stop\"/>"));
    assert!(xml.contains("<beats>2+2+3</beats>"));
    assert!(xml.contains("Keys &amp; bells"));
    let source = import::decode(&xml, &["score0".into()].into_iter().collect()).unwrap();
    assert!(!source.contains("pattern score0 "));
    let decoded = format::parse(&source).unwrap();
    assert_eq!(decoded.title, project.title);
    assert_eq!(decoded.tempo, 96.);
    assert_eq!(decoded.meter, (4, 4));
    assert_eq!(decoded.meter_at(4.), (7, 8));
    assert_eq!(decoded.grouping_at(4.).groups, [2, 2, 3]);
    assert_eq!(decoded.meter_at(11.), (3, 4));
    assert_eq!(notes(&decoded), notes(&project));
}

#[test]
fn score_import_resolves_concert_pitch_chords_rests_and_cursor_in_denominator_beats() {
    let p = format::parse(&import::decode(XML, &Default::default()).unwrap()).unwrap();
    assert_eq!(p.meter, (6, 8));
    assert_eq!(
        notes(&p),
        [
            (0, 59, 90, 0., 1.),
            (0, 63, 96, 0., 1.),
            (0, 70, 96, 4., 2.)
        ]
    );
}

#[test]
fn score_invalid_xml_is_bounded_and_never_silently_changes_pitch_or_time() {
    for bad in [
        XML.replace("<divisions>6", "<divisions>0"),
        XML.replace("<alter>-1", "<alter>-0.5"),
        XML.replace("<octave>4", "<octave>100"),
        XML.replace("<duration>12", "<duration>19"),
        XML.replace("<duration>12", "<duration>1</duration><duration>12"),
        XML.replace("<duration>9", "<duration>10"),
        XML.replace("<duration>3", "<duration>9223372036854775807"),
        XML.replace("<beats>6", "<beats>33"),
        XML.replace("<beat-type>8", "<beat-type>3"),
        XML.replace("<voice>2", "<tie type=\"stop\"/><voice>2"),
        XML.replace("<voice>2", "<tie type=\"start\"/><voice>2"),
        XML.replace(
            "<part-list>",
            "<!ENTITY x SYSTEM \"file:example\"><part-list>",
        ),
        XML.replace("score-partwise", "score-timewise"),
        XML.replace("<rest/>", "<unpitched/>"),
        XML.replace("<part-name>", "<part-name>Bad&#10;finish"),
        XML.replace(
            "<measure number=\"1\">",
            "<measure number=\"1\" implicit=\"yes\">",
        ),
        " ".repeat(MAX_XML + 1),
    ] {
        assert!(import::decode(&bad, &Default::default()).is_err());
    }
}

#[test]
fn score_print_is_local_escaped_scoped_and_waits_for_user_print_action() {
    let mut p = format::parse(PROJECT).unwrap();
    p.title = "<script>alert(1)</script>".into();
    let html = print::encode(&p, Some("keys")).unwrap();
    assert!(html.contains("&lt;script&gt;"));
    assert!(!html.contains("<script>"));
    assert!(!html.contains("onload"));
    assert!(html.contains("onclick=\"window.print()\""));
    assert!(html.contains("Keys &amp; bells"));
    assert!(!html.contains("Bass"));
    assert_eq!(html.matches("<svg ").count(), 3);
    assert!(print::encode(&p, Some("missing")).is_err());
    assert_eq!(print::encode(&p, None).unwrap().matches("<svg ").count(), 6);
    assert!(Part::collect(&p, &p.tracks[0], &mut 1).is_err());
}

#[test]
fn score_preview_stale_input_revision_no_clobber_and_one_undo() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("fixture.velto");
    let source = PROJECT.replace('\n', "\r\n");
    fs::write(&file, &source).unwrap();
    let mut s = Session::open(file.clone(), dir.path().join("private.json"));
    let revision = s.doc.revision;
    let input = dir.path().join("part.musicxml");
    fs::write(&input, XML).unwrap();
    let preview = s.preview_music_xml(revision, "part.musicxml").unwrap();
    let fingerprint = preview["fingerprint"].as_str().unwrap();
    assert_eq!(preview["notes"], 3);
    assert!(s.preview_music_xml(revision, "../part.musicxml").is_err());
    assert!(s.preview_music_xml(revision, "part.mxl").is_err());
    assert!(s.export_music_xml(revision, "part.musicxml").is_err());
    assert_eq!(fs::read_to_string(&input).unwrap(), XML);
    s.export_music_xml(revision, "new.xml").unwrap();
    s.export_score_print(revision, "print.html", None).unwrap();
    assert!(s.export_score_print(revision, "print.html", None).is_err());
    assert!(s.export_score_print(revision, "print.exe", None).is_err());
    assert_eq!(s.doc.revision, revision);
    assert!(s.undo.is_empty());
    fs::write(&input, XML.replace("Clarinet", "Different")).unwrap();
    assert_eq!(
        s.import_music_xml(revision, "part.musicxml", fingerprint)
            .unwrap_err()
            .0,
        "conflict"
    );
    fs::write(input, XML).unwrap();
    assert_eq!(
        s.import_music_xml(revision - 1, "part.musicxml", fingerprint)
            .unwrap_err()
            .0,
        "conflict"
    );
    assert_eq!(fs::read_to_string(&file).unwrap(), source);
    assert!(s.undo.is_empty());
    s.execute(Command::ImportMusicXml {
        revision,
        path: "part.musicxml".into(),
        fingerprint: fingerprint.into(),
    })
    .unwrap();
    assert_eq!(s.doc.revision, revision + 1);
    assert_eq!(s.undo.len(), 1);
    assert_eq!(s.undo[0].edit.operation, Operation::ImportMusicXml);
    assert!(s.undo[0].version_focus.is_none());
    assert!(
        !serde_json::to_string(&s.undo[0].edit)
            .unwrap()
            .contains("part.musicxml")
    );
    assert_eq!(s.project().unwrap().id, "unchanged");
    assert_eq!(s.project().unwrap().meter, (6, 8));
    assert!(!s.doc.source.replace("\r\n", "").contains('\n'));
    s.execute(Command::Undo {
        revision: revision + 1,
        transaction_id: None,
    })
    .unwrap();
    assert_eq!(fs::read_to_string(file).unwrap(), source);
}

#[test]
fn score_preview_and_commit_reject_unretainable_undo_without_touching_the_project() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("fixture.velto");
    fs::write(&file, PROJECT).unwrap();
    fs::write(dir.path().join("part.xml"), XML).unwrap();
    let mut s = Session::open(file.clone(), dir.path().join("private.json"));
    let revision = s.doc.revision;
    let preview = || Command::PreviewMusicXml {
        revision,
        path: "part.xml".into(),
    };
    let checked = s.execute(preview()).unwrap();
    let import = || Command::ImportMusicXml {
        revision,
        path: "part.xml".into(),
        fingerprint: checked["fingerprint"].as_str().unwrap().into(),
    };
    let before = json!([s.doc, s.state, s.undo, s.redo]);
    for (steps, bytes) in [
        (Some(0), None),
        (None, Some(0)),
        (Some(1), Some(PROJECT.len() as u64)),
    ] {
        s.drafts.policy.runtime_steps = steps;
        s.drafts.policy.runtime_bytes = bytes;
        for command in [preview(), import()] {
            let (code, reason) = s.execute(command).unwrap_err();
            assert_eq!(code, "invalid");
            assert!(reason.contains("undo limits"));
            assert_eq!(json!([s.doc, s.state, s.undo, s.redo]), before);
            assert_eq!(fs::read_to_string(&file).unwrap(), PROJECT);
        }
    }
    s.drafts.policy.runtime_bytes = Some(8192);
    s.execute(preview()).unwrap();
    s.execute(import()).unwrap();
    assert_eq!(s.undo.len(), 1);
    assert_eq!(s.undo[0].source, PROJECT);
    s.execute(Command::Undo {
        revision: revision + 1,
        transaction_id: None,
    })
    .unwrap();
    assert_eq!(fs::read_to_string(file).unwrap(), PROJECT);
}

#[test]
fn score_catalog_and_actions_use_the_same_revision_and_report_only_export_metadata() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("fixture.velto");
    fs::write(&file, PROJECT).unwrap();
    let mut s = Session::open(file.clone(), dir.path().join("private.json"));
    let revision = s.doc.revision;
    let run = |s: &mut Session, cmd| s.execute(serde_json::from_value(cmd).unwrap());
    let catalog = run(&mut s, json!({"op":"describe"})).unwrap();
    for op in [
        "preview_music_xml",
        "import_music_xml",
        "export_music_xml",
        "export_score_print",
    ] {
        let tool = catalog["tools"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["name"] == op)
            .unwrap();
        assert!(!tool["description"].as_str().unwrap().is_empty());
        let required = tool["inputSchema"]["required"].as_array().unwrap();
        assert!(required.contains(&json!("revision")) && required.contains(&json!("path")));
        assert_eq!(
            required.contains(&json!("fingerprint")),
            op == "import_music_xml"
        );
        assert!(!required.contains(&json!("track")));
    }
    for id in ["velto.session_view", "velto.score"] {
        let info = s.automation.describe(id, true).unwrap();
        assert_eq!(info["handler"], "workspace");
        assert_eq!(info["permissions"], json!(["actions.invoke", "ui.write"]));
    }
    let alias = |op: &str, args: Value| {
        json!({
            "op":"execute_action","id":format!("velto.{op}"),"revision":revision,"arguments":args
        })
    };
    let xml = "private-part.musicxml";
    let print = "private-print.html";
    let export = json!({"op":"export_music_xml","revision":revision,"path":xml});
    let saved = run(&mut s, export.clone()).unwrap();
    assert_eq!(saved["requested_path"], xml);
    assert!(run(&mut s, export).is_err());
    let preview = run(&mut s, alias("preview_music_xml", json!({"path":xml}))).unwrap();
    let args = json!({"path":print,"track":"keys"});
    let saved = run(&mut s, alias("export_score_print", args.clone())).unwrap();
    assert_eq!(saved["requested_path"], print);
    assert!(
        !fs::read_to_string(dir.path().join(print))
            .unwrap()
            .contains("Bass")
    );
    let page = s
        .automation
        .changes(Some(0), Some(vec!["export".into()]), None, None, false)
        .unwrap();
    let events = page["events"].as_array().unwrap();
    assert_eq!(events.len(), 3);
    assert_eq!(events[0]["data"]["format"], "musicxml");
    assert_eq!(events[0]["data"]["state"], "completed");
    assert_eq!(events[1]["data"]["state"], "failed");
    assert_eq!(events[2]["data"]["format"], "html");
    assert!(!page.to_string().contains("private-"));
    assert!(s.undo.is_empty());
    let import = alias(
        "import_music_xml",
        json!({"path":xml,"fingerprint":preview["fingerprint"]}),
    );
    run(&mut s, import).unwrap();
    assert_eq!(s.undo.len(), 1);
    assert_eq!(s.undo[0].edit.operation, Operation::ImportMusicXml);
    assert!(s.undo[0].version_focus.is_none());
    assert_eq!(
        run(&mut s, alias("export_score_print", args))
            .unwrap_err()
            .0,
        "conflict"
    );
    run(&mut s, json!({"op":"undo","revision":revision+1})).unwrap();
    assert_eq!(fs::read_to_string(file).unwrap(), PROJECT);
}
