//! Metadata and timestamps only. No host, driver, stream or callback is needed.
use super::*;
use crate::model::devices::BusOutput;
use cpal::StreamInstant;

const ASIO: &str = "asio:Studio:1";
const WASAPI: &str = "wasapi:Studio:1";
const BUFFER: SupportedBufferSize = SupportedBufferSize::Range { min: 64, max: 512 };

impl Audio {
    pub(crate) fn simulated_output(info: StreamInfo) -> Self {
        let mut audio = Self::pair(f64::from(info.sample_rate)).0;
        audio.info = Some(info);
        audio
    }

    pub(crate) fn simulate_disconnect(&self) {
        self.stats.failed.store(true, Relaxed);
    }
}

fn endpoint(id: &str, default_rate: u32) -> Endpoint {
    let format = SampleFormat::I24;
    // CPAL ASIO reports a full default layout and mono-first prefixes per rate.
    let mut ranges = Vec::new();
    for rate in [48000, 96000] {
        for channels in 1..=4 {
            ranges.push(SupportedStreamConfigRange::new(
                channels, rate, rate, BUFFER, format,
            ));
        }
    }
    Direction::Output
        .describe(
            id.into(),
            "Studio".into(),
            true,
            Some(SupportedStreamConfig::new(4, default_rate, BUFFER, format)),
            ranges,
        )
        .unwrap()
}

#[test]
fn asio_never_becomes_default_or_matches_a_same_named_device() {
    let asio = endpoint(ASIO, 48000);
    assert!(!asio.is_default);
    let mut list = DeviceList {
        outputs: vec![asio.clone(), endpoint(WASAPI, 48000)],
        inputs: vec![asio],
        ..Default::default()
    };
    let mut settings = AudioSettings::default();
    let default = Direction::Output.select(&list, &settings).unwrap();
    assert_eq!(default.id, WASAPI);
    assert_eq!(default.channels, 4);
    assert!(Direction::Input.select(&list, &settings).is_err());
    settings.output = Some(ASIO.into());
    assert_eq!(Direction::Output.select(&list, &settings).unwrap().id, ASIO);
    list.outputs.remove(0);
    assert!(Direction::Output.select(&list, &settings).is_err());
}

#[test]
fn explicit_reconnect_requires_one_unchanged_id_per_direction() {
    let selected = endpoint(ASIO, 48000);
    let other = endpoint(WASAPI, 48000);
    let mut list = DeviceList {
        outputs: vec![other.clone(), selected.clone()],
        inputs: vec![selected.clone(), other.clone()],
        ..Default::default()
    };
    let settings = AudioSettings {
        input: Some(ASIO.into()),
        output: Some(ASIO.into()),
        ..Default::default()
    };
    for direction in [Direction::Input, Direction::Output] {
        assert_eq!(direction.select(&list, &settings).unwrap().id, ASIO);
        // A device can change between the host's ID lookup and the format probe.
        assert!(direction.choose(&other, &settings).is_err());
    }

    list.inputs.push(selected.clone());
    assert!(Direction::Input.select(&list, &settings).is_err());
    assert_eq!(Direction::Output.select(&list, &settings).unwrap().id, ASIO);
    list.outputs.push(selected);
    assert!(Direction::Output.select(&list, &settings).is_err());
    let automatic = AudioSettings::default();
    assert_eq!(
        Direction::Output.select(&list, &automatic).unwrap().id,
        WASAPI
    );
    assert!(Direction::Input.select(&list, &automatic).is_err());

    list.inputs.retain(|d| d.id != ASIO);
    assert!(Direction::Input.select(&list, &settings).is_err());
    list.inputs.push(endpoint(ASIO, 96000));
    let restored = Direction::Input.select(&list, &settings).unwrap();
    assert_eq!(restored.id, ASIO);
    assert_eq!(restored.sample_rate, 96000);
}

