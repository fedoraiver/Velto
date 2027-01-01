//! Silent in-memory MIDI ports. Never enumerate native ports or open audio.
use super::*;
use crate::session::midi_ports::backend::{Backend, Scan};
use std::{
    cell::RefCell,
    collections::BTreeMap,
    rc::Rc,
    sync::mpsc::{self, Receiver},
    time::Duration,
};

const IN: &str = "midi:in:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const KEYS: &str = "midi:in:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const OUT: &str = "midi:out:cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc";

#[derive(Default)]
struct Driver {
    sinks: BTreeMap<String, events::Sink>,
    packets: Vec<Vec<u8>>,
    opened: usize,
    closed: usize,
    fail_input: bool,
    fail_send: bool,
    unplugged: bool,
    loopback: bool,
}

#[derive(Clone, Default)]
struct Fake(Rc<RefCell<Driver>>);

struct Output(Fake);

impl Drop for Output {
    fn drop(&mut self) {
        self.0.0.borrow_mut().closed += 1;
    }
}

impl SendMidi for Output {
    fn send(&mut self, data: &[u8]) -> Result<(), String> {
        let mut driver = self.0.0.borrow_mut();
        if driver.fail_send {
            return Err("Simulated cable loss.".into());
        }
        driver.packets.push(data.to_vec());
        if driver.loopback {
            driver.sinks.get_mut(IN).unwrap().receive(9, data);
        }
        Ok(())
    }
}

impl Backend for Fake {
    fn scan(&self) -> Scan {
        Ok([IN, KEYS, OUT]
            .into_iter()
            .filter(|id| *id != OUT || !self.0.borrow().unplugged)
            .map(|id| MidiPort {
                id: id.into(),
                direction: if id == OUT {
                    Direction::Output
                } else {
                    Direction::Input
                },
                name: "Same visible name".into(),
                connected: false,
                targets: vec![],
            })
            .collect())
    }

    fn monitor(&self) -> Receiver<Scan> {
        let (tx, rx) = mpsc::channel();
        tx.send(self.scan()).unwrap();
        rx
    }

    fn input(&self, id: &str, sink: events::Sink) -> Result<Box<dyn FnOnce()>, String> {
        if self.0.borrow().fail_input {
            return Err("Simulated input failure.".into());
        }
        let id = id.to_owned();
        self.0.borrow_mut().sinks.insert(id.clone(), sink);
        let driver = self.clone();
        Ok(Box::new(move || {
            driver.0.borrow_mut().sinks.remove(&id);
        }))
    }

    fn output(&self, id: &str) -> Result<Box<dyn SendMidi>, String> {
        assert_eq!(id, OUT);
        self.0.borrow_mut().opened += 1;
        Ok(Box::new(Output(self.clone())))
    }
}

impl Fake {
    fn emit(&self, bytes: [u8; 3]) {
        self.0
            .borrow_mut()
            .sinks
            .get_mut(IN)
            .unwrap()
            .receive(1, &bytes);
    }

    fn take(&self) -> Vec<Vec<u8>> {
        std::mem::take(&mut self.0.borrow_mut().packets)
    }
}

fn fixture() -> (tempfile::TempDir, Session, Fake) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("console.velto");
    let mut text = String::from("velto 1\ntitle \"Console\"\ntempo 120\nmeter 4/4\nbars 4\n");
    for i in 0..10 {
        text.push_str(&format!("track t{i} \"Strip {i}\"\n  gain -6\nend\n"));
    }
    text.push_str("finish\n");
    std::fs::write(&path, text).unwrap();
    let mut s = Session::open(path, dir.path().join("settings.json"));
    let fake = Fake::default();
    s.ports.backend = Box::new(fake.clone());
    (dir, s, fake)
}

fn pair(action: &str) -> Value {
    json!({"op":"midi_console","action":action,"input":IN,"output":OUT,"protocol":"mackie_control"})
}

fn send(s: &mut Session, body: Value) -> Value {
    s.socket_reply(17, "mcp", None, body)
}

fn connect(s: &mut Session) {
    s.allow_midi_ports([IN, KEYS, OUT].map(str::to_owned).to_vec())
        .unwrap();
    let reply = send(s, pair("connect"));
    assert_eq!(reply["result"]["console"]["connected"], true, "{reply}");
}

