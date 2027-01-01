//! Exercise command construction without a native window or a running engine.
use super::*;
use crate::actions;

#[test]
fn configurable_actions_respect_context_and_text_focus() {
    let mut view = json!({"window":"main","windowFocus":true,"textInputFocus":false,
        "terminalFocus":false,"panel":"piano","pianoRollFocus":true,"notesSelected":true});
    let keys = vec![actions::Binding {
        command: "velto.split_notes".into(),
        key: "ctrl+k s".into(),
        when: "pianoRollFocus && notesSelected".into(),
        ..Default::default()
    }];
    assert_eq!(
        actions::resolve("velto.split_clip"),
        Some(Action::SplitClip)
    );
    let id = actions::lookup(&keys, "ctrl+k s", &view).unwrap();
    assert_eq!(actions::resolve(&id), Some(Action::SplitNotes));
    assert!(actions::lookup(&vec![], "ctrl+k s", &view).is_none());
    for field in ["terminalFocus", "textInputFocus", "notesSelected"] {
        let previous = view[field].clone();
        view[field] = json!(!previous.as_bool().unwrap());
        assert!(actions::lookup(&keys, "ctrl+k s", &view).is_none());
        view[field] = previous;
    }
}

#[test]
fn single_clip_uses_its_uid_and_grid_needs_selected_notes() {
    let (mut doc, mut status) = tests::document();
    let mut canvas = Canvas::default();
    status.beat = 4.;
    assert!(canvas.split_clip(&doc, &status).is_none());
    status.beat = 4.25;
    let request = canvas.split_clip(&doc, &status).unwrap();
    assert_eq!(
        request,
        json!({"op":"transaction","revision":3,"edits":[
            {"op":"edit_clip","action":"split","track":"keys","clip":"test-clip","at":4.25}
        ]})
    );
    assert!(canvas.split_notes(&doc, &status, 0.25).is_none());
    canvas.select_all(&doc, &status);
    assert!(canvas.split_notes(&doc, &status, 0.).is_none());
    let request = canvas.split_notes(&doc, &status, 0.25).unwrap();
    assert_eq!(
        request,
        json!({"op":"transaction","revision":3,"edits":[
            {"op":"edit_note","action":"split","track":"keys","clip":"test-clip",
                "note_ids":["note-0","note-1"],"grid":0.25}
        ]})
    );
    doc.revision += 1;
    assert!(canvas.split_notes(&doc, &status, 0.25).is_none());
    doc.error = Some("Invalid document".into());
    assert!(canvas.split_clip(&doc, &status).is_none());
}

#[test]
fn marquee_uses_one_project_range_across_tracks_and_never_falls_back_to_focus() {
    let (mut doc, mut status) = tests::document();
    let tracks = &mut doc.project.as_mut().unwrap().tracks;
    let mut other = tracks[0].clips[0].clone();
    other.uid = "other:a".into();
    other.notes[1].id = "other:a:n".into();
    tracks[1].clips.push(other);
    let range = BeatRange {
        start: 4.25,
        end: 5.5,
    };
    let canvas = Canvas {
        marquee: Some(Marquee {
            explicit: false,
            revision: doc.revision,
            range,
            lanes: 0..=1,
            groups: vec![
                Group {
                    lane: 0,
                    clip: 0,
                    indices: vec![0],
                },
                Group {
                    lane: 1,
                    clip: 0,
                    indices: vec![1],
                },
            ],
        }),
        ..Default::default()
    };
    status.beat = 5.;
    let clips = canvas.split_clip(&doc, &status).unwrap();
    let notes = canvas.split_notes(&doc, &status, 0.25).unwrap();
    assert_eq!(clips["edits"].as_array().unwrap().len(), 2);
    assert_eq!(notes["edits"].as_array().unwrap().len(), 2);
    for (i, (uid, id)) in [("test-clip", "note-0"), ("other:a", "other:a:n")]
        .iter()
        .enumerate()
    {
        assert_eq!(clips["edits"][i]["clip"], *uid);
        assert_eq!(notes["edits"][i]["note_ids"], json!([id]));
        assert_eq!(notes["edits"][i]["range"], json!(range));
        assert!(notes["edits"][i].get("grid").is_none());
    }
    doc.revision += 1;
    assert!(canvas.split_clip(&doc, &status).is_none());
    assert!(canvas.split_notes(&doc, &status, 0.25).is_none());
}
