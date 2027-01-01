//! One bounded window per published plan. The graph owner retires pages, a
//! single producer fills them, and speculative readers never advance a cursor.
use super::{Mixer, Part, Progress, Project, Stereo, Timeline};
use std::{
    ops::Range,
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    thread::{self, JoinHandle},
    time::Duration,
};

const SLOTS: usize = 4;
const PAGE_BUDGET: usize = 8 * 1024 * 1024 / size_of::<Stereo>();
const EMPTY: u64 = u64::MAX;
const MISSED: &str = "Media prefetch missed the playback deadline. Playback stopped.";

#[derive(Default)]
struct Failure {
    missed: AtomicBool,
    message: OnceLock<String>,
}

#[derive(Default)]
pub(in super::super) struct Monitor(Option<Arc<Failure>>);

impl Failure {
    fn error(&self) -> Option<String> {
        self.message
            .get()
            .cloned()
            .or_else(|| self.missed.load(Ordering::Acquire).then(|| MISSED.into()))
    }
}

impl Monitor {
    pub(in super::super) fn error(&self) -> Option<String> {
        self.0.as_ref()?.error()
    }
}

struct Page {
    index: AtomicU64,
    present: Vec<AtomicBool>,
    // A late scratch reader can outlive the owner block. Atomic stereo pairs
    // keep such reads safe even while recycling an already retired page.
    frames: Vec<AtomicU64>,
}

struct Window {
    range: Range<u64>,
    width: u64,
    count: u64,
    first: u64,
    looping: bool,
    pages: Vec<Page>,
    retired: AtomicU64,
    stopped: AtomicBool,
    failure: Arc<Failure>,
}

impl Window {
    fn new(channels: usize, range: Range<u64>, frame: u64, looping: bool) -> Result<Self, String> {
        let width = PAGE_BUDGET.checked_div(channels).unwrap_or(0).min(16384);
        if width < super::super::BLOCK || !range.contains(&frame) {
            return Err("Invalid media window bounds.".into());
        }
        let count = (range.end - range.start).div_ceil(width as u64);
        let first = (frame - range.start) / width as u64;
        let mut pages = Vec::new();
        for _ in 0..count.min(SLOTS as u64) {
            let mut frames = Vec::new();
            frames
                .try_reserve_exact(width * channels)
                .map_err(|e| e.to_string())?;
            frames.resize_with(width * channels, || AtomicU64::new(EMPTY));
            pages.push(Page {
                index: AtomicU64::new(EMPTY),
                present: (0..channels).map(|_| AtomicBool::new(false)).collect(),
                frames,
            });
        }
        Ok(Self {
            range,
            width: width as u64,
            count,
            first,
            looping,
            pages,
            retired: AtomicU64::new(0),
            stopped: AtomicBool::new(false),
            failure: Arc::default(),
        })
    }

    fn page(&self, index: u64) -> Option<&Page> {
        self.pages
            .iter()
            .find(|page| page.index.load(Ordering::Acquire) == index)
    }

    fn index(&self, at: u64) -> u64 {
        (at - self.range.start) / self.width
    }

    fn contains(&self, at: u64, n: usize) -> bool {
        let end = at + n as u64;
        let first = self.index(at);
        let last = self.index((end.min(self.range.end) - 1).max(at));
        self.page(first).is_some()
            && (first == last || self.page(last).is_some())
            && (!self.looping || end <= self.range.end || self.page(0).is_some())
    }

