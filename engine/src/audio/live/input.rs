//! Control-thread ownership and admission. One entry represents one resolved
//! track. The device receives only prepared voices and bounded slot masks.
use super::{Event, Input, LastStart, Note, Overrides, POLYPHONY, Project, Sound, TrackId, Voice};
use crate::audio::midi_chain::controller;
use crate::model::live::{MidiAction, MidiInput};
use crate::model::midi_chain;
use ringbuf::traits::{Observer, Producer};

const CONTROLS: usize = 128;

pub(crate) struct Held {
    pub connection: u64,
    pub input: MidiInput,
    list: bool,
    slots: u64,
    deferred: bool,
}

impl Held {
    fn matches(&self, connection: u64, input: &MidiInput) -> bool {
        self.connection == connection
            && self.input.source == input.source
            && self.input.window == input.window
            && self.input.trigger_id == input.trigger_id
            && !self.deferred
            && self.input.held()
    }

    fn same_route(&self, other: &Self) -> bool {
        self.connection == other.connection
            && self.input.source == other.input.source
            && self.input.window == other.input.window
            && self.input.channel == other.input.channel
            && self.input.target == other.input.target
    }

    fn controller(&self) -> Option<u8> {
        if self.input.action == MidiAction::Sustain {
            Some(64)
        } else {
            self.input.controller
        }
    }

    fn is_note_or_pedal(&self) -> bool {
        self.slots != 0 || self.controller() == Some(64)
    }

    fn same_control(&self, other: &Self) -> bool {
        self.same_route(other)
            && match self.controller() {
                Some(controller) => other.controller() == Some(controller),
                None => self.input.action == other.input.action,
            }
    }

    // A hardware wheel streams updates under one trigger. Distinct held
    // controls still form a stack, while latched values replace one another.
    fn replaces(&self, previous: &Self) -> bool {
        self.same_control(previous)
            && self.input.held() == previous.input.held()
            && (!self.input.held() || self.input.trigger_id == previous.input.trigger_id)
    }

    fn count(&self) -> usize {
        self.slots.count_ones().max(1) as usize
    }
}

#[derive(Default)]
struct ChannelState {
    slots: u64,
    sustain: bool,
    program: Option<u8>,
    controls: Overrides,
}

impl ChannelState {
    fn sound(&self, track: Sound) -> Sound {
        match self.program {
            Some(0) => Sound::Sine,
            Some(1) => Sound::Triangle,
            Some(2) => Sound::Saw,
            Some(3) => Sound::Square,
            Some(4) => Sound::Noise,
            _ => track,
        }
    }
}

impl Input {
    pub(crate) fn has_notes(&self) -> bool {
        self.reserved != 0 || self.slots() != 0
    }

    // Controllers work before a stream exists. No device events are needed
    // until the first live note, which reads the current channel state.
    pub(crate) fn attach(&mut self, pending: &mut Self) {
        debug_assert!(pending.events.is_none() && pending.slots() == 0);
        self.held.append(&mut pending.held);
    }

    fn slots(&self) -> u64 {
        self.held.iter().fold(0, |bits, h| bits | h.slots)
    }

    pub(crate) fn len(&self) -> usize {
        self.slots().count_ones() as usize
    }

    #[cfg(test)]
    pub(crate) fn controls(&self) -> impl Iterator<Item = &MidiInput> {
        self.held.iter().filter(|h| h.slots == 0).map(|h| &h.input)
    }

    pub(crate) fn repeated(&self, connection: u64, input: &MidiInput) -> Option<MidiInput> {
        let mut entries = self.held.iter().filter(|h| h.matches(connection, input));
        let first = entries.next()?;
        let mut result = first.input.clone();
        if first.list {
            result.targets = Some(
                result
                    .target
                    .take()
                    .into_iter()
                    .chain(entries.filter_map(|h| h.input.target.clone()))
                    .collect(),
            );
        }
        Some(result)
    }

    fn state(&self, route: &Held) -> ChannelState {
        let mut state = ChannelState::default();
        let Some(track) = route.input.target.as_deref() else {
            return state;
        };
        let chain = self.chains.track(track);
        for h in self.held.iter().filter(|h| h.same_route(route)) {
            let m = &h.input;
            state.slots |= h.slots;
            match m.action {
                MidiAction::Cc => match m.controller {
                    Some(1) => state.controls.modulation = controller(chain, 1, m.value),
                    Some(7) => state.controls.volume = controller(chain, 7, m.value),
                    Some(11) => state.controls.expression = controller(chain, 11, m.value),
                    Some(64) => state.sustain = m.value >= Some(64),
                    _ => {}
                },
                MidiAction::Sustain => state.sustain = true,
                MidiAction::ProgramChange => state.program = m.program,
                MidiAction::PitchBend => state.controls.set_bend(m.value.unwrap()),
                MidiAction::Aftertouch => state.controls.pressure = m.value.map(|v| v as u8),
                _ => {}
            }
        }
        state
    }

