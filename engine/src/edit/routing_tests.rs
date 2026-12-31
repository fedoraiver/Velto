//! Text, command and graph metadata only. Never open a stream or compile a playback plan.
use super::*;

fn query(s: &mut Session, request: Value) -> Value {
    s.execute(serde_json::from_value(request).unwrap()).unwrap()
}

fn example() -> Vec<Value> {
    vec![
        json!({"op":"edit_routing","track":"master","kind":"insert","action":"add","id":"a","latency_frames":7}),
        json!({"op":"edit_routing","track":"master","kind":"insert","action":"add","id":"b","position":0}),
        json!({"op":"edit_routing","track":"keys","kind":"send","action":"add","id":"wet","tap":"pre","target":"master","gain_db":-12}),
        json!({"op":"edit_routing","track":"keys","kind":"send","action":"add","id":"key","target":"master:a"}),
    ]
}

#[test]
fn vst2_shared_instrument_uses_the_first_slot_and_sparse_outputs() {
    let (mut s, _dir) = session();
    let original = s.doc.source.clone();
    let add = json!({"op":"edit_plugin_device","action":"add","track":"keys",
        "new_instance":"rack","format":"vst2","class_id":"da7aAbcD","fingerprint":"A".repeat(64)});
    let revision = s.doc.revision;
    let preview = query(
        &mut s,
        json!({"op":"preview_transaction","revision":revision,"edits":[add]}),
    );
    assert_eq!(s.doc.source, original);
    save(&mut s, add);
    assert_eq!(s.doc.source, preview["source"]);
    let placed = s.doc.source.clone();
    assert!(placed.contains(&format!(
        "plugin_device rack keys rack vst2 DA7AABCD {} on\r\n",
        "a".repeat(64)
    )));
    let parts = json!([
        {"id":"main","instance":"rack","track":"keys","name":"Keys","midi_channel":1,"output":1},
        {"id":"aux","instance":"rack","track":"master","name":"Return","midi_channel":16,"output":36}
    ]);
    let edit = json!({"op":"set_instrument_parts","instance":"rack","parts":parts});
    save(&mut s, edit.clone());
    let shared = s.doc.source.clone();
    assert!(shared.contains("send part_aux rack:35 master 0\r\n"));
    let rows = query(&mut s, json!({"op":"list_plugin_devices"}));
    assert_eq!(rows["parts"], parts);
    assert_eq!(rows["devices"][0]["plugin_id"], "vst2_DA7AABCD");
    assert_eq!(rows["devices"][0]["load_authorized"], false);
    let revision = s.doc.revision;
    let mut invalid_output = edit;
    invalid_output["parts"][1]["output"] = json!(0);
    for request in [
        invalid_output,
        json!({"op":"edit_plugin_device","action":"delete","instance":"rack"}),
        json!({"op":"edit_routing","action":"add","kind":"insert","track":"keys","position":0,"id":"first"}),
    ] {
        assert_eq!(send(&mut s, request)["code"], "invalid");
        assert_eq!(s.doc.source, shared);
        assert_eq!(s.doc.revision, revision);
    }
    save(&mut s, json!({"op":"undo"}));
    assert_eq!(s.doc.source, placed);
    let sidechain = json!({"op":"edit_routing","action":"add","kind":"send",
        "track":"master","target":"keys:rack:4294967296","id":"side"});
    let response = send(&mut s, sidechain);
    assert_eq!(response["code"], "invalid");
    assert!(response["error"].as_str().unwrap().contains("input index"));
    save(&mut s, json!({"op":"redo"}));
    assert_eq!(s.doc.source, shared);
    save(&mut s, json!({"op":"undo"}));
    let send_key = json!({"op":"edit_routing","action":"add","kind":"send",
        "track":"master","target":"keys:rack:17","id":"side"});
    save(&mut s, send_key);
    assert!(s.doc.source.contains("send side post keys:rack:17 0"));
    save(&mut s, json!({"op":"undo"}));
    assert_eq!(s.doc.source, placed);
    save(&mut s, json!({"op":"undo"}));
    assert_eq!(s.doc.source, original);
}

