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
