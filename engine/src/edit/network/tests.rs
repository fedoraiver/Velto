//! Project strings and routing metadata only. No host, files or audio stream.
use super::*;
use crate::{
    format::parse_with_id,
    model::{
        network::{Edge, Group, Node},
        plugins::PluginFormat,
    },
};

const SOURCE: &str = r#"velto 1
title "Graph"
tempo 120
meter 4/4
bars 2
pattern theme 1
    note 1:1 C4 1
end
track keys "Keys // lead"
    gain -2
    insert buffer 3 // reserved
    clip phrase 1:1 theme
    output   bus// original
    send parallel pre extra -9
end
track extra "Other"
    pan 0.4 // independent
end
track bus "Bus"
    insert tail 4
end
finish"#;

fn parse(source: &str) -> Project {
    parse_with_id(source, "test").unwrap()
}

fn apply(source: &str, net: &Network) -> String {
    let edit = edit_network(&parse(source), source, net.clone()).unwrap();
    assert!(edit.select.is_none());
    validate_networks(&parse(&edit.source), &edit.source).unwrap();
    edit.source
}

fn reject(source: &str, net: &Network) {
    let project = parse(source);
    let before = serde_json::to_value(&project).unwrap();
    assert!(
        edit_network(&project, source, net.clone()).is_err(),
        "{net:?}"
    );
    assert_eq!(serde_json::to_value(&project).unwrap(), before);
}

fn node(id: &str, kind: Kind) -> Node {
    let device = matches!(kind, Kind::Effect | Kind::Instrument).then(|| {
        PluginDevice::vst3(
            format!("{id}_instance"),
            "0123456789ABCDEF0123456789ABCDEF",
            Some(&"a".repeat(64)),
            false,
        )
        .unwrap()
    });
    Node {
        id: id.into(),
        name: id.into(),
        kind,
        device,
    }
}

fn edge(id: &str, from: &str, to: &str) -> Edge {
    Edge {
        id: id.into(),
        from: from.into(),
        to: to.into(),
    }
}

fn parallel() -> Network {
    Network {
        id: "rack".into(),
        source: "keys".into(),
        target: Some("bus".into()),
        nodes: vec![
            node("join", Kind::Merge),
            node("short", Kind::Effect),
            node("fork", Kind::Split),
            node("long", Kind::Effect),
        ],
        edges: vec![
            edge("start", "input", "fork"),
            edge("b", "fork", "short"),
            edge("a", "fork", "long"),
            edge("c", "short", "join"),
            edge("d", "long", "join"),
            edge("exit", "join", "output"),
        ],
        groups: vec![],
    }
}

fn remove(net: &Network) -> Network {
    Network {
        nodes: vec![],
        edges: vec![],
        groups: vec![],
        ..net.clone()
    }
}

fn instrument() -> Network {
    Network {
        nodes: vec![node("synth", Kind::Instrument)],
        edges: vec![
            edge("first", "input", "synth"),
            edge("last", "synth", "output"),
        ],
        ..remove(&parallel())
    }
}

#[test]
fn physical_branches_join_with_real_route_compensation() {
    let text = apply(SOURCE, &parallel())
        .replace("insert long 0", "insert long 31")
        .replace("insert short 0", "insert short 7");
    let p = parse(&text);
    let graph = p.routing().unwrap();
    let index = |id: &str| p.tracks.iter().position(|t| t.id == id).unwrap();
    let (fork, long, short, join) = (index("fork"), index("long"), index("short"), index("join"));
    assert_eq!(p.tracks.len(), 7);
    assert_eq!(graph.outputs[index("keys")], Some(fork));
    assert_eq!(graph.outputs[fork], Some(long));
    assert_eq!(graph.edges[fork][1].target, Some(short));
    assert!(graph.edges[fork].iter().all(|e| e.enabled));
    let send = &p.tracks[fork].sends[0];
    assert_eq!((&*send.id, &send.tap, send.gain_db), ("b", &Tap::Post, 0.));
    for i in [fork, short, long, join] {
        assert_eq!(p.tracks[i].gain_db, 0.);
    }
    for i in [long, short] {
        assert_eq!(graph.outputs[i], Some(join));
        assert_eq!(p.tracks[i].inserts[0].id, p.tracks[i].id);
        assert!(p.tracks[i].inserts[0].device.is_some());
    }
    assert_eq!(graph.edges[short][0].delay_frames, 24);
    assert_eq!(graph.edges[long][0].delay_frames, 0);
    assert_eq!(graph.timing[join].source_delay, 34);
    assert_eq!(graph.outputs[join], Some(index("bus")));
    assert_eq!(graph.latency_frames, 38);
}