    fn publish(&mut self, batch: &[Event]) {
        // A single ring-buffer write publishes the whole batch to the callback.
        // Only this producer reduces vacant_len. Every hold reserves its stop.
        if let Some(events) = &mut self.events {
            assert_eq!(events.push_slice(batch), batch.len());
            self.published = self.published.wrapping_add(batch.len() as u64);
        }
    }

    // Each delayed note reserves a start/stop pair. Each hold reserves a stop
    // per track. A slot may also need a hard cut after its stop, even if the
    // consumer has not drained anything. Budget that cut for future starts too.
    fn admit(&self, notes: usize, entries: usize) -> Result<(), &'static str> {
        if self.len() + self.reserved + notes > POLYPHONY {
            return Err("Live voice limit reached.");
        }
        let stops = self.held.iter().filter(|h| h.input.held()).count();
        let cuts = self
            .starts
            .iter()
            .filter(|start| start.track.is_some())
            .count()
            + self.reserved
            + notes;
        if self
            .events
            .as_ref()
            .is_some_and(|events| events.vacant_len() < stops + self.reserved * 2 + entries + cuts)
        {
            return Err("Live input queue full.");
        }
        Ok(())
    }

    pub(crate) fn reserve(&mut self, count: usize) -> Result<(), &'static str> {
        self.admit(count, count * 2)?;
        self.reserved += count;
        Ok(())
    }

    pub(crate) fn unreserve(&mut self) {
        self.reserved -= 1;
    }

    pub(crate) fn press(
        &mut self,
        connection: u64,
        input: &MidiInput,
        targets: &[(String, Sound)],
    ) -> Result<(), &'static str> {
        let mut used = self.slots();
        let notes = input.pitches().len() * targets.len();
        let starts = notes.max(targets.len());
        let stops = if input.held() { targets.len() } else { 0 };
        self.admit(notes, starts + stops)?;
        let mut entries: Vec<_> = targets
            .iter()
            .map(|(track, _)| {
                let mut message = input.clone();
                message.targets = None;
                message.target = Some(track.clone());
                Held {
                    connection,
                    input: message,
                    list: input.targets.is_some(),
                    slots: 0,
                    deferred: false,
                }
            })
            .collect();
        if !input.action.is_note() {
            let additional = entries
                .iter()
                .filter(|e| !self.held.iter().any(|h| e.replaces(h)))
                .count();
            if self.held.iter().filter(|h| h.slots == 0).count() + additional > CONTROLS {
                return Err("Live control limit reached.");
            }
        }
        // A lift can free a slot before its start reaches the consumer.
        // Count only starts still in the ring, even if some older stops remain.
        let pending = self.events.as_ref().map_or(0, |q| q.occupied_len() as u64);
        let mut queued = 0;
        if notes != 0 && pending != 0 {
            for (slot, start) in self.starts.iter().enumerate() {
                if start
                    .position
                    .is_some_and(|n| self.published.wrapping_sub(n) < pending)
                {
                    queued |= 1u64 << slot;
                }
            }
        }
        let mut batch = Vec::with_capacity(starts);
        for (mut entry, (track, sound)) in entries.drain(..).zip(targets) {
            if !input.action.is_note() {
                self.held.retain(|h| !entry.replaces(h));
                self.held.push(entry);
                self.adjust(self.held.last().unwrap(), &mut batch);
                continue;
            }
            let (Some(velocity), Some(channel)) = (input.velocity, input.channel) else {
                return Err("Expected MIDI note velocity and channel.");
            };
            let state = self.state(&entry);
            let chain = self.chains.track(track);
            let track = TrackId::new(track);
            for &pitch in input.pitches() {
                // Prefer a spare slot. At capacity only a released slot may be reused.
                let busy = used | queued;
                let free = if busy == u64::MAX { !used } else { !busy };
                let slot = free.trailing_zeros() as usize;
                if let Some(start) = self.starts.get_mut(slot) {
                    start.track = Some(track);
                    start.position = Some(self.published.wrapping_add(batch.len() as u64 + 1));
                }
                used |= 1 << slot;
                entry.slots |= 1 << slot;
                let (pitch, velocity) = midi_chain::note(chain, pitch, velocity);
                let note = Note::new(0, u64::MAX, pitch, velocity, state.sound(*sound), self.rate);
                batch.push(Event::Start(
                    slot,
                    Voice {
                        track,
                        route: None,
                        note,
                        age: 0,
                        fresh: true,
                        pitch_age: 0.,
                        channel,
                        controls: state.controls,
                    },
                ));
            }
            self.held.push(entry);
        }
        self.flush_deferred(&mut batch);
        self.publish(&batch);
        Ok(())
    }

    fn adjust(&self, route: &Held, batch: &mut Vec<Event>) {
        let state = self.state(route);
        batch.push(Event::Adjust {
            slots: state.slots,
            controls: state.controls,
        });
    }

    fn flush_deferred(&mut self, batch: &mut Vec<Event>) {
        for i in (0..self.held.len()).rev() {
            let h = &self.held[i];
            if h.deferred && !self.state(h).sustain {
                batch.push(Event::Stop {
                    slots: self.held.remove(i).slots,
                    cancel: false,
                });
            }
        }
    }

    pub(crate) fn lift(&mut self, connection: u64, input: &MidiInput) -> usize {
        let mut batch = vec![];
        let mut released = 0;
        let controls: Vec<_> = self
            .held
            .extract_if(.., |h| {
                if !h.matches(connection, input) {
                    return false;
                }
                released += h.count();
                h.deferred = h.slots != 0;
                !h.deferred
            })
            .collect();
        for mut control in controls {
            if let Some(value) = control.input.release_value.take()
                && !self
                    .held
                    .iter()
                    .any(|h| h.input.held() && h.same_control(&control))
            {
                self.held
                    .retain(|h| h.input.held() || !h.same_control(&control));
                control.input.value = Some(value.into());
                self.held.push(control);
                self.adjust(self.held.last().unwrap(), &mut batch);
            } else {
                self.adjust(&control, &mut batch);
            }
        }
        self.flush_deferred(&mut batch);
        self.publish(&batch);
        released
    }

    // Panic, disconnect and removed tracks clear entire routes, including
    // latched values and pedal-held voices, regardless of controller state.
    pub(crate) fn release(&mut self, matches: impl Fn(&Held) -> bool) -> usize {
        let mut slots = 0;
        let mut released = 0;
        self.held.retain(|h| {
            if !matches(h) {
                return true;
            }
            slots |= h.slots;
            released += h.count();
            false
        });
        if slots != 0 {
            for (slot, start) in self.starts.iter_mut().enumerate() {
                if slots & (1 << slot) != 0 {
                    start.position = None;
                }
            }
            self.publish(&[Event::Stop {
                slots,
                cancel: true,
            }]);
        }
        released
    }

    pub(crate) fn silence(&mut self, track: Option<&str>) {
        self.held.retain(|h| {
            !h.is_note_or_pedal() || track.is_some_and(|id| h.input.target.as_deref() != Some(id))
        });
        // Publish the cut in the same FIFO as attacks. A later note can take
        // the very same slot before the next block without being silenced.
        let target = track.map(TrackId::new);
        let mut slots = 0;
        for (slot, start) in self.starts.iter_mut().enumerate() {
            if start.track.is_some() && (target.is_none() || start.track == target) {
                *start = LastStart::default();
                slots |= 1 << slot;
            }
        }
        if slots != 0 {
            self.publish(&[Event::Silence { slots }]);
        }
    }

    pub(crate) fn reconcile(&mut self, project: &Project) {
        let (switched, changed) = self.chains.update(project);
        if !self.held.is_empty() {
            self.release(|h| {
                let Some(id) = h.input.target.as_deref() else {
                    return true;
                };
                // Cancel both sounding and deferred slots. Keep the raw
                // controller stack for new attacks under the new mapping.
                switched
                    || !project.tracks.iter().any(|t| t.id == id)
                    || (changed.contains(id) && h.is_note_or_pedal())
            });
        }
    }

    // An idle stream can close between notes. Keep latched and momentary
    // controls on their original routes until the next attach or release.
    pub(crate) fn detach(&mut self, pending: &mut Self) {
        debug_assert!(self.slots() == 0 && self.reserved == 0 && pending.events.is_none());
        pending.held.append(&mut self.held);
    }
}