#[test]
fn console_needs_both_grants_and_never_borrows_a_performance_port() {
    let (_dir, mut s, fake) = fixture();
    for id in [IN, OUT] {
        s.allow_midi_ports(vec![id.into()]).unwrap();
        assert_eq!(send(&mut s, pair("connect"))["code"], "denied");
    }
    s.allow_midi_ports(vec![IN.into(), OUT.into()]).unwrap();
    let mut reversed = pair("connect");
    reversed["input"] = json!(OUT);
    reversed["output"] = json!(IN);
    assert_eq!(send(&mut s, reversed)["ok"], false);
    let mut unknown = pair("connect");
    unknown["protocol"] = json!("guess");
    assert_eq!(send(&mut s, unknown)["code"], "invalid");
    assert!(fake.0.borrow().sinks.is_empty());
    assert_eq!(fake.0.borrow().opened, 0);
    s.connect_midi_port(IN.into(), None, false).unwrap();
    assert_eq!(send(&mut s, pair("connect"))["code"], "busy");
    assert!(s.ports.input_stream(IN, false).is_ok());
    assert_eq!(fake.0.borrow().opened, 0);
    s.disconnect_midi_port(IN).unwrap();
    connect(&mut s);
    assert_eq!(s.ports.connection_count(), 2);
    assert!(s.ports.input_stream(IN, true).is_err());
    assert!(s.ports.output_ready(OUT, true).is_err());
    assert!(s.connect_midi_port(IN.into(), None, false).is_err());
    assert!(s.connect_midi_port(OUT.into(), None, false).is_err());
    assert!(s.disconnect_midi_port(OUT).is_err());
    assert_eq!(send(&mut s, pair("connect"))["code"], "busy");
    assert_eq!(send(&mut s, pair("disconnect"))["ok"], true);
    assert_eq!(s.ports.connection_count(), 0);
    assert_eq!(fake.0.borrow().closed, 1);
    assert!(s.undo.is_empty() && s.audio.is_none());
}

#[test]
fn console_private_pair_is_absent_from_unapproved_snapshots_and_closes_with_desktop() {
    use crate::model::keyboard::editor::DesktopReply;
    let (_dir, mut s, fake) = fixture();
    s.allow_midi_ports(vec![IN.into()]).unwrap();
    let pipe = s.simulated_desktop();
    pipe.send(Ok(DesktopReply::Connected(71))).unwrap();
    s.poll_editor_bindings();
    let reply = s.socket_reply(11, "gui", Some(71), pair("connect"));
    assert_eq!(reply["result"]["console"]["connected"], true, "{reply}");
    assert!(s.ports.status(false).console.is_none());
    assert!(!send(&mut s, json!({"op":"get"})).to_string().contains(OUT));
    assert_eq!(send(&mut s, pair("disconnect"))["code"], "denied");
    fake.emit([0x90, 0x10, 127]);
    s.release_desktop_devices();
    s.poll_midi_ports();
    assert!(fake.0.borrow().sinks.is_empty());
    assert_eq!(fake.0.borrow().closed, 1);
    assert!(s.ports.status(true).console.is_none() && s.undo.is_empty());
}

#[test]
fn console_touch_previews_and_releases_once_without_recording_or_echo() {
    let (_dir, mut s, fake) = fixture();
    fake.0.borrow_mut().loopback = true;
    connect(&mut s);
    let initial = fake.take();
    assert_eq!(initial.len(), 24);
    s.poll_midi_ports();
    fake.emit([0xe0, 20, 8]);
    fake.emit([0x90, 0x68, 127]);
    fake.emit([0xe0, 0, 64]);
    fake.emit([0xe0, 127, 127]);
    fake.emit([0x90, 0x2f, 127]);
    fake.emit([0x90, 0x2f, 0]);
    s.poll_midi_ports();
    let status = s.ports.status(false).console.unwrap();
    assert_eq!(status.touched, [1]);
    assert_eq!(status.bank, 0);
    assert_eq!(status.preview["t0"], 12_000);
    assert_eq!(s.project().unwrap().tracks[0].gain_db, -6.);
    assert!(s.undo.is_empty() && fake.take().is_empty());
    fake.emit([0x80, 0x68, 12]);
    fake.emit([0x90, 0x68, 0]);
    s.poll_midi_ports();
    assert_eq!(s.project().unwrap().tracks[0].gain_db, 12.);
    assert_eq!(fake.take(), [vec![0xe0, 127, 127]]);
    s.poll_midi_ports();
    assert_eq!(s.undo.len(), 1);
    assert!(fake.take().is_empty());
    assert!(s.ports.status(true).console.unwrap().preview.is_empty());
    for desktop in [false, true] {
        let events = s.ports.events(0, 32, desktop).unwrap();
        assert_eq!(events["head"], 0);
        assert_eq!(events["streams"], json!({}));
    }
    let revision = s.doc.revision;
    assert_eq!(
        send(&mut s, json!({"op":"undo","revision":revision}))["ok"],
        true
    );
    s.poll_midi_ports();
    assert_eq!(fake.take(), [initial[0].clone()]);
    assert!(s.audio.is_none());
}

