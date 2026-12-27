//! Each connection reads the server catalog before the first snapshot.
//! No file handles, optimistic mutations or command replay in the view.
use bevy::prelude::Resource;
use serde_json::{Value, json};
use std::{
    sync::{
        Mutex,
        mpsc::{self, Receiver, RecvTimeoutError, SyncSender},
    },
    thread,
    time::Duration,
};
use velto_protocol::{Client, Document, Status};

pub enum Event {
    Preferences {
        tools: Vec<Value>,
        zh: bool,
        file: String,
        error: Option<String>,
    },
    Snapshot(Option<Box<Document>>, Status),
    Response(Value),
    Offline(String),
}

#[derive(Resource)]
pub struct Remote {
    pub port: u16,
    tx: SyncSender<Value>,
    rx: Mutex<Receiver<Event>>,
}

impl Remote {
    pub fn start(port: u16) -> Self {
        let (tx, requests) = mpsc::sync_channel(16);
        let (events, rx) = mpsc::sync_channel(16);
        thread::spawn(move || {
            loop {
                let Err(e) = connected(port, &requests, &events) else {
                    break;
                };
                if events.send(Event::Offline(e)).is_err() {
                    break;
                }
                thread::sleep(Duration::from_millis(750));
                // A lost connection can leave a request in an unknown state. Never replay it.
                while requests.try_recv().is_ok() {}
            }
        });
        Self {
            port,
            tx,
            rx: Mutex::new(rx),
        }
    }
    pub fn send(&self, request: Value) -> Result<(), String> {
        self.tx
            .try_send(request)
            .map_err(|_| "Request queue unavailable".to_string())
    }
    pub fn receive(&self) -> Option<Event> {
        self.rx.lock().unwrap().try_recv().ok()
    }
}

fn connected(
    port: u16,
    requests: &Receiver<Value>,
    events: &SyncSender<Event>,
) -> Result<(), String> {
    let mut client = Client::connect(port)?;
    let mut revision = None;
    let mut last_preferences = None;
    loop {
        let mut reply = client.request(json!({"op":"sync","since":revision}))?;
        let result = &mut reply["result"];
        let zh = result["settings"]["language"] == "zh";
        let error = result["settings_error"].as_str().map(str::to_string);
        if last_preferences.as_ref() != Some(&(zh, error.clone())) {
            let mut manifest =
                client.request(json!({"op":"describe","lang":if zh{"zh"}else{"en"}}))?;
            let tools = manifest["result"]["tools"]
                .as_array_mut()
                .ok_or("Missing operation catalog")?;
            let file = result["settings_file"]
                .as_str()
                .unwrap_or_default()
                .to_string();
            last_preferences = Some((zh, error.clone()));
            if events
                .send(Event::Preferences {
                    tools: std::mem::take(tools),
                    zh,
                    file,
                    error,
                })
                .is_err()
            {
                return Ok(());
            }
            // Diagnostics in the new language may change without changing the project revision.
            if result["document"].is_null() {
                revision = None;
                continue;
            }
        }
        let status: Status =
            serde_json::from_value(result["status"].take()).map_err(|e| e.to_string())?;
        let document: Option<Box<Document>> =
            serde_json::from_value(result["document"].take()).map_err(|e| e.to_string())?;
        revision = result["revision"].as_u64();
        let delay = if status.playing { 33 } else { 100 };
        if events.send(Event::Snapshot(document, status)).is_err() {
            return Ok(());
        }
        match requests.recv_timeout(Duration::from_millis(delay)) {
            Ok(request) => {
                let response = client.request(request)?;
                if events.send(Event::Response(response)).is_err() {
                    return Ok(());
                }
            }
            Err(RecvTimeoutError::Disconnected) => return Ok(()),
            Err(RecvTimeoutError::Timeout) => (),
        }
    }
}
