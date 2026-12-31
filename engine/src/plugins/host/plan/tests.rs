//! Project and worker metadata only. No mapping, worker, media or graph is opened.
use super::super::{BusLayout, Buses, Chain, Device, Fallback, Hosts, PluginFormat, Project};
use super::check_instrument_track;
use velto_protocol::plugins::DeclaredIo;

fn project() -> Project {
    crate::format::parse(
        r#"velto 1
title "Dual input"
tempo 120
meter 4/4
bars 1
media sample "unused.wav" 1
pattern melody 1
  note 1:1 C4 1 90
end
track keys "Keys"
  clip notes 1:1 melody
  media_clip take 1:1 sample 0 1
  insert slot 0
  send return17 slot:16 separate 0
end
track main "Main"
  output keys
  insert early 5
end
track key "Key"
  insert late 17
  send side post keys:slot:7 0
end
track separate "Return"
end
plugin_device synth keys slot vst2 DEADBEEF - on
finish"#,
    )
    .unwrap()
}

fn device(p: &Project) -> Device {
    Device {
        format: PluginFormat::Vst2,
        buses: Buses::resolve(p)
            .unwrap()
            .get("synth")
            .cloned()
            .unwrap_or_default(),
        instance: "synth".into(),
        class_id: "DEADBEEF".into(),
        module_id: "fixture".into(),
        fingerprint: "f".repeat(64),
        path: "fixture".into(),
        slot: "slot".into(),
        position: 0,
        state: None,
    }
}

#[test]
fn vst2_only_an_input_instrument_can_share_media_and_main_routes() {
    let mut p = project();
    let mut first = device(&p);
    assert_eq!(first.buses.inputs, [7]);
    assert_eq!(first.buses.outputs, [16]);
    assert!(check_instrument_track(&p, 0, &first, 8).is_ok());
    first.position = 1;
    assert!(
        check_instrument_track(&p, 0, &first, 8)
            .unwrap_err()
            .contains("first insert")
    );
    first.position = 0;
    for format in [PluginFormat::Clap, PluginFormat::Vst3] {
        first.format = format;
        assert!(check_instrument_track(&p, 0, &first, 1).is_err());
    }
    first.format = PluginFormat::Vst2;
    p.tracks[2].sends.clear();
    assert!(
        check_instrument_track(&p, 0, &first, 0)
            .unwrap_err()
            .contains("media")
    );
    p.tracks[0].clips.retain(|c| c.media.is_none());
    assert!(check_instrument_track(&p, 0, &first, 0).is_err());
    assert!(check_instrument_track(&p, 0, &first, 1).is_ok());
    p.tracks[1].output = None;
    let mut send = p.tracks[0].sends[0].clone();
    send.tap = crate::model::routing::Tap::Post;
    send.target = "keys".into();
    p.tracks[1].sends.push(send);
    assert!(check_instrument_track(&p, 0, &first, 0).is_err());
    assert!(check_instrument_track(&p, 0, &first, 1).is_ok());
    p.tracks[1].sends.clear();
    assert!(check_instrument_track(&p, 0, &first, 0).is_ok());
}

#[test]
fn vst2_failed_input_instrument_keeps_silence_latency_and_auxiliary_routes() {
    let p = project();
    let mut hosts = Hosts::default();
    let io = DeclaredIo {
        inputs: 15,
        outputs: 33,
    };
    let (inputs, outputs) = io.vst2_buses().unwrap();
    hosts.failed.push(Fallback {
        generation: 1,
        error: None,
        chain: Chain {
            track: "keys".into(),
            devices: vec![device(&p)],
        },
        instrument: true,
        layouts: vec![BusLayout {
            inputs,
            outputs,
            declared_io: Some(io),
        }],
        latency: 1031,
        tail_frames: 43,
        initial: vec![None],
    });
    hosts.check_buses(&p).unwrap();
    let plan = hosts.plan(&p).unwrap().unwrap();
    assert_eq!(plan.silent, [0]);
    assert!(plan.endpoints.is_empty());
    assert_eq!(plan.tail_frames, 43);
    assert_eq!(p.tracks[0].inserts[0].latency_frames, 0);
    let route = plan.project.routing().unwrap();
    assert_eq!(route.timing[0].source_delay, 5);
    assert_eq!(route.timing[0].inserts[0].main_delay, 12);
    assert_eq!(route.timing[3].source_delay, 1048);
    assert_eq!(route.latency_frames, 1048);
    assert_eq!(route.edges[0][1].output_bus, Some((0, 16)));
    assert_eq!(route.edges[2][1].input_bus, 7);
    hosts.failed[0].layouts[0] = BusLayout {
        inputs: 0,
        outputs,
        declared_io: Some(DeclaredIo { inputs: 0, ..io }),
    };
    assert!(hosts.check_buses(&p).is_err());
    assert!(hosts.plan(&p).is_err());
}