#[test]
fn console_external_mix_change_cancels_preview_but_motor_waits_for_release() {
    let (_dir, mut s, fake) = fixture();
    connect(&mut s);
    fake.take();
    fake.emit([0x90, 0x68, 127]);
    fake.emit([0xe0, 127, 127]);
    s.poll_midi_ports();
    let revision = s.doc.revision;
    let change = json!({"op":"set_track","revision":revision,"track":"t0","gain":-90.0});
    assert_eq!(send(&mut s, change)["ok"], true);
    s.poll_midi_ports();
    let status = s.ports.status(false).console.unwrap();
    assert_eq!(status.touched, [1]);
    assert!(status.preview.is_empty() && fake.take().is_empty());
    fake.emit([0xe0, 0, 64]);
    fake.emit([0x90, 0x68, 0]);
    s.poll_midi_ports();
    assert_eq!(fake.take(), [vec![0xe0, 0, 0]]);
    assert_eq!(s.project().unwrap().tracks[0].gain_db, -90.);
    assert_eq!(s.undo.len(), 1);
    fake.0.borrow_mut().fail_send = true;
    let revision = s.doc.revision;
    let change = json!({"op":"set_track","revision":revision,"track":"t0","mute":true});
    assert_eq!(send(&mut s, change)["ok"], true);
    s.poll_midi_ports();
    assert_eq!(s.ports.connection_count(), 0);
    assert_eq!(fake.0.borrow().closed, 1);
    assert!(s.project().unwrap().tracks[0].mute);
    assert!(s.audio.is_none());
}

#[test]
fn console_banks_reset_unused_strips_and_suppress_repeated_or_echoed_lamps() {
    let (_dir, mut s, fake) = fixture();
    fake.0.borrow_mut().loopback = true;
    connect(&mut s);
    fake.take();
    s.poll_midi_ports();
    fake.emit([0x90, 0x2f, 127]);
    fake.emit([0x90, 0x2f, 127]);
    fake.emit([0x90, 0x2f, 0]);
    fake.emit([0x90, 0x12, 127]);
    fake.emit([0x90, 0x10, 127]);
    fake.emit([0x90, 0x10, 127]);
    fake.emit([0x80, 0x10, 0]);
    s.poll_midi_ports();
    let frame = fake.take();
    assert_eq!(s.ports.status(true).console.unwrap().bank, 8);
    assert_eq!(frame.len(), 24);
    assert_eq!(frame[1], [0x90, 0x10, 127]);
    assert_eq!(frame[6], [0xe2, 0, 0]);
    assert!(s.project().unwrap().tracks[8].mute);
    assert!(!s.project().unwrap().tracks[0].mute);
    s.poll_midi_ports();
    assert!(fake.take().is_empty());
    assert_eq!(s.undo.len(), 1);
    fake.emit([0x90, 0x08, 127]);
    fake.emit([0x90, 0x08, 0]);
    s.poll_midi_ports();
    let track = &s.project().unwrap().tracks[8];
    assert!(!track.mute && track.solo);
    assert_eq!(fake.take(), [vec![0x90, 0x10, 0], vec![0x90, 0x08, 127]]);
    s.poll_midi_ports();
    assert_eq!(s.undo.len(), 2);
    assert!(fake.take().is_empty());
}

#[test]
fn console_overflow_and_unplug_discard_touches_and_require_new_confirmation() {
    let (_dir, mut s, fake) = fixture();
    connect(&mut s);
    fake.emit([0x90, 0x68, 127]);
    fake.emit([0xe0, 0, 64]);
    s.poll_midi_ports();
    for _ in 0..257 {
        fake.emit([0x90, 0x68, 0]);
    }
    s.poll_midi_ports();
    let status = s.ports.status(false).console.unwrap();
    assert!(!status.connected && status.touched.is_empty() && status.preview.is_empty());
    assert!(status.error.unwrap().contains("overflow"));
    assert_eq!(s.ports.connection_count(), 0);
    assert!(s.undo.is_empty());
    assert_eq!(send(&mut s, pair("connect"))["ok"], true);
    fake.0.borrow_mut().unplugged = true;
    s.refresh_midi_ports();
    fake.0.borrow_mut().unplugged = false;
    s.refresh_midi_ports();
    s.poll_midi_ports();
    assert!(fake.0.borrow().sinks.is_empty());
    assert_eq!(fake.0.borrow().closed, 2);
    assert!(!s.ports.status(false).console.unwrap().connected);
    assert!(s.connect_midi_port(IN.into(), None, true).is_err());
    assert_eq!(send(&mut s, pair("connect"))["ok"], true);
    assert!(s.ports.status(false).console.unwrap().touched.is_empty());
    assert!(s.audio.is_none());
}

