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

fn live_press(audio: &mut Audio, id: u64, track: &str) {
    let input = serde_json::from_value(serde_json::json!({
        "action":"note_on", "source":"keyboard", "window":"main", "trigger_id":"a",
        "target":track, "note":69, "velocity":100, "channel":1
    }))
    .unwrap();
    audio
        .live
        .press(id, &input, &[(track.into(), Sound::Square)])
        .unwrap();
}

#[test]
fn stopped_live_notes_use_the_bus_meters_pan_and_master_without_moving_or_clicking() {
    let mut p = crate::format::parse(SOURCE).unwrap();
    let (mut audio, mut device) = Audio::pair(RATE);
    let mut state = Status {
        metronome: true,
        master_gain: -6.,
        ..Default::default()
    };
    audio.update(&p, &state).unwrap();
    let mut block = [0f32; 1024];
    device.write(&mut block, 2, RATE);
    assert!(block.iter().all(|s| *s == 0.));
    live_press(&mut audio, 1, "left");
    device.write(&mut block, 2, RATE);
    audio.refresh(&mut state, &p);
    assert_eq!(state.beat, 0.);
    assert!(!state.playing);
    assert!(block.as_chunks::<2>().0.iter().all(|s| s[1] == 0.));
    assert!(state.peaks[0] > 0.);
    let db = 10f32.powf(-6. / 20.);
    assert!((state.track_peaks[2][0] * db - state.track_peaks[0][0]).abs() < 1e-5);
    assert!((state.track_peaks[0][0] * db - state.peaks[0]).abs() < 1e-5);
    assert_eq!(state.track_peaks[1], [0.; 2]);
    p.tracks.reverse();
    audio.update(&p, &state).unwrap();
    device.write(&mut block, 2, RATE);
    assert!(block[800].abs() > 0. && block[801] == 0.);
    p.tracks[2].mute = true;
    audio.update(&p, &state).unwrap();
    device.write(&mut block, 2, RATE);
    assert!(block[400..].iter().all(|s| *s == 0.));
    p.tracks[2].mute = false;
    p.tracks[1].solo = true;
    audio.update(&p, &state).unwrap();
    device.write(&mut block, 2, RATE);
    assert!(block.iter().all(|s| *s == 0.));
    audio.live.release(|_| true);
    device.write(&mut [0f32; 2048], 2, RATE);
    assert!(!device.live.active());
}

#[test]
fn live_unisons_release_independently_and_never_enter_a_wav_plan() {
    let p = crate::format::parse(SOURCE).unwrap();
    let (mut audio, mut device) = Audio::pair(RATE);
    let mut state = Status {
        playing: true,
        ..Default::default()
    };
    audio.update(&p, &state).unwrap();
    let baseline = render(&p);
    live_press(&mut audio, 1, "right");
    live_press(&mut audio, 2, "right");
    let mut samples = [0f32; 2048];
    device.write(&mut samples, 2, RATE);
    let both = (samples[2001] - baseline[1000][1]).abs();
    assert!(both > 0.);
    assert_eq!(samples[2000], baseline[1000][0]);
    let mut wav_plan = playback(&p);
    let mut bytes = vec![];
    wav::render(
        &mut wav_plan,
        &mut bytes,
        RATE as u32,
        crate::model::ExportFormat::Wav,
        16,
        &wav::Progress::default(),
    )
    .unwrap();
    for (pcm, sample) in bytes[44..]
        .as_chunks::<2>()
        .0
        .iter()
        .zip(baseline.iter().flatten())
    {
        assert_eq!(*pcm, i16::from_sample_(*sample).to_le_bytes());
    }
    audio.live.release(|h| h.connection == 1);
    device.write(&mut samples, 2, RATE);
    let one = (samples[2001] - baseline[2024][1]).abs();
    assert!((2. * one - both).abs() < 1e-5);
    audio.live.release(|_| true);
    device.write(&mut samples, 2, RATE);
    assert_eq!(samples[2000..2002], baseline[3048]);
    audio.refresh(&mut state, &p);
    assert!(state.playing);
    assert_eq!(state.beat, 3072. / RATE / p.seconds_per_beat());
}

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

