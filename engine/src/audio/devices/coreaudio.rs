//! Core Audio checks run on the control thread, except for the host clock
//! and the atomic callback guards. No device query runs in a data callback.
use super::{Endpoint, Stats, StreamInfo};
use cpal::StreamInstant;
use std::sync::atomic::Ordering::Relaxed;

#[cfg(target_os = "macos")]
pub(in super::super) fn verify_opened(
    direction: super::Direction,
    device: &cpal::Device,
    info: &StreamInfo,
) -> Result<(), String> {
    // A nominal rate switch can also change the available hardware channels.
    // CPAL has initialized the unit but no callback has been started yet.
    let current = direction.endpoint(device, false)?;
    if !matches_stream(&current, info) {
        return Err(format!(
            "Core Audio {} device, rate or layout changed. Refresh devices and select again.",
            direction.label()
        ));
    }
    Ok(())
}

fn matches_stream(current: &Endpoint, info: &StreamInfo) -> bool {
    current.id == info.id
        && current.default_rate == Some(info.sample_rate)
        && current.formats.iter().any(|f| {
            f.channels == info.channels
                && f.sample_format == info.sample_format
                && (f.min_rate..=f.max_rate).contains(&info.sample_rate)
        })
}

#[cfg(target_os = "macos")]
pub(in super::super) fn now() -> StreamInstant {
    #[link(name = "CoreAudio", kind = "framework")]
    unsafe extern "C" {
        fn AudioGetCurrentHostTime() -> u64;
        fn AudioConvertHostTimeToNanos(host_time: u64) -> u64;
    }
    // SAFETY: Both clock functions take only scalar values, require no device,
    // and use the same Mach time base as the HAL audio timestamp.
    StreamInstant::from_nanos(unsafe { AudioConvertHostTimeToNanos(AudioGetCurrentHostTime()) })
}

impl Stats {
    pub(in super::super) fn accepts_buffer(&self, samples: usize, channels: usize) -> bool {
        if channels == 0 || !samples.is_multiple_of(channels) {
            self.failed.store(true, Relaxed);
        }
        samples != 0 && !self.failed.load(Relaxed)
    }