#[cfg(test)]
#[path = "../midi_chain/live_tests.rs"]
mod midi_chain_tests;

#[cfg(test)]
mod tests {
    use super::*;

    fn note(pitch: u8) -> MidiInput {
        serde_json::from_value(serde_json::json!({
            "action":"note_on","source":"keys","window":"main","trigger_id":pitch.to_string(),
            "target":"bass","channel":1,"note":pitch,"velocity":92
        }))
        .unwrap()
    }

    #[test]
    fn queued_tap_preserves_the_attack_only_for_a_normal_release() {
        let note = note(41);
        for cancel in [false, true] {
            let (_, monitor) = triple_buffer::TripleBuffer::default().split();
            let (mut input, mut voices) = super::super::queue(48000., monitor);
            input
                .press(1, &note, &[("bass".into(), Sound::Sine)])
                .unwrap();
            if cancel {
                assert_eq!(input.release(|_| true), 1);
            } else {
                assert_eq!(input.lift(1, &note), 1);
            }
            assert_eq!(input.published, 2);
            assert_eq!(voices.received, 0);
            voices.begin_block(&Default::default(), false, 48000.);
            assert_eq!(voices.received, input.published);
            if cancel {
                assert!(voices.slots[0].is_none());
            } else {
                let voice = voices.slots[0].unwrap();
                assert!(voice.fresh);
                assert_eq!(voice.note.end, 576);
            }
        }
    }

