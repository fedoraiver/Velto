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
    assert_eq!(slot.input_buses, [7]);
    assert_eq!(slot.output_buses, [16]);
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
    assert_eq!(muted.timing[1].inserts[0].input_buses, [7]);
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
    assert!(slot.input_buses.is_empty() && slot.output_buses.is_empty());
    assert_eq!(slot.arrival, 0);
}

#[test]
fn route_pdc_realigns_parallel_sends_and_mixed_keys_when_latency_changes() {
    let mut p = project();
    p.tracks[2].inserts.push(Insert {
        id: "comp".into(),
        latency_frames: 5,
        device: None,
    });
    // Two outputs leave the same slot. One also feeds the return's key
    // alongside the full strip and a shorter branch from the original input.
    for (track, id, tap, target) in [
        (1, "other", "slot:3", "bus"),
        (1, "aux_key", "slot:16", "bus:comp"),
        (1, "strip_key", "post", "bus:comp"),
        (3, "early", "pre", "bus"),
        (3, "early_key", "post", "bus:comp"),
    ] {
        p.tracks[track].sends.push(SendRoute {
            id: id.into(),
            tap: Tap::parse(tap).unwrap(),
            target: target.into(),
            gain_db: 0.,
        });
    }
    // Switch which side of the first join arrives last, then remove all
    // latency after that join except the return's own processor.
    for (key, rack, later, join, tap, strip, master) in [
        (13, 7, 11, 13, 20, 31, 36),
        (2, 37, 9, 3, 40, 49, 54),
        (3, 0, 0, 3, 3, 3, 8),
    ] {
        p.tracks[0].inserts[0].latency_frames = key;
        p.tracks[1].inserts[0].latency_frames = rack;
        p.tracks[1].inserts[1].latency_frames = later;
        let route = p.routing().unwrap();
        let slot = &route.timing[1].inserts[0];
        assert_eq!(slot.output_buses, [3, 16]);
        assert_eq!((slot.arrival, slot.main_delay), (join, join - 3));
        assert_eq!(route.timing[1].output_latency, strip);
        let bus = &route.timing[2];
        assert_eq!(bus.source_delay, tap);
        assert_eq!(bus.inserts[0].arrival, strip);
        assert_eq!(bus.inserts[0].main_delay, later);
        assert_eq!(route.latency_frames, master);
        let delays = |i: usize| {
            route.edges[i]
                .iter()
                .map(|edge| edge.delay_frames)
                .collect::<Vec<_>>()
        };
        assert_eq!(delays(0), [master - key, join - key]);
        assert_eq!(delays(1), [5, 0, 0, later, 0]);
        assert_eq!(delays(2), [0]);
        assert_eq!(delays(3), [0, tap - 3, strip - 3]);
    }
}

#[test]
fn route_pdc_rejects_send_feedback_through_an_auxiliary_return_even_when_muted() {
    let mut p = project();
    p.tracks[2].mute = true;
    for target in ["key", "key:lookahead", "keys:slot:7"] {
        p.tracks[2].sends = vec![SendRoute {
            id: "feedback".into(),
            tap: Tap::Post,
            target: target.into(),
            gain_db: 0.,
        }];
        assert!(p.routing().unwrap_err().1.contains("cycle"), "{target}");
    }
}

