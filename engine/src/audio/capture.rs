//! A single input stream owns the source. Monitoring subscribes independently
//! of playback plans and never passes through the offline graph.
use super::{
    Graph, Stereo,
    channels::Layout,
    devices::{Stats, buffer_frames, config},
    graph::Channel,
    live::TrackId,
};
use crate::model::devices::{DeviceStatus, StreamInfo};
use cpal::{
    FromSample, SizedSample,
    traits::{DeviceTrait, StreamTrait},
};
use ringbuf::{
    HeapCons, HeapProd, HeapRb,
    traits::{Consumer, Producer, Split},
};
use std::sync::{
    Arc,
    atomic::{
        AtomicU64,
        Ordering::{Relaxed, Release},
    },
};
use triple_buffer::{Input, Output, TripleBuffer};

#[cfg(any(target_os = "macos", test))]
mod microphone;

pub(crate) struct Capture {
    _stream: Option<cpal::Stream>,
    #[cfg(target_os = "macos")]
    access_checked: std::cell::Cell<std::time::Instant>,
    info: StreamInfo,
    pub(super) stats: Arc<Stats>,
    // The mixer uses the first feed. A worker can consume the same routed
    // input independently on the second feed, even with monitoring disabled.
    pub(crate) feeds: [Feed; 2],
}

pub(crate) struct Feed {
    writer: Input<Option<Subscription>>,
    pub(super) drops: Arc<AtomicU64>,
}

#[derive(Clone, Copy, Default)]
pub(crate) struct CaptureTiming {
    // Distance between the first frames of two input callbacks, in frames
    // and driver clock nanoseconds. Never compare different stream origins.
    pub(crate) span: Option<(u64, u64)>,
    pub(crate) latency_ns: Option<u64>,
    // Sampled only when the callback accepts the last block of this take.
    pub(crate) end_xruns: Option<u64>,
}

struct Clock {
    frames: u64,
    limit: u64,
    first: Option<u64>,
    last: Option<u64>,
    report: Input<CaptureTiming>,
}

impl Clock {
    fn observe(&mut self, frames: usize, stamp: Option<(u64, u64)>, xruns: &AtomicU64) -> usize {
        let count = (frames as u64).min(self.limit - self.frames);
        if count == 0 {
            return 0;
        }
        // Equal instants can mean an unknown driver delay. A missing or
        // reversed timestamp also breaks the continuous observation window.
        let stamp = stamp.filter(|&(capture, callback)| capture > 0 && capture < callback);
        let capture = stamp.map(|(capture, _)| capture);
        if self.frames == 0 {
            self.first = capture;
        } else if capture <= self.last {
            self.first = None;
        }
        self.last = capture;
        // The block is already in hand. Publish the cutoff before exposing
        // any of its frames, including when monitoring continues past it.
        self.report.write(CaptureTiming {
            end_xruns: (self.frames + count == self.limit).then(|| xruns.load(Relaxed)),
            span: self
                .first
                .zip(capture)
                .filter(|_| self.frames != 0)
                .map(|(first, now)| (self.frames, now - first)),
            latency_ns: stamp.map(|(capture, callback)| callback - capture),
        });
        self.frames += count;
        count as usize
    }
}

struct Subscription {
    frames: HeapProd<Stereo>,
    drops: Arc<AtomicU64>,
    clock: Option<Clock>,
}

pub(crate) struct RecordingInput {
    pub(crate) frames: HeapCons<Stereo>,
    pub(crate) drops: Arc<AtomicU64>,
    pub(crate) timing: Output<CaptureTiming>,
}

impl Feed {
    fn pair() -> (Self, Destination) {
        let (writer, queue) = TripleBuffer::default().split();
        (
            Self {
                writer,
                drops: Arc::default(),
            },
            Destination { queue },
        )
    }

    pub(crate) fn subscribe(&mut self, capacity: usize) -> HeapCons<Stereo> {
        let (producer, frames) = HeapRb::new(capacity).split();
        self.writer.write(Some(Subscription {
            frames: producer,
            drops: self.drops.clone(),
            clock: None,
        }));
        frames
    }

