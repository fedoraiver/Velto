//! In-memory project text only. These checks never open a session.
use super::*;

const SOURCE: &str = concat!(
    "velto 1\r\ntitle \"Mix // room\"\r\ntempo 120\r\nmeter 4/4\r\nbars 8\r\n",
    "track a \"Keys\"\r\n  gain\t-6.00// keep\r\n  pan 0.1\r\n",
    "  clip lead 1:1 riff uid home:lead\r\nend\r\n",
    "track b \"Bass\"\r\n  clip low 1:1 bass\r\nend\r\n",
    "pattern riff 1\r\n  note 1:1 C4 1 id one // first\r\nend\r\n",
    "pattern bass 1\r\n  note 1:1 C2 1\r\nend\r\nfinish",
);

fn doc(source: &str) -> Document {
    Document {
        file: "memory.velto".into(),
        revision: 1,
        project: Some(format::parse_with_id(source, "temporary").unwrap()),
        source: source.into(),
        error: None,
    }
}

fn reverse(before: &str, after: &str, now: &str, choices: Value) -> Outcome<Value> {
    reverse_edit(&doc(before), &doc(after), &doc(now), &choices)
}

#[test]
fn independent_fields_preserve_later_draft_bytes_and_repeated_reverts_are_noops() {
    let after = SOURCE.replace("-6.00", "-2");
    let now = after
        .replace("pan 0.1", "pan -0.2 // later")
        .replace("  clip low", "  mute true\n  clip low");
    let result = reverse(SOURCE, &after, &now, json!({})).unwrap();
    let expected = now.replace("-2//", "-6.00//");
    assert_eq!(
        result,
        json!({"changed":true,"source":expected,"conflicts":[]})
    );
    for (before, after) in [(SOURCE, after.as_str()), (SOURCE, SOURCE)] {
        assert_eq!(
            reverse(before, after, &expected, json!({})).unwrap(),
            json!({"changed":false,"source":expected,"conflicts":[]})
        );
    }
}

#[test]
fn conflicting_gain_does_not_prevent_pan_reversal_and_manual_keeps_layout() {
    let after = SOURCE.replace("-6.00", "-2").replace("pan 0.1", "pan 0.3");
    let now = after
        .replace("-2// keep", "-8// later")
        .replace("Keys", "Piano");
    let choose = |choices| reverse(SOURCE, &after, &now, choices).unwrap();
    let partial = now.replace("pan 0.3", "pan 0.1");
    assert_eq!(
        choose(json!({})),
        json!({"changed":true,"source":partial,"conflicts":[{
            "id":"track:a:gain","current":"  gain\t-8// later\r\n",
            "original":"  gain\t-6.00// keep\r\n"
        }]})
    );
    for (choice, line) in [
        (json!("current"), "  gain\t-8// later"),
        (json!("original"), "  gain\t-6.00// keep"),
        (json!({"manual":"-5.50"}), "  gain\t-5.50// later"),
        (json!({"manual":" gain -7 // new"}), " gain -7 // new"),
    ] {
        assert_eq!(
            choose(json!({"track:a:gain":choice})),
            json!({
                "changed":true,"conflicts":[],
                "source":partial.replace("  gain\t-8// later",line)
            })
        );
    }
}

#[test]
fn additions_deletions_and_a_partial_decision_keep_the_other_conflict() {
    let line = "  pan 0.1\r\n";
    let after = SOURCE.replace(line, "  mute true\r\n");
    let independent = after.replace("  mute", "  color #112233\n  mute");
    let clean = reverse(SOURCE, &after, &independent, json!({})).unwrap();
    assert_eq!(clean["conflicts"], json!([]));
    assert_eq!(
        clean["source"],
        independent.replace("  mute true\r\n", line)
    );

    let now = after.replace("  mute true", "  pan -0.4\r\n  mute false");
    let decide = |choices| reverse(SOURCE, &after, &now, choices).unwrap();
    let preview = decide(json!({}));
    assert_eq!(preview["changed"], false);
    assert_eq!(preview["source"], now);
    assert_eq!(preview["conflicts"].as_array().unwrap().len(), 2);
    let partial = decide(json!({"track:a:pan":"original"}));
    assert_eq!(partial["source"], now.replace("pan -0.4", "pan 0.1"));
    assert_eq!(
        partial["conflicts"],
        json!([{"id":"track:a:mute","current":"  mute false\r\n","original":""}])
    );
    let resolved = decide(json!({"track:a:pan":"original","track:a:mute":"original"}));
    assert_eq!(resolved["source"], SOURCE);
    assert_eq!(resolved["conflicts"], json!([]));
}

#[test]
fn a_missing_row_can_be_restored_beside_a_later_insertion() {
    let after = SOURCE.replace("-6.00", "-2");
    let now = after.replace("  gain\t-2// keep\r\n", "  mute true\n");
    let conflict = reverse(SOURCE, &after, &now, json!({})).unwrap();
    assert_eq!(conflict["conflicts"][0]["current"], "");
    let restored = reverse(SOURCE, &after, &now, json!({"track:a:gain":"original"})).unwrap();
    assert_eq!(
        restored["source"],
        SOURCE.replace("  gain", "  mute true\n  gain")
    );
}

