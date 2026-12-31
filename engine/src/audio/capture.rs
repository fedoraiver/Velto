//! A single input stream owns the source. Monitoring subscribes independently
//! of playback plans and never passes through the offline graph.
use super::{
    Graph, Stereo,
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
    atomic::{AtomicU64, Ordering::Relaxed},
};
use triple_buffer::{Input, Output, TripleBuffer};

pub(crate) struct Capture {
    _stream: Option<cpal::Stream>,
    info: StreamInfo,
    stats: Arc<Stats>,
    // The mixer uses the first feed. A worker can consume the same routed
    // input independently on the second feed, even with monitoring disabled.
    pub(crate) feeds: [Feed; 2],
}

pub(crate) struct Feed {
    writer: Input<Option<HeapProd<Stereo>>>,
    pub(crate) drops: Arc<AtomicU64>,
}

impl Feed {
    fn pair() -> (Self, Destination) {
        let (writer, queue) = TripleBuffer::default().split();
        let drops = Arc::<AtomicU64>::default();
        (
            Self {
                writer,
                drops: drops.clone(),
            },
            Destination { queue, drops },
        )
    }

    pub(crate) fn subscribe(&mut self, capacity: usize) -> HeapCons<Stereo> {
        let (writer, frames) = HeapRb::new(capacity).split();
        self.writer.write(Some(writer));
        frames
    }

    pub(crate) fn unsubscribe(&mut self) {
        self.writer.write(None);
    }
}

struct Destination {
    queue: Output<Option<HeapProd<Stereo>>>,
    drops: Arc<AtomicU64>,
}

struct Source {
    destinations: [Destination; 2],
    stats: Arc<Stats>,
    channels: usize,
    left: usize,
    right: usize,
}

impl Source {
    fn receive<T: SizedSample>(&mut self, samples: &[T])
    where
        f32: FromSample<T>,
    {
        let frames = samples.chunks_exact(self.channels);
        self.stats.frames.store(frames.len() as u32, Relaxed);
        for dest in &mut self.destinations {
            dest.queue.update();
        }
        if self
            .destinations
            .iter()
            .all(|dest| dest.queue.output_buffer().is_none())
        {
            return;
        }
        let mut drops = [0; 2];
        for frame in frames {
            let pair = [
                frame[self.left].to_sample::<f32>(),
                frame[self.right].to_sample::<f32>(),
            ];
            for (dest, lost) in self.destinations.iter_mut().zip(&mut drops) {
                if let Some(queue) = dest.queue.output_buffer_mut()
                    && queue.try_push(pair).is_err()
                {
                    // Publish the first gap before any subsequent frame can
                    // reach a consumer that is concurrently finishing a take.
                    if *lost == 0 {
                        dest.drops.fetch_add(1, Relaxed);
                    }
                    *lost += 1;
                }
            }
        }
        for (dest, lost) in self.destinations.iter().zip(drops) {
            if lost > 1 {
                dest.drops.fetch_add(lost - 1, Relaxed);
            }
        }
    }
}

impl Capture {
    fn pair(info: StreamInfo) -> (Self, Source) {
        let (monitor, mixer) = Feed::pair();
        let (feed, worker) = Feed::pair();
        let stats = Arc::<Stats>::default();
        let left = usize::from(info.route[0] - 1);
        let source = Source {
            destinations: [mixer, worker],
            stats: stats.clone(),
            channels: usize::from(info.channels),
            left,
            right: info.route.get(1).map_or(left, |n| usize::from(*n - 1)),
        };
        (
            Self {
                _stream: None,
                info,
                stats,
                feeds: [monitor, feed],
            },
            source,
        )
    }

    #[cfg(test)]
    pub(crate) fn simulated(info: StreamInfo) -> Self {
        Self::pair(info).0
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
        let config = config(&info);
        let (mut input, mut source) = Self::pair(info);
        let errors = input.stats.clone();
        let stream = device
            .build_input_stream(
                config,
                move |data: &[T], _callback| {
                    #[cfg(target_os = "windows")]
                    {
                        let stamp = _callback.timestamp();
                        source.stats.timing(stamp.capture, stamp.callback);
                    }
                    source.receive(data);
                },
                move |e| errors.error(e),
                None,
            )
            .map_err(|e| e.to_string())?;
        input.info.buffer_frames = buffer_frames(&stream);
        stream.play().map_err(|e| e.to_string())?;
        input._stream = Some(stream);
        Ok(input)
    }

    pub(crate) fn sample_rate(&self) -> u32 {
        self.info.sample_rate
    }
    pub(crate) fn failed(&self) -> bool {
        self.stats.failed.load(Relaxed)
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
    track: TrackId,
    route: Option<usize>,
    frames: HeapCons<Stereo>,
    stats: Arc<Stats>,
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