    #[test]
    fn adjacent_queued_taps_do_not_steal_a_pending_attack_when_slots_are_free() {
        let (_, monitor) = triple_buffer::TripleBuffer::default().split();
        let (mut input, mut voices) = super::super::queue(48000., monitor);
        let targets = [("bass".into(), Sound::Sine)];
        input.press(1, &note(41), &targets).unwrap();
        assert_eq!(input.lift(1, &note(41)), 1);
        input.press(1, &note(43), &targets).unwrap();
        assert_eq!(input.release(|_| true), 1);
        voices.begin_block(&Default::default(), false, 48000.);
        assert_eq!(voices.received, 4);
        assert_eq!(voices.slots.iter().flatten().count(), 1);
        let voice = voices.slots[0].unwrap();
        assert!(voice.fresh);
        assert_eq!(voice.note.end, 576);
        assert_eq!(voice.note.midi, 41);
    }

    #[test]
    fn a_busy_queue_protects_only_unconsumed_starts_when_reusing_released_slots() {
        let (_, monitor) = triple_buffer::TripleBuffer::default().split();
        let (mut input, mut voices) = super::super::queue(48000., monitor);
        let targets = [("bass".into(), Sound::Sine)];
        input.published = u64::MAX - POLYPHONY as u64 - 1;
        voices.received = input.published;
        // Start slot zero in a separate block. The other 63 starts have
        // also been consumed when the next tap takes slot zero.
        input.press(1, &note(0), &targets).unwrap();
        voices.begin_block(&Default::default(), false, 48000.);
        for pitch in 1..POLYPHONY as u8 {
            input.press(1, &note(pitch), &targets).unwrap();
        }
        voices.begin_block(&Default::default(), false, 48000.);
        for voice in voices.slots.iter_mut().flatten() {
            voice.fresh = false;
        }
        assert_eq!(input.lift(1, &note(0)), 1);
        input.press(2, &note(70), &targets).unwrap();
        assert_eq!(input.lift(2, &note(70)), 1);
        assert_eq!(input.lift(1, &note(1)), 1);
        input.press(2, &note(71), &targets).unwrap();
        assert_eq!(input.release(|h| h.connection == 2), 1);
        voices.begin_block(&Default::default(), false, 48000.);
        let tap = voices.slots[0].unwrap();
        assert!(tap.fresh);
        assert_eq!(tap.note.midi, 70);
        assert!(voices.slots[1].is_none());
        assert_eq!(input.len(), POLYPHONY - 2);
    }

    #[test]
    fn forced_release_preserves_the_tail_after_the_first_fragment() {
        let (_, monitor) = triple_buffer::TripleBuffer::default().split();
        let (mut input, mut voices) = super::super::queue(48000., monitor);
        let note = note(41);
        input
            .press(1, &note, &[("bass".into(), Sound::Sine)])
            .unwrap();
        voices.begin_block(&Default::default(), false, 48000.);
        let voice = voices.slots[0].as_mut().unwrap();
        voice.fresh = false;
        voice.age = 128;
        assert_eq!(input.release(|_| true), 1);
        voices.begin_block(&Default::default(), false, 48000.);
        assert_eq!(voices.slots[0].unwrap().note.end, 128 + 576);
    }