    fn record(&mut self, capacity: usize, limit: u64, xruns: &AtomicU64) -> (RecordingInput, u64) {
        let (producer, frames) = HeapRb::new(capacity).split();
        let (report, timing) = TripleBuffer::default().split();
        // A callback finishing an older subscription must never charge a
        // newly armed take for its drops, including the end-of-block batch.
        let drops = Arc::<AtomicU64>::default();
        // File creation and queue allocation are outside the subscription.
        let start_xruns = xruns.load(Relaxed);
        self.writer.write(Some(Subscription {
            frames: producer,
            drops: drops.clone(),
            clock: Some(Clock {
                frames: 0,
                limit,
                first: None,
                last: None,
                report,
            }),
        }));
        (
            RecordingInput {
                frames,
                drops,
                timing,
            },
            start_xruns,
        )
    }

    pub(crate) fn unsubscribe(&mut self) {
        self.writer.write(None);
    }
}

struct Destination {
    queue: Output<Option<Subscription>>,
}

struct Source {
    destinations: [Destination; 2],
    stats: Arc<Stats>,
    channels: usize,
    layout: Layout,
}

impl Source {
    fn receive<T: SizedSample>(&mut self, samples: &[T], stamp: Option<(u64, u64)>)
    where
        f32: FromSample<T>,
    {
        #[cfg(not(target_os = "macos"))]
        if !samples.len().is_multiple_of(self.channels) || self.stats.failed.load(Relaxed) {
            self.stats.failed.store(true, Relaxed);
            return;
        }
        let frames = samples.chunks_exact(self.channels);
        self.stats.frames.store(frames.len() as u32, Relaxed);
        let mut counts = [0; 2];
        for (dest, count) in self.destinations.iter_mut().zip(&mut counts) {
            dest.queue.update();
            if let Some(sub) = dest.queue.output_buffer_mut() {
                *count = match &mut sub.clock {
                    Some(clock) => clock.observe(frames.len(), stamp, &self.stats.xruns),
                    None => frames.len(),
                };
            }
        }
        if counts == [0; 2] {
            return;
        }
        let mut drops = [0; 2];
        for (index, frame) in frames.enumerate() {
            let pair = self.layout.read(frame);
            for (i, dest) in self.destinations.iter_mut().enumerate() {
                if index < counts[i]
                    && let Some(sub) = dest.queue.output_buffer_mut()
                    && sub.frames.try_push(pair).is_err()
                {
                    // Publish the first gap before any subsequent frame can
                    // reach a consumer that is concurrently finishing a take.
                    if drops[i] == 0 {
                        sub.drops.fetch_add(1, Release);
                    }
                    drops[i] += 1;
                    if let Some(clock) = &mut sub.clock {
                        // Preserve a contiguous prefix. Never enqueue a
                        // post-gap frame even if the reader frees space now.
                        drops[i] += (counts[i] - index - 1) as u64;
                        counts[i] = 0;
                        clock.limit = clock.frames;
                    }
                }
            }
        }
        for (dest, lost) in self.destinations.iter().zip(drops) {
            if lost > 1
                && let Some(sub) = dest.queue.output_buffer()
            {
                sub.drops.fetch_add(lost - 1, Relaxed);
            }
        }
    }
}

impl Capture {
    fn pair(info: StreamInfo) -> Result<(Self, Source), String> {
        let layout = Layout::new(info.channels, &info.route)?;
        let (monitor, mixer) = Feed::pair();
        let (feed, worker) = Feed::pair();
        let stats = Arc::<Stats>::default();
        let source = Source {
            destinations: [mixer, worker],
            stats: stats.clone(),
            channels: usize::from(info.channels),
            layout,
        };
        Ok((
            Self {
                _stream: None,
                #[cfg(target_os = "macos")]
                access_checked: std::cell::Cell::new(std::time::Instant::now()),
                info,
                stats,
                feeds: [monitor, feed],
            },
            source,
        ))
    }

    #[cfg(test)]
    pub(crate) fn simulated(info: StreamInfo) -> Self {
        Self::pair(info).unwrap().0
    }

    #[cfg(test)]
    pub(crate) fn simulate_disconnect(&self) {
        self.stats.failed.store(true, Relaxed);
    }