fn export_plan(p: &Project, helpers: usize) -> Playback {
    let mut plan = Playback::routed(
        p,
        &Status {
            playing: true,
            ..Default::default()
        },
        RATE,
        p.routing().unwrap(),
        None,
        media::Input::Export(&media::Snapshot::default(), &wav::Progress::default()),
    )
    .unwrap();
    plan.graph.set_export_helpers_for_test(helpers);
    plan
}

#[test]
fn parallel_export_matches_serial_with_delayed_joins_and_short_fragments() {
    let source = SOURCE
        .replace("pan 1", "pan 1\ninsert slow 137")
        .replace("pan -1", "pan -1\ninsert fast 5\nsend tap pre bus -9");
    let project = crate::format::parse(&source).unwrap();
    let mut serial = export_plan(&project, 0);
    let mut parallel = export_plan(&project, 1);
    let mut remaining = serial.length as usize;
    for size in [BLOCK, 11, 32, 173, 3].into_iter().cycle() {
        let count = size.min(remaining);
        let mut expected = vec![[0.; 2]; count];
        let mut actual = vec![[0.; 2]; count];
        serial.render(RATE, &mut expected);
        parallel.render(RATE, &mut actual);
        assert_eq!(actual, expected);
        assert_eq!(parallel.graph.peaks(), serial.graph.peaks());
        remaining -= count;
        if remaining == 0 {
            break;
        }
    }
}

#[test]
fn device_matches_wav_sample_for_sample_with_irregular_buffers() {
    let p = crate::format::parse(SOURCE).unwrap();
    let mut offline = export_plan(&p, 1);
    let mut bytes = Vec::new();
    wav::render(
        &mut offline,
        &mut bytes,
        RATE as u32,
        crate::model::ExportFormat::Wav,
        16,
        &wav::Progress::default(),
    )
    .unwrap();
    let (mut audio, mut device) = Audio::pair(RATE);
    audio
        .update(
            &p,
            &Status {
                playing: true,
                ..Default::default()
            },
        )
        .unwrap();
    let mut samples = vec![0i16; offline.length as usize * 2];
    for out in samples.chunks_mut(2 * 173) {
        device.write(out, 2, RATE);
    }
    assert!(
        !device
            .plans
            .output_buffer()
            .as_ref()
            .unwrap()
            .playback
            .playing
    );
    let pcm: Vec<_> = samples.iter().flat_map(|v| v.to_le_bytes()).collect();
    assert_eq!(pcm.len(), bytes.len() - 44);
    assert!(pcm == bytes[44..]);
}

#[test]
fn swap_keeps_old_graph_until_control_takes_ownership() {
    let mut p = crate::format::parse(SOURCE).unwrap();
    let (mut audio, mut device) = Audio::pair(RATE);
    let mut state = Status {
        playing: true,
        ..Default::default()
    };
    audio.update(&p, &state).unwrap();
    device.write(&mut [0f32; 2 * BLOCK], 2, RATE);
    let old = device
        .plans
        .output_buffer()
        .as_ref()
        .unwrap()
        .playback
        .graph
        .peaks()
        .as_ptr();
    p.tracks.remove(1);
    audio.update(&p, &state).unwrap();
    device.write(&mut [0f32; 2 * BLOCK], 2, RATE);
    audio.refresh(&mut state, &p);
    assert_eq!(state.track_peaks.len(), 2);
    // The next publish returns the retired buffer to the producer for reuse.
    audio.update(&p, &state).unwrap();
    assert_eq!(
        audio
            .plans
            .input_buffer()
            .as_ref()
            .unwrap()
            .playback
            .graph
            .peaks()
            .as_ptr(),
        old
    );
}