    fn fill(
        &self,
        project: &Project,
        tracks: &[Vec<Part>],
        rate: f64,
        cancelled: Option<&AtomicBool>,
        waiter: &thread::Thread,
    ) -> Result<(), String> {
        let check = || {
            if self.stopped.load(Ordering::Acquire) {
                return Err("Media prefetch stopped.".into());
            }
            if cancelled.is_some_and(|flag| flag.load(Ordering::Relaxed)) {
                return Err("Export cancelled.".into());
            }
            Ok(())
        };
        let mut mixer = Mixer::new(project, rate)?;
        let capacity = self.pages.len() as u64;
        for sequence in 0u64.. {
            if (!self.looping && self.first + sequence >= self.count)
                || (capacity == self.count && sequence >= self.count)
            {
                return Ok(());
            }
            // Only release a slot after all usable results from that graph
            // fragment are final. Late helpers can no longer be adopted.
            while sequence >= self.retired.load(Ordering::Acquire) + capacity {
                check()?;
                thread::park();
            }
            check()?;
            let index = (self.first + sequence) % self.count;
            let start = self.range.start + index * self.width;
            let range = start..self.range.end.min(start + self.width);
            let page = &self.pages[(sequence % capacity) as usize];
            page.index.store(EMPTY, Ordering::Release);
            let mut channels = page
                .frames
                .chunks_exact(self.width as usize)
                .zip(&page.present);
            for parts in tracks {
                if parts.is_empty() {
                    continue;
                }
                check()?;
                let (channel, present) = channels.next().ok_or("Missing media channel.")?;
                let runs = mixer.runs(parts, &range, &check)?;
                present.store(!runs.is_empty(), Ordering::Relaxed);
                if runs.is_empty() {
                    continue;
                }
                for frame in channel {
                    frame.store(EMPTY, Ordering::Relaxed);
                }
                for run in runs {
                    let offset = (run.start - start) as usize;
                    for (frame, [l, r]) in channel[offset..].iter().zip(run.frames) {
                        // EMPTY encodes two NaNs. Validated samples cannot
                        // collide with it, including a silent but active clip.
                        let pair = u64::from(l.to_bits()) | (u64::from(r.to_bits()) << 32);
                        frame.store(pair, Ordering::Relaxed);
                    }
                }
            }
            check()?;
            page.index.store(index, Ordering::Release);
            waiter.unpark();
        }
        Ok(())
    }
}

#[derive(Clone)]
pub(super) struct Track {
    window: Arc<Window>,
    channel: usize,
}

impl Track {
    pub(super) fn mix(&self, mut at: u64, out: &mut [Stereo], mut active: bool) -> bool {
        let mut done = 0;
        while done < out.len() {
            let index = self.window.index(at);
            let Some(page) = self.window.page(index) else {
                // The owner checked and holds this entire fragment until
                // graph completion. Only abandoned scratch work can get here.
                return active;
            };
            let width = self.window.width as usize;
            let offset = ((at - self.window.range.start) % self.window.width) as usize;
            let n = (out.len() - done).min(width - offset);
            if !page.present[self.channel].load(Ordering::Relaxed) {
                done += n;
                at += n as u64;
                continue;
            }
            let first = self.channel * width + offset;
            for (i, frame) in page.frames[first..first + n].iter().enumerate() {
                let pair = frame.load(Ordering::Relaxed);
                if pair == EMPTY {
                    continue;
                }
                if !active {
                    out.fill([0.; 2]);
                    active = true;
                }
                out[done + i][0] += f32::from_bits(pair as u32);
                out[done + i][1] += f32::from_bits((pair >> 32) as u32);
            }
            done += n;
            at += n as u64;
        }
        active
    }
}

struct Worker {
    window: Arc<Window>,
    handle: Option<JoinHandle<()>>,
}