#[test]
fn asio_negotiates_the_requested_route_at_one_supported_rate() {
    let device = endpoint(ASIO, 48000);
    assert_eq!(device.formats.len(), 8);
    let mut settings = AudioSettings {
        output: Some(ASIO.into()),
        input: Some(ASIO.into()),
        buffer_frames: Some(64),
        ..Default::default()
    };
    for rate in [None, Some(96000)] {
        settings.sample_rate = rate;
        let output = Direction::Output.choose(&device, &settings).unwrap();
        assert_eq!(output.route, [1, 2]);
        assert_eq!(output.channels, 2);
        assert_eq!(output.sample_rate, rate.unwrap_or(48000));
        assert_eq!(output.sample_format, "i24");
        assert_eq!(config(&output).buffer_size, BufferSize::Fixed(64));
        let input = Direction::Input.choose(&device, &settings).unwrap();
        assert_eq!(input.channels, 1);
        assert_eq!(input.route, [1]);
    }
    settings.output_channels = vec![3, 1];
    let output = Direction::Output.choose(&device, &settings).unwrap();
    assert_eq!(output.channels, 3);
    assert_eq!(output.route, [3, 1]);
    settings.buffer_frames = Some(513);
    assert!(Direction::Output.choose(&device, &settings).is_err());
    settings.buffer_frames = None;
    settings.sample_rate = Some(64000);
    assert!(Direction::Output.choose(&device, &settings).is_err());
    settings.sample_rate = None;
    settings.output_channels = vec![5];
    assert!(Direction::Output.choose(&device, &settings).is_err());
}

#[test]
fn asio_rejects_two_drivers_and_requires_a_rate_when_unknown() {
    let device = endpoint(ASIO, 0);
    assert_eq!(device.default_rate, None);
    let mut settings = AudioSettings {
        output: Some(ASIO.into()),
        ..Default::default()
    };
    assert!(Direction::Output.choose(&device, &settings).is_err());
    settings.sample_rate = Some(48000);
    settings.input = Some("asio:Studio:2".into());
    assert!(Direction::Output.choose(&device, &settings).is_err());
    settings.input = Some(WASAPI.into());
    let output = Direction::Output.choose(&device, &settings).unwrap();
    assert_eq!(output.sample_rate, 48000);
    assert_eq!(config(&output).buffer_size, BufferSize::Default);
}

#[test]
fn asio_excludes_formats_rejected_at_stream_creation_only_for_that_host() {
    for format in [SampleFormat::F64, SampleFormat::U16] {
        let describe = |id: &str| {
            Direction::Input.describe(
                id.into(),
                "Studio".into(),
                false,
                Some(SupportedStreamConfig::new(2, 48000, BUFFER, format)),
                vec![],
            )
        };
        assert!(describe(ASIO).is_err());
        assert!(describe(WASAPI).is_ok());
    }
}

#[test]
fn stream_reports_keep_requested_buffer_callback_and_timestamp_separate() {
    let settings = AudioSettings {
        output: Some(ASIO.into()),
        buffer_frames: Some(128),
        ..Default::default()
    };
    let mut info = Direction::Output
        .choose(&endpoint(ASIO, 48000), &settings)
        .unwrap();
    let stats = Stats::default();
    stats.update(&mut info);
    assert_eq!(info.requested_frames, Some(128));
    assert_eq!(info.buffer_frames, None);
    assert_eq!(info.callback_frames, None);
    assert_eq!(info.timestamp_latency_ns, None);

    info.buffer_frames = Some(256);
    stats.frames.store(192, Relaxed);
    let first = StreamInstant::from_nanos(100_000_000);
    let last = StreamInstant::from_nanos(101_234_567);
    stats.timing(first, last);
    stats.update(&mut info);
    assert_eq!(info.timestamp_latency_ns, Some(1_234_567));
    assert_eq!(info.callback_frames, Some(192));
    assert_eq!(info.buffer_frames, Some(256));
    assert_eq!(config(&info).buffer_size, BufferSize::Fixed(128));

    for (start, end) in [
        (first, first),
        (last, first),
        (StreamInstant::ZERO, last),
        (first, StreamInstant::new(u64::MAX, 0)),
    ] {
        stats.timing(start, end);
        stats.update(&mut info);
        assert_eq!(info.timestamp_latency_ns, None);
    }
}

