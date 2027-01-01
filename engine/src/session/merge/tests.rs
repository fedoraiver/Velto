//! Synthetic project metadata only. No session, device, host or file is opened.
use super::*;
use crate::{format::parse_with_id, model::Project};
use serde_json::json;

const SOURCE: &str = r#"velto 1
title "Layers"
tempo 120
meter 4/4
bars 8
track a "Keys"
  gain -8
  clip part 1:1 lead
end
track b "Bass"
  gain -9
  clip line 1:1 bass
end
pattern lead 1
  note 1:1 C4 1 id n
end
pattern bass 1
  note 1:1 C2 1 id m
end
finish
"#;

fn project(source: &str) -> Project {
    parse_with_id(source, "open").unwrap()
}

fn gain() -> Value {
    json!({"op":"set_track","track":"a","gain":-3})
}

fn note() -> Value {
    json!({"op":"edit_note","track":"a","clip":"a:part","action":"update",
        "note_id":"a:part:n","velocity":100})
}

fn dependencies(source: &str, edits: &[Value]) -> Dependencies {
    Dependencies::capture(
        &project(source),
        source,
        edits,
        &json!({"source":source}),
        true,
    )
    .unwrap()
}

fn check(before: &str, after: &str, edits: &[Value]) -> Outcome<()> {
    dependencies(before, edits).check(&project(after), after, edits)
}

#[test]
fn managed_note_replay_preserves_reordered_siblings_and_ordinary_mode_stays_strict() {
    let before = SOURCE.replace(
        "note 1:1 C4 1 id n",
        "note 1:2 C4 1 id n\n  note 1:3 E4 1 id e",
    );
    let after = before.replace("1:3 E4 1 id e", "1:1 G4 1 id e // keep");
    let edits = [note()];
    let ordinary = Dependencies::capture(
        &project(&before),
        &before,
        &edits,
        &json!({"source":before}),
        false,
    )
    .unwrap();
    assert!(ordinary.check(&project(&after), &after, &edits).is_err());
    check(&before, &after, &edits).unwrap();
    let mut request = note();
    request["revision"] = json!(3);
    let crate::api::Command::EditNote(change) = serde_json::from_value(request).unwrap() else {
        unreachable!()
    };
    let replay =
        crate::edit::note_batch(&project(&after), &after, &[change], &Default::default()).unwrap();
    assert!(replay.source.contains("1:1 G4 1 id e // keep"));
    let result = project(&replay.source);
    let notes = &result.tracks[0].clips[0].notes;
    assert_eq!(notes[0].id, "a:part:e");
    assert_eq!(notes[1].id, "a:part:n");
    assert_eq!(notes[1].velocity, 100);
    let mut both = note();
    both.as_object_mut().unwrap().remove("note_id");
    both["note_ids"] = json!(["a:part:n", "a:part:e"]);
    let (code, message) = check(&before, &after, &[gain(), both]).unwrap_err();
    assert_eq!(code, "conflict");
    assert!(message.contains("note"));
    let removed = after.replace("  note 1:2 C4 1 id n\n", "");
    assert!(check(&before, &removed, &edits).is_err());
}

#[test]
fn managed_independent_clips_and_parameters_merge_but_one_conflict_blocks_the_batch() {
    let before = SOURCE.replace("gain -8", "gain -8\n  clip other 2:1 bass");
    let after = before
        .replace("other 2:1", "other 3:1")
        .replace("C2 1", "D2 1")
        .replace("gain -8", "gain -8\n  pan 0.3")
        .replace("\"Bass\"", "\"Low\"");
    let placement = json!({"op":"edit_clip","track":"a","clip":"part","action":"update","start":4});
    let rename = json!({"op":"edit_track","track":"a","action":"update","name":"Lead"});
    let batch = [gain(), placement, rename];
    check(&before, &after, &batch).unwrap();
    for changed in [
        after.replace("gain -8", "gain -1"),
        after.replace("\"Keys\"", "\"Organ\""),
        after.replace("part 1:1", "part 2:1"),
        after.replace("C4 1", "F4 1"),
        after.replace("part 1:1 lead", "part 1:1 lead uid a:replacement"),
    ] {
        assert_eq!(check(&before, &changed, &batch).unwrap_err().0, "conflict");
    }
}

