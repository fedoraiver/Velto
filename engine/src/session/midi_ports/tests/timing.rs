use super::*;

fn arrive(fake: &Fake, port: &str, at: Instant, stamp: u64, bytes: &[u8]) {
    fake.0
        .borrow_mut()
        .sinks
        .get_mut(port)
        .unwrap()
        .receive_at(at, stamp, bytes);
}

#[test]
fn overlapping_output_owners_keep_one_attack_across_a_dense_poll_boundary() {
    let (_dir, mut s, fake) = fixture();
    allow(&mut s);
    connect(&mut s, OUT, &[]);
    for port in [IN, OTHER] {
        connect(&mut s, port, &[OUT]);
    }
    let start = Instant::now() - Duration::from_millis(2);
    let at = |us| start + Duration::from_micros(us);
    // The earlier key belongs to the lexically later port and has a much
    // larger driver timestamp. Both owners are down at the first boundary.
    arrive(&fake, OTHER, at(0), 9_000_000, &[0x90, 60, 83]);
    for i in 1..=62 {
        arrive(&fake, OTHER, at(i), 9_000_000 + i, &[0xd0, i as u8]);
    }
    arrive(&fake, IN, at(63), 1, &[0x90, 60, 99]);
    arrive(&fake, OTHER, at(64), 9_000_064, &[0x80, 60, 0]);
    arrive(&fake, IN, at(65), 3, &[0x90, 60, 0]);

    assert_eq!(s.control_timeout(), Duration::ZERO);
    s.poll_midi_ports();
    assert_eq!(s.ports.history.cursor, 64);
    assert_eq!(s.ports.history.events[63].port, IN);
    assert_eq!(s.control_timeout(), Duration::ZERO);
    let sent = fake.take(OUT);
    assert_eq!(sent.len(), 63);
    assert_eq!(sent[0], [0x90, 60, 83]);
    assert_eq!(sent[62], [0xd0, 62]);
    s.poll_midi_ports();
    assert_eq!(fake.take(OUT), vec![vec![0x80, 60, 0]]);
    assert_eq!(s.control_timeout(), Duration::from_millis(2));
    assert_eq!(s.ports.history.events[64].timestamp_us, 9_000_064);
    assert_eq!(s.ports.history.events[65].timestamp_us, 3);
    assert!(s.audio.is_none() && s.undo.is_empty());
}

#[test]
fn dense_monitor_preserves_stream_clocks_and_fifo_through_ring_wraps() {
    let (_dir, mut s, fake) = fixture();
    allow(&mut s);
    for port in [IN, OTHER] {
        connect(&mut s, port, &[]);
    }
    let start = Instant::now() - Duration::from_millis(2);
    let mut expected = vec![];
    for wave in 0..3 {
        for i in 0..128 {
            let n = wave * 128 + i;
            let at = start + Duration::from_micros(n * 2);
            let early = (OTHER, u64::MAX - 1_000 + n / 4);
            let late = (IN, n * 17);
            let bytes = [0xb2, 11, i as u8];
            arrive(&fake, early.0, at, early.1, &bytes);
            if i % 4 == 0 {
                // Equal arrival instants use stable port order.
                arrive(&fake, late.0, at, late.1, &bytes);
                expected.extend([late, early]);
            } else {
                let later = at + Duration::from_micros(1);
                arrive(&fake, late.0, later, late.1, &bytes);
                expected.extend([early, late]);
            }
        }
        for _ in 0..4 {
            assert_eq!(s.control_timeout(), Duration::ZERO);
            s.poll_midi_ports();
        }
        assert_eq!(s.control_timeout(), Duration::from_millis(2));
    }
    for history in [&s.ports.history, &s.ports.shared] {
        assert_eq!(history.events.len(), expected.len());
        for (i, event) in history.events.iter().enumerate() {
            assert_eq!(event.sequence, i as u64 + 1);
            assert_eq!((event.port.as_str(), event.timestamp_us), expected[i]);
            assert_eq!(event.bytes, [0xb2, 11, (i / 2 % 128) as u8]);
        }
    }
    assert!(s.ports.error.is_none() && s.audio.is_none());
}

