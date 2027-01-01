//! Included from midi_ports/tests.rs, beside the in-memory backend.
use super::*;
use crate::model::{Clip, retrospective::Settings};

const SOURCE: &str = "velto 1\r\ntitle \"Recall\"\r\ntempo 120\r\nmeter 4/4\r\nbars 64\r\ntrack keys \"Keys\"\r\n  // Keep this comment.\r\nend\r\ntrack pad \"Pad\"\r\nend\r\nfinish\r\n";

fn setup() -> (tempfile::TempDir, Session, Fake) {
    let (dir, mut s, fake) = fixture();
    std::fs::write(&s.path, SOURCE).unwrap();
    s.external(Ok(SOURCE.into()));
    assert_eq!(s.doc.error, None);
    allow(&mut s);
    connect(&mut s, IN, &[]);
    (dir, s, fake)
}

fn packet(fake: &Fake, port: &str, stamp: u64, bytes: &[u8]) {
    fake.0
        .borrow_mut()
        .sinks
        .get_mut(port)
        .unwrap()
        .receive(stamp, bytes);
}

fn note(fake: &Fake, port: &str, at: u64, pitch: u8) {
    packet(fake, port, at, &[0x90, pitch, 95]);
    packet(fake, port, at + 1_000_000, &[0x80, pitch, 0]);
}

fn status(s: &mut Session) -> Value {
    ok(s, 1, json!({"op":"retrospective_midi","action":"status"}))
}

fn write(s: &Session, uid: Option<&str>) -> Value {
    let mut request = json!({"op":"retrospective_midi","action":"recover",
        "project_id":s.project().unwrap().id,"revision":s.doc.revision,"track":"keys"});
    if let Some(uid) = uid {
        request["action"] = json!("prepend");
        request["clip_uid"] = json!(uid);
    }
    request
}

fn commit(s: &mut Session, uid: Option<&str>) -> String {
    let request = write(s, uid);
    ok(s, 1, request)["clip_uid"].as_str().unwrap().to_owned()
}

fn clip(s: &Session) -> &Clip {
    let project = s.project().unwrap();
    assert_eq!(project.tracks[0].clips.len(), 1);
    &project.tracks[0].clips[0]
}

fn history(s: &mut Session, op: &str) {
    let revision = s.doc.revision;
    ok(s, 1, json!({"op":op,"revision":revision}));
}

#[test]
fn retrospective_recovers_bc_prepends_a_preserves_eight_seconds_and_undo() {
    let (_dir, mut s, fake) = setup();
    let original = s.doc.revision;
    note(&fake, IN, 0, 60);
    note(&fake, IN, 9_000_000, 62);
    note(&fake, IN, 12_000_000, 64);
    s.poll_midi_ports();
    let summary = status(&mut s);
    assert_eq!(
        summary,
        json!({"settings":Settings::default(),"can_recover":true,
        "can_prepend":false,"can_clear":true})
    );
    assert_eq!(s.read().unwrap(), SOURCE);
    assert!(s.undo.is_empty() && s.audio.is_none());
    assert_eq!(s.doc.revision, original);
    s.state.beat = 30.125;
    let uid = commit(&mut s, None);
    assert_eq!(s.doc.revision, original + 1);
    assert_eq!(clip(&s).uid, uid);
    assert_eq!(clip(&s).start, 30.125);
    let bc = clip(&s).notes.clone();
    assert_eq!(
        bc.iter().map(|n| (n.midi, n.start)).collect::<Vec<_>>(),
        [(62, 0.), (64, 6.)]
    );
    let middle = s.doc.source.clone();
    assert_eq!(status(&mut s)["can_prepend"], true);
    assert_eq!(commit(&mut s, Some(&uid)), uid);
    assert_eq!(s.undo.len(), 2);
    assert_eq!(s.doc.revision, original + 2);
    let abc = clip(&s);
    assert_eq!(abc.start, 12.125);
    assert_eq!(abc.notes.len(), 3);
    assert_eq!(abc.notes[0].midi, 60);
    assert_eq!(abc.notes[1].start - abc.notes[0].length, 16.);
    for (a, b) in abc.notes[1..].iter().zip(&bc) {
        assert_eq!(a.id, b.id);
        assert_eq!(a.start + abc.start, b.start + 30.125);
    }
    assert!(s.doc.source.contains("  // Keep this comment.\r\n"));
    assert!(!s.doc.source.replace("\r\n", "").contains('\n'));
    history(&mut s, "undo");
    assert_eq!(s.doc.source, middle);
    assert_eq!(status(&mut s)["can_prepend"], true);
    history(&mut s, "redo");
    assert_eq!(status(&mut s)["can_prepend"], false);
    history(&mut s, "undo");
    history(&mut s, "undo");
    assert_eq!(s.doc.source, SOURCE);
    assert_eq!(status(&mut s)["can_recover"], true);
    s.retrospective.configure(Settings {
        pause_seconds: 9,
        ..Default::default()
    });
    commit(&mut s, None);
    assert_eq!(clip(&s).notes.len(), 3);
}