    // CPAL 0.18.2 puts the HAL first-frame time in timestamp.callback.
    // Its capture/playback fields shift that time by another buffer (cpal#1398).
    // Observe the callback clock separately. Never adjust the recording range.
    pub(in super::super) fn capture_time(
        &self,
        first_frame: StreamInstant,
        observed: StreamInstant,
    ) -> Option<(u64, u64)> {
        self.timing(first_frame, observed);
        Some((
            u64::try_from(first_frame.as_nanos()).ok()?,
            u64::try_from(observed.as_nanos()).ok()?,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::super::{AudioSettings, DeviceList, Direction};
    use super::*;
    use cpal::{
        SampleFormat, SupportedBufferSize, SupportedStreamConfig, SupportedStreamConfigRange,
    };

    const UID: &str = "coreaudio:USB:Studio:7";
    const BUFFER: SupportedBufferSize = SupportedBufferSize::Range { min: 64, max: 512 };

    fn aggregate(direction: Direction, rate: u32) -> Endpoint {
        direction
            .describe(
                UID.into(),
                "Studio".into(),
                true,
                Some(SupportedStreamConfig::new(
                    1,
                    rate,
                    BUFFER,
                    SampleFormat::I16,
                )),
                vec![
                    SupportedStreamConfigRange::new(8, 44100, 48000, BUFFER, SampleFormat::F32),
                    SupportedStreamConfigRange::new(4, 96000, 96000, BUFFER, SampleFormat::F32),
                ],
            )
            .unwrap()
    }

    #[test]
    fn coreaudio_duplex_keeps_the_full_layout_and_ordered_channel_numbers() {
        let list = DeviceList {
            inputs: vec![aggregate(Direction::Input, 44100)],
            outputs: vec![aggregate(Direction::Output, 48000)],
            ..Default::default()
        };
        let mut settings = AudioSettings::default();
        let output = Direction::Output.select(&list, &settings).unwrap();
        assert_eq!(output.route, [1, 2]);
        assert_eq!(output.channels, 8);
        assert_eq!(output.sample_format, "f32");
        assert!(Direction::Input.select(&list, &settings).is_err());
        settings.input = Some(UID.into());
        let input = Direction::Input.select(&list, &settings).unwrap();
        assert_eq!(input.route, [1]);
        assert_eq!((input.sample_rate, output.sample_rate), (44100, 48000));
        settings.output_channels = vec![7, 2];
        settings.input_channels = vec![8, 3];
        settings.buffer_frames = Some(512);
        settings.sample_rate = Some(48000);
        assert_eq!(
            Direction::Input.select(&list, &settings).unwrap().route,
            [8, 3]
        );
        assert_eq!(
            Direction::Output.select(&list, &settings).unwrap().route,
            [7, 2]
        );
        for (rate, frames) in [(96000, 512), (88200, 128), (48000, 513)] {
            settings.sample_rate = Some(rate);
            settings.buffer_frames = Some(frames);
            for direction in [Direction::Output, Direction::Input] {
                assert!(direction.select(&list, &settings).is_err());
            }
        }
    }

    #[test]
    fn coreaudio_requires_real_input_ranges_and_an_unambiguous_default() {
        let default = SupportedStreamConfig::new(2, 48000, BUFFER, SampleFormat::F32);
        // A stale default format alone cannot authorize opening a loopback tap.
        assert!(
            Direction::Input
                .describe(UID.into(), "Studio".into(), true, Some(default), vec![])
                .is_err()
        );
        let mut list = DeviceList {
            outputs: vec![aggregate(Direction::Output, 0)],
            ..Default::default()
        };
        let mut settings = AudioSettings::default();
        assert!(Direction::Output.select(&list, &settings).is_err());
        settings.sample_rate = Some(48000);
        assert!(Direction::Output.select(&list, &settings).is_ok());
        let mut duplicate = list.outputs[0].clone();
        duplicate.is_default = false;
        list.outputs.push(duplicate);
        assert!(Direction::Output.select(&list, &settings).is_err());
        settings.output = Some(UID.into());
        assert!(Direction::Output.select(&list, &settings).is_err());
    }

    #[test]
    fn coreaudio_rate_switch_rechecks_identity_and_layout_before_start() {
        let direction = Direction::Input;
        let mut settings = AudioSettings {
            input: Some(UID.into()),
            sample_rate: Some(96000),
            input_channels: vec![4, 1],
            ..Default::default()
        };
        let info = direction
            .choose(&aggregate(direction, 48000), &settings)
            .unwrap();
        assert_eq!(info.channels, 4);
        let mut current = aggregate(direction, 96000);
        assert!(matches_stream(&current, &info));
        assert!(!matches_stream(&aggregate(direction, 48000), &info));
        current.default_rate = None;
        assert!(!matches_stream(&current, &info));
        current.default_rate = Some(info.sample_rate);
        current.id.push('0');
        assert!(!matches_stream(&current, &info));
        current.id = UID.into();
        current.formats[1].channels = 2;
        assert!(!matches_stream(&current, &info));
        for route in [vec![0], vec![1, 1], vec![1, 2, 3], vec![5]] {
            settings.input_channels = route;
            assert!(
                direction
                    .choose(&aggregate(direction, 96000), &settings)
                    .is_err()
            );
        }
    }

    #[test]
    fn coreaudio_callback_gates_close_on_device_loss_or_incomplete_frames() {
        let stats = Stats::default();
        assert!(!stats.accepts_buffer(0, 8));
        assert!(stats.accepts_buffer(1024, 8));
        stats.error(cpal::ErrorKind::Xrun.into());
        assert_eq!(stats.xruns.load(Relaxed), 1);
        assert!(stats.accepts_buffer(1024, 8));
        stats.error(cpal::ErrorKind::StreamInvalidated.into());
        assert!(!stats.accepts_buffer(1024, 8));
        let stats = Stats::default();
        assert!(!stats.accepts_buffer(1023, 8));
        assert!(!stats.accepts_buffer(1024, 8));
    }

    #[test]
    fn coreaudio_timing_uses_the_hal_frame_clock_without_a_buffer_offset() {
        let stats = Stats::default();
        let first = StreamInstant::from_nanos(100_000_000);
        let observed = StreamInstant::from_nanos(103_000_000);
        assert_eq!(
            stats.capture_time(first, observed),
            Some((100_000_000, 103_000_000))
        );
        assert_eq!(stats.timestamp_latency_ns.load(Relaxed), 3_000_000);
        stats.timing(observed, first);
        assert_eq!(stats.timestamp_latency_ns.load(Relaxed), 0);
    }
}