#[test]
fn physical_routes_share_one_format_but_keep_direction_and_channel_order() {
    let mut device = endpoint(ASIO, 48000);
    device
        .formats
        .retain(|f| f.max_rate == 48000 || f.channels <= 2);
    let mut settings = AudioSettings {
        output: Some(ASIO.into()),
        input: Some(ASIO.into()),
        input_channels: vec![3, 1],
        output_channels: vec![2],
        bus_outputs: vec![BusOutput {
            project_id: "p_session".into(),
            track: "drums".into(),
            channels: vec![4, 1],
        }],
        buffer_frames: Some(128),
        ..Default::default()
    };
    let output = Direction::Output.choose(&device, &settings).unwrap();
    let input = Direction::Input.choose(&device, &settings).unwrap();
    assert_eq!(output.channels, 4);
    assert_eq!(output.route, [2]);
    assert_eq!(input.channels, 3);
    assert_eq!(input.physical_route().channels, [3, 1]);
    let mut changed = input.clone();
    changed.route.reverse();
    assert_ne!(changed.physical_route(), input.physical_route());
    assert!(
        Direction::Input
            .verify_opened(&changed, &settings, None)
            .is_err()
    );
    changed = input.clone();
    changed.id = WASAPI.into();
    assert!(
        Direction::Input
            .verify_opened(&changed, &settings, None)
            .is_err()
    );
    let mut narrowed = output.clone();
    narrowed.channels = 3;
    assert!(
        Direction::Output
            .verify_opened(&narrowed, &settings, Some("p_session"))
            .is_err()
    );
    assert!(
        Direction::Output
            .verify_opened(&narrowed, &settings, Some("p_other"))
            .is_ok()
    );
    settings.sample_rate = Some(96000);
    assert!(Direction::Input.choose(&device, &settings).is_err());
    assert!(Direction::Output.choose(&device, &settings).is_err());
    settings.input_channels = vec![1];
    assert_eq!(
        Direction::Input
            .choose(&device, &settings)
            .unwrap()
            .channels,
        1
    );
    assert!(Direction::Output.choose(&device, &settings).is_err());
    settings.sample_rate = None;
    settings.buffer_frames = Some(32);
    assert!(Direction::Output.choose(&device, &settings).is_err());
}

#[test]
fn physical_outputs_reject_duplicate_tracks_shared_channels_and_unpinned_devices() {
    let bus = |project: &str, track: &str, channels: &[u16]| BusOutput {
        project_id: project.into(),
        track: track.into(),
        channels: channels.to_vec(),
    };
    let mut settings = AudioSettings {
        bus_outputs: vec![bus("song", "keys", &[4, 3])],
        ..Default::default()
    };
    assert!(settings.validate().is_err());
    settings.output = Some(WASAPI.into());
    settings.bus_outputs.push(bus("other", "keys", &[3]));
    settings.validate().unwrap();
    for invalid in [
        bus("song", "keys", &[6]),
        bus("song", "pad", &[4]),
        bus("song", "pad", &[1, 6]),
        bus("song", "pad", &[6, 6]),
        bus("song", "pad", &[0]),
        bus("song", "pad", &[5, 6, 7]),
        bus("song", "pad", &[]),
    ] {
        settings.bus_outputs.push(invalid);
        assert!(settings.validate().is_err());
        settings.bus_outputs.pop();
    }
    settings.output_channels = vec![1];
    settings.bus_outputs.push(bus("song", "pad", &[2]));
    settings.validate().unwrap();

    settings.bus_outputs = (0..64)
        .map(|i| bus("song", &format!("t{i}"), &[i + 2]))
        .collect();
    settings.bus_outputs.push(bus("other", "pad", &[2]));
    settings.validate().unwrap();
    settings.bus_outputs.push(bus("song", "extra", &[66]));
    assert!(settings.validate().is_err());
}

#[test]
fn physical_first_reply_reports_the_published_plan_without_a_device_poll() {
    use crate::model::Status;
    use serde_json::json;

    let mut state = Status::default();
    let bus = BusOutput {
        project_id: "song".into(),
        track: "drums".into(),
        channels: vec![4, 3],
    };
    state.devices.settings.output = Some(ASIO.into());
    state.devices.settings.bus_outputs = vec![
        bus.clone(),
        BusOutput {
            project_id: "other".into(),
            ..bus.clone()
        },
    ];
    let info = Direction::Output
        .choose(
            &endpoint(ASIO, 48000),
            &state.devices.settings.for_project(Some("song")),
        )
        .unwrap();
    let mut audio = Audio::simulated_output(info);
    // Seed only the control-side result of publication. No graph or callback.
    audio.active_bus_outputs = vec![bus.clone()];
    audio.report_published_plan(&mut state, Some("Media unavailable".into()));
    let reply = json!({"status": state});
    let devices = &reply["status"]["devices"];
    assert_eq!(devices["output"]["route"], json!([1, 2]));
    assert_eq!(devices["active_bus_outputs"], json!([bus]));
    assert_eq!(state.audio_error.as_deref(), Some("Media unavailable"));

    audio.active_bus_outputs.clear();
    audio.report_published_plan(&mut state, None);
    assert!(state.devices.active_bus_outputs.is_empty());
    assert!(state.audio_error.is_none());
    assert_eq!(state.devices.settings.bus_outputs.len(), 2);
}
