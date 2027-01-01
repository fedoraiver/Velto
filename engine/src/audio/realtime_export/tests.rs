//! Silent callback fixtures with no driver, native host or external input.
use super::*;
use crate::model::devices::StreamInfo;
use ringbuf::traits::Observer;

fn info() -> StreamInfo {
    StreamInfo {
        id: "silent".into(),
        name: "Silent".into(),
        sample_rate: 48000,
        sample_format: "f32".into(),
        channels: 2,
        route: vec![1, 2],
        requested_frames: Some(128),
        callback_frames: Some(128),
        buffer_frames: Some(128),
        timestamp_latency_ns: None,
        xruns: 0,
    }
}

impl Audio {
    pub(crate) fn realtime_test_output() -> (Self, impl FnMut(usize)) {
        let (mut audio, mut device) = Self::pair(48000.);
        audio.info = Some(info());
        (audio, move |frames| {
            let mut silence = [0f32; 2 * BLOCK];
            device.write(&mut silence[..2 * frames], 2, 48000.);
            assert!(silence.iter().all(|&x| x == 0.));
        })
    }

    pub(crate) fn realtime_test_pending(&self) -> bool {
        self.realtime_export.pending.occupied_len() != 0
    }

    pub(crate) fn realtime_test_xrun(&self) {
        self.stats.xruns.fetch_add(1, Ordering::Relaxed);
    }
}

fn silent(
    binding: Binding,
    progress: &wav::Progress,
    capacity: usize,
) -> (Box<Pass>, HeapCons<Stereo>, Arc<Watch>) {
    let (_, monitor) = triple_buffer::TripleBuffer::default().split();
    let (_, voices) = live::queue(48000., monitor);
    let (frames, reader) = HeapRb::new(capacity).split();
    let watch = Arc::new(Watch::new(binding, progress));
    let pass = Box::new(Pass {
        graph: Graph::default(),
        media: media::Stream::default(),
        voices,
        input_frame: 24000,
        end: 24003,
        priming: 5,
        remaining: 7,
        frames,
        watch: watch.clone(),
    });
    (pass, reader, watch)
}

#[test]
fn realtime_export_device_clock_trims_pdc_and_stops_at_exact_tail() {
    let (mut audio, mut callback) = Audio::realtime_test_output();
    let progress = wav::Progress::default();
    let binding = audio.export_binding(48000, None).unwrap();
    let (pass, frames, watch) = silent(binding, &progress, 7);
    audio.realtime_export.install(pass).unwrap();
    assert_eq!(frames.occupied_len(), 0);
    callback(4);
    assert_eq!(frames.occupied_len(), 0);
    callback(3);
    assert_eq!(frames.occupied_len(), 2);
    callback(9);
    assert_eq!(frames.occupied_len(), 7);
    assert_eq!(watch.state.load(Ordering::Acquire), COMPLETE);
    let returned = audio.realtime_export.retired.try_pop().unwrap();
    assert_eq!(returned.input_frame, 24003);
    assert_eq!(returned.remaining, 0);
    assert_eq!(returned.priming, 0);
    callback(128);
    assert_eq!(watch.callbacks.load(Ordering::Acquire), 3);
}

#[test]
fn realtime_export_replacement_after_capture_still_closes_the_publication_gate() {
    let (mut audio, mut callback) = Audio::realtime_test_output();
    let progress = wav::Progress::default();
    let binding = audio.export_binding(48000, None).unwrap();
    let (pass, _frames, watch) = silent(binding, &progress, 7);
    audio.realtime_export.install(pass).unwrap();
    callback(12);
    assert_eq!(watch.state.load(Ordering::Acquire), COMPLETE);
    audio.realtime_export.reclaim();
    assert!(!progress.cancelled());
    audio.realtime_export.invalidate();
    assert!(progress.begin_publication().is_err());
}

