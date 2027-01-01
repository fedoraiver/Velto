//! All examples use only synthetic source and the public track editing paths.
use super::*;
use crate::{
    api::Command,
    edit::{parameters, track},
    format::parse,
};
use serde_json::{Value, json};

mod transactions;

const SOURCE: &str = r#"velto 1 id demo
title "Groups"
tempo 120
meter 4/4
bars 2
track a "Twin"
  gain -10.00// left
  pan -0.25
end
track b "Twin"
  gain -6
  pan 0.5
  color #223344 // right
  mute true
end
track c "Other"
  solo true
end
finish"#;

fn grouped(links: &str) -> String {
    SOURCE.replace(
        "track a ",
        &format!("track_group pair active {links} b a // keep\ntrack a "),
    )
}

fn change(source: &str, mut fields: Value) -> Result<String, String> {
    fields["revision"] = json!(1);
    let edit = serde_json::from_value(fields).unwrap();
    let result = track(&parse(source)?, source, edit)?;
    parse(&result.source)?;
    Ok(result.source)
}

fn group(source: &str, edit: Value) -> Result<String, String> {
    change(source, json!({"action":"group","group":edit}))
}

#[test]
fn forward_references_are_disjoint_and_report_the_declaration_line() {
    let source = grouped("gain,pan,color,mute,solo");
    let project = parse(&source).unwrap();
    assert_eq!(project.track_groups[0].line, 6);
    assert_eq!(project.other_group_tracks("a"), ["b"]);
    assert!(project.other_group_tracks("Twin").is_empty());
    assert!(project.other_group_tracks("c").is_empty());
    assert!(project.other_group_tracks("a:clip").is_empty());
    for invalid in [
        "pair active gain a",
        "pair active gain a a",
        "pair active gain a missing",
        "pair paused gain,gain a b",
        "pair active gain,none a b",
        "pair active wrong a b",
        "pair other gain a b",
        "pair active gain a b\ntrack_group pair active mute c a",
        "pair active gain a b\ntrack_group other active solo a c",
    ] {
        let text = SOURCE.replace("track a ", &format!("track_group {invalid}\ntrack a "));
        let error = parse(&text).unwrap_err();
        let expected = if invalid.contains('\n') {
            "Line 7:"
        } else {
            "Line 6:"
        };
        assert!(error.starts_with(expected), "{invalid}: {error}");
    }
}

#[test]
fn stable_ids_survive_moves_rename_duplicate_membership_changes_and_reparse() {
    let text = grouped("color").replace('\n', "\r\n");
    let text = change(
        &text,
        json!({
            "action":"update","track":"a","position":1,"name":"Renamed","color":"#abcdef"
        }),
    )
    .unwrap();
    let p = parse(&text).unwrap();
    assert_eq!(p.tracks[1].id, "a");
    assert_eq!(p.tracks[0].color, [0xab, 0xcd, 0xef]);
    assert_eq!(p.tracks[0].color, p.tracks[1].color);
    assert_eq!(p.tracks[0].name, "Twin");
    assert!(text.contains("color #abcdef // right\r\n"));
    let text = change(
        &text,
        json!({"action":"duplicate","track":"b","color":"#332211"}),
    )
    .unwrap();
    let p = parse(&text).unwrap();
    assert!(p.track_group(&p.tracks[1].id).is_none());
    assert_eq!(p.other_group_tracks("a"), ["b"]);
    let text = group(
        &text,
        json!({"action":"update","id":"pair","tracks":["c","a","b"]}),
    )
    .unwrap();
    assert_eq!(parse(&text).unwrap().other_group_tracks("a"), ["b", "c"]);
    let text = change(&text, json!({"action":"delete","track":"b"})).unwrap();
    assert_eq!(parse(&text).unwrap().track_group("c").unwrap().id, "pair");
    assert!(text.contains("track_group pair active color c a // keep\r\n"));
    let text = change(&text, json!({"action":"delete","track":"a"})).unwrap();
    assert!(parse(&text).unwrap().track_groups.is_empty());
    assert!(text.contains("// keep\r\n"));
    assert!(!text.replace("\r\n", "").contains('\n'));
}

