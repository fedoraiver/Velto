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
    Dependencies::capture(&project(source), source, edits, &json!({"source":source})).unwrap()
}

fn check(before: &str, after: &str, edits: &[Value]) -> Outcome<()> {
    dependencies(before, edits).check(&project(after), after, edits)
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
        json!({"op":"set_tempo","tempo":130}),
        json!({"op":"edit_track","track":"a","action":"update","position":1}),
        json!({"op":"edit_note","action":"delete","track":"a","clip":"part","index":0}),
        json!({"op":"set_parameter","address":"plugin:fx:gain","value":0.5}),
        json!({"op":"edit_plugin_device","action":"delete","instance":"fx"}),
        json!({"op":"edit_routing","track":"b","kind":"insert","action":"delete","id":"s"}),
    ] {
        assert!(Dependencies::capture(&p, SOURCE, &[gain(), edit], &reply).is_none());
    }
    let add =
        json!({"op":"edit_note","track":"a","clip":"part","action":"add","start":1,"midi":60});
    assert!(Dependencies::capture(&p, SOURCE, &[add.clone(), note()], &reply).is_none());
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
    let proof = Dependencies::capture(&project(&source), &source, &[note()], &reply).unwrap();
    let other = json!({"source":staged.replace("pattern1", "pattern2")});
    assert!(proof.new_patterns.is_some());
    assert_eq!(proof.new_patterns, dependencies::pattern_names(&reply));
    assert_ne!(proof.new_patterns, dependencies::pattern_names(&other));
}

#[test]
fn bases_are_bounded_single_use_and_bound_to_project_revision_and_ordered_edits() {
    let mut merges = Merges::default();
    let edits = [gain(), note()];
    let preview = || Preview {
        revision: 12,
        open_id: "open".into(),
        project_id: "song".into(),
        edits: fingerprint(&edits).unwrap(),
        dependencies: None,
    };
    let first = merges.remember(preview());
    let second = merges.remember(preview());
    let valid = |m: &Merges, base: &str| m.lookup(base, 12, "open", "song", &edits).is_ok();
    assert!(valid(&merges, &first));
    assert!(!valid(&Merges::default(), &first));
    assert!(!valid(&merges, "invented"));
    assert!(merges.lookup(&first, 13, "open", "song", &edits).is_err());
    assert!(merges.lookup(&first, 12, "copy", "song", &edits).is_err());
    assert!(merges.lookup(&first, 12, "open", "other", &edits).is_err());
    assert!(
        merges
            .lookup(&first, 12, "open", "song", &[note(), gain()])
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
