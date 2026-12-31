//! Only the output callback advances project time. No IPC waits, locks, file
//! operations, heap allocation or graph destruction are allowed here.
use super::*;
use cpal::{FromSample, SizedSample};
use ringbuf::traits::Observer;

impl Callback {
    // A monitor can be disabled and enabled on the same stream and track
    // between two callbacks. Let the normal plan resolve a new subscription
    // before borrowing it, even if the previous ring still contains frames.
    pub(in super::super) fn update(&mut self, live: &mut live::Voices) -> bool {
        if self.current.is_some() {
            return false;
        }
        self.current = self.pending.try_pop();
        self.current
            .as_ref()
            .is_some_and(|pass| pass.watch.binding.input.is_some() && live.monitor.update())
    }

    pub(in super::super) fn write<T: SizedSample + FromSample<f32>>(
        &mut self,
        block: &mut [T],
        channels: usize,
        rate: f64,
        route: (usize, Option<usize>),
        live: &mut live::Voices,
    ) -> bool {
        let Some(pass) = &mut self.current else {
            return false;
        };
        let mut rendered = false;
        if pass.watch.active() {
            let count = block.len() / channels;
            let mut buffer = [[0.; 2]; BLOCK];
            let out = &mut buffer[..count];
            let result = pass.process(rate, out, live);
            if result == RUNNING || result == COMPLETE {
                for (frame, &[left, right]) in block.chunks_exact_mut(channels).zip(out.iter()) {
                    frame.fill(T::EQUILIBRIUM);
                    if let Some(index) = route.1 {
                        frame[route.0] = T::from_sample(left);
                        frame[index] = T::from_sample(right);
                    } else {
                        frame[route.0] = T::from_sample((left + right) * 0.5);
                    }
                }
                rendered = true;
                pass.watch.callbacks.fetch_add(1, Ordering::Release);
                if result == RUNNING {
                    return true;
                }
            }
            pass.watch
                .finish(if pass.watch.active() { result } else { STOPPED });
        } else {
            pass.watch.finish(STOPPED);
        }
        // A cancelled predecessor may still be waiting for the control poll.
        // If the return slot is full, retain ownership and resume normal audio.
        self.current = self.retired.try_push(self.current.take().unwrap()).err();
        rendered
    }
}

impl Pass {
    fn process(&mut self, rate: f64, out: &mut [Stereo], live: &mut live::Voices) -> u8 {
        let count = out.len();
        let discard = self.priming.min(count);
        let keep = self.remaining.min((count - discard) as u64) as usize;
        let n = discard + keep;
        let scheduled = (self.end - self.input_frame).min(n as u64) as usize;
        self.graph.begin_block(n, rate);
        if scheduled > 0 {
            let frame = self.input_frame;
            if !self.media.ready(frame, scheduled) {
                return MEDIA_GAP;
            }
            let source = &mut out[..scheduled];
            if let Some(input) = &self.watch.binding.input {
                let slot = live.monitor.output_buffer_mut();
                let Some(monitor) = slot else {
                    return INPUT_GAP;
                };
                if !Arc::ptr_eq(&monitor.stats, &input.stats)
                    || monitor.track != input.track
                    || monitor.frames.occupied_len() < scheduled
                {
                    return INPUT_GAP;
                }
                // Borrow only the already monitored stream. The private voice
                // queue has no sender, so no live MIDI can enter the file.
                let previous = monitor.route;
                monitor.resolve(&self.graph);
                if monitor.route.is_none() {
                    monitor.route = previous;
                    return INPUT_GAP;
                }
                std::mem::swap(slot, self.voices.monitor.output_buffer_mut());
                self.graph
                    .render(Some(frame), rate, source, Some(&mut self.voices));
                std::mem::swap(slot, self.voices.monitor.output_buffer_mut());
                slot.as_mut().unwrap().route = previous;
            } else {
                self.graph.render(Some(frame), rate, source, None);
            }
            self.media.consumed(frame, scheduled);
            self.input_frame += scheduled as u64;
        }
        // Keep monitoring current while latency and tails drain. Samples beyond
        // the half-open source range must never enter a delayed insert.
        if self.watch.binding.input.is_some()
            && count > scheduled
            && let Some(monitor) = live.monitor.output_buffer_mut()
        {
            monitor.frames.skip(count - scheduled);
        }
        if scheduled < n {
            self.graph.render(None, rate, &mut out[scheduled..n], None);
        }
        out[..discard].fill([0.; 2]);
        let captured = &out[discard..n];
        if captured.iter().flatten().any(|x| !x.is_finite()) {
            return INVALID_SAMPLE;
        }
        if self.frames.push_slice(captured) != keep {
            return OVERFLOW;
        }
        self.priming -= discard;
        self.remaining -= keep as u64;
        if self.remaining == 0 {
            COMPLETE
        } else {
            RUNNING
        }
    }
}
