//! Interleaved slices and metadata only. No playback, graph execution or driver.
use super::*;
use crate::model::devices::BusOutput;

#[test]
fn physical_input_preserves_order_and_mono_without_reading_unused_lanes() {
    let frame = [f32::NAN, -0.25, f32::NAN, 0.75];
    assert_eq!(Layout::new(4, &[4, 2]).unwrap().read(&frame), [0.75, -0.25]);
    assert_eq!(Layout::new(4, &[2]).unwrap().read(&frame), [-0.25; 2]);
    for bad in [&[][..], &[0], &[5], &[1, 1], &[1, 2, 3]] {
        assert!(Layout::new(4, bad).is_err());
    }
    assert!(Layout::new(0, &[1]).is_err());
}

fn fixture() -> (Project, AudioSettings, StreamInfo) {
    let project = crate::format::parse_with_id(
        "velto 1 id song\ntitle \"Silent\"\ntempo 120\nmeter 4/4\nbars 1\ntrack a \"Strip\"\nend\ntrack b \"Strip\"\nend\nfinish",
        "temporary",
    )
    .unwrap();
    let bus = |track: &str, channels: &[u16]| BusOutput {
        project_id: project.id.clone(),
        track: track.to_owned(),
        channels: channels.to_vec(),
    };
    let settings = AudioSettings {
        output: Some("studio".into()),
        bus_outputs: vec![bus("a", &[6, 3]), bus("b", &[4])],
        ..Default::default()
    };
    let info = StreamInfo {
        id: "studio".into(),
        name: "Studio".into(),
        sample_rate: 48000,
        sample_format: "f32".into(),
        channels: 6,
        route: vec![1, 2],
        requested_frames: None,
        callback_frames: None,
        buffer_frames: None,
        timestamp_latency_ns: None,
        xruns: 0,
    };
    (project, settings, info)
}

#[test]
fn physical_layout_and_plan_metadata_exclude_sidechain_only_strips() {
    assert_eq!(Layout::new(6, &[6, 2]).unwrap().offsets, (5, Some(1)));
    assert_eq!(Layout::new(6, &[2]).unwrap().offsets, (1, None));
    for bad in [&[][..], &[0], &[7], &[1, 1], &[1, 2, 3]] {
        assert!(Layout::new(6, bad).is_err());
    }
    let (project, settings, info) = fixture();
    let mut routing = project.routing().unwrap();
    routing.channels[1] = false;
    routing.sources[1] = true;
    let plan = BusOutputs::prepare(&project, &settings, &info, &alignment(&routing), |track| {
        assert_eq!(track, 0);
        Some(0)
    })
    .unwrap();
    assert_eq!(plan.report(&settings), settings.bus_outputs[..1]);
}

#[test]
fn physical_buses_use_stable_ids_and_disjoint_post_fader_fragments() {
    let (mut project, settings, info) = fixture();
    project.tracks.reverse();
    let timing = alignment(&project.routing().unwrap());
    let mut buses = BusOutputs::prepare(&project, &settings, &info, &timing, Some).unwrap();
    let pair = [[0.5, -0.25]];
    let mono = [[1., -0.5]];
    buses.begin_block();
    buses.skip(1);
    buses.capture(1, |slot| {
        Some(if slot == 1 { &pair[..] } else { &mono[..] })
    });
    buses.capture(1, |slot| (slot == 0).then_some(&mono[..]));
    let mut frames = [0f32; 24];
    for frame in frames.chunks_exact_mut(6) {
        write_frame(frame, (0, Some(1)), [-0.5, 0.5]);
    }
    buses.write(&mut frames, 6, 1);
    assert_eq!(frames[..6], [-0.5, 0.5, 0., 0., 0., 0.]);
    assert_eq!(frames[6..12], [-0.5, 0.5, -0.25, 0.25, 0., 0.5]);
    assert_eq!(frames[12..18], [-0.5, 0.5, 0., 0.25, 0., 0.]);
    assert_eq!(frames[18..], [-0.5, 0.5, 0., 0., 0., 0.]);
    // Priming and a muted fragment must not replay a previous block.
    buses.begin_block();
    buses.capture(1, |_| Some(&pair[..]));
    buses.capture(1, |_| None);
    frames.fill(0.);
    buses.write(&mut frames, 6, 1);
    assert_eq!(frames, [0.; 24]);
}

#[test]
fn physical_buses_refuse_changed_hardware_or_missing_tracks_without_cross_project_reuse() {
    let (mut project, settings, mut info) = fixture();
    let timing = alignment(&project.routing().unwrap());
    info.channels = 5;
    assert!(BusOutputs::prepare(&project, &settings, &info, &timing, Some).is_err());
    info.channels = 6;
    info.id = "another".into();
    assert!(BusOutputs::prepare(&project, &settings, &info, &timing, Some).is_err());
    info.id = "studio".into();
    project.id_persisted = false;
    assert!(BusOutputs::prepare(&project, &settings, &info, &timing, Some).is_err());
    project.id_persisted = true;
    project.tracks.remove(0);
    assert!(BusOutputs::prepare(&project, &settings, &info, &timing, Some).is_err());
    project.id = "next".into();
    let buses =
        BusOutputs::prepare(&project, &settings, &info, &timing, |_| unreachable!()).unwrap();
    assert!(buses.sends.is_empty());
}

#[test]
fn physical_buses_align_with_master_across_blocks_without_exposing_sidechain_only_strips() {
    let (project, settings, info) = fixture();
    let mut routing = project.routing().unwrap();
    routing.latency_frames = 8;
    routing.timing[0].output_latency = 6;
    routing.channels[1] = false;
    routing.sources[1] = true;
    let timing = alignment(&routing);
    assert_eq!(timing, [Some(2), None]);
    let mut buses = BusOutputs::prepare(&project, &settings, &info, &timing, Some).unwrap();
    assert_eq!(buses.report(&settings), settings.bus_outputs[..1]);
    let data = [[0.125, -0.25]];
    buses.begin_block();
    buses.capture(1, |slot| {
        assert_eq!(slot, 0);
        Some(&data[..])
    });
    buses.begin_block();
    buses.capture(2, |_| None);
    let mut frames = [0f32; 12];
    buses.write(&mut frames, 6, 1);
    assert_eq!(frames[..6], [0.; 6]);
    assert_eq!(frames[6..], [0., 0., -0.25, 0., 0., 0.125]);
}

#[test]
fn stop_sounds_clears_only_the_selected_physical_delay_and_keeps_future_input() {
    let (project, settings, info) = fixture();
    let mut buses =
        BusOutputs::prepare(&project, &settings, &info, &[Some(3), Some(3)], Some).unwrap();
    let data = [[0.5, -0.25]; 8];
    buses.begin_block();
    buses.capture(8, |_| Some(&data));
    buses.stop_sounds(Some(0), 1_000.);
    buses.begin_block();
    buses.capture(8, |_| None);
    assert_eq!(buses.sends[0].frames[0], [0.25, -0.125]);
    assert_eq!(buses.sends[0].frames[1..8], [[0.; 2]; 7]);
    assert_eq!(buses.sends[1].frames[..3], data[..3]);
    buses.begin_block();
    buses.capture(8, |_| Some(&data));
    assert_eq!(buses.sends[0].frames[3..8], data[..5]);
}