impl Drop for Worker {
    fn drop(&mut self) {
        // Playback graphs retire on the control or export thread.
        self.stop();
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

impl Worker {
    fn stop(&self) {
        self.window.stopped.store(true, Ordering::Release);
        if let Some(handle) = &self.handle {
            handle.thread().unpark();
        }
    }

    fn wait_for(&self, ready: impl Fn() -> bool) -> Result<(), String> {
        loop {
            if let Some(error) = self.window.failure.error() {
                return Err(error);
            }
            if ready() {
                return Ok(());
            }
            if self.handle.as_ref().is_none_or(JoinHandle::is_finished) {
                if let Some(error) = self.window.failure.error() {
                    return Err(error);
                }
                return ready()
                    .then_some(())
                    .ok_or_else(|| "Missing media snapshot page.".into());
            }
            thread::park_timeout(Duration::from_millis(2));
        }
    }

    fn advance(&self, at: u64) -> bool {
        let w = &self.window;
        let retired = w.retired.load(Ordering::Relaxed);
        let current = (w.first + retired) % w.count;
        let index = w.index(at);
        if index == current {
            return true;
        }
        if index != (current + 1) % w.count || (!w.looping && index < current) {
            return false;
        }
        w.retired.store(retired + 1, Ordering::Release);
        if let Some(handle) = &self.handle {
            handle.thread().unpark();
        }
        true
    }
}

#[derive(Default)]
pub(in super::super) struct Stream(Option<Worker>);

impl Stream {
    pub(super) fn start(
        project: &Project,
        tracks: Vec<Vec<Part>>,
        rate: f64,
        range: Range<u64>,
        frame: u64,
        looping: bool,
        progress: Option<&Progress>,
    ) -> Result<(Vec<Timeline>, Self), String> {
        let count = tracks.iter().filter(|parts| !parts.is_empty()).count();
        let window = Arc::new(Window::new(count, range, frame, looping)?);
        let mut timelines = Vec::with_capacity(tracks.len());
        let mut channel = 0;
        for parts in &tracks {
            let mut timeline = Timeline::default();
            if !parts.is_empty() {
                timeline.paged = Some(Track {
                    window: window.clone(),
                    channel,
                });
                channel += 1;
            }
            timelines.push(timeline);
        }
        let project = project.clone();
        let cancelled = progress.map(Progress::cancellation);
        let waiter = thread::current();
        let producer = window.clone();
        let handle = thread::Builder::new()
            .name("velto-media".into())
            .spawn(move || {
                let result = catch_unwind(AssertUnwindSafe(|| {
                    producer.fill(&project, &tracks, rate, cancelled.as_deref(), &waiter)
                }))
                .unwrap_or_else(|_| Err("Media prefetch worker failed.".into()));
                if let Err(message) = result
                    && !producer.stopped.load(Ordering::Acquire)
                {
                    let _ = producer.failure.message.set(message);
                }
                waiter.unpark();
            })
            .map_err(|e| format!("Cannot start media prefetch. {e}"))?;
        let stream = Self(Some(Worker {
            window,
            handle: Some(handle),
        }));
        stream.wait(frame, super::super::BLOCK)?;
        Ok((timelines, stream))
    }

    pub(in super::super) fn retire(&self) {
        if let Some(worker) = &self.0 {
            worker.stop();
        }
    }

    pub(super) fn enabled(&self) -> bool {
        self.0.is_some()
    }

    pub(in super::super) fn monitor(&self) -> Monitor {
        Monitor(self.0.as_ref().map(|worker| worker.window.failure.clone()))
    }

    pub(in super::super) fn check(&self) -> Result<(), String> {
        match self
            .0
            .as_ref()
            .and_then(|worker| worker.window.failure.error())
        {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }

    // Refill after control-thread latency compensation, before publication.
    pub(in super::super) fn prime(&self, at: u64) -> Result<(), String> {
        let Some(worker) = &self.0 else { return Ok(()) };
        let w = &worker.window;
        self.wait(at, super::super::BLOCK)?;
        if !w.looping && at >= w.range.end {
            return self.check();
        }
        let first = if at >= w.range.end { 0 } else { w.index(at) };
        let ahead = if w.looping { w.count } else { w.count - first };
        worker.wait_for(|| (0..ahead.min(3)).all(|i| w.page((first + i) % w.count).is_some()))
    }

    /// Control-thread priming and offline rendering only.
    pub(in super::super) fn wait(&self, mut at: u64, n: usize) -> Result<(), String> {
        let Some(worker) = &self.0 else { return Ok(()) };
        let w = &worker.window;
        if at >= w.range.end {
            if !w.looping {
                return Ok(());
            }
            at = w.range.start;
        }
        if !worker.advance(at) {
            return Err("Media cursor moved outside the scheduled window.".into());
        }
        worker.wait_for(|| w.contains(at, n))
    }

    /// Called once per graph fragment by the owner, never by a helper.
    pub(in super::super) fn ready(&self, at: u64, n: usize) -> bool {
        let Some(worker) = &self.0 else { return true };
        let w = &worker.window;
        if w.failure.message.get().is_some() || w.failure.missed.load(Ordering::Acquire) {
            return false;
        }
        if !worker.advance(at) || !w.contains(at, n) {
            w.failure.missed.store(true, Ordering::Release);
            worker.stop();
            return false;
        }
        true
    }

    // A fragment can include both the penultimate page and the entire
    // short final page. Retire the former before a wrap directly to page 0.
    pub(in super::super) fn consumed(&self, at: u64, n: usize) {
        let Some(worker) = &self.0 else { return };
        let last = at + n as u64 - 1;
        let w = &worker.window;
        if w.index(at) != w.index(last) && !worker.advance(last) {
            w.failure.missed.store(true, Ordering::Release);
            worker.stop();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Only page tags and cursor metadata, without a producer or signal data.
    fn fixture(start: u64, frame: u64) -> (Stream, Arc<Window>) {
        let window = Arc::new(Window::new(1, start..start + 100000, frame, true).unwrap());
        let stream = Stream(Some(Worker {
            window: window.clone(),
            handle: None,
        }));
        (stream, window)
    }

    #[test]
    fn streamed_media_seek_isolates_stale_pages_and_faults() {
        fn shareable<T: Send + Sync>() {}
        shareable::<Timeline>();
        assert!(Timeline::default().replayable());
        let (old, a) = fixture(7, 7);
        let (new, b) = fixture(7, 50007);
        assert_ne!(a.first, b.first);
        a.pages[0].index.store(b.first, Ordering::Release);
        assert!(!new.ready(50007, 128));
        assert_eq!(new.monitor().error().as_deref(), Some(MISSED));
        assert!(new.check().is_err());
        assert!(old.monitor().error().is_none());
        a.pages[0].index.store(a.first, Ordering::Release);
        assert!(old.ready(7, 128));
        assert_eq!(a.retired.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn streamed_media_delayed_input_wrap_accounts_for_the_available_prefix() {
        let (stream, w) = fixture(7, 100000);
        w.pages[0].index.store(w.first, Ordering::Release);
        let mut playback = crate::audio::Playback {
            frame: 99872,
            input_frame: 100000,
            looping: true,
            loop_start: w.range.start,
            loop_end: w.range.end,
            media_stream: stream,
            ..Default::default()
        };
        let n = playback.fragment_len(128);
        assert_eq!(n, 7);
        assert!(playback.media_stream.ready(playback.input_frame, n));
        playback.frame += n as u64;
        playback.input_frame += n as u64;
        assert_eq!(playback.frame, 99879);
        let next = playback.fragment_len(128 - n);
        assert_eq!(next, 121);
        assert!(!playback.media_stream.ready(playback.loop_start, next));
        assert_eq!(
            playback.media_stream.monitor().error().as_deref(),
            Some(MISSED)
        );
        assert!(w.stopped.load(Ordering::Acquire));
    }

    #[test]
    fn streamed_media_loop_checks_both_sides_and_retires_once() {
        let (stream, w) = fixture(7, 100000);
        assert_eq!(w.pages.len(), SLOTS);
        assert_eq!(w.first, w.count - 1);
        w.pages[0].index.store(w.first, Ordering::Release);
        assert!(w.contains(100000, 7));
        assert!(!w.contains(100000, 8));
        w.pages[1].index.store(0, Ordering::Release);
        assert!(w.contains(100000, 8));
        assert!(stream.ready(100000, 7));
        assert!(stream.ready(7, 128));
        assert!(stream.ready(7, 128));
        assert_eq!(w.retired.load(Ordering::Acquire), 1);
        assert!(!w.contains(7 + w.width - 1, 2));
        w.pages[2].index.store(1, Ordering::Release);
        assert!(w.contains(7 + w.width - 1, 2));
    }

    #[test]
    fn streamed_media_fragment_can_cross_the_entire_short_last_page_before_wrap() {
        let start = 23;
        let last = start + 5 * 16384;
        let at = last - 10;
        let w = Arc::new(Window::new(1, start..last + 3, at, true).unwrap());
        let stream = Stream(Some(Worker {
            window: w.clone(),
            handle: None,
        }));
        for (page, index) in w.pages.iter().zip([4, 5, 0]) {
            page.index.store(index, Ordering::Release);
        }
        assert!(stream.wait(at, 128).is_ok());
        assert!(stream.ready(at, 13));
        stream.consumed(at, 13);
        assert!(stream.ready(start, 115));
        assert_eq!(w.retired.load(Ordering::Acquire), 2);
        assert!(stream.check().is_ok());
    }

    #[test]
    fn streamed_media_export_reports_a_missing_page_or_worker_error() {
        let (stream, w) = fixture(0, 0);
        assert!(stream.wait(0, 128).unwrap_err().contains("Missing"));
        w.pages[0].index.store(0, Ordering::Release);
        assert!(stream.wait(0, 128).is_ok());
        w.failure
            .message
            .set("Snapshot read failed.".into())
            .unwrap();
        assert_eq!(stream.wait(0, 128).unwrap_err(), "Snapshot read failed.");
        assert!(!stream.ready(0, 128));
        assert_eq!(stream.check().unwrap_err(), "Snapshot read failed.");
    }
}