#[test]
fn later_pattern_use_requires_a_decision_only_for_the_source_edit() {
    let after = SOURCE.replace("C4 1", "D4 1").replace("-6.00", "-2");
    let now = after.replace("low 1:1 bass", "low 1:1 riff");
    let preview = reverse(SOURCE, &after, &now, json!({})).unwrap();
    assert_eq!(preview["source"], now.replace("-2", "-6.00"));
    assert_eq!(preview["conflicts"].as_array().unwrap().len(), 1);
    assert_eq!(preview["conflicts"][0]["id"], "note:riff:one");
    let resolved = reverse(SOURCE, &after, &now, json!({"note:riff:one":"original"})).unwrap();
    assert_eq!(
        resolved["source"],
        SOURCE.replace("low 1:1 bass", "low 1:1 riff")
    );
}

#[test]
fn indirect_curve_dependencies_and_unsafe_comment_merges_require_review() {
    let before = SOURCE.replace(
        "finish",
        concat!(
            "curve_source shape 1\r\ncurve_point shape p 0 0 linear\r\n",
            "curve_instance volume shape 0 1 track:a:gain level -20 0\r\nfinish"
        ),
    );
    let after = before.replace("-6.00", "-2");
    let now = after.replace("shape p 0 0", "shape p 0 0.5");
    let preview = reverse(&before, &after, &now, json!({})).unwrap();
    assert_eq!(preview["source"], now);
    assert_eq!(preview["conflicts"][0]["id"], "track:a:gain");

    let after = SOURCE.replace("  gain", "  // first\r\n  gain");
    let before = after.replace("  gain\t-6.00// keep\r\n", "");
    let now = after.replace("  pan", "  // second\r\n  pan");
    let preview = reverse(&before, &after, &now, json!({})).unwrap();
    assert_eq!(preview["source"], now);
    assert_eq!(preview["conflicts"][0]["id"], "track:a:gain");
    assert!(reverse(&before, &after, &now, json!({"track:a:gain":"original"})).is_err());
}

#[test]
fn malformed_unknown_stale_and_cross_field_decisions_are_rejected() {
    let after = SOURCE.replace("-6.00", "-2");
    let now = after.replace("-2", "-3");
    for choices in [
        json!(null),
        json!([]),
        json!({"track:a:gain":"keep"}),
        json!({"track:a:gain":"current","extra":"original"}),
        json!({"track:a:gain":{"other":"-2"}}),
        json!({"track:a:gain":{"manual":false}}),
        json!({"track:a:gain":{"manual":"-2","extra":0}}),
        json!({"track:a:gain":{"manual":"mute true"}}),
        json!({"track:a:gain":{"manual":"gain -1\n  mute true"}}),
        json!({"track:a:gain":{"manual":"not-a-number"}}),
        json!({"track:a:gain":{"manual":""}}),
    ] {
        assert_eq!(
            reverse(SOURCE, &after, &now, choices).unwrap_err().0,
            "invalid"
        );
    }
    assert!(reverse(SOURCE, &after, &after, json!({"track:a:gain":"current"})).is_err());
}

#[test]
fn choosing_an_original_value_preserves_a_later_row_reorder() {
    let after = SOURCE.replace("-6.00", "-2");
    let now = after.replace(
        "  gain\t-2// keep\r\n  pan 0.1\r\n",
        "  pan 0.1\r\n  gain\t-3// keep\r\n",
    );
    let result = reverse(SOURCE, &after, &now, json!({"track:a:gain":"original"})).unwrap();
    assert_eq!(result["source"], now.replace("-3", "-6.00"));
    assert_eq!(result["conflicts"], json!([]));
}

#[test]
fn unresolved_moves_expose_the_full_text_and_require_an_explicit_choice() {
    let after = SOURCE.replace(
        "  gain\t-6.00// keep\r\n  pan 0.1\r\n",
        "  pan 0.1\r\n  gain\t-2// keep\r\n",
    );
    let now = after.replace("-2", "-3");
    let preview = reverse(SOURCE, &after, &now, json!({})).unwrap();
    assert_eq!(preview["changed"], false);
    assert_eq!(
        preview["conflicts"],
        json!([{"id":"project:source","current":now,"original":SOURCE}])
    );
    let keep = reverse(SOURCE, &after, &now, json!({"project:source":"current"})).unwrap();
    assert_eq!(keep["source"], now);
    assert_eq!(keep["conflicts"], json!([]));
}

#[test]
fn stale_or_foreign_snapshots_are_rejected_before_decisions() {
    let snapshot = doc(SOURCE);
    let check = |other: &Document| {
        let result = reverse_edit(&snapshot, other, &snapshot, &json!({}));
        assert_eq!(result.unwrap_err().0, "conflict");
    };
    let mut other = doc(SOURCE);
    other.file = "different.velto".into();
    check(&other);
    let mut other = doc(SOURCE);
    other.project.as_mut().unwrap().id = "different".into();
    check(&other);
    let mut other = doc(SOURCE);
    other.error = Some("Broken external edit.".into());
    check(&other);
}