#[test]
fn auxiliary_routes_share_revision_preview_gain_and_global_undo() {
    let (mut s, _dir) = session();
    for (track, instance) in [("keys", "drums"), ("master", "comp")] {
        save(
            &mut s,
            json!({"op":"edit_plugin_device","action":"add","track":track,
            "new_instance":instance,"class_id":"0123456789ABCDEF0123456789ABCDEF"}),
        );
    }
    let before = s.doc.source.clone();
    let revision = s.doc.revision;
    let edits = json!([{"op":"edit_routing","kind":"send","action":"add","track":"keys",
        "id":"hit","tap":"drums:128","target":"master:comp:64","gain_db":-4}]);
    let preview = query(
        &mut s,
        json!({"op":"preview_transaction","revision":revision,"edits":edits}),
    );
    assert_eq!(s.doc.source, before);
    save(&mut s, json!({"op":"transaction","edits":edits}));
    assert_eq!(s.doc.source, preview["source"]);
    let wired = s.doc.source.clone();
    assert!(wired.contains("send hit drums:128 master:comp:64 -4\r\n"));
    let graph = query(&mut s, json!({"op":"get_context","fields":["graph"]}));
    let row = graph["graph"]["edges"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["id"] == "send:keys:hit")
        .unwrap();
    assert_eq!(row["from"], "insert:keys:drums");
    assert_eq!(row["to"], "insert:master:comp");
    assert_eq!(row["input_bus"], 64);
    assert_eq!(row["output_bus"], 128);
    assert_eq!(row["tap"], "drums:128");
    save(
        &mut s,
        json!({"op":"set_parameter","address":"send:keys:hit:gain","value":-3}),
    );
    assert!(
        s.doc
            .source
            .contains("send hit drums:128 master:comp:64 -3")
    );
    save(&mut s, json!({"op":"undo"}));
    assert_eq!(s.doc.source, wired);
    for (tap, target) in [
        ("drums:0", "master"),
        ("drums:4294967296", "master"),
        ("drums:01", "master"),
        ("absent:1", "master"),
        ("pre", "master:comp:4294967296"),
        ("post", "master:comp:0"),
        ("drums:1", "keys:drums"),
        ("pre", "master:comp:2:1"),
    ] {
        let bad = send(
            &mut s,
            json!({"op":"edit_routing","track":"keys","kind":"send","id":"hit",
            "action":"update","tap":tap,"target":target}),
        );
        assert_eq!(bad["code"], "invalid", "{bad}");
        assert_eq!(s.doc.source, wired);
    }
    save(&mut s, json!({"op":"undo"}));
    assert_eq!(s.doc.source, before);
    save(&mut s, json!({"op":"redo"}));
    assert_eq!(s.doc.source, wired);
    assert!(
        query(&mut s, json!({"op":"list_plugin_hosts"}))["hosts"]
            .as_array()
            .unwrap()
            .is_empty()
    );
}

#[test]
fn numbered_keys_follow_moves_and_output_taps_keep_their_track() {
    let (mut s, _dir) = session();
    save(
        &mut s,
        json!({"op":"edit_plugin_device","action":"add","track":"master",
        "new_instance":"fx","class_id":"0123456789ABCDEF0123456789ABCDEF"}),
    );
    save(
        &mut s,
        json!({"op":"edit_track","action":"add","name":"Bus"}),
    );
    let bus = s
        .project()
        .unwrap()
        .tracks
        .iter()
        .find(|t| t.name == "Bus")
        .unwrap()
        .id
        .clone();
    save(
        &mut s,
        json!({"op":"edit_routing","action":"add","track":"keys","kind":"send",
        "target":"master:fx:2","id":"key"}),
    );
    save(
        &mut s,
        json!({"op":"edit_plugin_device","action":"move","instance":"fx","track":bus}),
    );
    assert!(
        s.doc
            .source
            .contains(&format!("send key post {bus}:fx:2 0"))
    );
    save(
        &mut s,
        json!({"op":"edit_routing","action":"add","track":bus,"kind":"send",
        "target":"master","tap":"fx:1","id":"aux"}),
    );
    let before = s.doc.source.clone();
    let bad = send(
        &mut s,
        json!({"op":"edit_plugin_device","action":"move","instance":"fx","track":"master"}),
    );
    assert_eq!(bad["code"], "invalid");
    assert_eq!(s.doc.source, before);
}