#[test]
fn console_failed_open_send_and_revocation_release_both_handles() {
    let (_dir, mut s, fake) = fixture();
    s.allow_midi_ports(vec![IN.into(), OUT.into()]).unwrap();
    fake.0.borrow_mut().fail_input = true;
    assert_eq!(send(&mut s, pair("connect"))["code"], "midi_port");
    assert_eq!(fake.0.borrow().closed, 1);
    assert!(s.ports.console.is_none());
    fake.0.borrow_mut().fail_input = false;
    fake.0.borrow_mut().fail_send = true;
    assert_eq!(send(&mut s, pair("connect"))["code"], "midi_port");
    assert_eq!(fake.0.borrow().closed, 2);
    assert!(fake.0.borrow().sinks.is_empty());
    fake.0.borrow_mut().fail_send = false;
    connect(&mut s);
    fake.emit([0x90, 0x10, 127]);
    s.ports.allowed.remove(OUT);
    s.poll_midi_ports();
    assert!(s.ports.status(false).console.is_none());
    assert!(!s.ports.status(true).console.unwrap().connected);
    assert_eq!(fake.0.borrow().closed, 3);
    assert!(s.undo.is_empty() && s.audio.is_none());
}

#[test]
fn console_and_performance_inputs_share_arrival_order_and_overload_budget() {
    let (_dir, mut s, fake) = fixture();
    connect(&mut s);
    fake.take();
    s.connect_midi_port(KEYS.into(), None, false).unwrap();
    let at = Instant::now();
    {
        let mut driver = fake.0.borrow_mut();
        for i in 0..63 {
            driver.sinks.get_mut(KEYS).unwrap().receive_at(
                at + Duration::from_micros(i),
                1_000_000,
                &[0x90, 60, 100],
            );
        }
        let sink = driver.sinks.get_mut(IN).unwrap();
        sink.receive_at(at + Duration::from_micros(64), 0, &[0x90, 0x68, 127]);
        sink.receive_at(at + Duration::from_micros(65), 0, &[0xe0, 0, 0]);
        sink.receive_at(at + Duration::from_micros(66), 0, &[0x90, 0x68, 0]);
    }
    s.merge_midi_inputs(at + Duration::from_micros(66), None);
    assert_eq!(s.ports.history.cursor, 63);
    assert_eq!(s.ports.status(true).console.unwrap().touched, [1]);
    assert!(s.undo.is_empty());
    assert_eq!(s.midi_port_poll_interval(), Duration::ZERO);
    s.merge_midi_inputs(at + Duration::from_micros(66), None);
    assert_eq!(s.project().unwrap().tracks[0].gain_db, -90.);
    assert_eq!(s.ports.history.cursor, 63);
    assert_eq!(s.undo.len(), 1);
    assert!(s.audio.is_none());
}

#[test]
fn console_touch_returning_to_the_motor_position_is_a_no_op() {
    let (_dir, session, _) = fixture();
    let adapter = protocol::adapter("mackie_control").unwrap();
    let mut surface = Surface::default();
    let project = session.project().unwrap();
    let mut sent = Vec::new();
    surface
        .feedback(adapter, project, |bytes| {
            sent.push(*bytes);
            Ok(())
        })
        .unwrap();
    let mut snapshot = MidiConsole::default();
    let at = Instant::now();
    let feed = |surface: &mut Surface, packet: [u8; 3]| {
        assert!(surface.receive(adapter, at, &packet, project, 1).is_none());
    };
    feed(&mut surface, [0x90, 0x68, 127]);
    feed(&mut surface, [0xe0, 0, 0]);
    surface.snapshot(&mut snapshot);
    assert_eq!(snapshot.preview["t0"], -90_000);
    feed(&mut surface, sent[0]);
    let mut returned = MidiConsole::default();
    surface.snapshot(&mut returned);
    assert!(returned.preview.is_empty());
    feed(&mut surface, [0x80, 0x68, 0]);
}

