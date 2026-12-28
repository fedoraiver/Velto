//! Exercise the actual WebSocket handler and bounded control channel. The
//! session has only a producer for live events and never opens a device.
use crate::{Call, ENDPOINT, audio::Audio, client, session::Session};
use serde_json::{Value, json};
use std::{
    net::{Ipv4Addr, TcpListener, TcpStream},
    sync::mpsc,
    thread,
    time::Duration,
};
use tungstenite::{Message, WebSocket};

type Socket = WebSocket<TcpStream>;

fn connect(tx: mpsc::SyncSender<Call>, id: u64) -> (Socket, thread::JoinHandle<()>) {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let addr = listener.local_addr().unwrap();
    let worker = thread::spawn(move || client(listener.accept().unwrap().0, &tx, id));
    let stream = TcpStream::connect(addr).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let (socket, _) = tungstenite::client(format!("ws://{addr}{ENDPOINT}"), stream).unwrap();
    (socket, worker)
}

fn receive(rx: &mpsc::Receiver<Call>) -> Call {
    rx.recv_timeout(Duration::from_secs(5)).unwrap()
}

fn request(
    socket: &mut Socket,
    session: &mut Session,
    rx: &mpsc::Receiver<Call>,
    value: Value,
) -> Value {
    socket.send(Message::text(value.to_string())).unwrap();
    receive(rx).handle(session);
    let result: Value = serde_json::from_str(&socket.read().unwrap().into_text().unwrap()).unwrap();
    assert_eq!(result["ok"], true, "{result}");
    result["result"].clone()
}

#[test]
#[ignore = "requires the egui key trace from tools/e2e.py --no-audio --gui"]
fn replay_keyboard_layer_trace() {
    let trace: [Value; 5] =
        serde_json::from_str(&std::env::var("VELTO_KEYBOARD_TRACE").unwrap()).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("test.velto");
    std::fs::write(&path, include_str!("../../../../examples/Sketch.velto")).unwrap();
    let mut session = Session::open(path, dir.path().join("settings.json"));
    session.audio = Some(Audio::input_only());
    let revision = session.doc.revision;
    let (tx, rx) = mpsc::sync_channel(1);
    let (mut socket, worker) = connect(tx, 1);
    for (index, packet) in trace.into_iter().enumerate() {
        assert_eq!(packet["op"], "midi_input");
        if index == 1 {
            request(
                &mut socket,
                &mut session,
                &rx,
                json!({"op":"select","track":"pad"}),
            );
        }
        let reply = request(&mut socket, &mut session, &rx, packet);
        if matches!(index, 2 | 3) {
            assert_eq!(reply["released"], 1);
        } else {
            assert_eq!(reply["target"], if index == 0 { "keys" } else { "pad" });
            assert_eq!(reply["note"], if index == 1 { 37 } else { 60 });
            assert_eq!(reply["channel"], if index == 1 { 10 } else { 1 });
        }
        assert_eq!(
            session.audio.as_ref().unwrap().live.len(),
            [1, 2, 1, 0, 1][index]
        );
    }
    drop(socket);
    receive(&rx).handle(&mut session);
    worker.join().unwrap();
    assert_eq!(session.audio.as_ref().unwrap().live.len(), 0);
    assert_eq!(session.doc.revision, revision);
    assert!(session.undo.is_empty());
}

#[test]
fn loopback_recording_owns_its_controls_until_disconnect() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("take.velto");
    let source = "velto 1\ntitle \"CC\"\ntempo 120\nmeter 4/4\nbars 2\ntrack t \"T\"\nclip c 1:1 p\nend\npattern p 1\nend\nfinish\n";
    std::fs::write(&path, source).unwrap();
    let mut session = Session::open(path, dir.path().join("settings.json"));
    let (tx, rx) = mpsc::sync_channel(1);
    let (mut a, first) = connect(tx.clone(), 1);
    let (mut b, second) = connect(tx, 2);
    let arm = json!({"op":"midi_recording","action":"start","project_id":session.project().unwrap().id,
        "revision":session.doc.revision,"beat":0,"time_us":0,"targets":[{"track":"t","clip_uid":"t:c"}]});
    let press = json!({"op":"midi_input","action":"cc","source":"keyboard","window":"main",
        "trigger_id":"wheel","target":"t","channel":3,"controller":1,"value":73,"time_us":100});
    request(&mut a, &mut session, &rx, arm.clone());
    request(&mut b, &mut session, &rx, press.clone());
    let status = json!({"op":"midi_recording","action":"status"});
    assert_eq!(
        request(&mut a, &mut session, &rx, status.clone())["controls"],
        0
    );
    request(&mut a, &mut session, &rx, press.clone());
    assert_eq!(request(&mut a, &mut session, &rx, status)["controls"], 1);
    drop(a);
    receive(&rx).handle(&mut session);
    first.join().unwrap();
    assert!(session.undo.is_empty());
    assert_eq!(session.read().unwrap(), source);
    let take = request(&mut b, &mut session, &rx, arm);
    request(&mut b, &mut session, &rx, press);
    let stop = json!({"op":"midi_recording","action":"stop","project_id":take["project_id"],
        "revision":take["revision"],"take_id":take["take_id"],"time_us":500000});
    let result = request(&mut b, &mut session, &rx, stop);
    assert_eq!(result["controls"], 1);
    assert_eq!(
        session.project().unwrap().curves.at("midi:t:3:cc:1", 0.5),
        Some(73.)
    );
    assert!(session.audio.is_none());
    assert_eq!(session.undo.len(), 1);
    drop(b);
    receive(&rx).handle(&mut session);
    second.join().unwrap();
}