    #[test]
    fn silence_cuts_released_voices_at_the_snapshot_and_preserves_later_attacks() {
        let (_, monitor) = triple_buffer::TripleBuffer::default().split();
        let (mut input, mut voices) = super::super::queue(48000., monitor);
        let bass = [("bass".into(), Sound::Sine)];
        let pad = [("pad".into(), Sound::Sine)];
        let graph = Default::default();
        input.press(1, &note(41), &bass).unwrap();
        input.press(1, &note(42), &pad).unwrap();
        input.press(2, &note(43), &bass).unwrap();
        voices.begin_block(&graph, false, 48000.);
        for voice in voices.slots.iter_mut().flatten() {
            voice.fresh = false;
            voice.age = 128;
        }
        assert_eq!(input.lift(1, &note(41)), 1);
        assert_eq!(input.release(|h| h.connection == 2), 1);
        voices.begin_block(&graph, false, 48000.);
        for slot in [0, 2] {
            assert_eq!(voices.slots[slot].unwrap().note.end, 128 + 576);
        }
        assert_eq!(voices.pending_count(), 0);
        input.silence(Some("bass"));
        let cutoff = input.published;
        input.press(1, &note(44), &bass).unwrap();
        let count = cutoff.wrapping_sub(voices.received) as usize;
        voices.begin_block_through(&graph, false, 48000., count);
        assert_eq!(voices.received, cutoff);
        assert_eq!(voices.pending_count(), 1);
        assert!(voices.slots[0].is_none() && voices.slots[2].is_none());
        assert_eq!(voices.slots[1].unwrap().note.midi, 42);
        voices.begin_block(&graph, false, 48000.);
        assert_eq!(voices.slots[0].unwrap().note.midi, 44);

        // A cut and a replacement in a single block must also respect FIFO order.
        input.silence(None);
        input.press(2, &note(45), &pad).unwrap();
        voices.begin_block(&graph, false, 48000.);
        assert_eq!(voices.slots.iter().flatten().count(), 1);
        assert_eq!(voices.slots[0].unwrap().note.midi, 45);
        assert_eq!(voices.received, input.published);
    }

    #[test]
    fn full_queue_reserves_individual_tail_cuts_and_a_future_timed_note() {
        let (_, monitor) = triple_buffer::TripleBuffer::default().split();
        let (mut input, mut voices) = super::super::queue(48000., monitor);
        input.reserve(1).unwrap();
        for pitch in 0..POLYPHONY as u8 - 1 {
            let target = [(format!("track-{pitch}"), Sound::Sine)];
            input.press(1, &note(pitch), &target).unwrap();
            assert_eq!(input.lift(1, &note(pitch)), 1);
        }
        let target = [("bass".into(), Sound::Sine)];
        let program = MidiInput {
            action: MidiAction::ProgramChange,
            program: Some(1),
            note: None,
            velocity: None,
            ..note(80)
        };
        for _ in 0..super::super::CAPACITY {
            if input.press(1, &program, &target).is_err() {
                break;
            }
        }
        assert_eq!(
            input.press(1, &program, &target),
            Err("Live input queue full.")
        );
        for pitch in 0..POLYPHONY - 1 {
            let id = format!("track-{pitch}");
            input.silence(Some(&id));
            input.silence(Some(&id));
        }
        input.unreserve();
        input.press(0, &note(81), &target).unwrap();
        assert_eq!(input.lift(0, &note(81)), 1);
        input.silence(None);
        assert_eq!(input.events.as_ref().unwrap().vacant_len(), 0);
        voices.begin_block(&Default::default(), false, 48000.);
        assert_eq!(voices.received, input.published);
        assert!(!voices.active());
    }

    #[test]
    fn pending_controllers_restore_the_matching_owner_without_a_device() {
        let mut input = Input::default();
        let targets = [("keys".to_owned(), Sound::Sine)];
        for (owner, channel, trigger, pressure) in [
            (1, 1, "first", 20),
            (1, 1, "second", 0),
            (2, 1, "peer", 60),
            (1, 2, "other-channel", 80),
        ] {
            let message: MidiInput = serde_json::from_value(serde_json::json!({
                "source":"keys", "window":"main", "trigger_id":trigger,
                "action":"aftertouch", "channel":channel, "target":"keys", "value":pressure,
            }))
            .unwrap();
            message.validate().unwrap();
            input.press(owner, &message, &targets).unwrap();
        }
        let pressure = |input: &Input| input.state(&input.held[0]).controls.pressure;
        assert_eq!(pressure(&input), Some(0));
        let release: MidiInput = serde_json::from_value(serde_json::json!({
            "action":"note_off", "source":"keys", "window":"main", "trigger_id":"second"
        }))
        .unwrap();
        assert_eq!(input.lift(2, &release), 0);
        assert_eq!(input.lift(1, &release), 1);
        assert_eq!(pressure(&input), Some(20));
        assert_eq!(input.release(|h| h.connection == 1), 2);
        assert_eq!(pressure(&input), Some(60));
        assert_eq!(input.release(|_| true), 1);
        assert_eq!(input.controls().count(), 0);
    }
}