#[test]
fn managed_detach_reads_the_full_pattern_including_inactive_users() {
    let simple = SOURCE.replace("C4 1 id n", "C4 1 id n\n  note 1:2 E4 1 id e");
    let frozen = simple
        .replace("line 1:1 bass", "line 1:1 lead")
        .replace(
            "clip line",
            "media_clip take 1:1 mic 0 1\n  frozen_clip line",
        )
        .replace("finish", "media mic \"missing.mock\" 5\nfinish");
    check(&simple, &simple.replace("E4", "D4"), &[note()]).unwrap();
    for before in [
        simple.replace("part 1:1 lead", "part 1:1 lead repeat 2"),
        simple.replace("part 1:1 lead", "part 1:1 lead transpose 0"),
        frozen.clone(),
    ] {
        assert!(check(&before, &before.replace("E4", "D4"), &[note()]).is_err());
    }
    assert!(check(&simple, &frozen, &[note()]).is_err());
    assert!(check(&frozen, &simple, &[note()]).is_err());
}

const CURVES: &str = "curve_source rise 2
curve_point rise p 0 0 linear
curve_point rise q 2 1 linear
curve_instance level rise 0 2 track:a:gain volume -20 0
curve_source fall 2
curve_point fall p 0 1 linear
curve_point fall q 2 0 linear
curve_instance balance fall 0 2 track:a:pan stereo -1 1
finish";

fn curve() -> Value {
    json!({"op":"edit_curves","changes":[{"action":"update_instance","id":"level","to":-1}]})
}

#[test]
fn managed_disjoint_curve_instances_can_share_a_target_but_not_a_source() {
    let before = SOURCE
        .replace("finish", CURVES)
        .replace("fall 0 2 track:a:pan", "fall 4 2 track:a:gain");
    let after = before.replace("fall p 0 1", "fall p 0 0.5");
    check(&before, &after, &[curve()]).unwrap();
    assert!(check(&before, &after, &[gain()]).is_err());
    let shared = before.replace("balance fall", "balance rise");
    assert!(check(&before, &shared, &[curve()]).is_err());
}

#[test]
fn managed_curve_and_automation_dependencies_follow_lanes_shared_users_and_links() {
    let before = SOURCE
        .replace("finish", CURVES)
        .replace("gain -8", "gain -8\n  point gain g 0 -12 linear");
    let point = json!({"op":"edit_automation","address":"track:a:gain","action":"update","point_id":"g","value":-3});
    let batch = [curve(), point];
    let other = before
        .replace("fall p 0 1", "fall p 0 0.5")
        .replace("gain -8", "gain -8\n  point pan b 1 0 linear");
    check(&before, &other, &batch).unwrap();
    let shared = before.replace(
        "finish",
        "curve_instance copy rise 0 2 track:b:pan alt -1 1\nfinish",
    );
    let linked = before.replace("stereo -1 1", "stereo -1 1 link value level");
    for changed in [
        shared.clone(),
        linked.clone(),
        before.replace("rise q 2 1", "rise q 2 0.5"),
        before.replace("g 0 -12", "g 0 -6"),
        before.replace("gain -8", "gain -4"),
    ] {
        assert_eq!(check(&before, &changed, &batch).unwrap_err().0, "conflict");
    }
    assert!(check(&shared, &before, &[gain()]).is_err());
    assert!(
        check(
            &linked,
            &linked.replace("fall q 2 0", "fall q 2 0.5"),
            &[curve()]
        )
        .is_err()
    );
    let follower =
        json!({"op":"edit_curves","changes":[{"action":"delete_instance","id":"balance"}]});
    assert!(
        check(
            &linked,
            &linked.replace("rise q 2 1", "rise q 2 0.5"),
            &[follower]
        )
        .is_err()
    );
}

