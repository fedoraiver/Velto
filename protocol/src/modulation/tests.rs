use super::*;
use crate::parameters::ParameterValue;
use serde_json::json;

fn project() -> Project {
    let track = |id: &str, output: Option<&str>| {
        json!({
            "id":id,"name":id,"color":[10,20,30],"sound":"sine","gain_db":-6,
            "pan":0,"mute":false,"solo":false,"output":output,"clips":[],"line":1
        })
    };
    serde_json::from_value(json!({
        "id":"test","id_persisted":false,"title":"Modulation","tempo":120,
        "meter":[4,4],"bars":1,"sections":[],
        "tracks":[track("bus",None),track("kick",Some("bus")),track("keys",None)]
    }))
    .unwrap()
}

fn patch() -> Modulation {
    serde_json::from_value(json!({
        "nodes":[
            {"id":"osc","source":{"kind":"lfo","rate_hz":2,"amplitude":0.5,"phase":0,"waveform":"sine"}},
            {"id":"env","source":{"kind":"envelope","track":"kick","tap":"pre","attack_ms":0,"release_ms":100,"sensitivity":1}}
        ],
        "connections":[
            {"id":"speed","source":"env","target":"modulator:osc:rate_hz","depth":3,"inverted":false,"bypass":false},
            {"id":"motion","source":"osc","target":"track:keys:pan","depth":0.5,"inverted":true,"bypass":false}
        ]
    })).unwrap()
}

#[test]
fn modulation_orders_detectors_before_controlled_faders_and_rejects_feedback() {
    let p = project();
    let mut graph = patch();
    let plan = graph.plan(&p).unwrap();
    assert_eq!(
        plan.levels[0].steps,
        [Step::Node(1), Step::Node(0), Step::Fader(2)]
    );
    graph.connections[1].target = "track:kick:gain".into();
    assert!(graph.plan(&p).is_ok());
    graph
        .set_parameter("modulator:env:tap", ParameterValue::Text("post".into()))
        .unwrap();
    assert_eq!(graph.plan(&p).unwrap_err(), FEEDBACK);
    graph.connections[1].target = "modulator:env:sensitivity".into();
    graph.connections[1].bypass = true;
    assert_eq!(graph.plan(&p).unwrap_err(), FEEDBACK);
    if let Source::Envelope { track, tap, .. } = &mut graph.nodes[1].source {
        *track = "bus".into();
        *tap = Tap::Pre;
    }
    graph.connections[1].target = "track:kick:pan".into();
    assert_eq!(graph.plan(&p).unwrap_err(), FEEDBACK);
}

#[test]
fn modulation_parameter_catalog_addresses_and_rejects_invalid_edits() {
    let mut graph = patch();
    graph
        .set_parameter("modulator:osc:rate_hz", ParameterValue::Integer(4))
        .unwrap();
    graph
        .set_parameter("modulation:motion:bypass", ParameterValue::Switch(true))
        .unwrap();
    let rows = graph.parameters();
    let rate = rows
        .iter()
        .find(|v| v["address"] == "modulator:osc:rate_hz")
        .unwrap();
    assert_eq!(rate["value"], json!(4.0));
    assert_eq!(rate["unit"], "Hz");
    assert_eq!(rate["provider"], "modulation");
    assert_eq!(graph.connections[1].amount(), 0.);
    let before = graph.clone();
    for (address, value) in [
        ("modulator:osc:id", ParameterValue::Text("new".into())),
        ("modulator:osc:rate_hz", ParameterValue::Number(f64::NAN)),
        ("modulation:motion:depth", ParameterValue::Number(3.)),
        ("modulation:motion:bypass", ParameterValue::Integer(1)),
        (
            "modulator:osc:waveform",
            ParameterValue::Text("invalid".into()),
        ),
    ] {
        assert!(graph.set_parameter(address, value).is_err());
    }
    assert_eq!(graph, before);
}

#[test]
fn modulation_rejects_unknown_duplicate_or_unbounded_connections() {
    let p = project();
    let mut graph = patch();
    for address in [
        "track:keys:mute",
        "track:missing:gain",
        "modulator:env:rate_hz",
        "plugin:x:y",
    ] {
        graph.connections[1].target = address.into();
        assert!(graph.plan(&p).is_err());
    }
    let mut graph = patch();
    graph.connections.push(graph.connections[0].clone());
    graph.connections[2].id = "duplicate".into();
    assert!(graph.plan(&p).is_err());
    graph.connections[2].target = "track:keys:pan".into();
    graph.connections[2].depth = 0.2;
    assert!(graph.plan(&p).is_ok());
    graph.nodes.resize(MAX_NODES + 1, graph.nodes[0].clone());
    assert!(graph.plan(&p).unwrap_err().contains("16 modulators"));
}

fn insert(id: &str, latency_frames: usize) -> crate::routing::Insert {
    crate::routing::Insert {
        id: id.into(),
        latency_frames,
        device: None,
    }
}