#[test]
fn arrivals_during_dispatch_rejoin_the_next_poll_in_order() {
    struct Relay(Fake, Instant);
    impl SendMidi for Relay {
        fn send(&mut self, bytes: &[u8]) -> Result<(), String> {
            if bytes == [0xc0, 1] {
                let at = self.1 + Duration::from_micros(1);
                arrive(&self.0, OTHER, at, 200, &[0xc0, 2]);
                let later = at + Duration::from_micros(1);
                arrive(&self.0, IN, later, 12, &[0xc0, 3]);
            }
            Ok(())
        }
    }

    let (_dir, mut s, fake) = fixture();
    allow(&mut s);
    let start = Instant::now() - Duration::from_millis(2);
    s.ports.outputs.insert(
        OUT.into(),
        Output::new(Box::new(Relay(fake.clone(), start))),
    );
    connect(&mut s, IN, &[OUT]);
    connect(&mut s, OTHER, &[]);
    arrive(&fake, IN, start, 10, &[0xc0, 1]);
    s.poll_midi_ports();
    assert_eq!(s.ports.history.cursor, 1);
    assert_eq!(s.control_timeout(), Duration::ZERO);
    s.poll_midi_ports();
    let events = &s.ports.history.events;
    assert_eq!(events.len(), 3);
    assert_eq!(events[1].bytes, [0xc0, 2]);
    assert_eq!(events[2].bytes, [0xc0, 3]);
}

#[test]
fn dropped_callback_discards_the_backlog_and_releases_only_that_stream() {
    let (_dir, mut s, fake) = fixture();
    allow(&mut s);
    s.audio = Some(Audio::input_only());
    connect(&mut s, OUT, &[]);
    for port in [IN, OTHER] {
        connect(&mut s, port, &["keys", OUT]);
    }
    fake.emit(OTHER, &[0x90, 55, 80]);
    s.poll_midi_ports();
    fake.emit(IN, &[0x90, 60, 81]);
    for _ in 1..POLL_BATCH {
        fake.emit(IN, &[0x90, 60, 81]);
    }
    fake.emit(IN, &[0x90, 61, 82]);
    s.poll_midi_ports();
    assert_eq!(s.live_input().len(), 2);
    assert_eq!(s.control_timeout(), Duration::ZERO);
    fake.0.borrow_mut().sinks.remove(IN);
    s.poll_midi_ports();
    assert_eq!(s.live_input().len(), 1);
    assert_eq!(s.ports.history.cursor, POLL_BATCH as u64 + 1);
    assert_eq!(
        fake.take(OUT),
        vec![vec![0x90, 55, 80], vec![0x90, 60, 81], vec![0x80, 60, 0]]
    );
    assert_eq!(s.control_timeout(), Duration::from_millis(2));
    fake.0.borrow_mut().sinks.remove(OTHER);
    assert_eq!(s.control_timeout(), Duration::ZERO);
    s.poll_midi_ports();
    assert_eq!(s.live_input().len(), 0);
    assert_eq!(fake.take(OUT), vec![vec![0x80, 55, 0]]);
    assert_eq!(s.control_timeout(), Duration::from_millis(25));
}

#[test]
fn loss_during_the_last_stop_packet_invalidates_the_take() {
    struct Unplug(Fake);
    impl SendMidi for Unplug {
        fn send(&mut self, _: &[u8]) -> Result<(), String> {
            self.0.0.borrow_mut().sinks.remove(IN);
            Ok(())
        }
    }

    let (_dir, mut s, fake) = fixture();
    allow(&mut s);
    let revision = s.doc.revision;
    s.ports
        .outputs
        .insert(OUT.into(), Output::new(Box::new(Unplug(fake.clone()))));
    connect(&mut s, IN, &[OUT]);
    let request = arm(&s, IN);
    let take = ok(&mut s, 1, request);
    arrive(&fake, IN, Instant::now(), 11_000, &[0xb0, 11, 73]);
    assert_eq!(send(&mut s, 1, save_take(&take))["code"], "invalid");
    assert!(s.ports.inputs.is_empty());
    assert_eq!(s.doc.revision, revision);
    assert!(s.undo.is_empty() && s.audio.is_none());
}