#[test]
fn routing_transactions_expose_stable_parameters_and_restore_exact_source() {
    let (mut s, _dir) = session();
    let original = s.doc.source.clone();
    let revision = s.doc.revision;
    let preview = query(
        &mut s,
        json!({"op":"preview_transaction","revision":revision,"edits":example()}),
    );
    assert_eq!(s.doc.source, original);
    assert_eq!(s.doc.revision, revision);
    save(&mut s, json!({"op":"transaction","edits":example()}));
    let source = s.doc.source.clone();
    assert_eq!(preview["source"], source);
    assert!(source.contains("    send wet pre master -12\r\n    send key post master:a 0\r\n"));
    assert!(source.contains("    insert b 0\r\n    insert a 7\r\n"));
    save(&mut s, json!({"op":"undo"}));
    assert_eq!(s.doc.source, original);
    save(&mut s, json!({"op":"redo"}));
    assert_eq!(s.doc.source, source);
    let perms = query(
        &mut s,
        json!({"op":"describe_action","id":"velto.edit_routing","origin":"mcp"}),
    );
    assert_eq!(perms["permissions"], json!(["project.write"]));
    let ctx = query(&mut s, json!({"op":"get_context","fields":["graph"]}));
    let graph = &ctx["graph"];
    assert_eq!(graph["latency_frames"], 7);
    assert_eq!(
        graph["channel_levels"],
        json!([["channel:keys"], ["channel:master"]])
    );
    assert_eq!(
        graph["order"],
        json!([
            "source:keys",
            "source:master",
            "channel:keys",
            "insert:master:b",
            "insert:master:a",
            "channel:master",
            "master"
        ])
    );
    let edges = graph["edges"].as_array().unwrap();
    let edge = edges.iter().find(|e| e["kind"] == "sidechain").unwrap();
    assert_eq!(edge["to"], "insert:master:a");
    assert_eq!(edge["id"], "send:keys:key");
    assert_eq!(edge["tap"], "post");
    let address = "send:keys:wet:gain";
    let list = query(
        &mut s,
        json!({"op":"query","entity":"parameters","filter":{"address":address}}),
    );
    assert_eq!(list["items"][0]["automatable"], false);
    assert_eq!(list["items"][0]["value"], -12.);
    let base = s.doc.revision;
    let integer = query(
        &mut s,
        json!({"op":"preview_transaction","revision":base,"edits":[
            {"op":"set_parameter","address":address,"value":-4}
        ]}),
    );
    assert_eq!(integer["changed"], true);
    assert_eq!(s.doc.revision, base);
    save(
        &mut s,
        json!({"op":"edit_track","track":"keys","action":"update","position":1}),
    );
    save(
        &mut s,
        json!({"op":"set_parameter","address":address,"value":-3.5}),
    );
    assert_eq!(
        query(&mut s, json!({"op":"get_parameter","address":address}))["value"],
        -3.5
    );
    assert!(s.doc.source.contains("send wet pre master -3.5\r\n"));
    save(
        &mut s,
        json!({"op":"edit_routing","track":"keys","kind":"send","action":"update","id":"wet","tap":"post","target":"master:b"}),
    );
    assert!(s.doc.source.contains("send wet post master:b -3.5\r\n"));
    save(
        &mut s,
        json!({"op":"edit_routing","track":"keys","kind":"send","action":"delete","id":"wet"}),
    );
    save(
        &mut s,
        json!({"op":"edit_routing","track":"master","kind":"insert","action":"delete","id":"b"}),
    );
    assert_eq!(s.project().unwrap().tracks[1].sends[0].target, "master:a");
}

#[test]
fn reorder_keeps_comments_key_identity_and_untouched_text() {
    let (mut s, _dir) = session();
    save(&mut s, json!({"op":"transaction","edits":example()}));
    let text = s
        .doc
        .source
        .replace("    insert b 0", "  insert   b 0 // key slot")
        .replace("    insert a 7", "    insert a 7 // linked");
    s.save(text.clone(), Change::Edit).unwrap();
    let request = json!({"op":"edit_routing","action":"update","track":"master","kind":"insert","id":"a","position":0});
    save(&mut s, request.clone());
    assert_eq!(
        s.doc.source,
        text.replace(
            "  insert   b 0 // key slot\r\n    insert a 7 // linked",
            "    insert a 7 // linked\r\n  insert   b 0 // key slot"
        )
    );
    let p = s.project().unwrap();
    assert_eq!(p.routing().unwrap().edges[0][2].sidechain, Some(0));
    let revision = s.doc.revision;
    assert_eq!(send(&mut s, request)["ok"], true);
    assert_eq!(s.doc.revision, revision);
    save(
        &mut s,
        json!({"op":"edit_routing","action":"update","track":"master","kind":"insert","id":"a","position":1,"latency_frames":8}),
    );
    assert_eq!(s.doc.source, text.replace("insert a 7", "insert a 8"));
}

