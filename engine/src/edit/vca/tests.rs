use super::*;
use crate::{format, session::Session};
use serde_json::{Value, json};

const SOURCE: &str = r#"velto 1 id mix
title "Mix"
tempo 120
meter 4/4
bars 4
track a "First"
  gain -4 // base
  point gain move 1 -2 hold
  output bus
  send room pre fx -4
end
track b "Second"
  gain -8
  output bus
end
track bus "Bus"
end
track fx "FX"
end
finish"#;

fn with_block(block: &str) -> String {
    SOURCE.replace("track a ", &format!("{block}\ntrack a "))
}

fn apply(source: &str, value: Value) -> Result<String, String> {
    let p = format::parse(source)?;
    let request = serde_json::from_value(value).unwrap();
    Ok(edit(&p, source, request)?.source)
}

#[test]
fn vca_block_resolves_forward_members_and_rejects_ambiguous_or_invalid_source() {
    let block = "vca drums \"Kit\" -90 active live\n member a\n member b\nend";
    let source = with_block(block);
    let p = format::parse(&source).unwrap();
    assert_eq!(p.vcas[0].line, 6);
    assert_eq!(p.vcas[0].tracks, ["a", "b"]);
    assert_eq!(p.vcas[0].offset_db(None), Some(-90.));
    for broken in [
        block.replace("member a", "member missing"),
        block.replace("member b", "member a"),
        block.replace("member b", "member @master"),
        block.replace("member b", "member b extra"),
        block.replace("active", "inactive"),
        block.replace("live", "solo"),
        block.replace("-90", "-91"),
        block.replace("-90", "12.01"),
        block.replace("-90", "NaN"),
        block.replace("member a", "point gain p 17 0 linear"),
        block.replace("member a", "point pan p 0 0 linear"),
        block.replace(
            "member a",
            "point gain p 1 0 hold\npoint gain q 1 -3 linear",
        ),
        block.replace(
            "member a",
            "point gain p 1 0 hold\npoint gain p 2 -3 linear",
        ),
        format!("{block}\nvca drums \"Other\" 0 active live\nend"),
        format!("{block}\nvca more \"Other\" 0 paused live\nmember a\nend"),
    ] {
        assert!(format::parse(&with_block(&broken)).is_err(), "{broken}");
    }
}

#[test]
fn vca_patch_preserves_comments_unrelated_rows_routing_and_crlf() {
    let source = with_block(
        "vca g \"A // B\" -3 active live// header\n  member a // first\n  member b// second\n  point gain fade 4 -6 hold // fade\nend // group",
    )
    .replace('\n', "\r\n");
    let next = apply(
        &source,
        json!({"action":"update","id":"g","gain_db":12,"tracks":["a","fx"]}),
    )
    .unwrap();
    assert_eq!(
        next,
        source
            .replace("-3 active", "12 active")
            .replace("member b", "")
            .replace("end // group", "  member fx\r\nend // group")
    );
    let p = format::parse(&next).unwrap();
    assert_eq!(p.vcas[0].tracks, ["a", "fx"]);
    assert_eq!(p.tracks[0].gain_db, -4.);
    assert_eq!(p.tracks[0].output.as_deref(), Some("bus"));
    assert_eq!(p.tracks[0].sends[0].gain_db, -4.);
    assert_eq!(p.tracks[0].automation[0].value, -2.);
    let same = json!({"action":"update","id":"g","tracks":["fx","a"],"gain_db":12});
    assert_eq!(apply(&next, same).unwrap(), next);
    let removed = apply(&next, json!({"action":"delete","id":"g"})).unwrap();
    for comment in ["// header", "// first", "// second", "// fade", "// group"] {
        assert!(removed.contains(comment));
    }
    assert!(format::parse(&removed).unwrap().vcas.is_empty());
    assert_eq!(
        removed.split_once("track a ").unwrap().1,
        source.split_once("track a ").unwrap().1
    );
}