#[test]
fn retrospective_each_prepend_is_atomic_and_failures_leave_the_cursor_intact() {
    let (_dir, mut s, fake) = setup();
    s.retrospective.configure(Settings {
        pause_seconds: 2,
        ..Default::default()
    });
    for (us, pitch) in [(0, 60), (9_000_000, 62), (12_000_000, 64)] {
        note(&fake, IN, us, pitch);
    }
    s.poll_midi_ports();
    let request = write(&s, None);
    for (field, value) in [
        ("revision", json!(0)),
        ("project_id", json!("wrong")),
        ("track", json!("missing")),
    ] {
        let mut bad = request.clone();
        bad[field] = value;
        assert_eq!(send(&mut s, 1, bad)["ok"], false);
        assert_eq!(status(&mut s)["can_recover"], true);
    }
    std::fs::write(&s.path, format!("{SOURCE}// external\r\n")).unwrap();
    assert_eq!(send(&mut s, 1, request.clone())["code"], "conflict");
    std::fs::write(&s.path, SOURCE).unwrap();
    assert!(s.undo.is_empty());
    let uid = commit(&mut s, None);
    assert_eq!(clip(&s).notes.len(), 1);
    assert_eq!(clip(&s).notes[0].midi, 64);
    let unchanged = s.doc.source.clone();
    let prepend = write(&s, Some(&uid));
    // There is no space to the left of beat zero.
    assert_eq!(send(&mut s, 1, prepend.clone())["ok"], false);
    assert_eq!(send(&mut s, 2, prepend.clone())["ok"], false);
    for (field, value) in [
        ("clip_uid", json!("keys:wrong")),
        ("track", json!("pad")),
        ("revision", request["revision"].clone()),
        ("project_id", json!("elsewhere")),
    ] {
        let mut bad = prepend.clone();
        bad[field] = value;
        assert_eq!(send(&mut s, 1, bad)["ok"], false);
    }
    assert_eq!(s.doc.source, unchanged);
    assert_eq!(s.undo.len(), 1);
    assert_eq!(status(&mut s)["can_prepend"], true);
    let revision = s.doc.revision;
    ok(
        &mut s,
        1,
        json!({"op":"edit_clip","revision":revision,"action":"update",
        "track":"keys","clip":uid,"start":30.}),
    );
    for count in [2, 3] {
        assert_eq!(commit(&mut s, Some(&uid)), uid);
        assert_eq!(clip(&s).notes.len(), count);
        assert_eq!(s.undo.len(), count + 1);
    }
    assert_eq!(clip(&s).start, 6.);
    assert_eq!(
        clip(&s).notes.iter().map(|n| n.start).collect::<Vec<_>>(),
        [0., 18., 24.]
    );
    let exhausted = write(&s, Some(&uid));
    assert_eq!(send(&mut s, 1, exhausted)["ok"], false);
    assert_eq!(s.undo.len(), 4);
    history(&mut s, "undo");
    assert_eq!(clip(&s).notes.len(), 2);
    assert_eq!(status(&mut s)["can_prepend"], true);
}

#[test]
fn retrospective_playing_beats_are_independent_of_recovery_playhead_and_undo() {
    let (_dir, mut s, fake) = setup();
    s.state.playing = true;
    s.state.beat = 3.125;
    packet(&fake, IN, 100, &[0x90, 61, 111]);
    s.poll_midi_ports();
    s.state.beat = 3.875;
    packet(&fake, IN, 100_000, &[0x90, 61, 0]);
    s.poll_midi_ports();
    s.state.playing = false;
    s.state.beat = 17.;
    s.recording_transition(true);
    commit(&mut s, None);
    assert_eq!(clip(&s).start, 3.125);
    assert_eq!(clip(&s).notes[0].length, 0.75);
    assert_eq!(s.state.beat, 17.);
    history(&mut s, "undo");
    assert_eq!(s.read().unwrap(), SOURCE);
    assert!(s.audio.is_none());
}