#[test]
fn invalid_routes_do_not_write_or_advance_history() {
    let (mut s, _dir) = session();
    save(&mut s, json!({"op":"transaction","edits":example()}));
    let rev = s.doc.revision;
    let original = s.doc.source.clone();
    let stale = json!({"op":"edit_routing","revision":rev-1,"action":"delete","track":"keys","kind":"send","id":"wet"});
    assert_eq!(send(&mut s, stale)["code"], "conflict");
    for request in [
        json!({"op":"edit_track","action":"delete","track":"master"}),
        json!({"op":"edit_routing","track":"master","kind":"insert","id":"a","action":"delete"}),
        json!({"op":"edit_routing","track":"master","kind":"insert","id":"a","action":"update","position":2}),
        json!({"op":"edit_routing","track":"master","kind":"insert","id":"a","action":"update","latency_frames":16385}),
        json!({"op":"edit_routing","track":"master","kind":"send","action":"add","target":"keys"}),
        json!({"op":"edit_routing","track":"keys","kind":"send","action":"add","id":"wet","target":"master"}),
        json!({"op":"edit_routing","track":"keys","kind":"send","action":"add","target":"master\n    mute true"}),
        json!({"op":"edit_routing","track":"keys","kind":"send","action":"add","target":"master:missing"}),
        json!({"op":"edit_routing","track":"keys","kind":"send","action":"add","target":"keys"}),
        json!({"op":"edit_routing","track":"keys","kind":"send","action":"update","id":"wet","tap":"after"}),
        json!({"op":"edit_routing","track":"keys","kind":"send","action":"update","id":"wet","gain_db":12.00001}),
        json!({"op":"edit_routing","track":"keys","kind":"send","action":"delete","id":"wet","gain_db":0}),
        json!({"op":"set_parameter","address":"send:keys:wet:gain","value":-91}),
        json!({"op":"set_parameter","address":"send:keys:wet:gain","value":-2,"record_at":1}),
        json!({"op":"transaction","edits":[{"op":"edit_routing","track":"keys","kind":"send","action":"delete","id":"wet"},
            {"op":"edit_track","action":"update","track":"master","output":"keys"}]}),
    ] {
        assert_eq!(
            send(&mut s, request.clone())["code"],
            "invalid",
            "{request}"
        );
        assert_eq!(s.doc.revision, rev);
    }
    assert_eq!(fs::read_to_string(&s.path).unwrap(), original);
    assert_eq!(s.doc.source, original);
    save(&mut s, json!({"op":"undo"}));
    assert_eq!(s.doc.source, SOURCE.replace('\n', "\r\n"));
}

const GRAPH: &str = r#"velto 1
title "Plan"
tempo 120
meter 4/4
bars 1
track bus "Return"
    insert first 2
    insert comp 3
end
track dry "Dry"
    insert buffer 4
    send aux pre bus -3
end
track key "Key"
    insert buffer 10
    send control post bus:comp 0
end
track short "Short"
    output bus
    send control pre bus:comp -2
end
finish"#;

#[test]
fn routing_and_track_points_round_trip_with_shared_curves() {
    use crate::model::{Project, parameters::Parameter, routing::Tap};

    let source = GRAPH
        .replace("velto 1", "velto 1 id mix")
        .replace(
            "send aux pre bus -3",
            "output @master\ngain -9\nsend aux pre bus -3\n\
             point gain fade 1 -12 hold\npoint pan swing 1 0.5 linear",
        )
        .replace(
            "finish",
            "curve_source rise 1\ncurve_point rise a 0 0 linear\ncurve_point rise b 1 1 linear\n\
             curve_instance lift rise 2 1 track:dry:gain scale -6 0\nfinish",
        );
    let parsed = format::parse(&source).unwrap();
    let snapshot = serde_json::to_value(&parsed).unwrap();
    let project: Project = serde_json::from_value(snapshot).unwrap();
    let routing = project.routing().unwrap();
    assert_eq!(routing.outputs, [None, None, None, Some(0)]);
    let dry = &project.tracks[1];
    assert_eq!(dry.sends[0].tap, Tap::Pre);
    let aux = &routing.edges[1][1];
    assert_eq!((aux.target, aux.sidechain), (Some(0), None));
    assert_eq!(project.tracks[2].sends[0].tap, Tap::Post);
    let key = &routing.edges[2][1];
    assert_eq!(
        (key.target, key.sidechain, key.input_bus),
        (Some(0), Some(1), 1)
    );

    assert_eq!(dry.automation, parsed.tracks[1].automation);
    let gain = |beat| Parameter::Gain.at_project(&project, dry, beat);
    assert_eq!(gain(0.), json!(-9.0));
    assert_eq!(gain(1.), json!(-12.0));
    assert_eq!(gain(2.5), json!(-3.0));
    assert_eq!(gain(3.5), json!(-12.0));
    assert_eq!(Parameter::Pan.at_project(&project, dry, 2.5), json!(0.5));
}

