use super::*;
use crate::arrangement::{Canvas, selected, tests::document};
use serde_json::json;

#[test]
fn folded_chord_drag_uses_one_transaction_for_different_semitone_steps() {
    let (mut doc, status) = document();
    doc.project.as_mut().unwrap().tracks[0].clips[0].notes[1].midi = 64;
    let (track, clip) = selected(&doc, &status).unwrap();
    let mut scale = PianoScale {
        outside: Outside::Fold,
        ..Default::default()
    };
    let p = Pitches::new(&scale, track);
    let up = |midi| p.shifted(midi, -1);
    assert_eq!([60, 64, 67].map(up), [62, 65, 69]);
    for action in ["update", "duplicate"] {
        let mut request = super::super::note_request(doc.revision, action, track, clip, &[0, 1]);
        request["start"] = json!(0.25);
        let tx = super::super::grouped_move(&request, clip, &[0, 1], up, 0.25);
        assert_eq!(tx["op"], "transaction");
        assert_eq!(tx["revision"], doc.revision);
        let edits = tx["edits"].as_array().unwrap();
        assert_eq!(edits.len(), 2);
        for (edit, (id, target, start)) in edits
            .iter()
            .zip([("note-1", 65, 1.25), ("note-0", 62, 0.25)])
        {
            assert_eq!(edit["note_ids"], json!([id]));
            assert_eq!(edit["midi"], target);
            assert_eq!(edit["action"], action);
            assert_eq!(edit["start"], start);
            assert!(edit.get("revision").is_none());
        }
    }
    scale.outside = Outside::Dim;
    scale.snap = true;
    let p = Pitches::new(&scale, track);
    assert_eq!(p.shifted(61, 0), 61);
    assert_eq!(p.shifted(60, -1), 60);
    assert_eq!(p.shifted(64, -1), 65);
}

#[test]
fn all_roots_and_modes_round_trip_visible_rows_and_snap_at_the_limits() {
    let (doc, status) = document();
    let track = selected(&doc, &status).unwrap().0;
    for root in 0..12 {
        for preset in Scale::ALL {
            let scale = PianoScale {
                root,
                mode: Mode::Preset(preset),
                outside: Outside::Fold,
                snap: true,
                ..Default::default()
            };
            let pitches = Pitches::new(&scale, track);
            let expected = (0..128)
                .rev()
                .filter(|midi| preset.intervals().contains(&((midi + 12 - root) % 12)))
                .collect::<Vec<u8>>();
            assert_eq!(pitches.rows.len(), expected.len());
            for (i, &midi) in expected.iter().enumerate() {
                assert_eq!(pitches.rows.row(midi), i);
                assert_eq!(pitches.rows.midi(i), midi);
            }
            for midi in 0..128 {
                assert_eq!(pitches.rows.visible(midi), expected.contains(&midi));
                assert_eq!(
                    pitches.input(midi),
                    *expected
                        .iter()
                        .min_by_key(|&&p| (p.abs_diff(midi), p))
                        .unwrap()
                );
            }
        }
    }
}

#[test]
fn labels_and_spelling_never_change_scale_filter_or_key_identity() {
    let mut scale = PianoScale {
        root: 1,
        ..Default::default()
    };
    for (labels, expected) in [
        (Labels::White, [true, false, false]),
        (Labels::All, [true, true, true]),
        (Labels::Roots, [false, true, false]),
        (Labels::Hidden, [false, false, false]),
    ] {
        scale.labels = labels;
        assert_eq!([60, 61, 63].map(|p| scale.show_label(p)), expected);
        assert!(scale.contains(61));
        assert!(!scale.contains(62));
    }
    assert_eq!(scale.name(61, None), "C#4");
    scale.spelling = Spelling::Flats;
    assert_eq!(scale.name(61, None), "Db4");
    scale.spelling = Spelling::Numbered;
    assert_eq!(scale.name(61, None), "1");
    assert_eq!(scale.name(60, None), "7,");
    assert_eq!(scale.name(75, None), "2'");
    scale.spelling = Spelling::Custom;
    scale.names[1] = "Ra".into();
    assert_eq!(scale.name(61, None), "Ra4");
    assert_eq!(scale.name(61, Some("Open")), "Open");
    assert_eq!(scale.name(73, None), "Ra5");
    assert_eq!(scale.name(63, None), "D#4");
}

#[test]
fn custom_scale_preserves_switches_without_attracting_other_pitches() {
    let (doc, status) = document();
    let track = selected(&doc, &status).unwrap().0;
    let mut scale = PianoScale {
        intervals: [false; 12],
        mode: Mode::Custom,
        snap: true,
        ..Default::default()
    };
    scale.normalize();
    assert!(scale.intervals[0]);
    for outside in [Outside::Normal, Outside::Dim, Outside::Fold] {
        scale.outside = outside;
        let p = Pitches::with_switches(&scale, track, |midi| midi == 61);
        assert!(p.rows.visible(61));
        assert!(!p.dim(61));
        assert_eq!(p.input(61), 61);
        assert_eq!(p.input(62), 60);
        assert_eq!(p.input(66), 60);
        assert_eq!(p.rows.visible(62), outside != Outside::Fold);
        assert_eq!(p.dim(62), outside == Outside::Dim);
    }
    scale.snap = false;
    assert_eq!(Pitches::new(&scale, track).input(62), 62);
}

#[test]
fn desktop_scale_preserves_empty_bindings_and_custom_choices() {
    use crate::preferences::Desktop;
    let desktop = Desktop::load(json!({"keys":[], "piano_scale": {
        "root":25, "mode":"custom", "outside":"dim", "labels":"all", "spelling":"custom",
        "names":["","Ra","","","","","","","","","",""], "snap":true
    }}))
    .unwrap();
    assert_eq!(desktop.piano_scale.root, 1);
    assert_eq!(desktop.piano_scale.mode, Mode::Custom);
    let encoded = json!(desktop);
    assert_eq!(encoded["keys"], json!([]));
    assert_eq!(encoded["piano_scale"]["mode"], "custom");
    assert_eq!(
        Desktop::load(encoded).unwrap().piano_scale,
        desktop.piano_scale
    );
    let defaults = Desktop::load(json!({})).unwrap().piano_scale;
    assert_eq!(json!(defaults)["mode"], "major");
    assert!(!defaults.snap);
    assert_eq!(defaults.outside, Outside::Normal);
    assert_eq!(defaults.labels, Labels::White);
}

#[test]
fn folded_select_all_and_quantize_only_address_visible_occurrences() {
    let (mut doc, status) = document();
    doc.project.as_mut().unwrap().tracks[0].clips[0].notes[1].midi = 61;
    let snapshot = json!(doc);
    let mut canvas = Canvas::default();
    canvas.piano_scale.outside = Outside::Fold;
    canvas.select_all(&doc, &status);
    assert_eq!(
        canvas.delete_notes(&doc, &status).unwrap()["note_id"],
        "note-0"
    );
    assert_eq!(
        canvas.quantize(&doc, &status, 0.25).unwrap()["note_id"],
        "note-0"
    );
    canvas.piano_scale.outside = Outside::Dim;
    canvas.select_all(&doc, &status);
    assert_eq!(
        canvas.delete_notes(&doc, &status).unwrap()["note_ids"],
        json!(["note-0", "note-1"])
    );
    assert_eq!(json!(doc), snapshot);
}