    pub(super) fn open<T: SizedSample>(
        device: cpal::Device,
        info: StreamInfo,
    ) -> Result<Self, String>
    where
        f32: FromSample<T>,
    {
        // Only the session's authorized, explicit arm reaches this point.
        #[cfg(target_os = "macos")]
        microphone::system::authorize()?;
        let config = config(&info);
        let (mut input, mut source) = Self::pair(info)?;
        let errors = input.stats.clone();
        let stream = device
            .build_input_stream(
                config,
                move |data: &[T], _callback| {
                    #[cfg(target_os = "windows")]
                    let timestamp = {
                        let stamp = _callback.timestamp();
                        source.stats.timing(stamp.capture, stamp.callback);
                        u64::try_from(stamp.capture.as_nanos())
                            .ok()
                            .zip(u64::try_from(stamp.callback.as_nanos()).ok())
                    };
                    #[cfg(target_os = "macos")]
                    let timestamp = {
                        if !source.stats.accepts_buffer(data.len(), source.channels) {
                            return;
                        }
                        source.stats.capture_time(
                            _callback.timestamp().callback,
                            super::devices::coreaudio::now(),
                        )
                    };
                    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
                    let timestamp = None;
                    source.receive(data, timestamp);
                },
                move |e| errors.error(e),
                None,
            )
            .map_err(|e| e.to_string())?;
        #[cfg(target_os = "macos")]
        super::devices::coreaudio::verify_opened(
            super::devices::Direction::Input,
            &device,
            &input.info,
        )?;
        input.info.buffer_frames = buffer_frames(&stream);
        #[cfg(not(target_os = "macos"))]
        super::devices::Direction::Input.recheck(&device, &input.info)?;
        stream.play().map_err(|e| e.to_string())?;
        input._stream = Some(stream);
        Ok(input)
    }

    pub(crate) fn sample_rate(&self) -> u32 {
        self.info.sample_rate
    }
    // Admission and publication cannot rely on the periodic permission poll.
    pub(crate) fn export_available(&self) -> bool {
        #[cfg(target_os = "macos")]
        if self._stream.is_some() && !microphone::system::authorized() {
            self.stats.failed.store(true, Relaxed);
        }
        !self.stats.failed.load(Relaxed)
    }

    pub(crate) fn failed(&self) -> bool {
        // A revoked grant can leave a silent stream instead of a driver
        // error. Poll only open hardware on the control thread, without UI.
        #[cfg(target_os = "macos")]
        if self._stream.is_some()
            && microphone::revoked(
                &self.access_checked,
                std::time::Instant::now(),
                microphone::system::authorized,
            )
        {
            self.stats.failed.store(true, Relaxed);
        }
        self.stats.failed.load(Relaxed)
    }

    pub(crate) fn record(&mut self, capacity: usize, limit: u64) -> (RecordingInput, u64) {
        self.feeds[1].record(capacity, limit, &self.stats.xruns)
    }

    pub(crate) fn xruns(&self) -> u64 {
        self.stats.xruns.load(Relaxed)
    }

    pub(crate) fn report(&mut self, status: &mut DeviceStatus) {
        self.stats.update(&mut self.info);
        status.input = Some(self.info.clone());
        status.monitor_drops = self.feeds[0].drops.load(Relaxed);
        status.monitor_misses = self.stats.misses.load(Relaxed);
    }

    pub(crate) fn monitor(&mut self, track: &str) -> Monitor {
        // A new pair on every enable prevents playing stale input after a mute.
        let capacity = (self.info.requested_frames.unwrap_or(2048) * 2).max(2048);
        let frames = self.feeds[0].subscribe(capacity as usize);
        Monitor {
            track: TrackId::new(track),
            route: None,
            frames,
            stats: self.stats.clone(),
        }
    }

    pub(crate) fn stop_monitor(&mut self) {
        self.feeds[0].unsubscribe();
    }
}

pub(crate) struct Monitor {
    pub(super) track: TrackId,
    pub(super) route: Option<usize>,
    pub(super) frames: HeapCons<Stereo>,
    pub(super) stats: Arc<Stats>,
}

impl Monitor {
    pub(super) fn resolve(&mut self, graph: &Graph) {
        self.route = graph.routes.get(&self.track).copied();
    }

