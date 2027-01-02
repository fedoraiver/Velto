//! Virtual microseconds and an unconsumed producer. No device or audio callback.
use super::*;
use crate::audio::Audio;
use std::cell::RefCell;

fn fixture() -> (tempfile::TempDir, Session) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("copy.velto");
    std::fs::write(&path, crate::package::sketch_source()).unwrap();
    let mut s = Session::open(path, dir.path().join("settings.json"));
    s.audio = Some(Audio::input_only());
    (dir, s)
}

fn submit(s: &mut Session, source: &str, calls: &[Value], times: [u64; 3]) -> Outcome<Value> {
    let cause = s.automation.action_cause(source, &calls[0])?;
    let mut times = times.into_iter();
    s.timed_actions_with_clock(&cause, None, calls, |_| times.next().unwrap())
}

fn play(note: u8, at: u64) -> Value {
    json!({"id":"midi.play_note","arguments":{"note":note,"at_us":at,"duration_ms":1}})
}

fn held_in_order(s: &mut Session) -> Vec<u8> {
    let notes = RefCell::new(Vec::new());
    // Observe the producer's insertion order without removing any holds.
    s.live_input().release(|h| {
        notes.borrow_mut().push(h.input.note.unwrap());
        false
    });
    notes.into_inner()
}

#[test]
fn virtual_clock_separates_admission_from_late_dispatch_and_keeps_absolute_ends() {
    let (_dir, mut s) = fixture();
    let relative = json!({"id":"midi.play_note","arguments":{"note":60,"duration_ms":1}});
    let later = json!({"id":"midi.play_note","arguments":{"note":62,"delay_ms":1,"duration_ms":3}});
    let calls = [relative, play(61, 11_001), later];
    let reply = submit(&mut s, "client", &calls, [100, 10_000, 11_000]).unwrap();
    let notes = &reply["notes"];
    assert_eq!(notes[0]["at_us"], 10_000);
    assert_eq!(notes[0]["release_us"], 11_000);
    assert_eq!(notes[1]["at_us"], 11_001);
    assert_eq!(notes[2]["at_us"], 11_000);
    assert_eq!(held_in_order(&mut s), [62]);
    let interval = Duration::from_millis(2);
    let wait = |s: &Session, ns| {
        s.automation
            .timed
            .timeout(Duration::from_nanos(ns), interval)
    };
    assert_eq!(wait(&s, 11_000_750), Duration::from_nanos(250));
    assert_eq!(wait(&s, 11_001_001), Duration::ZERO);
    s.poll_timed(11_999);
    assert_eq!(held_in_order(&mut s), [62, 61]);
    assert_eq!(wait(&s, 11_999_000), Duration::from_micros(2));
    s.poll_timed(12_001);
    assert_eq!(held_in_order(&mut s), [62]);
    s.poll_timed(14_000);
    assert!(!s.live_input().has_notes());
    assert_eq!(wait(&s, 14_000_000), interval);

    // An absolute deadline missed during admission rejects the whole batch.
    let calls = [play(60, 20_000), play(61, 19_999)];
    let err = submit(&mut s, "client", &calls, [15_000, 20_000, 20_000]).unwrap_err();
    assert_eq!(err.0, "unavailable");
    assert!(!s.has_timed_midi() && !s.live_input().has_notes());
}

#[test]
fn dense_batches_dispatch_by_microsecond_then_admission_order() {
    let (_dir, mut s) = fixture();
    let revision = s.doc.revision;
    for offset in [0_u8, 32] {
        let calls: Vec<_> = (0_u8..32)
            .rev()
            .map(|i| play(i + offset, 1_000 + u64::from(i)))
            .collect();
        let reply = submit(&mut s, "client", &calls, [0; 3]).unwrap();
        assert_eq!(reply["notes"][0]["note"], offset + 31);
    }
    let expected: Vec<u8> = (0..32).flat_map(|i| [i, i + 32]).collect();
    s.poll_timed(999);
    assert_eq!(s.live_input().len(), 0);
    s.poll_timed(1_015);
    assert_eq!(held_in_order(&mut s), &expected[..32]);
    s.poll_timed(1_031);
    assert_eq!(held_in_order(&mut s), expected);
    s.poll_timed(2_015);
    assert_eq!(held_in_order(&mut s), &expected[32..]);
    s.poll_timed(2_031);
    assert!(!s.has_timed_midi() && !s.live_input().has_notes());
    assert_eq!(s.doc.revision, revision);
    assert!(s.undo.is_empty());
}

#[test]
fn coincident_release_precedes_attack_and_cancel_only_removes_its_schedule() {
    let (_dir, mut s) = fixture();
    let calls = [
        play(60, 2_000),
        play(60, 1_000),
        play(60, 2_000),
        play(60, 3_000),
    ];
    let reply = submit(&mut s, "client", &calls, [0; 3]).unwrap();
    let notes = &reply["notes"];
    s.poll_timed(1_000);
    let next = &s.automation.timed.notes[0];
    assert!(next.active);
    assert_eq!(next.deadline(), 2_000);
    assert_eq!(notes[1]["schedule"], next.id);
    s.disconnect(1);
    s.poll_timed(2_000);
    assert_eq!(held_in_order(&mut s), [60, 60]);

    let cancel =
        |i: usize| json!({"id":"midi.cancel","arguments":{"schedule":notes[i]["schedule"]}});
    let calls = [cancel(0), cancel(0), cancel(3)];
    let denied = submit(&mut s, "mcp", &calls, [2_001; 3]).unwrap();
    assert_eq!(denied["cancelled"], 0);
    let result = submit(&mut s, "client", &calls, [2_001; 3]).unwrap();
    assert_eq!(result["cancelled"], 2);
    assert_eq!(held_in_order(&mut s), [60]);
    let remaining = &s.automation.timed.notes[0];
    assert_eq!(notes[2]["schedule"], remaining.id);
    let held = remaining.message();
    assert!(s.live_input().repeated(0, &held).is_some());
    s.stop_timed();
    s.poll_timed(3_000);
    assert!(!s.has_timed_midi() && !s.live_input().has_notes());
}

#[test]
fn silence_retires_only_started_schedules_on_the_requested_track() {
    let (_dir, mut s) = fixture();
    let epoch = s.automation.timed.stop_epoch;
    let mut pad = play(61, 1_000);
    pad["arguments"]["target"] = json!("pad");
    let calls = [play(60, 1_000), pad, play(60, 1_500), play(62, 2_500)];
    let reply = submit(&mut s, "client", &calls, [0; 3]).unwrap();
    s.poll_timed(1_000);
    assert_eq!(held_in_order(&mut s), [60, 61]);
    s.silence_live(Some("keys"));
    assert_eq!(held_in_order(&mut s), [61]);
    let cancel = json!({"id":"midi.cancel","arguments":{"schedule":reply["notes"][0]["schedule"]}});
    assert_eq!(
        submit(&mut s, "client", &[cancel], [1_001; 3]).unwrap()["cancelled"],
        0
    );

    s.poll_timed(1_500);
    assert_eq!(held_in_order(&mut s), [61, 60]);
    s.poll_timed(2_000);
    assert_eq!(held_in_order(&mut s), [60]);
    s.silence_live(None);
    assert!(held_in_order(&mut s).is_empty());
    assert!(s.has_timed_midi() && s.live_input().has_notes());
    assert_eq!(s.automation.timed.stop_epoch, epoch);
    s.poll_timed(2_500);
    assert_eq!(held_in_order(&mut s), [62]);
    s.poll_timed(3_500);
    assert!(!s.has_timed_midi() && !s.live_input().has_notes());
}