#[test]
fn plan_aligns_main_sidechain_and_master_in_dependency_order() {
    let p = format::parse(GRAPH).unwrap();
    let plan = p.routing().unwrap();
    assert_eq!(plan.order, [1, 2, 3, 0]);
    assert_eq!(plan.timing[0].source_delay, 4);
    assert_eq!(plan.edges[3][0].delay_frames, 4);
    assert_eq!(plan.timing[0].inserts[1].arrival, 10);
    assert_eq!(plan.timing[0].inserts[1].main_delay, 4);
    assert_eq!(plan.edges[3][1].delay_frames, 10);
    assert_eq!(plan.edges[2][1].delay_frames, 0);
    assert_eq!(plan.edges[1][0].delay_frames, 9);
    assert_eq!(plan.edges[2][0].delay_frames, 3);
    assert_eq!(plan.latency_frames, 13);
    let mut reordered = p.clone();
    reordered.tracks.reverse();
    let plan = reordered.routing().unwrap();
    assert_eq!(plan.order, [2, 1, 0, 3]);
    assert_eq!(plan.latency_frames, 13);
}

#[test]
fn solo_and_stem_plans_keep_keys_separate_from_parallel_audio() {
    let mut p = format::parse(GRAPH).unwrap();
    p.tracks[0].solo = true;
    let plan = p.routing().unwrap();
    assert_eq!(plan.required, [true; 4]);
    assert_eq!(plan.channels, [true, true, false, true]);
    assert!(!plan.edges[1][0].enabled && plan.edges[1][1].enabled);
    assert!(!plan.edges[2][0].enabled && plan.edges[2][1].enabled);
    p.tracks[0].solo = false;
    for through_master in [false, true] {
        let mut stem = p.routing().unwrap();
        stem.isolate(&p.tracks, 0, through_master);
        assert!(stem.edges[0][0].enabled && stem.edges[1][1].enabled && stem.edges[2][1].enabled);
        assert!(!stem.edges[1][0].enabled && !stem.edges[2][0].enabled);
    }
    let mut stem = p.routing().unwrap();
    stem.isolate(&p.tracks, 1, false);
    assert_eq!(stem.required, [false, true, false, false]);
    assert_eq!(stem.latency_frames, 4);
    assert!(!stem.edges[1][1].enabled);
    p.tracks[0].mute = true;
    let plan = p.routing().unwrap();
    assert_eq!(plan.channels, [false, true, true, false]);
    assert!(plan.edges[1][0].enabled && !plan.edges[1][1].enabled);
}

#[test]
fn text_rejects_feedback_broken_targets_and_excessive_delay() {
    for invalid in [
        "output key",
        "send x pre dry 0",
        "send x post key:buffer 0",
        "send x pre missing 0",
        "send x post bus:first 0",
        "send x post dry NaN",
        "insert first 1",
        "insert x 16385",
        "send x pre key 0\nsend x post key 0",
        "insert x 16384\ninsert y 16384\ninsert z 16384\ninsert w 16384",
    ] {
        let source = GRAPH.replace("insert first 2", &format!("insert first 2\n{invalid}"));
        assert!(format::parse(&source).is_err(), "{invalid}");
    }
    let extra = (0..130)
        .map(|i| format!("track dry{i} \"Parallel\"\nend\n"))
        .collect::<String>();
    let source = GRAPH
        .replace("insert first 2", "insert first 16384")
        .replace("finish", &format!("{extra}finish"));
    assert!(format::parse(&source).unwrap_err().contains("delay budget"));
}