#[test]
fn reject_invalid_groups_and_mixed_action_fields_before_writing_source() {
    let source = grouped("none");
    for edit in [
        json!({"action":"create","id":"pair","tracks":["b","c"],"links":[]}),
        json!({"action":"create","id":"other","tracks":["a","c"],"links":[]}),
        json!({"action":"create","id":"bad\nfinish","tracks":["b","c"],"links":[]}),
        json!({"action":"update","id":"pair","tracks":["a","missing"]}),
        json!({"action":"update","id":"pair","tracks":["a"]}),
        json!({"action":"update","id":"pair","tracks":["a","a"]}),
        json!({"action":"update","id":"pair","links":["mute","mute"]}),
        json!({"action":"update","id":"pair"}),
        json!({"action":"update","id":"absent","paused":true}),
        json!({"action":"delete","id":"absent"}),
    ] {
        assert!(group(&source, edit.clone()).is_err(), "{edit}");
    }
    let delete = json!({"action":"delete","id":"pair"});
    for action in ["group", "update", "delete", "duplicate"] {
        assert!(change(&source, json!({"action":action,"track":"a","group":delete})).is_err());
    }
    assert!(change(&source, json!({"action":"group"})).is_err());
    assert!(
        change(
            &source,
            json!({"action":"group","color":"#000000","group":delete})
        )
        .is_err()
    );
    assert!(
        serde_json::from_value::<GroupEdit>(
            json!({"action":"delete","id":"pair","tracks":["a","b"]})
        )
        .is_err()
    );
}

#[test]
fn both_parameter_entry_points_preserve_offsets_and_reject_a_peer_overflow() {
    let source = grouped("gain,pan");
    let p = parse(&source).unwrap();
    let write = |gain, pan| parameters::mix(&p, &source, "a", Some(true), None, gain, pan);
    assert!(write(Some(10.), None).is_err());
    assert!(write(None, Some(0.5)).is_err());
    let next = write(Some(-8.), Some(0.)).unwrap().source;
    let edited = parse(&next).unwrap();
    assert_eq!(
        (edited.tracks[0].gain_db, edited.tracks[1].gain_db),
        (-8., -4.)
    );
    assert_eq!((edited.tracks[0].pan, edited.tracks[1].pan), (0., 0.75));
    assert!(next.contains("gain -8// left"));
    let set = |value, beat| parameters::set(&p, &source, 1, "track:b:gain".into(), value, beat);
    assert!(set(crate::api::ParameterValue::Integer(-90), None).is_err());
    let text = set(crate::api::ParameterValue::Integer(-10), None)
        .unwrap()
        .source;
    assert_eq!(parse(&text).unwrap().tracks[0].gain_db, -14.);
    let same = set(crate::api::ParameterValue::Integer(-6), None)
        .unwrap()
        .source;
    assert_eq!(same, source);
    let recorded = set(crate::api::ParameterValue::Integer(-3), Some(1.))
        .unwrap()
        .source;
    let p = parse(&recorded).unwrap();
    assert!(p.tracks[0].automation.is_empty());
    assert_eq!(p.tracks[1].automation.len(), 1);
    assert_eq!(p.tracks[1].gain_db, -6.);
}

#[test]
fn mixed_switches_follow_the_requested_value_even_if_the_anchor_already_matches() {
    let source = grouped("mute,solo").replace(" b a //", " b a c //");
    let p = parse(&source).unwrap();
    let on = parameters::mix(&p, &source, "b", Some(true), None, None, None).unwrap();
    let muted = parse(&on.source).unwrap();
    assert!(muted.tracks.iter().all(|t| t.mute && !t.solo));
    let off = parameters::mix(&p, &source, "a", Some(false), None, None, None).unwrap();
    let unmuted = parse(&off.source).unwrap();
    assert!(unmuted.tracks.iter().all(|t| !t.mute));
    assert!(unmuted.tracks[2].solo);
    let solo = parameters::set(
        &p,
        &source,
        1,
        "track:c:solo".into(),
        crate::api::ParameterValue::Switch(true),
        None,
    )
    .unwrap();
    assert!(
        parse(&solo.source)
            .unwrap()
            .tracks
            .iter()
            .all(|t| t.solo && !t.mute)
    );
}