#[test]
fn sparse_buses_follow_connections_across_formats() {
    use crate::plugins::{PluginDevice, PluginFormat};

    for (format, class) in [
        (PluginFormat::Vst2, "DEADBEEF"),
        (PluginFormat::Vst3, "0123456789ABCDEF0123456789ABCDEF"),
        (PluginFormat::Clap, "org.example.Rack"),
        (PluginFormat::Auv2, "61756D756162636441424344"),
        (PluginFormat::Auv3, "61756D756162636441424344"),
    ] {
        let mut p = project();
        p.tracks[1].inserts[0].device =
            Some(PluginDevice::new(format, "rack".into(), class, None, false).unwrap());
        p.tracks[0].sends.clear();
        p.tracks[1].sends.clear();
        for (i, (input, output)) in [(64, 128), (17, 35), (64, 128), (u32::MAX, u32::MAX)]
            .into_iter()
            .enumerate()
        {
            p.tracks[0].sends.push(SendRoute {
                id: format!("key{i}"),
                tap: Tap::Pre,
                target: format!("keys:slot:{input}"),
                gain_db: 0.,
            });
            p.tracks[1].sends.push(SendRoute {
                id: format!("out{i}"),
                tap: Tap::parse(&format!("slot:{output}")).unwrap(),
                target: "bus".into(),
                gain_db: 0.,
            });
        }
        let route = p.routing().unwrap();
        let slot = &route.timing[1].inserts[0];
        assert_eq!(slot.input_buses, [17, 64, u32::MAX]);
        assert_eq!(slot.output_buses, [35, 128, u32::MAX]);
        assert_eq!(route.edges[0][3].input_bus, 64);
        assert_eq!(route.edges[1][3].output_bus, Some((0, 128)));
        for (remaining, inputs, outputs) in [
            (3, &[17, 64][..], &[35, 128][..]),
            (2, &[17, 64][..], &[35, 128][..]),
            (1, &[64][..], &[128][..]),
            (0, &[][..], &[][..]),
        ] {
            p.tracks[0].sends.truncate(remaining);
            p.tracks[1].sends.truncate(remaining);
            let route = p.routing().unwrap();
            let slot = &route.timing[1].inserts[0];
            assert_eq!(slot.input_buses, inputs);
            assert_eq!(slot.output_buses, outputs);
        }
    }
}

#[test]
fn sidechains_from_multiple_tracks_share_ports_without_a_per_insert_send_limit() {
    let mut p = project();
    p.tracks[0].sends.clear();
    for track in [0, 3] {
        let base = if track == 0 { 64 } else { 64 + MAX_SENDS - 1 };
        for offset in 0..MAX_SENDS {
            p.tracks[track].sends.push(SendRoute {
                id: format!("key{offset}"),
                tap: Tap::Pre,
                target: format!("keys:slot:{}", base + offset),
                gain_db: 0.,
            });
        }
    }
    let route = p.routing().unwrap();
    let shared = route.edges[0][MAX_SENDS].input_bus;
    assert_eq!(shared, route.edges[3][1].input_bus);
    let inputs = &route.timing[1].inserts[0].input_buses;
    assert_eq!(inputs.len(), 2 * MAX_SENDS - 1);
    assert!(inputs.windows(2).all(|pair| pair[0] < pair[1]));
}

#[test]
fn auxiliary_addresses_preserve_send_budgets_and_cycle_checks() {
    let mut p = project();
    for bus in 1..MAX_SENDS {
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
        ("keys:slot:64", 64),
    ] {
        p.tracks[0].sends[0].target = target.into();
        let route = p.routing().unwrap();
        assert_eq!(route.timing[1].inserts[0].input_buses, [bus]);
        assert_eq!(route.timing[1].inserts[0].output_buses.len(), MAX_SENDS);
    }
    let mut extra = p.tracks[1].sends[0].clone();
    extra.id = "extra".into();
    p.tracks[1].sends.push(extra);
    assert!(p.routing().unwrap_err().1.contains("16 sends"));
    p.tracks[1].sends.pop();
    for bus in ["", "0", "01", "+1", "-1", "4294967296", "1:2"] {
        p.tracks[0].sends[0].target = format!("keys:slot:{bus}");
        assert!(p.routing().unwrap_err().1.contains("input index"));
    }
    p.tracks[0].sends[0].target = "keys:slot".into();
    p.tracks[2].output = Some("key".into());
    assert!(p.routing().unwrap_err().1.contains("cycle"));
}

#[test]
fn manually_constructed_taps_cannot_truncate_to_valid_addresses() {
    let mut p = project();
    for bus in [Some(0), (u32::MAX as usize).checked_add(1)]
        .into_iter()
        .flatten()
    {
        p.tracks[1].sends[0].tap = Tap::Output {
            insert: "slot".into(),
            bus,
        };
        assert!(p.routing().unwrap_err().1.contains("output index"));
    }
}