#[test]
fn vca_operations_validate_before_edit_and_round_trip_typed_parameters() {
    let source = apply(
        SOURCE,
        json!({"action":"create","id":"g","name":"Kit \"A\" \\ room","tracks":["a"]}),
    )
    .unwrap();
    for invalid in [
        json!({"action":"create","id":"g","name":"Other"}),
        json!({"action":"create","id":"h","name":"Other","tracks":["a"]}),
        json!({"action":"update","id":"g","name":"Kit\nend"}),
        json!({"action":"update","id":"g","tracks":["b","b"]}),
        json!({"action":"update","id":"g","tracks":["missing"]}),
        json!({"action":"update","id":"g","gain_db":12.1}),
        json!({"action":"update","id":"g"}),
        json!({"action":"delete","id":"missing"}),
    ] {
        assert!(apply(&source, invalid).is_err());
    }
    let p = format::parse(&source).unwrap();
    assert_eq!(p.vcas[0].name, "Kit \"A\" \\ room");
    assert_eq!(vca::parameters(&p).len(), 3);
    let address = "vca:g:gain";
    let row = vca::parameter(&p, address).unwrap();
    assert_eq!(row["provider"], "vca");
    assert_eq!(row["unit"], "dB");
    assert_eq!(row["min"], MIN_DB);
    assert_eq!(row["max"], MAX_DB);
    assert_eq!(row["automatable"], true);
    assert!(vca::set_parameter(&p, address, &ParameterValue::Switch(true)).is_err());
    assert!(vca::set_parameter(&p, "vca:g:mute", &ParameterValue::Integer(1)).is_err());
    assert!(vca::set_parameter(&p, address, &ParameterValue::Number(f64::NAN)).is_err());
    assert!(vca::parameter(&p, "vca:g:pan").is_none());
    assert!(vca::parameter(&p, "track:g:gain").is_none());
    let change = vca::set_parameter(&p, "vca:g:paused", &ParameterValue::Switch(true)).unwrap();
    let paused = edit(&p, &source, change).unwrap().source;
    assert!(format::parse(&paused).unwrap().vcas[0].paused);
    assert_eq!(
        apply(&paused, json!({"action":"delete","id":"g"})).unwrap(),
        SOURCE
    );
}

#[test]
fn vca_and_track_edit_groups_share_members_without_changing_each_other() {
    let source = with_block(
        "track_group link active gain a b\nvca g \"Kit\" 0 active live\nmember a\nmember b\nend",
    );
    let next = apply(
        &source,
        json!({"action":"update","id":"g","gain_db":-7,"mute":true}),
    )
    .unwrap();
    assert_eq!(next, source.replace("0 active live", "-7 active muted"));
    let p = format::parse(&next).unwrap();
    let linked = crate::edit::parameters::mix(&p, &next, "a", None, None, Some(-2.), None)
        .unwrap()
        .source;
    let after = format::parse(&linked).unwrap();
    assert_eq!(after.tracks[0].gain_db, -2.);
    assert_eq!(after.tracks[1].gain_db, -6.);
    assert_eq!(after.vcas, p.vcas);
    assert!(!after.tracks[0].mute && !after.tracks[1].mute);
    let ungrouped = apply(&linked, json!({"action":"delete","id":"g"})).unwrap();
    assert!(ungrouped.contains("track_group link active gain a b"));
    assert_eq!(format::parse(&ungrouped).unwrap().tracks[1].gain_db, -6.);
}

#[test]
fn vca_point_recording_retains_ids_base_and_other_automation() {
    let source =
        with_block("vca g \"Drums\" -5 active live\nmember b\npoint gain a 2 0 linear// keep\nend");
    let address = "vca:g:gain";
    let record = |source: &str, beat, gain| {
        set(
            &format::parse(source).unwrap(),
            source,
            27,
            address.into(),
            ParameterValue::Number(gain),
            Some(beat),
        )
        .map(|result| result.source)
    };
    let changed = record(&source, 2., -6.).unwrap();
    assert!(changed.contains("point gain a 2 -6 linear// keep"));
    let next = record(&changed, 4., 0.).unwrap();
    let p = format::parse(&next).unwrap();
    assert_eq!(p.vcas[0].automation.len(), 2);
    assert_eq!(p.vcas[0].gain_db, -5.);
    for (beat, db) in [(0., -5.), (2., -6.), (3., -3.), (4., 0.), (6., 0.)] {
        assert_eq!(vca::at(&p, address, beat), Some(db));
    }
    assert!(record(&next, 3., 13.).is_err());
    assert!(record(&next, 17., 0.).is_err());
    assert_eq!(p.tracks[0].automation[0].id, "move");
    let request = serde_json::from_value(json!({"revision":28,"action":"delete",
        "address":address,"point_id":p.vcas[0].automation[1].id}))
    .unwrap();
    assert_eq!(automation(&p, &next, request).unwrap().source, changed);
}

fn request(session: &mut Session, operation: Value) -> Value {
    let command = serde_json::from_value(operation).unwrap();
    serde_json::from_str(&session.dispatch_from(0, command, "client")).unwrap()
}

fn execute(session: &mut Session, operation: Value) -> Value {
    let reply = request(session, operation);
    assert_eq!(reply["ok"], true, "{reply}");
    reply["result"].clone()
}

