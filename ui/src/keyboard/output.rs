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
type Reply = Result<(u64, Instant, Value), String>;

pub(super) struct Output {
    tx: SyncSender<Packet>,
    epoch: Arc<AtomicU64>,
    replies: Receiver<Reply>,
    pub(super) recording: super::recording::Controls,
    pub error: Option<String>,
}

impl Output {
    fn connect(port: u16, private: bool) -> Result<Client, String> {
        if !private {
            return Client::connect(port);
        }
        let (mut socket, challenge) = Client::connect_desktop(port)?;
        if let Some(nonce) = challenge {
            Self::identify(
                || socket.request(serde_json::json!({"op":"status"})),
                || crate::plugins::editor_keys::identify_midi(nonce),
            )?;
        }
        Ok(socket)
    }

    fn identify(
        mut probe: impl FnMut() -> Result<Value, String>,
        identify: impl FnOnce() -> bool,
    ) -> Result<(), String> {
        // Older engines also issue challenges but close the entire desktop
        // pipe on an unknown frame. Negotiate before writing to that pipe.
        if probe()?["result"]["desktop_midi"].as_bool() != Some(false) || !identify() {
            return Ok(());
        }
        // The two channels arrive independently. Only retry the read-only
        // probe, never a note or recording command.
        let start = Instant::now();
        while probe()?["result"]["desktop_midi"] == false
            && start.elapsed() < Duration::from_millis(50)
        {
            thread::sleep(Duration::from_millis(2));
        }
        Ok(())
    }

    pub fn start(port: u16, private: bool) -> Self {
        let (output, rx, replies) = Self::channel(64);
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
                        socket = Some(Self::connect(port, private)?);
                    }
                    if id != epoch.load(Ordering::Acquire)
                        || queued.elapsed() > Duration::from_millis(250)
                    {
                        return Err("MIDI queue expired".into());
                    }
                    let recording = message["op"] == "midi_recording";
                    let mut reply = socket.as_mut().unwrap().request(message)?;
                    if reply["ok"] != true {
                        return Err(reply["error"]
                            .as_str()
                            .unwrap_or("MIDI input rejected")
                            .to_owned());
                    }
                    if recording {
                        replies
                            .try_send(Ok((id, queued, reply["result"].take())))
                            .map_err(|_| "Recording response queue unavailable".to_owned())?;
                    }
                    Ok(())
                })();
                if let Err(error) = result {
                    let _ = epoch.compare_exchange(id, id + 1, Ordering::AcqRel, Ordering::Acquire);
                    let _ = replies.try_send(Err(error));
                    socket = None;
                }
            }
        });
        output
    }

    fn channel(capacity: usize) -> (Self, Receiver<Packet>, SyncSender<Reply>) {
        let (tx, rx) = mpsc::sync_channel(capacity);
        let (report, replies) = mpsc::sync_channel(4);
        (
            Self {
                tx,
                epoch: Arc::default(),
                replies,
                recording: Default::default(),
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
        let epoch = self.epoch();
        self.recording.reconcile(epoch);
        while let Ok(reply) = self.replies.try_recv() {
            match reply {
                Ok((id, queued, value)) if id == epoch => self.recording.receive(queued, value),
                Err(error) => self.error = Some(error),
                _ => {}
            }
        }
    }

    pub fn send(&mut self, epoch: u64, mut message: Value) -> bool {
        if epoch != self.epoch() {
            return false;
        }
        let queued = Instant::now();
        self.recording.stamp(epoch, queued, &mut message);
        if self.tx.try_send((epoch, queued, message)).is_err() {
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
    fn desktop_midi_probes_before_writing_a_new_pipe_frame() {
        for result in [
            json!({}),
            json!({"desktop_midi":"false"}),
            json!({"desktop_midi":true}),
        ] {
            Output::identify(
                || Ok(json!({"ok":true,"result":result})),
                || panic!("unexpected desktop pipe frame"),
            )
            .unwrap();
        }
        let mut replies = [false, false, true].into_iter();
        let mut frames = 0;
        Output::identify(
            || Ok(json!({"ok":true,"result":{"desktop_midi":replies.next().unwrap()}})),
            || {
                frames += 1;
                true
            },
        )
        .unwrap();
        assert_eq!(frames, 1);
        assert_eq!(replies.len(), 0);
    }

    #[test]
    fn full_queue_closes_the_live_socket_without_playing_the_backlog() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let mut sender = Sender {
            output: Some(Output::start(port, false)),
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
            output: Some(Output::start(port, false)),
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
