//! A full queue invalidates the entire connection, including work already
//! enqueued. Closing the socket is the engine's final all-notes-off barrier.
use serde_json::Value;
use std::{
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
        mpsc::{self, Receiver, SyncSender},
    },
    thread,
    time::{Duration, Instant},
};
use velto_protocol::Client;

type Packet = (u64, Instant, Value);

pub(super) struct Output {
    tx: SyncSender<Packet>,
    epoch: Arc<AtomicU64>,
    errors: Receiver<String>,
    pub error: Option<String>,
}

impl Output {
    pub fn start(port: u16) -> Self {
        let (output, rx, errors) = Self::channel(64);
        let epoch = output.epoch.clone();
        thread::spawn(move || {
            let mut socket = None;
            while let Ok((id, queued, message)) = rx.recv() {
                if id != epoch.load(Ordering::Acquire) {
                    socket = None;
                    continue;
                }
                let result = (|| {
                    if socket.is_none() {
                        socket = Some(Client::connect(port)?);
                    }
                    if id != epoch.load(Ordering::Acquire)
                        || queued.elapsed() > Duration::from_millis(250)
                    {
                        return Err("MIDI queue expired".into());
                    }
                    let reply = socket.as_mut().unwrap().request(message)?;
                    if reply["ok"] != true {
                        return Err(reply["error"]
                            .as_str()
                            .unwrap_or("MIDI input rejected")
                            .to_owned());
                    }
                    Ok(())
                })();
                if let Err(error) = result {
                    let _ = epoch.compare_exchange(id, id + 1, Ordering::AcqRel, Ordering::Acquire);
                    let _ = errors.try_send(error);
                    socket = None;
                }
            }
        });
        output
    }

    fn channel(capacity: usize) -> (Self, Receiver<Packet>, SyncSender<String>) {
        let (tx, rx) = mpsc::sync_channel(capacity);
        let (report, errors) = mpsc::sync_channel(1);
        (
            Self {
                tx,
                epoch: Arc::default(),
                errors,
                error: None,
            },
            rx,
            report,
        )
    }

    #[cfg(test)]
    pub fn recorder(capacity: usize) -> (Self, Receiver<Packet>) {
        let (output, rx, _) = Self::channel(capacity);
        (output, rx)
    }

    pub fn epoch(&self) -> u64 {
        self.epoch.load(Ordering::Acquire)
    }

    pub fn poll(&mut self) {
        if let Ok(error) = self.errors.try_recv() {
            self.error = Some(error);
        }
    }

    pub fn send(&mut self, epoch: u64, message: Value) -> bool {
        if epoch != self.epoch() {
            return false;
        }
        if self.tx.try_send((epoch, Instant::now(), message)).is_err() {
            self.abort();
            self.error = Some("MIDI queue unavailable".into());
            return false;
        }
        self.error = None;
        true
    }

    pub fn abort(&self) {
        let old = self.epoch.fetch_add(1, Ordering::AcqRel);
        // Wake an idle receiver even if it drained the queue during overflow.
        let _ = self.tx.try_send((old, Instant::now(), Value::Null));
    }
}

impl Drop for Output {
    fn drop(&mut self) {
        self.abort();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keyboard::{Midi, MidiAction, Sender};
    use serde_json::json;
    use std::net::{Ipv4Addr, TcpListener};
    use tungstenite::{
        Message, accept_hdr,
        handshake::server::{Request, Response},
    };

    #[test]
    fn full_queue_closes_the_live_socket_without_playing_the_backlog() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let mut sender = Sender {
            output: Some(Output::start(port)),
            serial: 0,
        };
        let midi = Midi::default();
        let first = sender
            .start("main", &midi, MidiAction::NoteOn, &json!({"note":60}))
            .unwrap();
        let (stream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(4)))
            .unwrap();
        let mut ws = tungstenite::accept(stream).unwrap();
        let packet: Value = serde_json::from_str(ws.read().unwrap().to_text().unwrap()).unwrap();
        assert_eq!(packet["trigger_id"], first.id);
        // Stall the response so the worker cannot drain any queued messages.
        for note in 0..64 {
            sender
                .start("main", &midi, MidiAction::NoteOn, &json!({"note":note}))
                .unwrap();
        }
        sender.stop("main", first);
        assert!(sender.output.as_ref().unwrap().error.is_some());
        ws.send(Message::text(r#"{"ok":true,"result":{}}"#))
            .unwrap();
        match ws.read() {
            Err(tungstenite::Error::Io(e)) => assert!(matches!(
                e.kind(),
                std::io::ErrorKind::ConnectionReset
                    | std::io::ErrorKind::ConnectionAborted
                    | std::io::ErrorKind::UnexpectedEof
            )),
            Err(tungstenite::Error::Protocol(
                tungstenite::error::ProtocolError::ResetWithoutClosingHandshake,
            )) => {}
            other => panic!("Expected a dropped connection, got {other:?}"),
        }
    }

    #[test]
    fn dedicated_socket_never_syncs_or_replays_a_trigger_on_reconnect() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let (tx, rx) = mpsc::channel();
        let service = thread::spawn(move || {
            for count in [3, 2] {
                let (stream, _) = listener.accept().unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(4)))
                    .unwrap();
                let mut ws = accept_hdr(stream, |request: &Request, response: Response| {
                    assert_eq!(request.uri().path(), "/v1");
                    Ok(response)
                })
                .unwrap();
                for index in 0..count {
                    let packet: Value =
                        serde_json::from_str(ws.read().unwrap().to_text().unwrap()).unwrap();
                    assert_eq!(packet["op"], "midi_input");
                    tx.send(packet).unwrap();
                    if index == 2 {
                        break;
                    }
                    ws.send(Message::text(r#"{"ok":true,"result":{}}"#))
                        .unwrap();
                }
            }
        });
        let mut sender = Sender {
            output: Some(Output::start(port)),
            serial: 0,
        };
        let read = || rx.recv_timeout(Duration::from_secs(5)).unwrap();
        let on = |s: &mut Sender| {
            s.start(
                "main",
                &Midi::default(),
                MidiAction::NoteOn,
                &json!({"note":60}),
            )
            .unwrap()
        };
        let first = on(&mut sender);
        assert_eq!(read()["trigger_id"], first.id);
        sender.stop("main", first);
        assert_eq!(read()["action"], "note_off");
        let lost = on(&mut sender);
        assert_eq!(read()["trigger_id"], lost.id);
        let deadline = Instant::now() + Duration::from_secs(5);
        while sender.output.as_ref().unwrap().epoch() == lost.epoch {
            assert!(Instant::now() < deadline);
            thread::sleep(Duration::from_millis(2));
        }
        sender.stop("main", lost);
        let fresh = on(&mut sender);
        assert_eq!(read()["trigger_id"], fresh.id);
        sender.stop("main", fresh);
        assert_eq!(read()["action"], "note_off");
        service.join().unwrap();
    }
}
