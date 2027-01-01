//! Synthetic packets on a controllable clock. No devices or rendering.
use super::*;
use crate::model::{Note, Project, live::MidiAction};
use stream::LIMIT;

const OWNER: Owner = Owner {
    connection: 7,
    source: "mcp",
    desktop: false,
};

fn project() -> Project {
    crate::format::parse("velto 1\ntitle \"Test\"\ntempo 120\nmeter 4/4\nbars 128\ntrack keys \"Keys\"\nend\nfinish\n").unwrap()
}

fn event(seq: u64, us: u64, data: [u8; 3]) -> MidiPortEvent {
    let action = match (data[0] >> 4, data[1], data[2]) {
        (8, _, _) | (9, _, 0) => MidiAction::NoteOff,
        (9, _, _) => MidiAction::NoteOn,
        (11, 120 | 123, _) => MidiAction::Panic,
        (11, _, _) => MidiAction::Cc,
        (14, _, _) => MidiAction::PitchBend,
        _ => unreachable!(),
    };
    MidiPortEvent {
        sequence: seq,
        port: "input".into(),
        stream: 4,
        timestamp_us: us,
        channel: 1 + (data[0] & 15),
        action,
        bytes: data.into(),
    }
}

struct Trace {
    stream: Stream,
    start: Instant,
    state: Transport,
    seq: u64,
}

impl Trace {
    fn new() -> Self {
        let start = Instant::now();
        Self {
            stream: Stream::new(OWNER, "input", start),
            start,
            state: Transport::default(),
            seq: 0,
        }
    }

    fn push(&mut self, us: u64, data: [u8; 3]) {
        self.seq += 1;
        self.stream.push(
            &event(self.seq, us, data),
            self.start + Duration::from_micros(us),
            &self.state,
            Duration::from_secs(600),
        );
    }

    fn note(&mut self, us: u64, key: u8) {
        self.push(us, [0x90, key, 83]);
        self.push(us + 1_000_000, [0x80, key, 0]);
    }

    fn latest(&self, pause: u16) -> Vec<Note> {
        self.stream
            .phrase(false, pause, self.start, &self.state)
            .unwrap()
            .place(&project(), "keys", 7.25, None)
            .unwrap()
            .2
    }
}

#[test]
fn retrospective_thresholds_are_inclusive_recomputed_and_keep_short_rests() {
    let mut input = Trace::new();
    input.note(0, 60);
    input.push(8_500_000, [0xb0, 7, 83]);
    input.note(9_000_000, 62);
    input.note(12_000_000, 64);
    input.push(18_000_000, [0xe0, 37, 67]);
    for (threshold, pitches) in [
        (2, vec![64]),
        (5, vec![62, 64]),
        (8, vec![62, 64]),
        (9, vec![60, 62, 64]),
    ] {
        let notes = input.latest(threshold);
        assert_eq!(notes.iter().map(|n| n.midi).collect::<Vec<_>>(), pitches);
        assert_eq!(notes[0].start, 7.25);
        assert!(notes.iter().all(|n| n.velocity == 83 && n.length == 2.));
    }
    let notes = input.latest(5);
    assert_eq!(notes[1].start - notes[0].start - notes[0].length, 4.);
    let mut edge = Trace::new();
    edge.note(0, 60);
    edge.note(5_999_999, 61);
    assert_eq!(edge.latest(5).len(), 2);
    edge.note(11_999_999, 62);
    assert_eq!(edge.latest(5).len(), 1);
}

#[test]
fn retrospective_last_key_and_all_sustain_channels_define_the_pause() {
    let mut input = Trace::new();
    input.push(0, [0x90, 60, 93]);
    input.push(10, [0xb0, 64, 64]);
    input.push(15, [0xb1, 64, 127]);
    input.push(1_000_000, [0x90, 60, 0]);
    input.push(2_000_000, [0xb0, 64, 63]);
    input.push(7_000_000, [0xb1, 64, 0]);
    input.note(9_000_000, 62);
    assert_eq!(input.latest(5).len(), 2);
    assert_eq!(input.latest(2).len(), 1);
    let p = project();
    let phrase = input
        .stream
        .phrase(false, 5, input.start, &input.state)
        .unwrap();
    let (_, _, notes, controls) = phrase.place(&p, "keys", 0., None).unwrap();
    assert_eq!(notes[0].length, 2.);
    assert_eq!(notes[1].start, 18.);
    let curves = controls.curves(&p.curves, &Default::default()).unwrap();
    assert_eq!(curves.instances.len(), 2);
    assert_eq!(
        curves.sources.iter().map(|s| s.points.len()).sum::<usize>(),
        4
    );

    let mut overlap = Trace::new();
    overlap.push(0, [0x90, 60, 90]);
    overlap.push(1, [0x91, 60, 64]);
    overlap.push(2, [0x91, 60, 100]);
    overlap.push(1_000_000, [0xb0, 123, 0]);
    overlap.push(7_000_000, [0x81, 60, 0]);
    overlap.note(9_000_000, 62);
    assert_eq!(overlap.latest(5).len(), 3);
    assert_eq!(overlap.latest(2).len(), 1);
}