#[test]
fn selective_clear_matches_a_single_set_track_even_with_mixed_states() {
    for fields in ["mute", "solo", "mute,solo", "none"] {
        let source = grouped(fields).replace(" b a //", " b a c //");
        let p = parse(&source).unwrap();
        let direct =
            parameters::mix(&p, &source, "a", Some(false), Some(false), None, None).unwrap();
        let batch = clear_switches(&p, &source, &["a", "a"]).unwrap();
        assert_eq!(batch.source, direct.source);
        let after = parse(&batch.source).unwrap();
        assert_eq!(after.tracks[1].mute, !fields.contains("mute"));
        assert_eq!(after.tracks[2].solo, !fields.contains("solo"));
        assert!(clear_switches(&p, &source, &["a", "missing"]).is_err());
    }
}

fn allowed(text: &str, mut edit: Value, covered: &[&str]) -> bool {
    edit["revision"] = json!(1);
    let command: Command = serde_json::from_value(edit).unwrap();
    let project = parse(text).unwrap();
    permitted(&project, text, &command, false, |id| covered.contains(&id))
}

#[test]
fn group_scope_follows_membership_links_and_implicit_solo_changes() {
    let text = grouped("gain,color,mute");
    let gain = json!({"op":"set_parameter","address":"track:a:gain","value":-9});
    let color = json!({"op":"edit_track","action":"update","track":"a","color":"#112233"});
    let mute = json!({"op":"set_track","track":"a","mute":true});
    for edit in [&gain, &color, &mute] {
        assert!(!allowed(&text, edit.clone(), &["a"]));
        assert!(allowed(&text, edit.clone(), &["a", "b"]));
    }
    assert!(allowed(
        &text,
        json!({"op":"set_track","track":"a","pan":0}),
        &["a"]
    ));
    assert!(allowed(
        &text,
        json!({"op":"set_parameter","address":"track:a:gain","value":0,"record_at":0}),
        &["a"]
    ));
    let text = group(
        &text,
        json!({"action":"update","id":"pair","tracks":["a","c"]}),
    )
    .unwrap();
    assert!(!allowed(&text, mute.clone(), &["a", "c"]));
    assert!(allowed(&text, gain.clone(), &["a", "c"]));
    let paused = group(&text, json!({"action":"update","id":"pair","paused":true})).unwrap();
    let unlinked = group(&text, json!({"action":"update","id":"pair","links":[]})).unwrap();
    for source in [paused, unlinked] {
        assert_eq!(parse(&source).unwrap().other_group_tracks("a"), ["c"]);
        assert!(allowed(&source, mute.clone(), &["a"]));
        let p = parse(&source).unwrap();
        let next = parameters::mix(&p, &source, "a", Some(true), None, Some(-9.), None).unwrap();
        let p = parse(&next.source).unwrap();
        assert!(p.tracks[2].solo && !p.tracks[2].mute);
        assert_eq!(p.tracks[2].gain_db, -6.);
    }
}

#[test]
fn track_group_schema_exposes_the_existing_action_and_nested_fields() {
    let catalog = crate::api::describe();
    let tool = catalog["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == "edit_track")
        .unwrap();
    let fields = &tool["inputSchema"]["properties"];
    assert!(
        fields["action"]["enum"]
            .as_array()
            .unwrap()
            .contains(&json!("group"))
    );
    let schema = fields["group"].to_string();
    for name in ["create", "update", "delete", "tracks", "links", "paused"] {
        assert!(schema.contains(&format!("\"{name}\"")), "{schema}");
    }
}
