use super::*;
use crate::routing::{MAX_SENDS, Tap};

fn node(id: &str, kind: Kind) -> Node {
    let device = matches!(kind, Kind::Instrument | Kind::Effect).then(|| {
        let (format, class) = match id {
            "drive" => (PluginFormat::Vst2, "deadbeef"),
            "clean" => (PluginFormat::Clap, r#"org.test."Clean" // DI"#),
            _ => (PluginFormat::Vst3, "0123456789abcdef0123456789abcdef"),
        };
        PluginDevice::new(
            format,
            format!("unit_{id}"),
            class,
            Some(&"ab".repeat(32)),
            id == "clean",
        )
        .unwrap()
    });
    Node {
        id: id.into(),
        name: format!("Stage {id}"),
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

fn guitar() -> Network {
    Network {
        id: "electric".into(),
        source: "guitar".into(),
        target: Some("band".into()),
        nodes: vec![
            node("drive", Kind::Effect),
            node("clean", Kind::Effect),
            node("mix", Kind::Merge),
            node("split", Kind::Split),
            node("echo", Kind::Effect),
            node("room", Kind::Effect),
            node("wet", Kind::Split),
            node("return", Kind::Merge),
        ],
        edges: vec![
            edge("entry", INPUT, "split"),
            edge("parallel", "split", "clean"),
            edge("amp", "split", "drive"),
            edge("space", "drive", "wet"),
            edge("verb", "wet", "room"),
            edge("slap", "wet", "echo"),
            edge("tap", "echo", "return"),
            edge("tail", "room", "return"),
            edge("sum", "return", "mix"),
            edge("direct", "clean", "mix"),
            edge("exit", "mix", OUTPUT),
        ],
        groups: vec![
            Group {
                id: "ambience".into(),
                name: r#"Space // "Wide" \ A"#.into(),
                nodes: ["wet", "room", "echo", "return"].map(str::to_owned).into(),
            },
            Group {
                id: "tone".into(),
                name: "Amp".into(),
                nodes: vec!["drive".into()],
            },
        ],
    }
}

fn declaration(network: &Network) -> String {
    format!("{PREFIX}{}", serde_json::to_string(network).unwrap())
}

#[test]
fn electric_guitar_splits_and_merges_plan_stable_tracks_and_post_sends() {
    let mut network = guitar();
    let plan = network.plan().unwrap();
    let ids: Vec<_> = plan.iter().map(|row| row.id.as_str()).collect();
    assert_eq!(
        ids,
        [
            "guitar", "split", "clean", "drive", "wet", "echo", "room", "return", "mix"
        ]
    );
    assert_eq!(plan[0].output.as_deref(), Some("split"));
    assert!(plan[0].inserts.is_empty());
    for (i, main, branch, dest) in [
        (1, "drive", "parallel", "clean"),
        (4, "echo", "verb", "room"),
    ] {
        assert_eq!(plan[i].output.as_deref(), Some(main));
        assert!(plan[i].inserts.is_empty());
        assert_eq!(
            plan[i].sends,
            [SendRoute {
                id: branch.into(),
                tap: Tap::Post,
                target: dest.into(),
                gain_db: 0.0
            }]
        );
    }
    for (i, target) in [(2, "mix"), (3, "wet"), (5, "return"), (6, "return")] {
        let row = &plan[i];
        let node = network.nodes.iter().find(|node| node.id == row.id).unwrap();
        assert_eq!(
            row.inserts,
            [Insert {
                id: row.id.clone(),
                latency_frames: 0,
                device: node.device.clone()
            }]
        );
        assert_eq!(row.output.as_deref(), Some(target));
        assert!(row.sends.is_empty());
    }
    assert_eq!(plan[7].output.as_deref(), Some("mix"));
    assert_eq!(plan[8].output.as_deref(), Some("band"));
    network.nodes.reverse();
    network.edges.reverse();
    assert_eq!(network.plan().unwrap(), plan);
}

#[test]
fn instrument_uses_the_first_source_slot_and_removal_restores_the_destination() {
    let mut network = guitar();
    network.target = None;
    network.nodes.push(node("synth", Kind::Instrument));
    network.edges[0].to = "synth".into();
    network.edges.push(edge("audio", "synth", "split"));
    let plan = network.plan().unwrap();
    assert_eq!(plan.len(), network.nodes.len());
    assert_eq!(plan[0].id, "guitar");
    assert_eq!(plan[0].inserts[0].id, "synth");
    assert_eq!(
        plan[0].inserts[0].device,
        network.nodes.last().unwrap().device
    );
    assert_eq!(plan[0].output.as_deref(), Some("split"));
    assert!(plan.last().unwrap().output.is_none());

    network.nodes.retain(|node| node.kind == Kind::Instrument);
    network.edges = vec![edge("start", INPUT, "synth"), edge("end", "synth", OUTPUT)];
    network.groups.clear();
    let plan = network.plan().unwrap();
    assert_eq!(plan.len(), 1);
    assert!(plan[0].output.is_none());
    network.nodes.clear();
    assert!(network.validate().is_err());
    network.edges.clear();
    network.target = Some("bus".into());
    assert_eq!(
        network.plan().unwrap(),
        [PlannedTrack {
            id: "guitar".into(),
            output: Some("bus".into()),
            inserts: vec![],
            sends: vec![],
        }]
    );
    assert!(read(&declaration(&network)).is_err());
    assert!(network.instantiate("copy", "bass", None).is_err());
}

#[test]
fn template_rekeys_every_reference_and_retains_labels_pins_bypass_and_main_branch() {
    let mut network = guitar();
    let copy = network.instantiate("second", "lead", None).unwrap();
    assert_eq!(copy, network.instantiate("second", "lead", None).unwrap());
    assert_eq!(copy.id, "second");
    assert_eq!(copy.source, "lead");
    assert_eq!(copy.target, None);
    let reserved: BTreeSet<_> = network.owned_ids().collect();
    assert!(copy.owned_ids().all(|id| !reserved.contains(id)));
    let remap: BTreeMap<_, _> = network
        .nodes
        .iter()
        .zip(&copy.nodes)
        .map(|(a, b)| (a.id.as_str(), b.id.as_str()))
        .collect();
    for (original, new) in network.nodes.iter().zip(&copy.nodes) {
        assert_eq!(original.name, new.name);
        assert_eq!(original.kind, new.kind);
        let mut expected = original.device.clone();
        if let Some(device) = &mut expected {
            device.instance_id = new.device.as_ref().unwrap().instance_id.clone();
        }
        assert_eq!(expected, new.device);
    }
    for (original, new) in network.edges.iter().zip(&copy.edges) {
        assert_eq!(
            remap.get(original.from.as_str()).copied().unwrap_or(INPUT),
            new.from
        );
        assert_eq!(
            remap.get(original.to.as_str()).copied().unwrap_or(OUTPUT),
            new.to
        );
    }
    for (original, new) in network.groups.iter().zip(&copy.groups) {
        assert_eq!(original.name, new.name);
        assert_eq!(
            original
                .nodes
                .iter()
                .map(|id| remap[id.as_str()])
                .collect::<Vec<_>>(),
            new.nodes
        );
    }
    let plan = copy.plan().unwrap();
    let split = plan
        .iter()
        .find(|track| track.id == remap["split"])
        .unwrap();
    assert_eq!(split.output.as_deref(), Some(remap["drive"]));
    assert_eq!(split.sends[0].target, remap["clean"]);
    network.nodes.reverse();
    network.edges.reverse();
    network.groups.reverse();
    assert_eq!(
        network
            .instantiate("second", "lead", None)
            .unwrap()
            .plan()
            .unwrap(),
        plan
    );
}

#[test]
fn template_avoids_collisions_and_rejects_invalid_inputs() {
    let mut network = guitar();
    let first = network.instantiate("copy", "lead", None).unwrap();
    network.groups[0].id = first.edges[2].id.clone();
    let copy = network
        .instantiate("copy", &first.nodes[0].id, Some("band"))
        .unwrap();
    assert!(
        copy.owned_ids()
            .all(|id| id != network.groups[0].id && id != first.nodes[0].id)
    );
    let long = "a".repeat(crate::MAX_ID_BYTES);
    assert!(network.instantiate(&long, "lead", None).is_ok());
    for bad in [
        "electric",
        "drive",
        "amp",
        "unit_echo",
        "9bad",
        "",
        "id:slot",
    ] {
        assert!(network.instantiate(bad, "lead", None).is_err());
    }
    assert!(network.instantiate("copy", "lead", Some("lead")).is_err());
    network.edges[0].to = "missing".into();
    assert!(network.instantiate("copy", "lead", None).is_err());
}

#[test]
fn source_order_does_not_determine_dependencies_or_authorize_duplicates() {
    let network = guitar();
    let bus = network.instantiate("bus_fx", "band", None).unwrap();
    let other = network
        .instantiate("other_fx", "bass", Some("band"))
        .unwrap();
    let source = format!(
        "\u{feff}  {}\r\n// {}\r\n\t{}\n{}\nfinish",
        declaration(&bus),
        PREFIX,
        declaration(&other),
        declaration(&network)
    );
    assert_eq!(
        read(&source).unwrap(),
        [bus.clone(), other.clone(), network.clone()]
    );
    let conflict = |new: &Network| read(&format!("{source}\n{}", declaration(new))).is_err();
    let mut added = network.instantiate("extra", "synth", None).unwrap();
    assert!(!conflict(&added));
    added.source = "bass".into();
    assert!(conflict(&added));
    added.source = "drive".into();
    assert!(conflict(&added));
    added.source = "synth".into();
    added.target = Some("room".into());
    assert!(conflict(&added));
    added.target = None;
    added.groups[0].id = "tone".into();
    assert!(conflict(&added));
    added.groups[0].id = "extra_group".into();
    added.nodes[0].device.as_mut().unwrap().instance_id = "unit_drive".into();
    assert!(conflict(&added));
    let mut cycle = bus;
    cycle.target = Some("guitar".into());
    assert!(
        read(&format!(
            "{}\n{}",
            declaration(&network),
            declaration(&cycle)
        ))
        .unwrap_err()
        .contains("cycle")
    );
}

#[test]
fn source_rejects_unknown_fields_and_malformed_or_oversized_declarations() {
    let valid = declaration(&guitar());
    assert!(valid.contains(r#""kind":"split""#));
    assert_eq!(read(&valid).unwrap(), [guitar()]);
    for key in ["source", "kind", "fingerprint", "from", "groups", "name"] {
        let forged = valid.replace(
            &format!(r#""{key}":"#),
            &format!(r#""path":"unsafe","{key}":"#),
        );
        assert!(read(&forged).is_err(), "{key}");
    }
    for bad in [
        PREFIX.trim_end().to_owned(),
        format!("{}\t{{}}", PREFIX.trim_end()),
        format!("{PREFIX}[]"),
        format!("{PREFIX}{{"),
        format!("{valid} trailing"),
        valid.replacen(r#""id":"electric""#, r#""id":"electric","id":"other""#, 1),
        format!("{}{valid}", " ".repeat(MAX_LINE)),
    ] {
        assert!(
            read(&format!("title\n{bad}"))
                .unwrap_err()
                .contains("Line 2")
        );
    }
    assert!(read(&" ".repeat(MAX_BYTES + 1)).is_err());
}

#[test]
fn rejects_wrong_degrees_feedback_empty_branches_and_unowned_ports() {
    let invalid = |edit: fn(&mut Network)| {
        let mut network = guitar();
        edit(&mut network);
        assert!(network.plan().is_err());
    };
    invalid(|n| n.edges[0].from = OUTPUT.into());
    invalid(|n| n.edges[0].to = INPUT.into());
    invalid(|n| n.edges[1].to = "split".into());
    invalid(|n| n.edges[1].to = "missing".into());
    invalid(|n| n.edges[1].to = "clean:slot".into());
    invalid(|n| n.edges.push(edge("extra", "echo", "return")));
    invalid(|n| n.edges.push(edge("empty", "split", "mix")));
    invalid(|n| n.edges.push(edge("extra", INPUT, "echo")));
    invalid(|n| n.edges.push(edge("extra", "clean", OUTPUT)));
    invalid(|n| n.edges.push(edge("extra", "clean", "return")));
    invalid(|n| n.nodes[0].kind = Kind::Instrument);
    invalid(|n| n.nodes[2].kind = Kind::Split);
    invalid(|n| n.nodes[3].kind = Kind::Merge);
    let mut network = guitar();
    network
        .nodes
        .extend([node("one", Kind::Effect), node("two", Kind::Effect)]);
    network
        .edges
        .extend([edge("back", "one", "two"), edge("forth", "two", "one")]);
    assert!(network.validate().unwrap_err().contains("cycle"));
}

#[test]
fn rejects_forged_plugins_ambiguous_ids_and_unsafe_labels() {
    let invalid = |edit: fn(&mut Network)| {
        let mut network = guitar();
        edit(&mut network);
        assert!(network.validate().is_err());
    };
    invalid(|n| n.id = "unit_drive".into());
    invalid(|n| n.target = Some("guitar".into()));
    invalid(|n| n.source = "room".into());
    invalid(|n| n.nodes[0].id = INPUT.into());
    invalid(|n| n.nodes[0].id = "room".into());
    invalid(|n| n.edges[0].id = "parallel".into());
    invalid(|n| n.groups[0].id = "entry".into());
    invalid(|n| n.groups[0].nodes.clear());
    invalid(|n| n.groups[0].nodes.push("drive".into()));
    invalid(|n| n.groups[0].nodes.push("echo".into()));
    invalid(|n| n.groups[0].nodes.push(INPUT.into()));
    invalid(|n| n.groups[0].nodes.push("foreign".into()));
    invalid(|n| n.nodes[0].device = None);
    invalid(|n| n.nodes[3].device = node("extra", Kind::Effect).device);
    invalid(|n| n.nodes[0].device.as_mut().unwrap().instance_id = "unit_clean".into());
    invalid(|n| n.nodes[0].device.as_mut().unwrap().fingerprint = None);
    invalid(|n| n.nodes[0].device.as_mut().unwrap().fingerprint = Some("bad".into()));
    invalid(|n| n.nodes[0].device.as_mut().unwrap().class_id = "00000000".into());
    invalid(|n| n.nodes[0].device.as_mut().unwrap().class_id = "deadbeef".into());
    invalid(|n| n.nodes[1].device.as_mut().unwrap().class_id = "fx\u{2028}next".into());
    for name in [
        "",
        "   ",
        "x\rfinish",
        "x\nfinish",
        "a\u{202e}b",
        &"x".repeat(257),
    ] {
        let mut network = guitar();
        network.nodes[0].name = name.into();
        assert!(network.validate().is_err());
        network.nodes[0].name = "Amp".into();
        network.groups[0].name = name.into();
        assert!(network.validate().is_err());
    }
}

#[test]
fn limits_cover_physical_sends_and_encoded_size_even_for_in_memory_edits() {
    let mut network = guitar();
    network.groups.clear();
    network.nodes = vec![node("fork", Kind::Split), node("join", Kind::Merge)];
    network.edges = vec![edge("entry", INPUT, "fork"), edge("exit", "join", OUTPUT)];
    for i in 0..=MAX_SENDS + 1 {
        let id = format!("effect_{i}");
        network.nodes.push(node(&id, Kind::Effect));
        network.edges.push(edge(&format!("a{i}"), "fork", &id));
        network.edges.push(edge(&format!("b{i}"), &id, "join"));
        if i == MAX_SENDS {
            assert_eq!(network.plan().unwrap()[1].sends.len(), MAX_SENDS);
        }
    }
    assert!(network.validate().is_err());
    network.nodes.pop();
    network.edges.pop();
    network.edges.pop();
    for node in &mut network.nodes {
        node.name = "\\".repeat(256);
        if let Some(device) = &mut node.device {
            device.format = PluginFormat::Clap;
            device.class_id = "x".repeat(256);
        }
    }
    assert!(declaration(&network).len() > MAX_LINE);
    assert!(network.validate().unwrap_err().contains("16 KiB"));
    let mut too_many = guitar();
    too_many
        .nodes
        .resize(MAX_NODES + 1, node("another", Kind::Effect));
    assert!(too_many.validate().is_err());
    let mut too_many = guitar();
    too_many
        .edges
        .resize(MAX_EDGES + 1, edge("another", INPUT, "mix"));
    assert!(too_many.validate().is_err());
    let mut too_many = guitar();
    let group = too_many.groups[0].clone();
    too_many.groups.resize(MAX_GROUPS + 1, group);
    assert!(too_many.validate().is_err());
}