    pub(super) fn render(&mut self, frames: usize, channels: &mut [Channel]) {
        let mut target = self.route.map(|i| channels[i].input(frames));
        for i in 0..frames {
            let Some(pair) = self.frames.try_pop() else {
                self.stats.misses.fetch_add((frames - i) as u64, Relaxed);
                break;
            };
            if let Some(out) = &mut target {
                out[i][0] += pair[0];
                out[i][1] += pair[1];
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coreaudio_capture_keeps_the_chosen_slots_and_latches_driver_loss() {
        use crate::audio::devices::Direction;
        use crate::model::devices::{AudioSettings, DeviceList, Endpoint, Format};

        let uid = "coreaudio:Studio:Aggregate";
        let list = DeviceList {
            inputs: vec![Endpoint {
                id: uid.into(),
                name: "Studio".into(),
                is_default: true,
                default_rate: Some(48000),
                formats: vec![Format {
                    channels: 8,
                    min_rate: 48000,
                    max_rate: 48000,
                    sample_format: "f32".into(),
                    buffer_frames: None,
                }],
            }],
            ..Default::default()
        };
        for (route, slots) in [(vec![8, 2], (7, Some(1))), (vec![5], (4, None))] {
            let settings = AudioSettings {
                input: Some(uid.into()),
                input_channels: route.clone(),
                ..Default::default()
            };
            let info = Direction::Input.select(&list, &settings).unwrap();
            let (mut capture, source) = Capture::pair(info).unwrap();
            assert_eq!(source.channels, 8);
            assert_eq!(source.layout.offsets, slots);
            source.stats.error(cpal::ErrorKind::Xrun.into());
            assert_eq!(capture.xruns(), 1);
            assert!(!capture.failed());
            let mut status = DeviceStatus::default();
            capture.report(&mut status);
            let report = status.input.unwrap();
            assert_eq!(report.id, uid);
            assert_eq!(report.route, route);
            assert_eq!(report.xruns, 1);
            source
                .stats
                .error(cpal::ErrorKind::DeviceNotAvailable.into());
            assert!(capture.failed());
            assert!(!source.stats.accepts_buffer(512, 8));
        }
    }

    #[test]
    fn capture_span_uses_callback_starts_and_excludes_frames_after_punch_out() {
        let xruns = AtomicU64::new(7);
        let (report, mut timing) = TripleBuffer::default().split();
        let mut clock = Clock {
            frames: 0,
            limit: 500,
            first: None,
            last: None,
            report,
        };
        assert_eq!(clock.observe(0, Some((1, 2)), &xruns), 0);
        assert_eq!(clock.observe(192, Some((100, 120)), &xruns), 192);
        assert_eq!(timing.read().span, None);
        assert_eq!(
            clock.observe(256, Some((4_000_100, 6_000_100)), &xruns),
            256
        );
        assert_eq!(timing.read().span, Some((192, 4_000_000)));
        assert_eq!(timing.read().latency_ns, Some(2_000_000));
        assert_eq!(clock.observe(128, Some((9_333_434, 9_333_444)), &xruns), 52);
        xruns.fetch_add(1, Relaxed);
        assert_eq!(clock.observe(128, None, &xruns), 0);
        assert_eq!(timing.read().end_xruns, Some(7));
        assert_eq!(timing.read().span, Some((448, 9_333_334)));
        assert_eq!(timing.read().latency_ns, Some(10));
    }

    #[test]
    fn capture_timing_rejects_missing_reversed_and_discontinuous_stamps() {
        for stamp in [None, Some((0, 5)), Some((5, 5)), Some((7, 6)), Some((8, 9))] {
            let xruns = AtomicU64::new(7);
            let (report, mut timing) = TripleBuffer::default().split();
            let mut clock = Clock {
                frames: 0,
                limit: 100,
                first: None,
                last: None,
                report,
            };
            clock.observe(4, Some((10, 15)), &xruns);
            clock.observe(4, stamp, &xruns);
            assert_eq!(timing.read().span, None);
            if stamp != Some((8, 9)) {
                assert_eq!(timing.read().latency_ns, None);
            }
            clock.observe(4, Some((20, 25)), &xruns);
            assert_eq!(timing.read().span, None);
        }
    }

    #[test]
    fn recording_drops_stay_with_the_subscription_that_overflowed() {
        let (mut feed, mut destination) = Feed::pair();
        let xruns = AtomicU64::new(3);
        let (old, first) = feed.record(8, 20, &xruns);
        destination.queue.update();
        xruns.fetch_add(1, Relaxed);
        let (new, second) = feed.record(8, 20, &xruns);
        assert_eq!((first, second), (3, 4));
        let previous = destination.queue.output_buffer().as_ref().unwrap();
        previous.drops.fetch_add(3, Relaxed);
        assert_eq!(old.drops.load(Relaxed), 3);
        assert_eq!(new.drops.load(Relaxed), 0);
    }
}
