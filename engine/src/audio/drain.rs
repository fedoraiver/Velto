//! Frame budgets only. The editor supplies no notes or transport position.
#[derive(Default)]
pub(super) struct Drain {
    pub(super) remaining: usize,
    pub(super) editor_events: u64,
}

impl Drain {
    pub(super) fn observe(&mut self, issued: u64, rate: usize, latency: usize, tail: usize) {
        if self.editor_events != issued {
            self.editor_events = issued;
            // An internal audition can start a voice even when the plug-in
            // reports no tail. The plan already caps declared tails at 30 s.
            self.remaining = self.remaining.max(latency + tail.max(2 * rate));
        }
    }

    pub(super) fn schedule(&mut self, frames: usize, live: bool, live_tail: usize) -> usize {
        let scheduled = frames.min(self.remaining);
        self.remaining -= scheduled;
        if live {
            self.remaining = self.remaining.max(live_tail);
            frames
        } else {
            scheduled
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stopped_editor_tap_schedules_latency_and_decay_once() {
        let mut drain = Drain::default();
        assert_eq!(drain.schedule(128, false, 1024), 0);
        // Both edges arrived before the callback. This is one window of
        // processing, even if the instrument declares a zero tail.
        drain.observe(2, 48_000, 1024, 0);
        assert_eq!(drain.schedule(128, false, 1024), 128);
        drain.observe(2, 48_000, 1024, 0);
        assert_eq!(drain.remaining, 96_000 + 1024 - 128);
        while drain.remaining > 127 {
            assert_eq!(drain.schedule(127, false, 1024), 127);
        }
        assert_eq!(drain.schedule(127, false, 1024), (97_024 - 128) % 127);
        assert_eq!(drain.schedule(128, false, 1024), 0);
        assert_eq!(drain.editor_events, 2);
    }

    #[test]
    fn editor_activity_extends_without_stacking_or_shortening_live_drain() {
        let mut drain = Drain::default();
        drain.observe(1, 44_100, 2048, 132_300);
        assert_eq!(drain.schedule(128, true, 2048), 128);
        assert_eq!(drain.remaining, 134_348 - 128);
        drain.observe(2, 44_100, 2048, 132_300);
        assert_eq!(drain.remaining, 134_348);
        assert_eq!(drain.schedule(128, true, 140_000), 128);
        drain.observe(3, 44_100, 2048, 132_300);
        assert_eq!(drain.remaining, 140_000);
    }
}