#[test]
fn modulation_delay_follows_each_strip_and_counts_against_the_route_budget() {
    let mut p = project();
    p.modulation = patch();
    p.modulation.nodes.truncate(1);
    p.modulation.connections.remove(0);
    let mut wire = p.modulation.connections[0].clone();
    wire.id = "parallel".into();
    wire.target = "track:kick:pan".into();
    p.modulation.connections.push(wire);
    p.tracks[1].inserts.push(insert("delay", 1440));
    let route = p.routing().unwrap();
    assert_eq!(route.modulation_delay(0), 0);
    assert_eq!(route.modulation_delay(1), 1440);
    assert_eq!(route.edges[2][0].delay_frames, 1440);
    assert_eq!(route.latency_frames, 1440);
    // One long path and 32 independent LFO cables exceed the total delay limit.
    p.tracks[1].inserts = (0..4).map(|i| insert(&format!("i{i}"), 16384)).collect();
    p.modulation.connections.clear();
    let node = p.modulation.nodes[0].clone();
    p.modulation.nodes.clear();
    for i in 0..MAX_NODES {
        let id = format!("n{i}");
        p.modulation.nodes.push(Node {
            id: id.clone(),
            ..node.clone()
        });
        for param in ["gain", "pan"] {
            p.modulation.connections.push(Connection {
                id: format!("link{i}_{param}"),
                source: id.clone(),
                target: format!("track:kick:{param}"),
                depth: 0.5,
                inverted: false,
                bypass: false,
            });
        }
    }
    assert!(p.routing().unwrap_err().1.contains("delay budget"));
    for wire in &mut p.modulation.connections {
        wire.bypass = true;
    }
    assert_eq!(p.routing().unwrap().latency_frames, 65536);
}

#[test]
fn modulation_stem_requires_only_live_detector_dependencies_and_preserves_pre_timing() {
    let mut p = project();
    p.modulation = patch();
    if let Source::Envelope { track, .. } = &mut p.modulation.nodes[1].source {
        *track = "bus".into();
    }
    let mut unrelated = p.tracks[2].clone();
    unrelated.id = "unused".into();
    unrelated.inserts.push(insert("extra", 0));
    p.tracks.push(unrelated);
    p.tracks[1].inserts.push(insert("upstream", 480));
    p.tracks[0].inserts.push(insert("analysis", 960));
    p.tracks[2].inserts.push(insert("local", 120));
    p.tracks[2].sends.push(crate::routing::SendRoute {
        id: "before".into(),
        tap: crate::routing::Tap::Pre,
        target: "unused".into(),
        gain_db: 0.,
    });
    let full = p.routing().unwrap();
    assert_eq!(full.timing[2].inserts[0].arrival, 0);
    assert_eq!(full.timing[2].fader_delay, 1320);
    assert_eq!(full.timing[2].output_latency, 1440);
    assert_eq!(full.timing[3].source_delay, 120);
    assert_eq!(full.modulator_latency(0), 1440);
    for through_master in [false, true] {
        let mut route = p.routing().unwrap();
        route.isolate(&p.tracks, 2, through_master);
        assert_eq!(route.channels, [false, false, true, through_master]);
        assert_eq!(route.sources, [true, true, true, false]);
        assert_eq!(route.required, [true, true, true, through_master]);
        assert_eq!(
            route.required_inserts,
            [1, 1, 1, usize::from(through_master)]
        );
        assert!(!route.edges[0][0].enabled);
        assert!(route.edges[1][0].enabled);
        // A pre-only stem cannot acquire the post-fader detector's slots.
        let mut pre = p.routing().unwrap();
        pre.isolate(&p.tracks, 3, through_master);
        assert_eq!(pre.required, [false, false, true, true]);
        assert_eq!(pre.required_inserts, [0, 0, 1, 1]);
    }
    p.modulation.connections[0].bypass = true;
    let mut bypass = p.routing().unwrap();
    bypass.isolate(&p.tracks, 2, false);
    assert_eq!(bypass.required, [false, false, true, false]);
    assert_eq!(bypass.required_inserts, [0, 0, 1, 0]);
    assert_eq!(bypass.latency_frames, 120);
}

#[test]
fn modulation_bypassed_send_cycle_and_connection_limit_are_validated_before_routing() {
    let mut p = project();
    p.modulation = patch();
    p.tracks[2].sends.push(crate::routing::SendRoute {
        id: "return".into(),
        tap: crate::routing::Tap::Post,
        target: "kick".into(),
        gain_db: 0.,
    });
    p.modulation.connections[1].bypass = true;
    assert_eq!(p.routing().unwrap_err().1, FEEDBACK);
    let wire = p.modulation.connections[0].clone();
    p.modulation.connections.resize(MAX_CONNECTIONS + 1, wire);
    assert!(
        p.routing()
            .unwrap_err()
            .1
            .contains("48 modulation connections")
    );
}