// Inject directly into in-memory queues. No device discovery or system lease.
fn queue_input(session: &mut Session, id: &str, number: u64) -> events::Sink {
    let (sink, stream) = events::queue();
    session.ports.inputs.insert(
        id.into(),
        Input {
            stream,
            number,
            shared_number: None,
            targets: vec![],
            selection: None,
            queued_selections: Default::default(),
            close: Some(Box::new(|| {})),
        },
    );
    sink
}

#[test]
fn console_stop_merge_defers_an_earlier_switch_and_rejects_a_reused_id() {
    let (_dir, mut s, fake) = fixture();
    let mut controller = queue_input(&mut s, IN, 0);
    let mut performance = queue_input(&mut s, KEYS, 12);
    s.ports.allowed.extend([IN.to_owned(), OUT.to_owned()]);
    s.ports.console = Some(Console {
        input: IN.into(),
        input_name: "Surface".into(),
        output: OUT.into(),
        protocol: "mackie_control".into(),
        desktop: None,
        link: Some(Link {
            device: Box::new(Output(fake.clone())),
            adapter: protocol::adapter("mackie_control").unwrap(),
            surface: Surface::default(),
            project: s.project().unwrap().id.clone(),
            epoch: 0,
        }),
        error: None,
    });
    let revision = s.doc.revision;
    let at = Instant::now();
    controller.receive_at(at, 100, &[0x90, 0x10, 127]);
    performance.receive_at(at, 1, &[0xb0, 11, 100]);
    s.merge_midi_inputs(at, Some((IN, 11)));
    s.merge_midi_inputs(at, Some((KEYS, 11)));
    assert_eq!(s.ports.inputs[KEYS].stream.pending(), 1);
    s.merge_midi_inputs(at, Some((KEYS, 12)));
    assert_eq!(s.ports.inputs[IN].stream.pending(), 1);
    assert_eq!(s.ports.history.cursor, 1);
    assert_eq!(s.ports.history.events[0].stream, 12);
    assert_eq!(s.ports.history.events[0].bytes, [0xb0, 11, 100]);
    assert_eq!(s.doc.revision, revision);
    assert!(s.undo.is_empty() && fake.take().is_empty());
    s.merge_midi_inputs(at, None);
    assert_eq!(s.ports.history.cursor, 1);
    assert_eq!(s.doc.revision, revision + 1);
    assert!(s.project().unwrap().tracks[0].mute);
    assert_eq!(s.undo.len(), 1);
    controller.receive_at(at, 101, &[0x90, 0x11, 127]);
    s.ports.allowed.remove(OUT);
    s.check_console_access();
    assert!(!s.ports.inputs.contains_key(IN));
    assert!(s.ports.console_status(false).is_none());
    assert_eq!(s.undo.len(), 1);
}

#[test]
fn console_pair_cannot_borrow_desktop_access_through_actions_or_transactions() {
    let (_dir, mut s, fake) = fixture();
    let mut args = pair("connect");
    args.as_object_mut().unwrap().remove("op");
    let revision = s.doc.revision;
    for body in [
        pair("connect"),
        json!({"op":"execute_action","origin":"gui","id":"velto.midi_console","arguments":args}),
        json!({"op":"transaction","revision":revision,"edits":[pair("connect")]}),
        json!({"op":"execute_action","id":"velto.transaction",
            "arguments":{"edits":[pair("connect")]}}),
    ] {
        assert_eq!(send(&mut s, body)["ok"], false);
    }
    assert_eq!(s.doc.revision, revision);
    assert_eq!(fake.0.borrow().opened, 0);
    assert!(s.ports.console.is_none());
}

#[test]
fn console_loss_blocks_automatic_input_with_the_same_name_and_a_new_id() {
    let mut ports = Ports::default();
    let replacement = MidiPort {
        id: KEYS.into(),
        name: "MIDI Keyboard".into(),
        direction: Direction::Input,
        connected: false,
        targets: vec![],
    };
    ports.console = Some(Console {
        input: IN.into(),
        input_name: replacement.name.clone(),
        output: OUT.into(),
        protocol: "mackie_control".into(),
        desktop: None,
        link: None,
        error: Some("MIDI console input lost.".into()),
    });
    assert_eq!(
        ports.check_automatic_input(&replacement).unwrap_err().0,
        "busy"
    );
    ports.require_performance_port(&replacement.id).unwrap();
    assert!(ports.require_performance_port(IN).is_err());
    assert_eq!(
        ports.console_status(true).unwrap().input_name,
        replacement.name
    );
    ports.remove_console();
    ports.check_automatic_input(&replacement).unwrap();
}
