use super::*;
use serde_json::json;

fn project() -> Project {
    let track = |id: &str| {
        json!({"id":id,"line":1,"name":id,"color":[0,0,0],"sound":"sine","gain_db":0,
            "pan":0,"solo":false,"mute":false,"clips":[]})
    };
    let mut p: Project = serde_json::from_value(json!({
        "id":"p","id_persisted":true,"title":"Routing","tempo":120,"meter":[4,4],
        "bars":1,"sections":[],"tracks":[track("key"),track("keys"),track("bus"),track("main")]
    }))
    .unwrap();
    let slot = |id: &str, latency_frames| Insert {
        id: id.into(),
        latency_frames,
        device: None,
    };
    p.tracks[0].inserts.push(slot("lookahead", 13));
    p.tracks[0].sends.push(SendRoute {
        id: "side".into(),
        tap: Tap::Pre,
        target: "keys:slot:7".into(),
        gain_db: 0.,
    });
    p.tracks[1].inserts = vec![slot("slot", 7), slot("later", 11)];
    p.tracks[1].inserts[0].device = Some(
        crate::plugins::PluginDevice::new(
            crate::plugins::PluginFormat::Vst2,
            "rack".into(),
            "DEADBEEF",
            None,
            false,
        )
        .unwrap(),
    );
    p.tracks[1].sends.push(SendRoute {
        id: "out".into(),
        tap: Tap::parse("slot:16").unwrap(),
        target: "bus".into(),
        gain_db: 0.,
    });
    p.tracks[3].inserts.push(slot("delay", 3));
    p.tracks[3].output = Some("keys".into());
    p
}

#[test]
fn vst2_sidechains_and_outputs_share_the_insert_clock() {
    let mut p = project();
    let mut route = p.routing().unwrap();
    let timing = &route.timing[1];
    let slot = &timing.inserts[0];
    assert_eq!((slot.input_mask, slot.output_mask), (1 << 7, 1 << 16));
    assert_eq!(
        (timing.source_delay, slot.main_delay, slot.arrival),
        (3, 10, 13)
    );
    assert_eq!(route.edges[0][1].input_bus, 7);
    assert_eq!(route.edges[1][1].output_bus, Some((0, 16)));
    assert_eq!(route.timing[2].source_delay, 20);
    assert_eq!(route.edges[2][0].delay_frames, 11);
    assert_eq!(route.latency_frames, 31);
    route.isolate(&p.tracks, 2, false);
    assert_eq!(route.required_inserts, [1, 1, 0, 1]);
    assert!(route.edges[0][1].enabled && !route.edges[0][0].enabled);
    assert_eq!(route.latency_frames, 20);

    p.tracks[0].mute = true;
    let muted = p.routing().unwrap();
    assert!(!muted.edges[0][1].enabled);
    assert_eq!(muted.timing[1].inserts[0].input_mask, 1 << 7);
    assert_eq!(muted.latency_frames, 31);
    p.tracks[0].mute = false;
    p.tracks[1].inserts[0].device.as_mut().unwrap().bypassed = true;
    let bypassed = p.routing().unwrap();
    assert!(!bypassed.edges[0][1].enabled && !bypassed.edges[1][1].enabled);

    p.tracks[1].inserts[0].device.as_mut().unwrap().bypassed = false;
    p.tracks[0].sends.clear();
    p.tracks[1].sends.clear();
    p.tracks[3].output = None;
    let disconnected = p.routing().unwrap();
    let slot = &disconnected.timing[1].inserts[0];
    assert_eq!((slot.input_mask, slot.output_mask, slot.arrival), (0, 0, 0));
}

#[test]
fn vst2_routes_keep_canonical_bus_limits_and_cycle_checks() {
    let mut p = project();
    for bus in 1..AUX_OUTPUT_BUSES {
        p.tracks[1].sends.push(SendRoute {
            id: format!("out{bus}"),
            tap: Tap::Output {
                insert: "slot".into(),
                bus,
            },
            target: "bus".into(),
            gain_db: 0.,
        });
    }
    for (target, bus) in [
        ("keys:slot", 1),
        ("keys:slot:1", 1),
        ("keys:slot:2", 2),
        ("keys:slot:3", 3),
        ("keys:slot:4", 4),
        ("keys:slot:7", 7),
    ] {
        p.tracks[0].sends[0].target = target.into();
        let route = p.routing().unwrap();
        assert_eq!(route.timing[1].inserts[0].input_mask, 1 << bus);
        assert_eq!(route.timing[1].inserts[0].output_mask, 0x1fffe);
    }
    for bus in ["", "0", "01", "+1", "-1", "8", "1:2"] {
        p.tracks[0].sends[0].target = format!("keys:slot:{bus}");
        assert!(p.routing().unwrap_err().1.contains("input index"));
    }
    p.tracks[0].sends[0].target = "keys:slot".into();
    p.tracks[2].output = Some("key".into());
    assert!(p.routing().unwrap_err().1.contains("cycle"));
}