#[test]
fn recording_stop_merges_overlapping_owners_only_through_the_take() {
    let (_dir, mut s, fake) = fixture();
    allow(&mut s);
    connect(&mut s, OUT, &[]);
    for id in [IN, OTHER] {
        connect(&mut s, id, &[OUT]);
    }
    let request = arm(&s, IN);
    let take = ok(&mut s, 1, request);
    let at = Instant::now();
    arrive(&fake, IN, at, 10_000, &[0x90, 60, 83]);
    s.poll_midi_ports();
    assert_eq!(fake.take(OUT), vec![vec![0x90, 60, 83]]);
    // The first port releases while the other input still owns this key.
    let at = Instant::now();
    arrive(&fake, OTHER, at, 1, &[0x90, 60, 99]);
    let later = Instant::now().max(at + Duration::from_nanos(1));
    arrive(&fake, IN, later, 510_000, &[0x80, 60, 0]);
    arrive(&fake, OTHER, later, 2, &[0x80, 60, 0]);
    let result = ok(&mut s, 1, save_take(&take));
    assert_eq!(result["recorded"], 1);
    assert_eq!(s.undo.len(), 1);
    assert_eq!(s.ports.history.cursor, 3);
    assert_eq!(s.ports.history.events[1].port, OTHER);
    assert!(fake.take(OUT).is_empty());
    assert_eq!(s.ports.inputs[OTHER].stream.pending(), 1);
    s.poll_midi_ports();
    assert_eq!(fake.take(OUT), vec![vec![0x80, 60, 0]]);
}

#[test]
fn stale_recording_stop_leaves_a_reconnected_input_queued() {
    let (_dir, mut s, fake) = fixture();
    allow(&mut s);
    connect(&mut s, IN, &[]);
    let request = arm(&s, IN);
    let take = ok(&mut s, 1, request);
    ok(&mut s, 2, json!({"op":"disconnect_midi_port","port":IN}));
    connect(&mut s, IN, &[]);
    fake.emit(IN, &[0xc0, 1]);
    assert_eq!(send(&mut s, 1, save_take(&take))["code"], "invalid");
    assert_eq!(s.ports.history.cursor, 0);
    assert_eq!(s.ports.inputs[IN].stream.pending(), 1);
    s.poll_midi_ports();
    assert_eq!(s.ports.history.cursor, 1);
    assert!(s.undo.is_empty());
}

#[test]
fn rerouting_rechecks_outputs_after_a_failed_release() {
    let (_dir, mut s, fake) = fixture();
    allow(&mut s);
    connect(&mut s, OUT, &[]);
    connect(&mut s, SECOND, &[]);
    connect(&mut s, IN, &[OUT]);
    fake.emit(IN, &[0x90, 60, 84]);
    s.poll_midi_ports();
    assert_eq!(fake.take(OUT), vec![vec![0x90, 60, 84]]);
    fake.0.borrow_mut().failed = Some(OUT.into());
    let request = json!({"op":"connect_midi_port","port":IN,"targets":[OUT,SECOND]});
    assert_eq!(send(&mut s, 1, request)["code"], "invalid");
    assert!(!s.ports.outputs.contains_key(OUT));
    assert!(!s.ports.inputs.contains_key(IN));
    assert!(!fake.0.borrow().sinks.contains_key(IN));
    connect(&mut s, IN, &[SECOND]);
    fake.emit(IN, &[0x90, 60, 85]);
    s.poll_midi_ports();
    assert_eq!(fake.take(SECOND), vec![vec![0x90, 60, 85]]);
}

#[test]
fn common_cutoff_keeps_newer_packets_for_the_next_merge() {
    let (_dir, mut s, fake) = fixture();
    allow(&mut s);
    for id in [IN, OTHER] {
        connect(&mut s, id, &[]);
    }
    let now = Instant::now();
    let later = now + Duration::from_micros(1);
    let last = later + Duration::from_micros(1);
    arrive(&fake, OTHER, now, 90, &[0xc0, 0]);
    // Model a visit to IN before its callback and to OTHER after its callback.
    arrive(&fake, OTHER, last, 91, &[0xc0, 2]);
    s.merge_midi_inputs(now, None);
    assert_eq!(s.ports.history.cursor, 1);
    assert_eq!(s.control_timeout(), Duration::ZERO);
    arrive(&fake, IN, later, 600, &[0xc0, 1]);
    s.merge_midi_inputs(last, None);
    let events = &s.ports.history.events;
    assert_eq!(events.len(), 3);
    assert_eq!(events[1].bytes, [0xc0, 1]);
    assert_eq!(events[2].bytes, [0xc0, 2]);
}