#[test]
fn retrospective_live_snapshot_keeps_held_keys_and_has_no_controller_only_phrase() {
    let mut input = Trace::new();
    input.push(0, [0xb0, 64, 115]);
    input.push(1, [0xe0, 0, 64]);
    assert!(!input.stream.can_recover());
    input.push(2, [0x90, 70, 111]);
    let now = input.start + Duration::from_micros(123_459);
    let take = input.stream.phrase(false, 5, now, &input.state).unwrap();
    let (start, end, notes, _) = take.place(&project(), "keys", 3.125, None).unwrap();
    assert_eq!(start, 3.125);
    assert!((end - start - 0.246914).abs() < 1e-10);
    assert_eq!(notes[0].velocity, 111);
    input.push(500_002, [0x80, 70, 0]);
    input.push(1_000_002, [0xb0, 64, 0]);
    assert!((input.latest(5)[0].length - 1.).abs() < 1e-10);
}

#[test]
fn retrospective_uses_transport_beats_and_maps_stopped_endpoints_through_tempo() {
    let mut input = Trace::new();
    input.state.playing = true;
    input.state.beat = 4.37;
    input.push(0, [0x90, 65, 94]);
    input.state.beat = 5.21;
    input.push(20_000, [0x80, 65, 0]);
    input.state.playing = false;
    input.state.beat = 12.;
    input
        .stream
        .transition(&input.state, input.start + Duration::from_millis(21));
    let notes = input.latest(5);
    assert_eq!(notes[0].start, 4.37);
    assert!((notes[0].length - 0.84).abs() < 1e-10);
    input.note(30_000, 66);
    assert_eq!(input.latest(5).len(), 1);
    let p = crate::format::parse("velto 1\ntitle \"Test\"\ntempo 120\nmeter 4/4\nbars 8\ntempo_point slow 2:1 60 step\ntrack keys \"Keys\"\nend\nfinish\n").unwrap();
    let take = input
        .stream
        .phrase(false, 5, input.start, &input.state)
        .unwrap();
    let (_, _, placed, _) = take.place(&p, "keys", 3., None).unwrap();
    assert!((placed[0].length - 1.5).abs() < 1e-10);
}

#[test]
fn retrospective_transport_jump_closes_a_held_note_at_the_old_position() {
    let mut t = Trace::new();
    t.state.playing = true;
    t.state.beat = 3.25;
    t.push(0, [0xb0, 64, 127]);
    t.push(1, [0xb0, 123, 0]);
    t.push(10, [0x90, 57, 97]);
    t.state.beat = 41.;
    t.stream
        .transition(&t.state, t.start + Duration::from_micros(250_010));
    let notes = t.latest(5);
    assert_eq!(notes[0].start, 3.25);
    assert_eq!(notes[0].length, 0.5);
    t.push(300_000, [0x90, 58, 96]);
    t.state.beat = 42.;
    t.push(800_000, [0x80, 58, 0]);
    let notes = t.latest(5);
    assert_eq!(notes.len(), 1);
    assert_eq!(notes[0].start, 41.);
}

#[test]
fn retrospective_fifo_has_both_count_and_time_bounds_and_clock_loss_is_local() {
    let mut input = Trace::new();
    input.push(0, [0x90, 60, 65]);
    for i in 1..=LIMIT {
        input.push(i as u64, [0xb0, 1, 15]);
    }
    assert_eq!(input.stream.events.len(), LIMIT);
    assert!(!input.stream.can_recover());
    input.note(20_000, 67);
    input.stream.expire(
        input.start + Duration::from_micros(60_020_000),
        Duration::from_secs(60),
    );
    assert!(input.stream.can_recover());
    input.stream.expire(
        input.start + Duration::from_micros(60_020_001),
        Duration::from_secs(60),
    );
    assert!(!input.stream.can_recover());
    input.push(4_000_000, [0x90, 64, 50]);
    input.stream.push(
        &event(input.seq + 1, 3, [0x80, 64, 0]),
        input.start + Duration::from_secs(5),
        &input.state,
        Duration::from_secs(60),
    );
    assert!(input.stream.events.is_empty());
}

