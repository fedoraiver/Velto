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