#[test]
fn retrospective_rechecks_identity_and_revocation_even_when_restored() {
    let (_dir, mut s, fake) = setup();
    note(&fake, IN, 0, 60);
    s.poll_midi_ports();
    let request = write(&s, None);
    assert_eq!(send(&mut s, 2, request.clone())["ok"], false);
    assert_eq!(status(&mut s)["can_recover"], true);
    let other = s.socket_reply(1, "client", None, request.clone());
    assert_eq!(other["ok"], false);
    assert_eq!(send(&mut s, 1, request.clone())["ok"], false);
    ok(&mut s, 1, json!({"op":"disconnect_midi_port","port":IN}));
    connect(&mut s, IN, &[]);
    note(&fake, IN, 0, 65);
    s.poll_midi_ports();
    assert_eq!(status(&mut s)["can_recover"], true);
    s.allow_midi_ports(vec![]).unwrap();
    allow(&mut s);
    assert_eq!(send(&mut s, 1, request.clone())["ok"], false);
    assert_eq!(s.read().unwrap(), SOURCE);
    assert!(s.undo.is_empty());
}

#[test]
fn retrospective_prepend_expiry_does_not_rewrite_a_committed_clip() {
    let (_dir, mut s, fake) = setup();
    s.state.beat = 30.;
    note(&fake, IN, 0, 60);
    note(&fake, IN, 9_000_000, 62);
    s.poll_midi_ports();
    let uid = commit(&mut s, None);
    let prepend = write(&s, Some(&uid));
    assert_eq!(status(&mut s)["can_prepend"], true);
    let source = s.doc.source.clone();
    let revision = s.doc.revision;
    packet(&fake, IN, 601_000_001, &[0xb0, 1, 90]);
    s.poll_midi_ports();
    assert_eq!(send(&mut s, 1, prepend)["ok"], false);
    assert_eq!(status(&mut s)["can_prepend"], false);
    assert_eq!(s.doc.revision, revision);
    assert_eq!(s.read().unwrap(), source);
    assert_eq!(s.undo.len(), 1);
}

#[test]
fn retrospective_unpolled_input_does_not_survive_revocation_or_connection_loss() {
    let (_dir, mut s, fake) = setup();
    let request = write(&s, None);
    note(&fake, IN, 0, 60);
    s.allow_midi_ports(vec![]).unwrap();
    allow(&mut s);
    s.poll_midi_ports();
    assert_eq!(send(&mut s, 1, request.clone())["ok"], false);
    ok(&mut s, 1, json!({"op":"disconnect_midi_port","port":IN}));
    connect(&mut s, IN, &[]);
    note(&fake, IN, 0, 62);
    s.poll_midi_ports();
    assert_eq!(status(&mut s)["can_recover"], true);
    s.disconnect(1);
    assert_eq!(send(&mut s, 1, request.clone())["ok"], false);
    assert_eq!(send(&mut s, 2, request)["ok"], false);
    assert_eq!(s.read().unwrap(), SOURCE);
    assert!(s.undo.is_empty());
}

#[test]
fn retrospective_lost_stream_same_name_reconnect_and_project_switch_forget_input() {
    let (_dir, mut s, fake) = setup();
    let old = s.ports.inputs[IN].number;
    note(&fake, IN, 0, 60);
    s.poll_midi_ports();
    let request = write(&s, None);
    fake.0.borrow_mut().sinks.remove(IN);
    s.poll_midi_ports();
    connect(&mut s, IN, &[]);
    assert_ne!(s.ports.inputs[IN].number, old);
    assert_eq!(send(&mut s, 1, request)["ok"], false);
    note(&fake, IN, 0, 71);
    s.poll_midi_ports();
    assert_eq!(status(&mut s)["can_recover"], true);
    let other = crate::identity::independent(SOURCE);
    std::fs::write(&s.path, &other).unwrap();
    s.external(Ok(other.clone()));
    let request = write(&s, None);
    assert_eq!(send(&mut s, 1, request)["ok"], false);
    assert_eq!(s.read().unwrap(), other);
    assert!(s.undo.is_empty());
}