#[test]
fn retrospective_expired_predecessor_cannot_be_appended_or_restored_by_history() {
    let mut t = Trace::new();
    t.note(0, 60);
    t.note(9_000_000, 62);
    let p = t.stream.phrase(false, 5, t.start, &t.state).unwrap();
    t.stream.commit(Receipt {
        revision: 2,
        track: "keys".into(),
        uid: "keys:clip1".into(),
        pattern: "pattern1".into(),
        note: "keys:clip1:u1_0".into(),
        first: p.first,
        before: p.before,
        floor: p.floor,
        through: p.through,
    });
    assert!(t.stream.can_prepend());
    t.stream.history(2, false);
    assert!(t.stream.can_recover());
    t.stream
        .expire(t.start + Duration::from_secs(61), Duration::from_secs(60));
    t.stream.history(2, true);
    assert!(!t.stream.can_prepend());
    assert!(t.stream.phrase(true, 5, t.start, &t.state).is_err());
    t.stream.clear(t.start + Duration::from_secs(62));
    t.stream.history(2, false);
    assert!(!t.stream.can_recover());
}

#[test]
fn retrospective_clear_disable_and_identity_changes_fence_pending_packets() {
    let mut buffer = Buffer::default();
    buffer.identify(7, "mcp", false);
    buffer.connect(4, 7, false, "input");
    let state = Transport::default();
    let earlier = Instant::now();
    buffer.input(&event(1, 0, [0x90, 60, 80]), earlier, &state);
    assert!(buffer.status(OWNER).can_recover);
    buffer.clear();
    buffer.input(
        &event(2, 1, [0x90, 60, 80]),
        earlier - Duration::from_millis(1),
        &state,
    );
    assert!(!buffer.status(OWNER).can_clear);
    buffer.configure(Settings {
        enabled: false,
        ..Default::default()
    });
    buffer.input(&event(3, 2, [0x90, 62, 70]), Instant::now(), &state);
    buffer.configure(Settings::default());
    assert!(!buffer.status(OWNER).can_recover);
    buffer.input(&event(4, 3, [0x90, 64, 77]), Instant::now(), &state);
    assert!(buffer.status(OWNER).can_recover);
    buffer.identify(7, "client", false);
    buffer.identify(7, "mcp", false);
    assert!(!buffer.status(OWNER).can_clear);
    buffer.connect(4, 7, false, "input");
    buffer.input(&event(5, 4, [0x90, 60, 90]), Instant::now(), &state);
    buffer.identify(7, "mcp", true);
    buffer.identify(7, "mcp", false);
    assert!(!buffer.status(OWNER).can_recover);
}

#[test]
fn retrospective_private_commands_reject_delegation_and_persist_settings() {
    use crate::{reload::Watcher, settings::SettingsStore};
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("prefs.json");
    std::fs::write(&path, r#"{"language":"en","recent":["synthetic"]}"#).unwrap();
    let mut s = Session::empty(
        tmp.path().join("unused.velto"),
        SettingsStore::load_passive(path.clone()),
        Watcher::passive(),
    );
    let revision = s.doc.revision;
    assert!(s.retrospective_status().is_none());
    let settings = Settings {
        enabled: false,
        buffer_minutes: 2,
        pause_seconds: 9,
    };
    assert_eq!(s.set_retrospective_midi(settings).unwrap_err().0, "denied");
    let request = serde_json::from_value(json!({"action":"clear"})).unwrap();
    assert_eq!(s.retrospective_midi(request).unwrap_err().0, "denied");
    for name in [
        "velto.retrospective_midi",
        "velto.set_retrospective_midi",
        "velto.recover_midi",
        "velto.prepend_midi",
    ] {
        assert!(s.automation.describe(name, false).is_err());
        assert!(s.automation.describe(name, true).is_err());
    }
    assert_eq!(s.settings.retrospective_midi(), Settings::default());
    s.settings.set_retrospective_midi(settings).unwrap();
    let mut saved = SettingsStore::load_passive(path.clone());
    assert_eq!(saved.retrospective_midi(), settings);
    let public = saved.describe();
    assert_eq!(public["settings"]["recent"], json!(["synthetic"]));
    assert!(public["settings"].get("retrospective_midi").is_none());
    assert!(
        saved
            .set_retrospective_midi(Settings {
                pause_seconds: 0,
                ..settings
            })
            .is_err()
    );
    let external = r#"{"language":"en","retrospective_midi":{"enabled":true,"buffer_minutes":9,"pause_seconds":3}}"#;
    std::fs::write(&path, external).unwrap();
    assert!(saved.set_retrospective_midi(settings).is_err());
    assert_eq!(std::fs::read_to_string(path).unwrap(), external);
    assert_eq!(s.doc.revision, revision);
    assert!(s.undo.is_empty() && s.redo.is_empty());
}
