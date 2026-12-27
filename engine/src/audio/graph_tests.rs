use super::*;

const SOURCE: &str = r#"velto 1
title "Bus test"
tempo 120
meter 1/4
bars 1
pattern p 1
note 1:1 A4 0.25
note 1:1.5 G4 0.375
end
track bus "Group"
gain -6
end
track right "Right"
sound square
pan 1
output bus
clip a 1:1 p
end
track left "Left"
sound square
pan -1
output bus
clip b 1:1 p
end
finish"#;

const RATE: f64 = 48000.;

fn playback(p: &Project) -> Playback {
    Playback::project(
        p,
        &Status {
            playing: true,
            ..Default::default()
        },
        RATE,
    )
    .unwrap()
}

fn render(p: &Project) -> Vec<Stereo> {
    let mut plan = playback(p);
    let mut frames = vec![[0.; 2]; plan.length as usize];
    plan.render(RATE, &mut frames);
    frames
}

#[test]
fn parallel_sources_meet_before_bus_gain_and_master() {
    let mut p = crate::format::parse(SOURCE).unwrap();
    let route = p.routing().unwrap();
    assert_eq!(route.order, [2, 1, 0]);
    assert_eq!(route.outputs, [None, Some(0), Some(0)]);
    let mut plan = playback(&p);
    let mut out = [[0.; 2]; BLOCK];
    plan.render(RATE, &mut out);
    let [bus, right, left] = plan.graph.peaks() else {
        panic!("Expected three channels")
    };
    assert!(left[0] > 0. && left[1] == 0.);
    assert!(right[1] > 0. && right[0] == 0.);
    assert_eq!(out[100][0], out[100][1]);
    for i in 0..2 {
        assert!((bus[i] - (left[i] + right[i]) * 10f32.powf(-6. / 20.)).abs() < 1e-6);
    }
    let reference = render(&p);
    p.tracks.rotate_left(1);
    assert_eq!(render(&p), reference);
    // Both children now hit the same side of the stereo bus.
    p.tracks[0].pan = -1.;
    assert!((render(&p)[100][0] - 2. * reference[100][0]).abs() < 1e-6);
}

#[test]
fn bus_solo_includes_inputs_and_child_solo_excludes_siblings() {
    let mut p = crate::format::parse(SOURCE).unwrap();
    let both = render(&p);
    p.tracks[0].solo = true;
    assert_eq!(both, render(&p));
    p.tracks[0].solo = false;
    p.tracks[2].solo = true;
    assert_eq!(p.audibility(), [true, false, true]);
    let solo = render(&p);
    assert_eq!(solo[100], [both[100][0], 0.]);
    p.tracks[0].mute = true;
    assert!(render(&p).iter().all(|s| *s == [0.; 2]));
}

#[test]
fn bus_instrument_and_children_mix_before_nested_bus() {
    let mut p = crate::format::parse(SOURCE).unwrap();
    let inputs = render(&p);
    let mut parent = p.tracks[0].clone();
    parent.id = "parent".into();
    p.tracks[0].clips = p.tracks[1].clips.clone();
    p.tracks[0].sound = Sound::Square;
    let own = {
        let mut single = p.clone();
        single.tracks.truncate(1);
        render(&single)
    };
    p.tracks[0].output = Some(parent.id.clone());
    p.tracks.insert(0, parent);
    let result = render(&p);
    for i in 0..2 {
        let expected = (inputs[100][i] + own[100][i]) * 10f32.powf(-6. / 20.);
        assert!((expected - result[100][i]).abs() < 1e-6);
    }
    assert!(result[6000..12000].iter().all(|frame| *frame == [0.; 2]));
    assert!(result[12001][0].abs() > 0.);
}

#[test]
fn single_block_can_cross_custom_loop_multiple_times_at_exact_frame() {
    let p = crate::format::parse(SOURCE).unwrap();
    let reference = render(&p);
    let mut plan = Playback::project(
        &p,
        &Status {
            playing: true,
            looping: true,
            loop_start: 301. / 24000.,
            loop_end: 320. / 24000.,
            ..Default::default()
        },
        RATE,
    )
    .unwrap();
    let mut block = [[0.; 2]; BLOCK];
    plan.render(RATE, &mut block);
    for (i, frame) in block.iter().enumerate() {
        assert_eq!(*frame, reference[301 + i % 19]);
    }
    assert_eq!(plan.frame, 301 + (BLOCK % 19) as u64);
}

#[test]
fn invalid_connections_never_become_schedules() {
    for (from, to) in [("bus", "bus"), ("bus", "left"), ("left", "missing")] {
        let mut p = crate::format::parse(SOURCE).unwrap();
        p.tracks.iter_mut().find(|t| t.id == from).unwrap().output = Some(to.into());
        assert!(validate_routing(&p).is_err());
        assert!(Playback::project(&p, &Status::default(), RATE).is_err());
    }
    let cycle = SOURCE.replace("gain -6", "gain -6\noutput left");
    assert!(crate::format::parse(&cycle).unwrap_err().contains("cycle"));
}

#[test]
fn voice_limit_is_independent_of_display_order() {
    let mut p = crate::format::parse(SOURCE).unwrap();
    for t in &mut p.tracks[1..] {
        t.gain_db = -48.;
        let notes = &mut t.clips[0].notes;
        *notes = vec![notes[0].clone(); 64];
    }
    let first = render(&p);
    assert_ne!(first[100][0], 0.);
    assert_eq!(first[100][1], 0.);
    p.tracks.reverse();
    assert_eq!(render(&p), first);
}

#[test]
fn device_matches_wav_sample_for_sample_with_irregular_buffers() {
    let p = crate::format::parse(SOURCE).unwrap();
    let mut offline = playback(&p);
    let mut bytes = Vec::new();
    wav::render(
        &mut offline,
        &mut bytes,
        RATE as u32,
        &wav::Progress::default(),
    )
    .unwrap();
    let mut device = Device::new();
    let feed = Shared::default();
    feed.publish(playback(&p), RATE);
    let mut samples = vec![0i16; offline.length as usize * 2];
    for out in samples.chunks_mut(2 * 173) {
        device.write(&feed, out, 2, RATE);
    }
    assert!(!device.plan.playing);
    let pcm: Vec<_> = samples.iter().flat_map(|v| v.to_le_bytes()).collect();
    assert_eq!(pcm.len(), bytes.len() - 44);
    assert!(pcm == bytes[44..]);
}

#[test]
fn swap_keeps_old_graph_until_control_takes_ownership() {
    let mut p = crate::format::parse(SOURCE).unwrap();
    let feed = Shared::default();
    let mut device = Device::new();
    feed.publish(playback(&p), RATE);
    device.write(&feed, &mut [0f32; 2 * BLOCK], 2, RATE);
    assert_eq!(device.plan.graph.peaks().len(), 3);
    let old = device.plan.graph.peaks().as_ptr();
    p.tracks.remove(1);
    feed.publish(playback(&p), RATE);
    {
        let guard = feed.mailbox.lock().unwrap();
        device.write(&feed, &mut [0f32; 2 * BLOCK], 2, RATE);
        assert_eq!(device.plan.graph.peaks().as_ptr(), old);
        assert!(guard.pending);
    }
    device.write(&feed, &mut [0f32; 2 * BLOCK], 2, RATE);
    assert_eq!(device.plan.graph.peaks().len(), 2);
    let guard = feed.mailbox.lock().unwrap();
    assert_eq!(guard.slot.graph.peaks().as_ptr(), old);
    assert_eq!(guard.tracks.len(), 2);
}