#[test]
fn managed_note_and_expression_depend_on_each_other_without_locking_other_notes() {
    let before = SOURCE
        .replace("finish", CURVES)
        .replace("C4 1 id n", "C4 1 id n\n  note 1:2 E4 1 id e")
        .replace(
            "finish",
            "curve_instance touch rise note a:part:n track:a:velocity touch_map 1 127\nfinish",
        );
    check(&before, &before.replace("E4", "D4"), &[curve()]).unwrap();
    assert!(check(&before, &before.replace("C4", "D4"), &[curve()]).is_err());
    assert!(
        check(
            &before,
            &before.replace("rise q 2 1", "rise q 2 0.5"),
            &[note()]
        )
        .is_err()
    );
    assert!(
        check(
            &before,
            &before.replace("note a:part:n", "note a:part:e"),
            &[note()]
        )
        .is_err()
    );
}

#[test]
fn managed_crossfade_checks_both_placements_and_media_metadata() {
    let before = SOURCE
        .replace(
            "gain -8",
            "gain -8\n  media_clip left 1:1 mic 0 2\n  media_clip right 1:3 mic 2 2",
        )
        .replace("finish", "media mic \"absent.mock\" 6\nfinish");
    let batch = [
        json!({"op":"edit_clip","track":"a","action":"crossfade","clip":"left","other_clip":"a:right"}),
    ];
    check(&before, &before.replace("part 1:1", "part 2:1"), &batch).unwrap();
    for changed in [
        before.replace("left 1:1", "left 1:2"),
        before.replace("right 1:3", "right 1:4"),
        before.replace("absent.mock", "another.mock"),
    ] {
        assert!(check(&before, &changed, &batch).is_err());
    }
}

#[test]
fn managed_shared_instrument_tracks_protect_each_others_inputs() {
    let before = SOURCE
        .replace(
            "gain -8",
            "gain -8\n  insert instrument 0\n  send part_low instrument:1 b -6",
        )
        .replace(
            "finish",
            "instrument_part low rack b 2 2 \"Bass\"\n\
            instrument_part main rack a 1 1 \"Keys\"\n\
            plugin_device rack a instrument vst3 0123456789ABCDEF0123456789ABCDEF - on\nfinish",
        );
    assert!(check(&before, &before.replace("C2 1", "E2 1"), &[note()]).is_err());
    assert!(check(&before, &before.replace("gain -9", "gain -3"), &[gain()]).is_err());
}

#[test]
fn independent_track_gain_and_placement_edits_ignore_line_offsets() {
    let changed = SOURCE
        .replace("gain -9", "pan 0.2\n  gain -1")
        .replace("line 1:1", "line 2:1")
        .replace("C2 1", "D2 1");
    let parameter = json!({"op":"set_parameter","address":"track:a:gain","value":-2});
    let clip = json!({"op":"edit_clip","track":"a","clip":"part","action":"update","start":4});
    for edit in [gain(), parameter, note(), clip] {
        check(SOURCE, &changed, &[edit]).unwrap();
    }
    let also_b = json!({"op":"set_track","track":"b","pan":-0.5});
    assert!(check(SOURCE, &changed, &[gain(), also_b]).is_err());
    let moved =
        json!({"op":"edit_clip","track":"a","clip":"part","action":"update","target_track":"b"});
    assert!(check(SOURCE, &changed, &[moved]).is_err());
}

#[test]
fn conflicts_on_target_timing_routing_plugin_and_order_changes() {
    let first = "track a \"Keys\"\n  gain -8\n  clip part 1:1 lead\nend\n";
    let reordered = SOURCE
        .replace(first, "")
        .replace("pattern lead", &format!("{first}pattern lead"));
    for changed in [
        SOURCE.replace("gain -8", "gain -6"),
        SOURCE.replace("part 1:1", "part 1:2"),
        SOURCE.replace("C4 1", "D4 1"),
        SOURCE.replace("tempo 120", "tempo 122"),
        SOURCE.replace("finish", "tempo_point t 2:1 116 linear\nfinish"),
        SOURCE.replace("finish", "meter_point m 3 3/4\nfinish"),
        SOURCE.replace("gain -9", "output a"),
        SOURCE.replace("gain -9", "send wet pre a -6"),
        SOURCE
            .replace("gain -9", "insert s 0")
            .replace("finish", "plugin_device fx b s vst2 deadbeef - on\nfinish"),
        SOURCE.replace(
            "finish",
            &format!("plugin_state fx mock 1 sha256:1:{}\nfinish", "a".repeat(64)),
        ),
        reordered,
    ] {
        let (code, message) = check(SOURCE, &changed, &[gain(), note()]).unwrap_err();
        assert_eq!(code, "conflict");
        assert!(message.contains("preview=true"));
    }
}