#[test]
fn retrospective_authorized_fifo_only_no_learn_replay_or_injected_input() {
    let (_dir, mut s, fake) = setup();
    connect(&mut s, OTHER, &[]);
    connect(&mut s, OUT, &[]);
    ok(&mut s, 1, on(&[OUT]));
    ok(&mut s, 1, off());
    assert_eq!(status(&mut s)["can_clear"], false);
    note(&fake, IN, 8_000_000, 60);
    s.poll_midi_ports();
    // A newer onset can already be queued at recovery. Its device timestamp
    // is smaller, but AU06 orders these streams by callback arrival.
    note(&fake, OTHER, 1, 73);
    let request = write(&s, None);
    let nested = json!({"op":"transaction","revision":s.doc.revision,"edits":[request.clone()]});
    assert_eq!(send(&mut s, 1, nested)["ok"], false);
    let alias = json!({"op":"execute_action","id":"velto.retrospective_midi","arguments":{
        "action":"recover","track":"keys","project_id":s.project().unwrap().id,"revision":s.doc.revision}});
    assert_eq!(send(&mut s, 1, alias)["ok"], false);
    assert!(s.undo.is_empty());
    commit(&mut s, None);
    assert_eq!(clip(&s).notes.len(), 1);
    assert_eq!(clip(&s).notes[0].midi, 73);
    let saved = s.doc.source.clone();
    ok(
        &mut s,
        1,
        json!({"op":"retrospective_midi","action":"clear"}),
    );
    assert!(!s.ports.history.events.is_empty());
    assert_eq!(status(&mut s)["can_clear"], false);
    let request = write(&s, None);
    assert_eq!(send(&mut s, 1, request)["ok"], false);
    assert_eq!(s.doc.source, saved);
    assert_eq!(s.undo.len(), 1);
}

#[test]
fn retrospective_desktop_settings_clear_private_input_without_an_edit() {
    use crate::model::keyboard::editor::DesktopReply;
    let (_dir, mut s, fake) = fixture();
    let pipe = s.simulated_desktop();
    pipe.send(Ok(DesktopReply::Connected(71))).unwrap();
    s.poll_editor_bindings();
    let desktop = |s: &mut Session, cmd| s.socket_reply(11, "gui", Some(71), cmd);
    let sync = json!({"op":"sync","view":{"window":"main"}});
    let before = s.doc.revision;
    let original = s.doc.source.clone();
    assert_eq!(
        desktop(
            &mut s,
            json!({"op":"connect_midi_port","port":IN,"targets":[]})
        )["ok"],
        true
    );
    note(&fake, IN, 0, 67);
    s.poll_midi_ports();
    let snapshot = desktop(&mut s, sync.clone());
    let summary = &snapshot["result"]["retrospective_midi"];
    assert_eq!(
        summary,
        &json!({"settings":Settings::default(), "can_recover":true,
        "can_prepend":false,"can_clear":true})
    );
    assert!(
        snapshot["result"]["status"]
            .get("retrospective_midi")
            .is_none()
    );
    let peer = s.socket_reply(12, "gui", Some(73), sync.clone());
    assert_ne!(peer["result"]["retrospective_midi"]["can_recover"], true);
    let mut configure = json!({"op":"set_retrospective_midi","settings":{
        "enabled":false,"pause_seconds":2,"buffer_minutes":1}});
    assert_eq!(send(&mut s, 12, configure.clone())["ok"], false);
    assert_eq!(desktop(&mut s, configure.clone())["ok"], true);
    note(&fake, IN, 2_000_000, 73);
    configure["settings"]["enabled"] = json!(true);
    assert_eq!(desktop(&mut s, configure)["ok"], true);
    s.poll_midi_ports();
    let snapshot = desktop(&mut s, sync);
    let summary = &snapshot["result"]["retrospective_midi"];
    assert_eq!(summary["settings"]["pause_seconds"], 2);
    assert_eq!(summary["can_clear"], false);
    assert_eq!(s.doc.revision, before);
    assert_eq!(s.read().unwrap(), original);
    assert!(s.undo.is_empty() && s.redo.is_empty() && s.audio.is_none());
}