#[test]
fn cascaded_networks_edit_and_detach_independently() {
    let upstream = parallel();
    let downstream = Network {
        id: "bus_chain".into(),
        source: "bus".into(),
        target: None,
        nodes: vec![node("final_eq", Kind::Effect)],
        edges: vec![
            edge("into_eq", "input", "final_eq"),
            edge("to_master", "final_eq", "output"),
        ],
        groups: vec![],
    };
    let first = apply(SOURCE, &upstream);
    let combined = apply(&first, &downstream);
    let p = parse(&combined);
    assert_eq!(
        find_track(&p, "bus").unwrap().output.as_deref(),
        Some("final_eq")
    );
    assert_eq!(find_track(&p, "final_eq").unwrap().output, None);
    assert_eq!(apply(&combined, &remove(&downstream)), first);
    assert_eq!(
        apply(&combined, &remove(&upstream)),
        apply(SOURCE, &downstream)
    );
    let mut bad = downstream.clone();
    bad.target = Some("keys".into());
    reject(&combined, &bad);
    bad.target = Some("fork".into());
    reject(&combined, &bad);
    bad.source = "keys".into();
    bad.target = None;
    reject(&first, &bad);
}

#[test]
fn replacing_one_branch_keeps_the_other_instance_and_its_user_data() {
    let mut net = parallel();
    let text = apply(SOURCE, &net)
        .replace(
            "insert long 0",
            "insert long 13 // untouched\n    mute true",
        )
        .replace("insert short 0", "insert short 0 // keep this note")
        .replace("send b post short 0", "send b post short -2.75");
    net.nodes[1] = node("alternate", Kind::Effect);
    net.edges[1].to = "alternate".into();
    net.edges[3].from = "alternate".into();
    let next = apply(&text, &net);
    assert!(next.contains("insert long 13 // untouched\n    mute true"));
    assert!(next.contains("// keep this note"));
    assert!(next.contains("send b post alternate -2.75"));
    assert!(!next.contains("short_instance"));
    let p = parse(&next);
    let devices: HashSet<_> = p
        .plugin_devices()
        .map(|(_, _, _, d)| d.instance_id.as_str())
        .collect();
    assert_eq!(
        devices,
        HashSet::from(["long_instance", "alternate_instance"])
    );
    reject(&next, &remove(&net));
}