#[test]
fn shared_pattern_guards_users_in_both_directions_and_both_scopes() {
    let shared = SOURCE.replace("line 1:1 bass", "line 1:1 lead");
    let mut pattern = note();
    pattern["scope"] = json!("pattern");
    pattern["note_id"] = json!("lead:n");
    for edit in [note(), pattern] {
        let edits = [edit];
        assert!(check(SOURCE, &shared, &edits).is_err());
        assert!(check(&shared, SOURCE, &edits).is_err());
        let moved = shared.replace("line 1:1", "line 3:1");
        assert!(check(&shared, &moved, &edits).is_err());
        let transposed = shared.replace("line 1:1 lead", "line 1:1 lead transpose 12");
        assert!(check(&shared, &transposed, &edits).is_err());
    }
}

#[test]
fn unsupported_or_position_addressed_edits_keep_the_whole_batch_strict() {
    let p = project(SOURCE);
    let reply = json!({"source":SOURCE});
    for edit in [
        json!({"op":"future_edit","track":"a"}),
        json!({"op":"edit_curves","changes":[{"action":"future_change","id":"level"}]}),
        json!({"op":"set_tempo","tempo":130}),
        json!({"op":"edit_track","track":"a","action":"update","position":1}),
        json!({"op":"edit_note","action":"delete","track":"a","clip":"part","index":0}),
        json!({"op":"set_parameter","address":"plugin:fx:gain","value":0.5}),
        json!({"op":"edit_plugin_device","action":"delete","instance":"fx"}),
        json!({"op":"edit_routing","track":"b","kind":"insert","action":"delete","id":"s"}),
    ] {
        assert!(Dependencies::capture(&p, SOURCE, &[gain(), edit], &reply, true).is_none());
    }
    let add =
        json!({"op":"edit_note","track":"a","clip":"part","action":"add","start":1,"midi":60});
    assert!(Dependencies::capture(&p, SOURCE, &[add.clone(), note()], &reply, true).is_none());
    for generated in [
        json!({"op":"edit_note","track":"a","clip":"part","action":"split","note_id":"a:part:n","grid":0.5}),
        json!({"op":"edit_automation","address":"track:a:pan","action":"add","beat":1,"value":0.1}),
        json!({"op":"set_parameter","address":"track:a:gain","record_at":1,"value":-4}),
    ] {
        assert!(
            Dependencies::capture(&p, SOURCE, &[generated.clone(), gain()], &reply, true).is_none()
        );
        check(SOURCE, &SOURCE.replace("gain -9", "gain -1"), &[generated]).unwrap();
    }
    check(
        SOURCE,
        &SOURCE.replace("gain -9", "gain -4"),
        &[note(), add],
    )
    .unwrap();
}

#[test]
fn a_detached_pattern_must_receive_the_reviewed_name() {
    let source = SOURCE.replace("line 1:1 bass", "line 1:1 lead");
    let staged = source
        .replace("part 1:1 lead", "part 1:1 pattern1")
        .replace("finish", "pattern pattern1 1\nend\nfinish");
    let reply = json!({"source":staged});
    let proof = Dependencies::capture(&project(&source), &source, &[note()], &reply, true).unwrap();
    assert!(proof.new_patterns.is_some());
    assert_eq!(
        proof.new_patterns,
        dependencies::pattern_names(&source, &staged)
    );
    assert_ne!(
        proof.new_patterns,
        dependencies::pattern_names(&source, &staged.replace("pattern1", "pattern2"))
    );
    let unrelated = "pattern other 1\nend\nfinish";
    assert_eq!(
        proof.new_patterns,
        dependencies::pattern_names(
            &source.replace("finish", unrelated),
            &staged.replace("finish", unrelated),
        )
    );
}