#[test]
fn close_eof_and_reconnect_release_only_the_owning_socket() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("test.velto");
    std::fs::write(&path, include_str!("../../../../examples/Sketch.velto")).unwrap();
    let mut session = Session::open(path, dir.path().join("settings.json"));
    session.audio = Some(Audio::input_only());
    let held = |s: &Session| s.audio.as_ref().unwrap().live.len();
    let (tx, rx) = mpsc::sync_channel(1);
    let (mut a, first) = connect(tx.clone(), 1);
    let (mut b, second) = connect(tx.clone(), 2);
    let on = json!({"op":"midi_input","action":"note_on","source":"keyboard","window":"main",
        "trigger_id":"same","target":"selected_track","channel":1,"note":60,"velocity":100});
    for socket in [&mut a, &mut b] {
        assert_eq!(
            request(socket, &mut session, &rx, on.clone())["repeated"],
            false
        );
    }
    assert_eq!(held(&session), 2);
    a.close(None).unwrap();
    let close = receive(&rx);
    assert!(matches!(close, Call::Disconnect(1)));
    close.handle(&mut session);
    first.join().unwrap();
    assert_eq!(held(&session), 1);
    assert_eq!(
        request(&mut b, &mut session, &rx, on.clone())["repeated"],
        true
    );

    let (mut c, third) = connect(tx, 3);
    let off = json!({"op":"midi_input","action":"note_off","source":"keyboard","window":"main","trigger_id":"same"});
    assert_eq!(request(&mut c, &mut session, &rx, off)["released"], 0);
    assert_eq!(
        request(&mut c, &mut session, &rx, on.clone())["repeated"],
        false
    );
    drop(b);
    let eof = receive(&rx);
    assert!(matches!(eof, Call::Disconnect(2)));
    eof.handle(&mut session);
    second.join().unwrap();
    assert_eq!(held(&session), 1);
    assert_eq!(request(&mut c, &mut session, &rx, on)["repeated"], true);
    drop(c);
    receive(&rx).handle(&mut session);
    third.join().unwrap();
    assert_eq!(held(&session), 0);
}

#[test]
#[ignore = "requires the egui control trace from tools/e2e.py --no-audio --gui"]
fn replay_keyboard_control_trace() {
    let trace: [Value; 13] =
        serde_json::from_str(&std::env::var("VELTO_CONTROL_TRACE").unwrap()).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("test.velto");
    std::fs::write(&path, include_str!("../../../../examples/Sketch.velto")).unwrap();
    let mut session = Session::open(path, dir.path().join("settings.json"));
    session.audio = Some(Audio::input_only());
    let revision = session.doc.revision;
    let (tx, rx) = mpsc::sync_channel(1);
    let (mut socket, worker) = connect(tx, 1);
    for (index, packet) in trace.into_iter().enumerate() {
        if index == 6 {
            request(
                &mut socket,
                &mut session,
                &rx,
                json!({"op":"select","track":"bass"}),
            );
        }
        let result = request(&mut socket, &mut session, &rx, packet);
        if (6..=10).contains(&index) {
            assert_eq!(result["released"], if index == 6 { 6 } else { 2 });
        } else {
            assert_eq!(
                result["targets"],
                if index < 6 {
                    json!(["keys", "pad"])
                } else {
                    json!(["bass", "pad"])
                }
            );
        }
        let live = session.live_input();
        assert_eq!(live.len(), [0, 0, 6, 6, 6, 6, 6, 6, 6, 6, 0, 0, 6][index]);
        assert_eq!(
            live.controls().count(),
            [2, 4, 4, 6, 8, 10, 10, 8, 6, 6, 4, 6, 6][index]
        );
    }
    drop(socket);
    receive(&rx).handle(&mut session);
    worker.join().unwrap();
    assert_eq!(session.live_input().len(), 0);
    assert_eq!(session.live_input().controls().count(), 0);
    assert_eq!(session.doc.revision, revision);
    assert!(session.undo.is_empty() && session.redo.is_empty());
}