#[test]
fn vca_transaction_preview_conflict_undo_redo_reopen_and_member_deletion() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("mix.velto");
    let settings = temp.path().join("settings.json");
    let original = SOURCE.replace('\n', "\r\n");
    std::fs::write(&path, &original).unwrap();
    let mut s = Session::open(path.clone(), settings.clone());
    let revision = execute(&mut s, json!({"op":"get"}))["revision"].clone();
    let edits = json!([
        {"op":"edit_vca","action":"create","id":"g","name":"Kit","tracks":["a","b"]},
        {"op":"set_parameter","address":"vca:g:gain","value":-4},
        {"op":"set_parameter","address":"vca:g:gain","value":-9,"record_at":1}
    ]);
    let preview = execute(
        &mut s,
        json!({"op":"preview_transaction","revision":revision,"edits":edits}),
    );
    assert_eq!(preview["project"]["vcas"][0]["gain_db"], -4.);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), original);
    let saved = execute(
        &mut s,
        json!({"op":"transaction","revision":revision,"edits":edits}),
    );
    let committed = std::fs::read_to_string(&path).unwrap();
    assert_eq!(preview["source"], committed);
    let stale = request(
        &mut s,
        json!({"op":"edit_vca","revision":revision,"action":"delete","id":"g"}),
    );
    assert_eq!(stale["ok"], false);
    let undo = execute(&mut s, json!({"op":"undo","revision":saved["revision"]}));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), original);
    execute(&mut s, json!({"op":"redo","revision":undo["revision"]}));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), committed);
    drop(s);

    let mut s = Session::open(path.clone(), settings);
    for (entity, expected) in [("parameters", -4.), ("automation", -9.)] {
        let rows = execute(
            &mut s,
            json!({"op":"query","entity":entity,"filter":{"address":"vca:g:gain"}}),
        );
        assert_eq!(rows["items"][0]["vca"], "g");
        assert_eq!(rows["items"][0]["value"], expected);
    }
    let row = execute(
        &mut s,
        json!({"op":"get_parameter","address":"vca:g:gain","beat":1}),
    );
    assert_eq!(row["value"], -9.);
    let remove = json!([
        {"op":"edit_track","action":"delete","track":"a"},
        {"op":"edit_track","action":"delete","track":"b"}
    ]);
    let result = execute(
        &mut s,
        json!({"op":"transaction","revision":row["revision"],"edits":remove}),
    );
    let text = std::fs::read_to_string(&path).unwrap();
    let p = format::parse(&text).unwrap();
    assert!(p.vcas[0].tracks.is_empty());
    assert_eq!(p.vcas[0].automation.len(), 1);
    execute(&mut s, json!({"op":"undo","revision":result["revision"]}));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), committed);
}

#[test]
fn modulation_and_vca_share_one_preview_and_preserve_track_automation() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("mix.velto");
    std::fs::write(&path, SOURCE).unwrap();
    let mut s = Session::open(path.clone(), dir.path().join("settings.json"));
    let rev = execute(&mut s, json!({"op":"source"}))["revision"].clone();
    let patch = json!({"nodes":[{"id":"osc","source":{"kind":"lfo","waveform":"sine","rate_hz":1,"phase":0,"amplitude":1}}],
        "connections":[{"id":"wire","source":"osc","target":"track:b:gain","depth":2,"inverted":false,"bypass":false}]});
    let edits = json!([
        {"op":"edit_modulation","modulation":patch},
        {"op":"edit_vca","action":"create","id":"g","name":"Kit","tracks":["a","b"]},
        {"op":"set_parameter","address":"modulation:wire:depth","value":6},
        {"op":"set_parameter","address":"modulator:osc:rate_hz","value":3},
        {"op":"edit_automation","address":"vca:g:gain","action":"add","beat":1,"value":-6,"point_id":"mark"}
    ]);
    let preview = execute(
        &mut s,
        json!({"op":"preview_transaction","revision":rev,"edits":edits}),
    );
    assert_eq!(std::fs::read_to_string(&path).unwrap(), SOURCE);
    assert_eq!(preview["project"]["vcas"][0]["automation"][0]["id"], "mark");
    let result = execute(
        &mut s,
        json!({"op":"transaction","revision":rev,"edits":edits}),
    );
    let source = std::fs::read_to_string(&path).unwrap();
    assert_eq!(preview["source"], source);
    assert_eq!(
        format::parse(&source).unwrap().tracks[0].automation,
        format::parse(SOURCE).unwrap().tracks[0].automation
    );
    for (address, value) in [
        ("modulation:wire:depth", 6.),
        ("modulator:osc:rate_hz", 3.),
        ("vca:g:gain", -6.),
    ] {
        let row = execute(
            &mut s,
            json!({"op":"get_parameter","address":address,"beat":1}),
        );
        assert_eq!(row["value"], value);
        let found = execute(
            &mut s,
            json!({"op":"query","entity":"parameters","filter":{"address":address}}),
        );
        assert_eq!(found["items"][0], row["parameter"]);
    }
    let invalid = request(
        &mut s,
        json!({"op":"set_parameter","revision":result["revision"],
        "address":"modulator:osc:rate_hz","value":1,"record_at":1}),
    );
    assert_eq!(invalid["ok"], false);
    execute(&mut s, json!({"op":"undo","revision":result["revision"]}));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), SOURCE);
}