#[test]
fn bases_are_bounded_single_use_and_bound_to_project_revision_and_ordered_edits() {
    let mut merges = Merges::default();
    let edits = [gain(), note()];
    let context = || Context {
        session_id: Some("session".into()),
        actor_id: "actor".into(),
        open_id: "open".into(),
        project_id: "song".into(),
    };
    let preview = || Preview {
        revision: 12,
        context: context(),
        edits: fingerprint(&edits).unwrap(),
        dependencies: None,
    };
    let first = merges.remember(preview());
    let second = merges.remember(preview());
    let valid = |m: &Merges, base: &str| m.lookup(base, 12, &context(), &edits).is_ok();
    assert!(valid(&merges, &first));
    assert!(!valid(&Merges::default(), &first));
    assert!(!valid(&merges, "invented"));
    assert!(merges.lookup(&first, 13, &context(), &edits).is_err());
    for other in [
        Context {
            actor_id: "other".into(),
            ..context()
        },
        Context {
            session_id: Some("other".into()),
            ..context()
        },
        Context {
            session_id: None,
            ..context()
        },
        Context {
            open_id: "copy".into(),
            ..context()
        },
        Context {
            project_id: "other".into(),
            ..context()
        },
    ] {
        assert!(merges.lookup(&first, 12, &other, &edits).is_err());
    }
    assert!(valid(&merges, &first));
    assert!(
        merges
            .lookup(&first, 12, &context(), &[note(), gain()])
            .is_err()
    );
    merges.committed(&second);
    assert!(!valid(&merges, &second));
    for _ in 0..MAX_BASES {
        merges.remember(preview());
    }
    assert!(!valid(&merges, &first));
    assert_eq!(merges.0.len(), MAX_BASES);
}

#[test]
fn track_group_replay_checks_relative_peers_colors_and_mutually_exclusive_switches() {
    let before = SOURCE
        .replace(
            "track a ",
            "track_group pair active gain,pan,color,mute,solo a b\ntrack a ",
        )
        .replace(
            "gain -9",
            "gain -9\n  pan 0.25\n  color #001122\n  mute false\n  solo false",
        );
    for (request, from, to) in [
        (gain(), "gain -9", "gain -8"),
        (
            json!({"op":"set_parameter","address":"track:a:pan","value":0.2}),
            "pan 0.25",
            "pan 0.5",
        ),
        (
            json!({"op":"edit_track","action":"update","track":"a","color":"#112233"}),
            "color #001122",
            "color #123456",
        ),
        (
            json!({"op":"set_parameter","address":"track:a:solo","value":true}),
            "mute false",
            "mute true",
        ),
        (
            json!({"op":"set_track","track":"a","mute":true}),
            "solo false",
            "solo true",
        ),
    ] {
        let edits = [request];
        let after = before.replace(from, to);
        assert_eq!(check(&before, &after, &edits).unwrap_err().0, "conflict");
        assert!(
            check(
                &before,
                &before.replace("pair active", "pair paused"),
                &edits
            )
            .is_err()
        );
        if edits[0]["op"] != "edit_track" {
            let ordinary = Dependencies::capture(
                &project(&before),
                &before,
                &edits,
                &json!({"source":before}),
                false,
            )
            .unwrap();
            assert_eq!(
                ordinary
                    .check(&project(&after), &after, &edits)
                    .unwrap_err()
                    .0,
                "conflict"
            );
        }
    }
    let paused = before.replace("pair active", "pair paused");
    check(&paused, &paused.replace("gain -9", "gain -8"), &[gain()]).unwrap();
    let point = json!({"op":"set_parameter","address":"track:a:gain","value":0,"record_at":1});
    check(&before, &before.replace("gain -9", "gain -8"), &[point]).unwrap();
}