#[test]
fn retained_ids_keep_hand_edits_comments_and_crlf_through_rewiring() {
    let mut net = parallel();
    let original = SOURCE.replace('\n', "\r\n");
    let text = apply(&original, &net)
        .replace("insert long 0", "insert  long  17// reserve")
        .replace("send b post short 0", "send  b post short\t-3.50 // blend")
        .replace(
            "track short \"short\"",
            "track short \"manual name\"\r\n    pan -0.5",
        )
        .replace("track long \"long\"", "track long \"long\"// strip")
        .replace("    gain 0", "    gain -0.5")
        .replacen(" on\r\n", " bypass// local\r\n", 1);
    assert_eq!(apply(&text, &net), text);
    net.nodes.reverse();
    net.edges.reverse();
    net.groups.push(Group {
        id: "pair".into(),
        name: "Pair".into(),
        nodes: vec!["short".into(), "long".into()],
    });
    let regrouped = apply(&text, &net);
    let physical = |s: &str| {
        s.split_inclusive('\n')
            .filter(|l| !l.starts_with(network::PREFIX))
            .collect::<String>()
    };
    assert_eq!(physical(&regrouped), physical(&text));
    net.nodes.iter_mut().find(|n| n.id == "long").unwrap().name = "L // \"one\"".into();
    for e in &mut net.edges {
        match e.id.as_str() {
            "a" => e.to = "short".into(),
            "b" => e.to = "long".into(),
            _ => (),
        }
    }
    let next = apply(&regrouped, &net);
    assert_eq!(network::read(&next).unwrap(), [net]);
    assert_eq!(
        physical(&next),
        physical(&text)
            .replace("send  b post short", "send  b post long")
            .replace("output long", "output short")
            .replace("track long \"long\"", r#"track long "L // \"one\"""#)
    );
    assert!(!next.replace("\r\n", "").contains('\n'));
}

#[test]
fn removal_restores_only_the_owned_rows_and_preserves_annotations() {
    let net = parallel();
    let text = apply(SOURCE, &net);
    assert_eq!(apply(&text, &remove(&net)), SOURCE);
    let annotated = text
        .replace(
            "track join \"join\"",
            "track join \"join\"// sum\n    // body",
        )
        .replace("insert short 0", "insert short 0 // slot")
        .replace(" on\n", " on // device\n");
    let next = apply(&annotated, &remove(&net));
    assert!(network::read(&next).unwrap().is_empty());
    assert_eq!(parse(&next).tracks.len(), 3);
    for comment in ["// sum", "// body", "// slot", "// device", "// original"] {
        assert!(next.contains(comment));
    }
    assert!(!next.contains("plugin_device"));
    reject(&next, &remove(&net));
}

#[test]
fn instrument_uses_source_notes_and_a_real_first_slot_without_stealing_a_device() {
    let mut net = instrument();
    let device = net.nodes[0].device.as_mut().unwrap();
    device.format = PluginFormat::Clap;
    device.class_id = "org.example // \"voice\"".into();
    let text = apply(SOURCE, &net);
    let p = parse(&text);
    assert_eq!(p.tracks.len(), 3);
    let keys = find_track(&p, "keys").unwrap();
    assert_eq!(keys.inserts[0].id, "synth");
    assert_eq!(keys.inserts[0].device, net.nodes[0].device);
    assert_eq!(keys.inserts[1].id, "buffer");
    assert_eq!(keys.clips[0].notes.len(), 1);
    assert_eq!(apply(&text, &remove(&net)), SOURCE);
    reject(&SOURCE.replace("buffer 3", "synth 3"), &net);
    reject(
        &SOURCE
            .replace("clip phrase 1:1 theme", "media_clip take 1:1 mic 0 1")
            .replace("finish", "media mic \"missing.mock\" 5\nfinish"),
        &net,
    );
    reject(
        &SOURCE.replace(
            "finish",
            "plugin_device existing keys buffer vst2 DEADBEEF - on\nfinish",
        ),
        &net,
    );
    reject(
        &SOURCE
            .replace(
                "track extra \"Other\"",
                "track extra \"Other\"\n    output keys",
            )
            .replace("    send parallel pre extra -9\n", ""),
        &net,
    );
}

#[test]
fn project_read_rejects_detached_routes_extra_inputs_and_rebound_devices() {
    let text = apply(SOURCE, &parallel());
    for (from, to) in [
        ("output   fork", "output   bus"),
        ("send b post short", "send b pre short"),
        ("send b post short", "send b post long"),
        ("output join", "output bus"),
        ("pan 0.4", "send leak pre long:long 0"),
        ("pan 0.4", "output short"),
        ("insert short 0", "insert stray 0\n    insert short 0"),
        ("plugin_device long_instance", "plugin_device impostor"),
        ("vst3 01234567", "vst3 11234567"),
    ] {
        let broken = text.replace(from, to);
        assert_ne!(broken, text);
        assert!(parse_with_id(&broken, "test").is_err(), "{to}");
    }
    let text = apply(SOURCE, &instrument());
    for extra in ["send aux synth:1 extra 0", "insert before 0"] {
        let broken = text.replace("insert synth 0", &format!("{extra}\n    insert synth 0"));
        assert!(parse_with_id(&broken, "test").is_err());
    }
    let key = text.replace(
        "finish",
        "track side \"Key\"\n    send key pre keys:synth 0\nend\nfinish",
    );
    assert!(parse_with_id(&key, "test").is_err());
}

#[test]
fn occupied_ids_feedback_and_frozen_material_fail_as_one_edit() {
    let net = parallel();
    for source in [
        SOURCE.replace("finish", "track long \"Existing\"\nend\nfinish"),
        SOURCE.replace("1:1 theme", "1:1 theme uid long:old"),
        SOURCE.replace(
            "finish",
            "plugin_device long_instance keys buffer vst2 DEADBEEF - on\nfinish",
        ),
        SOURCE
            .replace("insert tail 4", "insert tail 4\n    output keys")
            .replace("output   bus", "output   @master"),
        SOURCE
            .replace(
                "clip phrase",
                "media_clip take 1:1 mic 0 1\n    frozen_clip phrase",
            )
            .replace("finish", "media mic \"missing.mock\" 5\nfinish"),
    ] {
        reject(&source, &net);
    }
    let mut bad = net.clone();
    bad.nodes[1].device.as_mut().unwrap().fingerprint = None;
    reject(SOURCE, &bad);
    let mut bad = net.clone();
    bad.target = Some("missing".into());
    reject(SOURCE, &bad);
    let mut bad = net.clone();
    bad.edges.pop();
    reject(SOURCE, &bad);
    let text = apply(SOURCE, &net);
    let mut wrong = remove(&net);
    wrong.source = "extra".into();
    reject(&text, &wrong);
    assert_eq!(apply(&text, &remove(&net)), SOURCE);
}

#[test]
fn deletion_cannot_drop_user_rows_curves_or_instrument_references() {
    let net = parallel();
    let text = apply(SOURCE, &net);
    for data in [
        "clip take 1:1 theme",
        "point gain fade 0 -6 linear",
        "key 50 name \"Hit\"",
        "pan -0.5",
    ] {
        let edited = text.replace("insert short 0", &format!("insert short 0\n    {data}"));
        reject(&edited, &remove(&net));
    }
    for target in ["track:short:gain", "plugin:short_instance:vst3_0"] {
        let curve = format!(
            "curve_source shape 1\ncurve_point shape p 0 0 linear\ncurve_instance lane shape 0 1 {target} range 0 1\nfinish"
        );
        reject(&text.replace("finish", &curve), &remove(&net));
    }
    let net = instrument();
    let text = apply(SOURCE, &net);
    for reference in [
        "instrument_key synth_instance 60 name \"Middle\"",
        "instrument_part main synth_instance keys 1 1 \"Main\"",
    ] {
        reject(
            &text.replace("finish", &format!("{reference}\nfinish")),
            &remove(&net),
        );
    }
}

#[test]
fn checkpoints_survive_removal_and_cannot_be_rebound_or_claimed() {
    let mut net = instrument();
    let state = format!(
        "plugin_state synth_instance vst3_0123456789ABCDEF0123456789ABCDEF 1 sha256:1:{} // saved\nfinish",
        "b".repeat(64)
    );
    let unplaced = SOURCE.replace("finish", &state);
    reject(&unplaced, &net);
    let text = apply(SOURCE, &net).replace("finish", &state);
    net.nodes[0].device.as_mut().unwrap().bypassed = true;
    let bypassed = apply(&text, &net);
    assert!(bypassed.contains(" bypass\n"));
    assert!(bypassed.contains(&state));
    net.nodes[0].device.as_mut().unwrap().fingerprint = Some("c".repeat(64));
    reject(&bypassed, &net);
    assert_eq!(apply(&bypassed, &remove(&net)), unplaced);
}

#[test]
fn deleting_track_preserves_an_interleaved_network_owned_by_another_track() {
    let graph = parallel();
    let text = apply(SOURCE, &graph);
    let marker = text
        .lines()
        .find(|s| s.starts_with(network::PREFIX))
        .unwrap();
    let source = text.replace(marker, &format!(
        "track spare \"Spare\"\n  {marker}  \n  insert slot 0\nend\nplugin_device fx spare slot vst2 deadbeef - on"
    ));
    let request = serde_json::json!({"revision":1,"action":"delete","track":"spare"});
    let result = crate::edit::track(
        &parse(&source),
        &source,
        serde_json::from_value(request).unwrap(),
    )
    .unwrap();
    assert_eq!(
        result.source,
        text.replace(marker, &format!("  {marker}  "))
    );
    assert_eq!(network::read(&result.source).unwrap(), [graph]);
    parse(&result.source);
}

#[test]
fn vca_dissolve_retains_interleaved_network_bytes_and_undo_restores_every_line() {
    use crate::session::Session;
    use serde_json::{Value, json};
    let network = parallel();
    let text = apply(SOURCE, &network);
    let marker = text
        .lines()
        .find(|s| s.starts_with(network::PREFIX))
        .unwrap();
    let annotation = format!("  {marker}  ");
    let before = text.replace(marker, &format!(
        "vca g \"Kit\" -3 active live\n  member keys\n{annotation}\n  point gain fade 1 -2 hold\nend"
    )).replace('\n', "\r\n");
    let expected = text.replace(marker, &annotation).replace('\n', "\r\n");
    let p = parse(&before);
    let edit = crate::edit::vca::edit(
        &p,
        &before,
        crate::model::vca::VcaEdit::Delete { id: "g".into() },
    )
    .unwrap();
    assert_eq!(edit.source, expected);
    assert_eq!(network::read(&expected).unwrap(), [network]);
    assert!(parse(&expected).vcas.is_empty());
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("mix.velto");
    std::fs::write(&path, &before).unwrap();
    let mut session = Session::open(path.clone(), dir.path().join("settings.json"));
    let mut run = |request: Value| {
        let result: Value = serde_json::from_str(&session.dispatch_from(
            0,
            serde_json::from_value(request).unwrap(),
            "client",
        ))
        .unwrap();
        assert_eq!(result["ok"], true, "{result}");
        result["result"]["revision"].clone()
    };
    let rev = run(json!({"op":"source"}));
    let rev = run(json!({"op":"edit_vca","revision":rev,"action":"delete","id":"g"}));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), expected);
    run(json!({"op":"undo","revision":rev}));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), before);
}