#[test]
fn realtime_export_overflow_cancellation_disconnect_and_replacement_retire_the_pass() {
    for failure in ["overflow", "cancel", "disconnect", "replace", "xrun"] {
        let (mut audio, mut callback) = Audio::realtime_test_output();
        let progress = wav::Progress::default();
        let binding = audio.export_binding(48000, None).unwrap();
        let (pass, frames, watch) = silent(binding, &progress, 1);
        audio.realtime_export.install(pass).unwrap();
        callback(6);
        match failure {
            "cancel" => assert!(progress.cancel()),
            "disconnect" => audio.stats.failed.store(true, Ordering::Relaxed),
            "replace" => audio.realtime_export.invalidate(),
            "xrun" => audio.realtime_test_xrun(),
            _ => {}
        }
        callback(6);
        let state = watch.state.load(Ordering::Acquire);
        assert_eq!(
            state,
            if failure == "overflow" {
                OVERFLOW
            } else {
                STOPPED
            }
        );
        assert_eq!(frames.occupied_len(), 1);
        assert_eq!(audio.realtime_export.retired.occupied_len(), 1);
        audio.realtime_export.reclaim();
        assert_eq!(audio.realtime_export.retired.occupied_len(), 0);
    }
}

#[test]
fn realtime_export_monitor_borrows_only_the_original_arm_and_restores_its_route() {
    let project = crate::format::parse(
        "velto 1\ntitle \"Silent\"\ntempo 120\nmeter 4/4\nbars 1\ntrack line \"Line\"\nend\nfinish",
    )
    .unwrap();
    for failure in ["none", "wrong arm", "empty", "drop", "miss", "xrun"] {
        let (mut audio, mut device) = Audio::pair(48000.);
        audio.info = Some(info());
        let capture = capture::Capture::simulated(info());
        let binding = audio
            .export_binding(48000, Some((&capture, "line")))
            .unwrap();
        let (mut pass, frames, watch) = silent(binding, &wav::Progress::default(), 7);
        pass.graph = Graph::compile(
            &project,
            &Default::default(),
            48000.,
            24000,
            0,
            24003,
            project.routing().unwrap(),
            vec![],
            None,
            false,
        )
        .unwrap();
        let (mut sender, samples) = HeapRb::new(16).split();
        if failure != "empty" {
            assert_eq!(sender.push_slice(&[[0.; 2]; 16]), 16);
        }
        audio.monitor.write(Some(capture::Monitor {
            track: live::TrackId::new("line"),
            route: Some(7),
            frames: samples,
            stats: if failure == "wrong arm" {
                Arc::default()
            } else {
                capture.stats.clone()
            },
        }));
        device.live.monitor.update();
        audio.realtime_export.install(pass).unwrap();
        match failure {
            "drop" => capture.feeds[0].drops.store(1, Ordering::Relaxed),
            "miss" => capture.stats.misses.store(1, Ordering::Relaxed),
            "xrun" => capture.stats.xruns.store(1, Ordering::Relaxed),
            _ => {}
        }
        device.write(&mut [0f32; 24], 2, 48000.);
        let monitor = device.live.monitor.output_buffer().as_ref().unwrap();
        assert_eq!(monitor.route, Some(7));
        let success = failure == "none";
        assert_eq!(watch.state.load(Ordering::Acquire) == COMPLETE, success);
        assert_eq!(frames.occupied_len(), if success { 7 } else { 0 });
        if success {
            assert_eq!(monitor.frames.occupied_len(), 4);
        }
    }
}

#[test]
fn realtime_export_never_borrows_a_replaced_monitor_ring_on_the_same_arm() {
    let (mut audio, mut device) = Audio::pair(48000.);
    audio.info = Some(info());
    let mut capture = capture::Capture::simulated(info());
    let (mut producer, frames) = HeapRb::new(16).split();
    producer.push_slice(&[[0.; 2]; 16]);
    audio.monitor.write(Some(capture::Monitor {
        track: live::TrackId::new("line"),
        route: None,
        frames,
        stats: capture.stats.clone(),
    }));
    device.live.monitor.update();
    audio.monitor.write(Some(capture.monitor("line")));
    let binding = audio
        .export_binding(48000, Some((&capture, "line")))
        .unwrap();
    let (pass, _, watch) = silent(binding, &wav::Progress::default(), 7);
    audio.realtime_export.install(pass).unwrap();
    assert!(device.realtime_export.update(&mut device.live));
    let current = device.live.monitor.output_buffer().as_ref().unwrap();
    assert_eq!(current.frames.occupied_len(), 0);
    assert_eq!(watch.callbacks.load(Ordering::Acquire), 0);
}
