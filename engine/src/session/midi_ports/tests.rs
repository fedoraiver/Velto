//! In-memory drivers only. The session has no device stream or renderer.
use super::*;
use crate::{api::Command, audio::Audio};
use backend::SendMidi;
use std::{cell::RefCell, rc::Rc};

const IN: &str = "midi:in:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const OTHER: &str = "midi:in:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const OUT: &str = "midi:out:cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc";
const SECOND: &str = "midi:out:dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd";
const BLOCKED: &str = "midi:out:eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee";

#[derive(Default)]
struct Driver {
    ports: Vec<MidiPort>,
    scans: usize,
    sinks: BTreeMap<String, events::Sink>,
    sent: BTreeMap<String, Vec<Vec<u8>>>,
    failed: Option<String>,
}

#[derive(Clone, Default)]
struct Fake(Rc<RefCell<Driver>>);

struct Cable(Fake, String);

impl SendMidi for Cable {
    fn send(&mut self, bytes: &[u8]) -> Result<(), String> {
        let mut driver = self.0.0.borrow_mut();
        if driver.failed.as_ref() == Some(&self.1) {
            return Err("Simulated output loss.".into());
        }
        driver.sent.get_mut(&self.1).unwrap().push(bytes.to_vec());
        Ok(())
    }
}

impl Backend for Fake {
    fn monitor(&self) -> Receiver<backend::Scan> {
        let (tx, rx) = std::sync::mpsc::channel();
        tx.send(self.scan()).unwrap();
        rx
    }

    fn scan(&self) -> Result<Vec<MidiPort>, String> {
        self.0.borrow_mut().scans += 1;
        Ok(self.0.borrow().ports.clone())
    }

    fn input(&self, id: &str, sink: events::Sink) -> Result<Box<dyn FnOnce()>, String> {
        self.0.borrow_mut().sinks.insert(id.into(), sink);
        let driver = self.clone();
        let id = id.to_string();
        Ok(Box::new(move || {
            driver.0.borrow_mut().sinks.remove(&id);
        }))
    }

    fn output(&self, id: &str) -> Result<Box<dyn SendMidi>, String> {
        self.0.borrow_mut().sent.entry(id.into()).or_default();
        Ok(Box::new(Cable(self.clone(), id.into())))
    }
}

impl Fake {
    fn emit(&self, id: &str, bytes: &[u8]) {
        self.0
            .borrow_mut()
            .sinks
            .get_mut(id)
            .unwrap()
            .receive(1234, bytes);
    }

    fn take(&self, id: &str) -> Vec<Vec<u8>> {
        std::mem::take(self.0.borrow_mut().sent.get_mut(id).unwrap())
    }
}

fn fixture() -> (tempfile::TempDir, Session, Fake) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("copy.velto");
    std::fs::write(&path, include_str!("../../../../examples/Sketch.velto")).unwrap();
    let mut s = Session::open(path, dir.path().join("settings.json"));
    let fake = Fake::default();
    for id in [IN, OTHER, OUT, SECOND, BLOCKED] {
        fake.0.borrow_mut().ports.push(MidiPort {
            id: id.into(),
            direction: if id.starts_with("midi:in:") {
                Direction::Input
            } else {
                Direction::Output
            },
            name: "Virtual cable".into(),
            connected: false,
            targets: vec![],
        });
    }
    s.ports.backend = Box::new(fake.clone());
    (dir, s, fake)
}

#[test]
fn remembered_input_is_private_and_keeps_monitor_only_after_restart() {
    use crate::model::keyboard::editor::DesktopReply;
    let (dir, mut s, fake) = fixture();
    let name = "KL Essential 61 mk3 MIDI";
    fake.0.borrow_mut().ports[0].name = name.into();
    let pipe = s.simulated_desktop();
    pipe.send(Ok(DesktopReply::Connected(71))).unwrap();
    s.poll_editor_bindings();
    let desktop = |s: &mut Session, cmd| s.socket_reply(11, "gui", Some(71), cmd);
    let connect = json!({"op":"connect_midi_port","port":IN,"targets":[]});
    assert_eq!(desktop(&mut s, connect)["ok"], true);
    let cmd = json!({"op":"remember_midi_input","port":IN,"targets":[],"reconnect":true});
    assert_eq!(
        s.socket_reply(14, "gui", Some(93), cmd.clone())["code"],
        "denied"
    );
    assert_eq!(send(&mut s, 15, cmd.clone())["code"], "denied");
    let mut wrong = cmd.clone();
    wrong["targets"] = json!(["selected_track"]);
    assert_eq!(desktop(&mut s, wrong)["code"], "invalid");
    let reply = desktop(&mut s, cmd.clone());
    assert_eq!(
        reply["result"]["remembered"],
        json!([{"name":name,"targets":[],"reconnect":true}])
    );
    assert!(s.undo.is_empty() && s.redo.is_empty());
    assert!(
        !send(&mut s, 15, json!({"op":"get"}))
            .to_string()
            .contains(name)
    );
    let open = || crate::settings::SettingsStore::open(dir.path().join("settings.json"));
    assert_eq!(open().midi_inputs(), s.settings.midi_inputs());
    s.settings
        .update(None, Some(json!({"midi_inputs":[]})), None, None)
        .unwrap();
    assert_eq!(open().midi_inputs().len(), 1);
    assert!(open().midi_inputs()[0].targets.is_empty());
    assert_eq!(
        desktop(&mut s, json!({"op":"disconnect_midi_port","port":IN}))["ok"],
        true
    );
    let mut off = cmd;
    off["reconnect"] = json!(false);
    assert_eq!(desktop(&mut s, off.clone())["ok"], true);
    assert!(!open().midi_inputs()[0].reconnect);
    fake.0.borrow_mut().ports[1].name = name.into();
    desktop(&mut s, json!({"op":"list_midi_ports"}));
    assert_eq!(desktop(&mut s, off)["code"], "invalid");
}

fn allow(s: &mut Session) {
    s.allow_midi_ports([IN, OTHER, OUT, SECOND].map(str::to_string).to_vec())
        .unwrap();
}

fn send(s: &mut Session, id: u64, request: Value) -> Value {
    let command = serde_json::from_value(request).unwrap();
    serde_json::from_str(&s.dispatch_from(id, command, "mcp")).unwrap()
}

fn ok(s: &mut Session, id: u64, request: Value) -> Value {
    let reply = send(s, id, request);
    assert_eq!(reply["ok"], true, "{reply}");
    reply["result"].clone()
}

fn connect(s: &mut Session, id: &str, targets: &[&str]) {
    let mut cmd = json!({"op":"connect_midi_port","port":id});
    if id.starts_with("midi:in:") {
        cmd["targets"] = json!(targets);
    }
    ok(s, 1, cmd);
}

fn arm(s: &Session, port: &str) -> Value {
    json!({"op":"midi_recording","action":"start","project_id":s.project().unwrap().id,
        "revision":s.doc.revision,"input_port":port,"beat":0,"time_us":10_000,
        "targets":[{"track":"keys","clip_uid":"keys:Ripple"}]})
}

fn save_take(take: &Value) -> Value {
    json!({"op":"midi_recording","action":"stop","project_id":take["project_id"],
        "revision":take["revision"],"take_id":take["take_id"],"time_us":1_010_000})
}

#[test]
fn approved_monitor_records_raw_timestamps_only_after_start_on_its_own_stream() {
    let (_dir, mut s, fake) = fixture();
    let original = s.read().unwrap();
    let request = arm(&s, IN);
    assert_eq!(send(&mut s, 1, request.clone())["code"], "denied");
    assert_eq!(fake.0.borrow().scans, 0);
    allow(&mut s);
    assert_eq!(send(&mut s, 1, request.clone())["code"], "invalid");
    connect(&mut s, IN, &[]);
    connect(&mut s, OTHER, &[]);
    fake.emit(IN, &[0xb1, 7, 1]);
    let take = ok(&mut s, 1, request.clone());
    assert_eq!(send(&mut s, 2, request)["code"], "busy");
    assert_eq!(send(&mut s, 2, save_take(&take))["code"], "invalid");
    fake.emit(OTHER, &[0xb1, 7, 2]);
    ok(
        &mut s,
        1,
        json!({"op":"midi_input","action":"cc","source":IN,"controller":7,
        "value":3,"channel":2,"trigger_id":"fake","target":"keys","window":"main"}),
    );
    let emit = |t, data: &[u8]| {
        fake.0
            .borrow_mut()
            .sinks
            .get_mut(IN)
            .unwrap()
            .receive(t, data)
    };
    emit(10_000, &[0x91, 60, 103]);
    emit(10_000, &[0xb1, 64, 99]);
    emit(110_000, &[0xb1, 64, 86]);
    emit(120_000, &[0xb1, 64, 40]);
    emit(260_000, &[0xe1, 0, 64]);
    emit(260_000, &[0xd1, 80]);
    emit(510_000, &[0x81, 60, 0]);
    for value in 0..40 {
        emit(510_000, &[0xb1, 11, value]);
    }
    // No intervening poll. Stop must drain more than a 32-message poll.
    assert_eq!(s.read().unwrap(), original);
    let result = ok(&mut s, 1, save_take(&take));
    assert_eq!(result["recorded"], 1);
    assert_eq!(result["controls"], 45);
    let p = s.project().unwrap();
    let at = |t| p.beat_at_seconds(t);
    assert_eq!(p.curves.at("midi:keys:2:cc:64", at(0.1)), Some(86.));
    assert_eq!(p.curves.at("midi:keys:2:cc:64", at(0.11)), Some(40.));
    assert_eq!(p.curves.at("midi:keys:2:cc:11", at(0.5)), Some(39.));
    assert_eq!(p.curves.at("midi:keys:2:cc:7", 0.), None);
    assert_eq!(p.curves.at("midi:keys:2:pitch_bend", at(0.25)), Some(0.));
    assert_eq!(
        p.curves.at("midi:keys:2:channel_pressure", at(0.25)),
        Some(80.)
    );
    assert!(
        p.tracks[0].clips[0]
            .notes
            .iter()
            .any(|n| n.velocity == 103 && (n.length - at(0.5)).abs() < 1e-8)
    );
    assert!(s.audio.is_none());
    assert_eq!(s.undo.len(), 1);
    ok(
        &mut s,
        1,
        json!({"op":"undo","revision":result["revision"]}),
    );
    assert_eq!(s.read().unwrap(), original);
}

#[test]
fn lost_input_clock_and_overflow_invalidate_the_entire_take() {
    let (_dir, mut s, fake) = fixture();
    allow(&mut s);
    let original = s.read().unwrap();
    for reason in ["disconnect", "overflow", "reversed"] {
        connect(&mut s, IN, &[]);
        let request = arm(&s, IN);
        let take = ok(&mut s, 1, request);
        fake.0
            .borrow_mut()
            .sinks
            .get_mut(IN)
            .unwrap()
            .receive(30_000, &[0xb1, 1, 72]);
        s.poll_midi_ports();
        match reason {
            "disconnect" => {
                ok(&mut s, 2, json!({"op":"disconnect_midi_port","port":IN}));
            }
            "overflow" => {
                for _ in 0..257 {
                    fake.emit(IN, &[0xb1, 1, 53]);
                }
            }
            _ => fake.emit(IN, &[0xb1, 1, 42]),
        }
        assert_eq!(send(&mut s, 1, save_take(&take))["code"], "invalid");
        assert!(s.undo.is_empty() && s.audio.is_none());
        assert_eq!(s.read().unwrap(), original);
    }
}

#[test]
fn automatic_port_clock_preserves_original_intervals_across_polls() {
    let (_dir, mut s, fake) = fixture();
    allow(&mut s);
    connect(&mut s, IN, &[]);
    let mut request = arm(&s, IN);
    request.as_object_mut().unwrap().remove("time_us");
    let take = ok(&mut s, 1, request);
    for (at, value) in [(12_000_000, 25), (12_125_000, 85)] {
        fake.0
            .borrow_mut()
            .sinks
            .get_mut(IN)
            .unwrap()
            .receive(at, &[0xb1, 1, value]);
        s.poll_midi_ports();
    }
    let mut stop = save_take(&take);
    stop.as_object_mut().unwrap().remove("time_us");
    let result = ok(&mut s, 1, stop);
    assert_eq!(result["controls"], 2);
    let p = s.project().unwrap();
    let i = &p.curves.instances[0];
    let s = p.curves.source(&i.source).unwrap();
    let times: Vec<_> = i
        .native_points(s)
        .map(|(_, beat, _)| p.seconds_at(beat))
        .collect();
    assert!((times[1] - times[0] - 0.125).abs() < 1e-9);
}

fn on(targets: &[&str]) -> Value {
    json!({"op":"midi_input","source":"keys","window":"main","trigger_id":"hold",
        "action":"chord","channel":16,"velocity":91,"notes":[60,64],"targets":targets})
}

fn off() -> Value {
    json!({"op":"midi_input","source":"keys","window":"main","trigger_id":"hold","action":"note_off"})
}

#[test]
fn legacy_port_snapshots_never_enable_automatic_connections() {
    let ports: MidiPorts = serde_json::from_value(json!({
        "enabled":true, "os_virtual_ports":true, "create_virtual_port":false, "ports":[], "error":null
    }))
    .unwrap();
    assert!(ports.enabled && !ports.desktop && !ports.auto_connect);
    assert!(ports.remembered.is_empty());
}

#[test]
fn automatic_input_rechecks_desktop_mode_and_preserves_manual_routes() {
    use crate::model::keyboard::editor::DesktopReply;
    let (_dir, mut s, fake) = fixture();
    fake.0.borrow_mut().ports[0].name = "MIDI Keyboard".into();
    s.allow_midi_ports(vec![IN.into()]).unwrap();
    let pipe = s.simulated_desktop();
    pipe.send(Ok(DesktopReply::Connected(71))).unwrap();
    s.poll_editor_bindings();
    let desktop = |s: &mut Session, cmd| s.socket_reply(11, "gui", Some(71), cmd);
    let sync = json!({"op":"sync"});
    let restore = json!({"op":"connect_midi_port","port":IN,
        "automatic":true,"targets":["selected_track"]});
    let scans = fake.0.borrow().scans;
    let remote = ok(&mut s, 8, sync.clone());
    assert_eq!(remote["midi_ports"]["enabled"], true);
    assert_eq!(remote["midi_ports"]["desktop"], false);
    assert_eq!(remote["midi_ports"]["auto_connect"], false);
    assert_eq!(remote["midi_ports"]["remembered"], json!([]));
    assert_eq!(send(&mut s, 8, restore.clone())["code"], "denied");
    let snapshot = desktop(&mut s, sync.clone());
    assert_eq!(snapshot["result"]["midi_ports"]["desktop"], true);
    assert_eq!(snapshot["result"]["midi_ports"]["auto_connect"], true);
    assert_eq!(s.realtime_status()["owns_devices"], false);
    for mode in ["background", "sleeping"] {
        s.set_realtime_mode(mode).unwrap();
        let snapshot = desktop(&mut s, sync.clone());
        assert_eq!(snapshot["result"]["midi_ports"]["auto_connect"], false);
        assert_eq!(desktop(&mut s, restore.clone())["code"], "busy");
        assert_eq!(s.realtime_status()["owns_devices"], false);
    }
    assert_eq!(fake.0.borrow().scans, scans);
    assert!(fake.0.borrow().sinks.is_empty());
    s.set_realtime_mode("realtime").unwrap();
    assert_eq!(
        desktop(&mut s, sync)["result"]["midi_ports"]["auto_connect"],
        true
    );
    fake.0.borrow_mut().ports[1].name = "MIDI Keyboard".into();
    assert_eq!(desktop(&mut s, restore.clone())["code"], "invalid");
    assert!(fake.0.borrow().sinks.is_empty());
    fake.0.borrow_mut().ports[1].name = "Other controller".into();
    assert_eq!(desktop(&mut s, restore.clone())["ok"], true);
    let stream = s.ports.inputs[IN].number;
    assert_eq!(s.ports.inputs[IN].targets, ["selected_track"]);
    assert_eq!(desktop(&mut s, restore.clone())["ok"], true);
    assert_eq!(s.ports.inputs[IN].number, stream);
    connect(&mut s, IN, &["pad"]);
    let manual = s.ports.inputs[IN].number;
    assert_ne!(manual, stream);
    assert_eq!(desktop(&mut s, restore)["code"], "busy");
    assert_eq!(s.ports.inputs[IN].number, manual);
    assert_eq!(s.ports.inputs[IN].targets, ["pad"]);
    assert!(s.audio.is_none() && s.undo.is_empty());
}

#[cfg(all(windows, target_arch = "x86_64"))]
#[test]
fn automatic_connection_observes_a_peer_lease_without_acquiring_it() {
    let (_dir, mut s, fake) = fixture();
    let (_other, mut owner, _) = fixture();
    s.trusted_device_request = true;
    assert!(s.midi_port_status().auto_connect);
    owner.set_realtime_mode("realtime").unwrap();
    assert!(!s.midi_port_status().auto_connect);
    let result = s.connect_midi_port(IN.into(), Some(vec!["selected_track".into()]), true);
    assert_eq!(result.unwrap_err().0, "busy");
    assert_eq!(owner.realtime_status()["owns_devices"], true);
    assert_eq!(s.realtime_status()["owns_devices"], false);
    assert_eq!(fake.0.borrow().scans, 0);
    drop(owner);
    assert!(s.midi_port_status().auto_connect);
    assert_eq!(s.realtime_status()["owns_devices"], false);
    assert!(fake.0.borrow().sinks.is_empty());
}

#[test]
fn successful_refresh_clears_only_the_scan_failure() {
    let (_dir, mut s, fake) = fixture();
    s.update_ports(Err("Temporary scan failure.".into()));
    assert!(s.ports.status(false).error.is_none());
    assert_eq!(
        s.ports.status(true).error.as_deref(),
        Some("Temporary scan failure.")
    );
    s.update_ports(fake.scan());
    assert!(s.ports.status(true).error.is_none());
    allow(&mut s);
    connect(&mut s, IN, &[]);
    s.update_ports(Err("Offline.".into()));
    assert_eq!(s.ports.status(false).error.as_deref(), Some("Offline."));
    s.refresh_midi_ports();
    assert_eq!(
        s.ports.status(false).error,
        Some(format!("MIDI port disconnected: {IN}"))
    );
    assert!(s.ports.inputs.is_empty());
}

#[test]
fn startup_only_approval_filters_discovery_and_rejects_impersonation() {
    let (_dir, mut s, fake) = fixture();
    let list = json!({"op":"list_midi_ports"});
    let disabled = ok(&mut s, 1, list.clone());
    assert_eq!(disabled["enabled"], false);
    assert_eq!(disabled["create_virtual_port"], false);
    assert_eq!(disabled["os_virtual_ports"], true);
    assert!(s.allow_midi_ports(vec!["*".into()]).is_err());
    let connect = json!({"op":"connect_midi_port","port":BLOCKED});
    assert_eq!(send(&mut s, 1, connect.clone())["code"], "denied");
    for cmd in [
        json!({"op":"allow_midi_port","port":OUT}),
        json!({"op":"connect_midi_port","port":OUT,"approved":true}),
        json!({"op":"set_settings","allow_midi":[OUT]}),
        json!({"op":"list_midi_ports","origin":"gui"}),
    ] {
        assert!(serde_json::from_value::<Command>(cmd).is_err());
    }
    ok(
        &mut s,
        1,
        json!({"op":"set_settings","desktop":{"layouts":{"allow_midi":[OUT]}}}),
    );
    assert_eq!(send(&mut s, 1, on(&[OUT]))["code"], "denied");
    assert_eq!(fake.0.borrow().scans, 0);
    allow(&mut s);
    let visible = ok(&mut s, 1, list);
    assert_eq!(visible["ports"].as_array().unwrap().len(), 4);
    assert!(!visible.to_string().contains(BLOCKED));
    assert_eq!(send(&mut s, 1, connect)["code"], "denied");
    let alias = json!({"op":"execute_action","id":"midi.note","origin":"gui","arguments":{
        "source":"keys","window":"main","trigger_id":"p","channel":1,"velocity":100,"note":50,"target":BLOCKED}});
    assert_eq!(send(&mut s, 1, alias)["code"], "denied");
    assert_eq!(send(&mut s, 1, on(&[OUT]))["code"], "invalid");
    assert!(fake.0.borrow().sent.is_empty() && s.audio.is_none());
}

#[test]
fn verified_desktop_midi_is_lazy_and_distinguishes_the_keyboard_pipe() {
    use crate::model::keyboard::editor::DesktopReply;
    let (_dir, mut s, fake) = fixture();
    let pipe = s.simulated_desktop();
    let desktop = |s: &mut Session, cmd| s.socket_reply(11, "gui", Some(71), cmd);
    let keyboard = |s: &mut Session, cmd| s.socket_reply(12, "client", Some(72), cmd);
    let list = json!({"op":"list_midi_ports"});
    let sync = json!({"op":"sync","view":{"window":"main"}});
    assert_eq!(desktop(&mut s, list.clone())["result"]["enabled"], false);
    pipe.send(Ok(DesktopReply::Connected(71))).unwrap();
    s.poll_editor_bindings();
    let first = desktop(&mut s, sync.clone());
    assert_eq!(first["result"]["midi_ports"]["enabled"], true);
    assert_eq!(first["result"]["midi_ports"]["ports"], json!([]));
    assert_eq!(fake.0.borrow().scans, 0);
    let found = desktop(&mut s, list.clone());
    assert_eq!(found["result"]["ports"].as_array().unwrap().len(), 5);
    assert!(fake.0.borrow().sinks.is_empty() && fake.0.borrow().sent.is_empty());
    for request in [
        json!({"op":"connect_midi_port","port":OUT}),
        json!({"op":"connect_midi_port","port":IN,"targets":[OUT]}),
    ] {
        assert_eq!(desktop(&mut s, request)["ok"], true);
    }
    fake.emit(IN, &[0xb1, 7, 31]);
    s.poll_midi_ports();
    assert_eq!(fake.take(OUT), vec![vec![0xb1, 7, 31]]);
    let read = json!({"op":"read_midi_events","since":0});
    let page = desktop(&mut s, read.clone());
    assert_eq!(page["result"]["events"][0]["port"], IN);
    assert_eq!(
        page["result"]["events"][0]["stream"],
        page["result"]["streams"][IN]
    );
    assert_eq!(page["result"]["head"], 1);
    for request in [list.clone(), sync, json!({"op":"get"}), read.clone()] {
        let reply = s.socket_reply(13, "gui", Some(73), request);
        assert_eq!(reply["ok"], true);
        assert!(!reply.to_string().contains(IN) && !reply.to_string().contains(OUT));
    }
    let page = ok(&mut s, 8, read);
    assert_eq!(page["head"], 0);
    assert_eq!(page["events"], json!([]));
    assert_eq!(page["streams"], json!({}));
    let record = arm(&s, IN);
    for request in [
        json!({"op":"disconnect_midi_port","port":IN}),
        on(&[OUT]),
        record.clone(),
    ] {
        assert_eq!(s.socket_reply(13, "gui", None, request)["code"], "denied");
    }
    let alias = json!({"op":"execute_action","id":"midi.note","origin":"gui","arguments":{
        "source":"keys","window":"main","trigger_id":"p","channel":1,"velocity":100,"note":50,"target":OUT}});
    assert_eq!(desktop(&mut s, alias)["code"], "denied");
    assert_eq!(keyboard(&mut s, on(&[OUT]))["code"], "denied");
    pipe.send(Ok(DesktopReply::MidiConnected(72))).unwrap();
    s.poll_editor_bindings();
    let probe = keyboard(&mut s, json!({"op":"status"}));
    assert_eq!(probe["result"]["desktop_midi"], true);
    assert_eq!(probe["result"]["status"]["devices"]["input_allowed"], false);
    assert_eq!(keyboard(&mut s, list)["result"]["enabled"], false);
    assert_eq!(keyboard(&mut s, on(&[OUT]))["ok"], true);
    assert_eq!(keyboard(&mut s, off())["ok"], true);
    assert_eq!(keyboard(&mut s, record)["result"]["active"], true);
    assert_eq!(
        s.socket_reply(12, "gui", Some(72), json!({"op":"get"}))["result"]["midi_ports"]["enabled"],
        false
    );
    assert_eq!(
        desktop(&mut s, json!({"op":"get"}))["result"]["midi_ports"]["enabled"],
        true
    );
    s.disconnect(12);
    assert!(s.ports.inputs.contains_key(IN));
    s.disconnect(11);
    assert!(s.ports.inputs.is_empty() && s.ports.outputs.is_empty());
    assert!(s.audio.is_none() && s.undo.is_empty() && s.redo.is_empty());
}

#[test]
fn verified_desktop_midi_keeps_explicit_ports_and_event_cursors_separate() {
    use crate::model::keyboard::editor::DesktopReply;
    let (_dir, mut s, fake) = fixture();
    s.allow_midi_ports(vec![IN.into(), OUT.into()]).unwrap();
    let pipe = s.simulated_desktop();
    pipe.send(Ok(DesktopReply::Connected(71))).unwrap();
    s.poll_editor_bindings();
    let desktop = |s: &mut Session, cmd| s.socket_reply(11, "gui", Some(71), cmd);
    connect(&mut s, OUT, &[]);
    for request in [
        json!({"op":"connect_midi_port","port":OTHER}),
        json!({"op":"connect_midi_port","port":SECOND}),
        json!({"op":"connect_midi_port","port":IN,"targets":[SECOND]}),
    ] {
        assert_eq!(desktop(&mut s, request)["ok"], true);
    }
    let list = ok(&mut s, 1, json!({"op":"list_midi_ports"}));
    assert_eq!(list["ports"].as_array().unwrap().len(), 2);
    assert!(!list.to_string().contains(OTHER) && !list.to_string().contains(SECOND));
    assert_eq!(
        send(
            &mut s,
            1,
            json!({"op":"connect_midi_port","port":IN,"targets":[SECOND]})
        )["code"],
        "denied"
    );
    fake.emit(OTHER, &[0xb0, 7, 21]);
    fake.emit(IN, &[0xb0, 7, 22]);
    s.poll_midi_ports();
    let read = json!({"op":"read_midi_events","since":0});
    let shared = ok(&mut s, 1, read.clone());
    assert_eq!(shared["head"], 1);
    assert_eq!(shared["streams"][IN], 1);
    assert_eq!(shared["events"][0]["stream"], 1);
    assert!(!shared.to_string().contains(OTHER));
    assert_eq!(desktop(&mut s, read)["result"]["head"], 2);
    let record = arm(&s, IN);
    let take = ok(&mut s, 1, record.clone());
    assert_eq!(take["stream"], shared["streams"][IN]);
    assert_eq!(desktop(&mut s, record)["code"], "busy");
    pipe.send(Err(())).unwrap();
    s.poll_editor_bindings();
    assert!(s.ports.inputs.contains_key(IN) && s.ports.outputs.contains_key(OUT));
    assert!(!s.ports.inputs.contains_key(OTHER) && !s.ports.outputs.contains_key(SECOND));
    assert!(s.ports.inputs[IN].targets.is_empty());
    assert_eq!(desktop(&mut s, on(&[SECOND]))["code"], "denied");
    assert!(s.audio.is_none() && s.undo.is_empty());
}

#[test]
fn multi_target_preflight_chord_repeat_release_and_isolated_disconnect() {
    let (_dir, mut s, fake) = fixture();
    allow(&mut s);
    connect(&mut s, OUT, &[]);
    connect(&mut s, SECOND, &[]);
    for bad in [BLOCKED, "missing", OUT, IN] {
        assert_eq!(send(&mut s, 1, on(&["keys", OUT, bad]))["ok"], false);
        assert!(fake.take(OUT).is_empty() && s.audio.is_none());
    }
    let before = s.doc.revision;
    let chord = on(&[OUT, SECOND]);
    ok(&mut s, 1, chord.clone());
    assert!(s.audio.is_none());
    assert_eq!(ok(&mut s, 1, chord.clone())["repeated"], true);
    ok(&mut s, 2, chord);
    let attack = vec![vec![0x9f, 60, 91], vec![0x9f, 64, 91]];
    let release = vec![vec![0x8f, 60, 0], vec![0x8f, 64, 0]];
    assert_eq!(fake.take(OUT), attack);
    assert_eq!(fake.take(SECOND), attack);
    s.disconnect(1);
    assert!(fake.take(OUT).is_empty());
    assert_eq!(ok(&mut s, 1, off())["released"], 0);
    assert_eq!(ok(&mut s, 2, off())["released"], 4);
    assert_eq!(fake.take(OUT), release);
    assert_eq!(fake.take(SECOND), release);
    s.audio = Some(Audio::input_only());
    let mixed = on(&["selected_track", OUT, "pad"]);
    assert_eq!(
        ok(&mut s, 3, mixed.clone())["targets"],
        json!(["keys", OUT, "pad"])
    );
    assert_eq!(s.live_input().len(), 4);
    s.state.track = Some("bass".into());
    assert_eq!(ok(&mut s, 3, mixed)["targets"], json!(["keys", OUT, "pad"]));
    assert_eq!(fake.take(OUT), attack);
    assert_eq!(ok(&mut s, 3, off())["released"], 6);
    assert_eq!(fake.take(OUT), release);
    assert_eq!(s.live_input().len(), 0);
    assert_eq!(s.doc.revision, before);
    assert!(s.undo.is_empty() && s.redo.is_empty());
}

#[test]
fn learn_reads_only_current_streams_and_persists_without_device_authority() {
    use crate::model::{midi_learn::Source, midi_ports::MidiPage};
    let (dir, mut s, fake) = fixture();
    allow(&mut s);
    connect(&mut s, IN, &[]);
    let revision = s.doc.revision;
    let read = |s: &mut Session, since| -> MidiPage {
        serde_json::from_value(ok(
            s,
            1,
            json!({"op":"read_midi_events","since":since,"limit":1}),
        ))
        .unwrap()
    };
    fake.emit(IN, &[0x90, 65, 80]);
    fake.emit(IN, &[0x90, 65, 0]);
    s.poll_midi_ports();
    let before = read(&mut s, 0);
    assert!(before.more);
    assert_eq!((before.cursor, before.head), (1, 2));
    assert_eq!(before.streams[IN], before.events[0].stream);
    fake.emit(IN, &[0xbf, 119, 0]);
    s.poll_midi_ports();
    let after = read(&mut s, before.head);
    let source = Source::learn(&after.events[0]).unwrap();
    assert_eq!(source.channel, 16);
    assert_eq!(source.number, 119);
    ok(&mut s, 1, json!({"op":"disconnect_midi_port","port":IN}));
    assert!(read(&mut s, after.cursor).streams.is_empty());
    connect(&mut s, IN, &[]);
    let reopened = read(&mut s, before.head);
    assert_ne!(reopened.streams[IN], reopened.events[0].stream);
    let mapping = json!({"id":"pad","source":source,"target":{"kind":"action","command":"velto.fit","edge":"release"}});
    let desktop = json!({"midi_bindings":[mapping],"keys":[]});
    ok(&mut s, 1, json!({"op":"set_settings","desktop":desktop}));
    assert_eq!(s.doc.revision, revision);
    assert!(s.undo.is_empty() && s.audio.is_none());
    drop(s);
    let open = || {
        Session::open(
            dir.path().join("copy.velto"),
            dir.path().join("settings.json"),
        )
    };
    let mut restored = open();
    assert_eq!(restored.settings.desktop(), Some(&desktop));
    assert!(!restored.ports.status(false).enabled && restored.ports.inputs.is_empty());
    assert_eq!(
        send(
            &mut restored,
            1,
            json!({"op":"connect_midi_port","port":IN})
        )["code"],
        "denied"
    );
    assert_eq!(
        send(
            &mut restored,
            1,
            json!({"op":"execute_action","id":"connect_midi_port","arguments":{"port":IN}})
        )["ok"],
        false
    );
    for invalid in [
        json!({"approved":true,"id":"learn","source":source,"target":mapping["target"]}),
        json!({"id":"bypass","source":source,"target":{"kind":"action","command":"velto.set_settings","args":{"allow_midi":[IN]}}}),
        json!({"id":"bypass","source":source,"target":{"kind":"action","command":"midi.note","args":{"target":OUT}}}),
    ] {
        assert_eq!(
            send(
                &mut restored,
                1,
                json!({"op":"set_settings","desktop":{"midi_bindings":[mapping,invalid]}})
            )["code"],
            "settings"
        );
        assert_eq!(restored.settings.desktop(), Some(&desktop));
    }
    ok(
        &mut restored,
        1,
        json!({"op":"set_settings","desktop":{"midi_bindings":[],"keys":[]}}),
    );
    drop(restored);
    assert_eq!(
        open().settings.desktop().unwrap()["midi_bindings"],
        json!([])
    );
}

#[test]
fn mcp_cannot_install_a_hidden_action_via_controller_settings_or_an_alias() {
    let (_dir, mut s, _) = fixture();
    let binding = json!({"id":"pad","source":{"port":IN,"channel":1,"number":64,"kind":"note"},
        "target":{"kind":"action","command":"user.private"}});
    let prefs = json!({"desktop":{"midi_bindings":[binding]}});
    let request = json!({"op":"set_settings","desktop":prefs["desktop"]});
    for cmd in [
        request.clone(),
        json!({"op":"execute_action","origin":"gui","id":"velto.set_settings","arguments":prefs}),
    ] {
        assert_eq!(send(&mut s, 1, cmd)["code"], "denied");
    }
    assert!(s.settings.desktop().is_none());
    let reply: Value = serde_json::from_str(&s.dispatch_from(
        2,
        serde_json::from_value(request.clone()).unwrap(),
        "gui",
    ))
    .unwrap();
    assert_eq!(reply["ok"], true);
    let mut keep = request;
    keep["desktop"]["keys"] = json!([]);
    ok(&mut s, 1, keep.clone());
    keep["desktop"]["midi_bindings"][0]["source"]["channel"] = json!(2);
    assert_eq!(send(&mut s, 1, keep)["code"], "denied");
    assert!(!s.ports.status(false).enabled);
}

#[test]
fn controller_parameter_edit_uses_normal_revision_and_one_undo_step() {
    use crate::model::midi_learn::{Effect, Gestures, IDLE_MS, Mapping};
    let (_dir, mut s, fake) = fixture();
    allow(&mut s);
    connect(&mut s, IN, &[]);
    let original = s.doc.source.clone();
    let revision = s.doc.revision;
    let bindings: Vec<Mapping> = serde_json::from_value(json!([{
        "id":"pan","source":{"port":IN,"kind":"cc","number":7,"channel":2},
        "target":{"kind":"parameter","project":s.doc.project.as_ref().unwrap().id,
            "address":"track:keys:pan","low":1.0,"high":-1.0}
    }]))
    .unwrap();
    let view = json!({"windowFocus":true,"textInputFocus":false,"terminalFocus":false});
    let mut gestures = Gestures::default();
    let mut cursor = 0;
    let start = Instant::now();
    let mut step = |s: &mut Session, ms| {
        s.poll_midi_ports();
        let page: crate::model::midi_ports::MidiPage =
            serde_json::from_value(ok(s, 1, json!({"op":"read_midi_events","since":cursor})))
                .unwrap();
        cursor = page.cursor;
        gestures.advance(
            &bindings,
            &view,
            &s.doc,
            Some(page),
            start + Duration::from_millis(ms),
            |_, _| false,
        )
    };
    for (ms, value) in [(0, 0), (200, 64), (400, 127)] {
        fake.emit(IN, &[0xb1, 7, value]);
        assert!(step(&mut s, ms).is_empty());
        assert_eq!(s.doc.source, original);
    }
    let mut result = step(&mut s, 400 + IDLE_MS);
    assert_eq!(result.len(), 1);
    let Effect::Edit(edit) = result.remove(0) else {
        panic!("Expected a parameter edit")
    };
    assert_eq!(
        edit,
        json!({"op":"set_parameter","address":"track:keys:pan","revision":revision,"value":-1.0})
    );
    ok(&mut s, 1, edit.clone());
    assert_eq!(s.undo.len(), 1);
    assert_eq!(s.doc.revision, revision + 1);
    assert_eq!(send(&mut s, 1, edit)["code"], "conflict");
    ok(&mut s, 1, json!({"op":"undo","revision":revision+1}));
    assert_eq!(s.doc.source, original);
    assert!(s.undo.is_empty() && s.audio.is_none());
}

#[test]
fn monitor_is_bounded_typed_and_independent_of_audio_or_routing() {
    let (_dir, mut s, fake) = fixture();
    allow(&mut s);
    assert_eq!(s.control_timeout(), Duration::from_millis(25));
    connect(&mut s, IN, &[]);
    assert_eq!(s.control_timeout(), Duration::from_millis(2));
    for bad in [
        &[][..],
        &[0xf8],
        &[0x90, 60],
        &[0x90, 128, 1],
        &[0xa0, 70, 5],
        &[0xf0, 1, 0xf7],
    ] {
        fake.emit(IN, bad);
    }
    fake.emit(IN, &[0x91, 60, 108]);
    fake.emit(IN, &[0x91, 60, 0]);
    s.poll_midi_ports();
    let page = s.ports.events(0, 1, false).unwrap();
    assert_eq!(page["cursor"], 1);
    assert_eq!(page["more"], true);
    assert_eq!(
        page["events"][0],
        json!({"sequence":1,"port":IN,"stream":1,"timestamp_us":1234,
        "action":"note_on","channel":2,"bytes":[145,60,108]})
    );
    let next = ok(&mut s, 1, json!({"op":"read_midi_events","since":1}));
    assert_eq!(next["events"][0]["action"], "note_off");
    assert_eq!(next["more"], false);
    assert!(s.ports.events(0, 0, false).is_err() && s.ports.events(0, 257, false).is_err());
    for _ in 0..HISTORY {
        fake.emit(IN, &[0xc1, 23]);
        s.poll_midi_ports();
    }
    let gap = s.ports.events(0, 1, false).unwrap();
    assert_eq!(gap["truncated"], true);
    assert_eq!(gap["cursor"], 3);
    assert!(s.audio.is_none());
}

#[test]
fn input_loss_overflow_and_route_changes_clean_up_only_their_source() {
    let (_dir, mut s, fake) = fixture();
    allow(&mut s);
    s.audio = Some(Audio::input_only());
    connect(&mut s, OUT, &[]);
    for source in [IN, OTHER] {
        connect(&mut s, source, &["keys", OUT]);
        fake.emit(source, &[0x92, 61, 100]);
    }
    s.poll_midi_ports();
    assert_eq!(s.live_input().len(), 2);
    assert_eq!(fake.take(OUT), vec![vec![0x92, 61, 100]]);
    let spoof = json!({"op":"midi_input","action":"panic","source":IN});
    assert_eq!(ok(&mut s, 1, spoof)["released"], 0);
    fake.0.borrow_mut().ports.retain(|p| p.id != IN);
    s.ports.last_scan -= Duration::from_secs(3);
    s.poll_midi_ports();
    assert_eq!(s.live_input().len(), 1);
    assert!(!fake.0.borrow().sinks.contains_key(IN));
    assert!(fake.take(OUT).is_empty());
    fake.emit(OTHER, &[0x92, 67, 100]);
    connect(&mut s, OTHER, &["pad", OUT]);
    s.poll_midi_ports();
    assert_eq!(s.live_input().len(), 0);
    assert_eq!(fake.take(OUT), vec![vec![0x82, 61, 0]]);
    fake.emit(OTHER, &[0x92, 64, 99]);
    s.poll_midi_ports();
    for _ in 0..257 {
        fake.emit(OTHER, &[0xc2, 30]);
    }
    s.poll_midi_ports();
    assert!(s.ports.inputs.is_empty());
    assert_eq!(s.live_input().len(), 0);
    assert_eq!(fake.take(OUT), vec![vec![0x92, 64, 99], vec![0x82, 64, 0]]);
    assert!(s.ports.error.as_ref().unwrap().contains("overflow"));
}

#[test]
fn hardware_controls_are_continuous_and_channel_panic_is_local() {
    let (_dir, mut s, fake) = fixture();
    allow(&mut s);
    connect(&mut s, OUT, &[]);
    connect(&mut s, IN, &["pad", OUT]);
    for bytes in [
        &[0xc7, 3][..],
        &[0xe7, 0, 0],
        &[0xe7, 127, 127],
        &[0xd7, 36],
        &[0xd7, 92],
        &[0xb7, 64, 127],
    ] {
        fake.emit(IN, bytes);
    }
    s.poll_midi_ports();
    assert_eq!(
        fake.take(OUT),
        vec![
            vec![0xc7, 3],
            vec![0xe7, 0, 0],
            vec![0xe7, 127, 127],
            vec![0xd7, 36],
            vec![0xd7, 92],
            vec![0xb7, 64, 127]
        ]
    );
    assert_eq!(s.live_input().controls().count(), 4);
    assert!(s.audio.is_none());
    fake.emit(IN, &[0xb6, 123, 0]);
    s.poll_midi_ports();
    assert_eq!(s.live_input().controls().count(), 4);
    assert!(fake.take(OUT).is_empty());
    fake.emit(IN, &[0xb7, 120, 0]);
    s.poll_midi_ports();
    assert_eq!(
        fake.take(OUT),
        vec![vec![0xb7, 64, 0], vec![0xd7, 0], vec![0xe7, 0, 64]]
    );
    assert_eq!(s.live_input().controls().count(), 0);
    let mode = json!({"op":"midi_input","source":"keys","window":"main","trigger_id":"t",
        "action":"cc","channel":1,"controller":123,"value":0,"targets":["keys",OUT]});
    assert_eq!(send(&mut s, 2, mode)["code"], "invalid");
    assert!(fake.take(OUT).is_empty());
    assert_eq!(s.live_input().controls().count(), 0);
}

#[test]
fn output_release_restores_other_owners_and_resets_momentary_controls() {
    let (_dir, mut s, fake) = fixture();
    allow(&mut s);
    connect(&mut s, OUT, &[]);
    let cc = |value| {
        json!({"op":"midi_input","source":"keys","window":"main","trigger_id":"hold",
        "action":"cc","channel":1,"controller":1,"value":value,"release_value":5,"target":OUT})
    };
    ok(&mut s, 1, cc(33));
    ok(&mut s, 2, cc(72));
    s.disconnect(2);
    ok(&mut s, 1, off());
    assert_eq!(
        fake.take(OUT),
        vec![
            vec![0xb0, 1, 33],
            vec![0xb0, 1, 72],
            vec![0xb0, 1, 33],
            vec![0xb0, 1, 5]
        ]
    );
    let pedal = json!({"op":"midi_input","source":"keys","window":"main","trigger_id":"hold",
        "action":"sustain","channel":2,"target":OUT});
    ok(&mut s, 1, pedal);
    ok(&mut s, 1, json!({"op":"disconnect_midi_port","port":OUT}));
    assert_eq!(fake.take(OUT), vec![vec![0xb1, 64, 127], vec![0xb1, 64, 0]]);
    assert_eq!(ok(&mut s, 1, off())["released"], 0);
}

#[test]
fn send_failure_releases_partial_holds_and_unroutes_the_failed_port() {
    let (_dir, mut s, fake) = fixture();
    allow(&mut s);
    for id in [OUT, SECOND] {
        connect(&mut s, id, &[]);
    }
    connect(&mut s, IN, &[OUT, SECOND]);
    fake.0.borrow_mut().failed = Some(SECOND.into());
    assert_eq!(send(&mut s, 2, on(&[OUT, SECOND]))["code"], "midi_port");
    assert_eq!(
        fake.take(OUT),
        vec![
            vec![0x9f, 60, 91],
            vec![0x9f, 64, 91],
            vec![0x8f, 60, 0],
            vec![0x8f, 64, 0]
        ]
    );
    assert!(!s.ports.outputs.contains_key(SECOND));
    assert_eq!(s.ports.inputs[IN].targets, [OUT]);
    assert_eq!(ok(&mut s, 2, off())["released"], 0);
    fake.emit(IN, &[0x91, 55, 88]);
    s.poll_midi_ports();
    assert_eq!(fake.take(OUT), vec![vec![0x91, 55, 88]]);
    fake.0.borrow_mut().ports.retain(|p| p.id != OUT);
    s.refresh_midi_ports();
    assert_eq!(fake.take(OUT), vec![vec![0x81, 55, 0]]);
    assert!(s.ports.inputs[IN].targets.is_empty());
    assert!(s.audio.is_none());
}

#[test]
fn switching_project_closes_ports_and_forgets_input_history() {
    let (_dir, mut s, fake) = fixture();
    allow(&mut s);
    connect(&mut s, OUT, &[]);
    connect(&mut s, IN, &[OUT]);
    fake.emit(IN, &[0x90, 44, 87]);
    s.poll_midi_ports();
    let revision = s.doc.revision;
    ok(
        &mut s,
        2,
        json!({"op":"new_project","path":"second.velto","revision":revision}),
    );
    assert!(s.ports.inputs.is_empty() && s.ports.outputs.is_empty());
    assert!(s.ports.history.events.is_empty() && s.ports.shared.events.is_empty());
    assert!(fake.0.borrow().sinks.is_empty());
    assert_eq!(fake.take(OUT), vec![vec![0x90, 44, 87], vec![0x80, 44, 0]]);
}

#[test]
fn port_state_and_permissions_never_enter_project_history() {
    let (_dir, mut s, fake) = fixture();
    allow(&mut s);
    let original = s.doc.source.clone();
    let revision = s.doc.revision;
    ok(
        &mut s,
        1,
        json!({"op":"set_tempo","revision":revision,"tempo":121}),
    );
    let edited = s.doc.source.clone();
    let revision = s.doc.revision;
    connect(&mut s, OUT, &[]);
    connect(&mut s, IN, &[OUT]);
    fake.emit(IN, &[0xe0, 25, 70]);
    s.poll_midi_ports();
    ok(&mut s, 1, json!({"op":"disconnect_midi_port","port":IN}));
    ok(&mut s, 1, json!({"op":"disconnect_midi_port","port":OUT}));
    assert_eq!(s.doc.revision, revision);
    assert_eq!(s.undo.len(), 1);
    ok(&mut s, 2, json!({"op":"undo","revision":revision}));
    assert_eq!(s.doc.source, original);
    assert!(s.undo.is_empty());
    let revision = s.doc.revision;
    ok(&mut s, 1, json!({"op":"list_midi_ports"}));
    ok(&mut s, 1, json!({"op":"redo","revision":revision}));
    assert_eq!(s.doc.source, edited);
    assert!(s.ports.inputs.is_empty() && s.ports.outputs.is_empty());
    assert_eq!(send(&mut s, 2, on(&[BLOCKED]))["code"], "denied");
    assert_eq!(fake.take(OUT), vec![vec![0xe0, 25, 70], vec![0xe0, 0, 64]]);
}

#[test]
fn failed_release_reports_loss_and_keeps_other_outputs_usable() {
    let (_dir, mut s, fake) = fixture();
    allow(&mut s);
    for id in [OUT, SECOND] {
        connect(&mut s, id, &[]);
    }
    ok(&mut s, 1, on(&[OUT, SECOND]));
    fake.0.borrow_mut().failed = Some(OUT.into());
    assert_eq!(send(&mut s, 1, off())["code"], "midi_port");
    assert_eq!(fake.take(SECOND).len(), 4);
    assert!(!s.ports.outputs.contains_key(OUT));
    assert!(s.ports.outputs.contains_key(SECOND));
}

#[test]
fn pedal_up_follows_original_track_and_dropped_callback_releases_the_input() {
    let (_dir, mut s, fake) = fixture();
    allow(&mut s);
    s.audio = Some(Audio::input_only());
    connect(&mut s, IN, &["selected_track"]);
    fake.emit(IN, &[0xb0, 64, 127]);
    fake.emit(IN, &[0x90, 59, 60]);
    fake.emit(IN, &[0x80, 59, 0]);
    s.poll_midi_ports();
    assert_eq!(s.live_input().len(), 1);
    s.state.track = Some("pad".into());
    fake.emit(IN, &[0xb0, 64, 0]);
    s.poll_midi_ports();
    assert_eq!(s.live_input().len(), 0);
    fake.emit(IN, &[0x90, 68, 90]);
    s.poll_midi_ports();
    assert_eq!(s.live_input().len(), 1);
    fake.0.borrow_mut().sinks.remove(IN);
    s.poll_midi_ports();
    assert!(s.ports.inputs.is_empty());
    assert_eq!(s.live_input().len(), 0);
}

fn held_tracks(s: &mut Session, note: u8) -> Vec<String> {
    let release = serde_json::from_value(json!({
        "action":"note_off","source":IN,"window":"channel-1","trigger_id":format!("key-{note}")
    }))
    .unwrap();
    s.live_input()
        .repeated(DRIVER, &release)
        .and_then(|input| input.targets)
        .unwrap_or_default()
}

#[test]
fn queued_presses_keep_each_selection_and_release_the_original_targets() {
    let (_dir, mut s, fake) = fixture();
    allow(&mut s);
    s.audio = Some(Audio::input_only());
    connect(&mut s, OUT, &[]);
    connect(&mut s, IN, &["selected_track", "bass", OUT]);
    let stream = s.ports.inputs[IN].number;
    // Both selection changes happen before the next driver poll. A repeated
    // attack on the first key must not create another voice on the new track.
    fake.emit(IN, &[0x90, 60, 90]);
    ok(&mut s, 1, json!({"op":"select","track":"pad"}));
    fake.emit(IN, &[0x90, 60, 99]);
    fake.emit(IN, &[0x90, 62, 91]);
    ok(&mut s, 1, json!({"op":"select","track":"keys"}));
    fake.emit(IN, &[0x90, 64, 92]);
    s.drain_midi_input(IN, Some(1));
    assert_eq!(held_tracks(&mut s, 60), ["keys", "bass"]);
    s.poll_midi_ports();
    assert_eq!(held_tracks(&mut s, 60), ["keys", "bass"]);
    assert_eq!(held_tracks(&mut s, 62), ["pad", "bass"]);
    assert_eq!(held_tracks(&mut s, 64), ["keys", "bass"]);
    assert_eq!(s.live_input().len(), 6);
    assert_eq!(s.ports.inputs[IN].number, stream);
    assert_eq!(s.ports.inputs[IN].targets, ["selected_track", "bass", OUT]);
    assert_eq!(
        fake.take(OUT),
        vec![vec![0x90, 60, 90], vec![0x90, 62, 91], vec![0x90, 64, 92]]
    );
    ok(&mut s, 1, json!({"op":"select","track":"bass"}));
    fake.emit(IN, &[0x90, 62, 0]);
    fake.emit(IN, &[0x80, 60, 0]);
    fake.emit(IN, &[0x80, 60, 0]);
    s.poll_midi_ports();
    assert!(held_tracks(&mut s, 60).is_empty());
    assert!(held_tracks(&mut s, 62).is_empty());
    assert_eq!(held_tracks(&mut s, 64), ["keys", "bass"]);
    assert_eq!(fake.take(OUT), vec![vec![0x80, 62, 0], vec![0x80, 60, 0]]);
    fake.emit(IN, &[0x80, 64, 0]);
    s.poll_midi_ports();
    assert_eq!(s.live_input().len(), 0);
    assert!(s.ports.error.is_none() && s.undo.is_empty());
}

#[test]
fn reconnect_discards_queued_packets_pedal_holds_and_duplicate_attacks() {
    let (_dir, mut s, fake) = fixture();
    allow(&mut s);
    s.audio = Some(Audio::input_only());
    connect(&mut s, OUT, &[]);
    connect(&mut s, IN, &["selected_track", OUT]);
    let old = s.ports.inputs[IN].number;
    for bytes in [
        [0xb0, 64, 127],
        [0x90, 60, 95],
        [0x80, 60, 0],
        [0x90, 65, 87],
    ] {
        fake.emit(IN, &bytes);
    }
    s.poll_midi_ports();
    assert_eq!(s.live_input().len(), 2);
    fake.emit(IN, &[0x90, 67, 90]);
    ok(&mut s, 1, json!({"op":"select","track":"pad"}));
    let port = fake.0.borrow_mut().ports.remove(0);
    s.refresh_midi_ports();
    assert_eq!(s.live_input().len(), 0);
    assert_eq!(s.live_input().controls().count(), 0);
    assert_eq!(
        fake.take(OUT),
        vec![
            vec![0xb0, 64, 127],
            vec![0x90, 60, 95],
            vec![0x80, 60, 0],
            vec![0x90, 65, 87],
            vec![0x80, 65, 0],
            vec![0xb0, 64, 0]
        ]
    );
    fake.0.borrow_mut().ports.push(port);
    connect(&mut s, IN, &["selected_track", OUT]);
    assert_ne!(s.ports.inputs[IN].number, old);
    fake.emit(IN, &[0xb0, 64, 0]);
    fake.emit(IN, &[0x80, 65, 0]);
    fake.emit(IN, &[0x90, 65, 81]);
    fake.emit(IN, &[0x90, 65, 81]);
    s.poll_midi_ports();
    assert_eq!(held_tracks(&mut s, 65), ["pad"]);
    assert_eq!(s.live_input().len(), 1);
    assert_eq!(fake.take(OUT), vec![vec![0x90, 65, 81]]);
    fake.emit(IN, &[0x90, 65, 0]);
    s.poll_midi_ports();
    assert_eq!(s.live_input().len(), 0);
    assert_eq!(fake.take(OUT), vec![vec![0x80, 65, 0]]);
}

#[test]
fn omitted_and_empty_input_targets_both_monitor_without_forwarding() {
    let (_dir, mut s, fake) = fixture();
    allow(&mut s);
    connect(&mut s, IN, &["pad"]);
    ok(&mut s, 1, json!({"op":"connect_midi_port","port":IN}));
    let stream = s.ports.inputs[IN].number;
    fake.emit(IN, &[0x90, 60, 92]);
    connect(&mut s, IN, &[]);
    assert_eq!(s.ports.inputs[IN].number, stream);
    assert!(s.ports.inputs[IN].targets.is_empty());
    fake.emit(IN, &[0x80, 60, 0]);
    s.poll_midi_ports();
    assert_eq!(s.ports.history.cursor, 2);
    assert!(s.audio.is_none() && s.ports.error.is_none());
}

#[test]
fn selection_may_arrive_after_connect_and_a_dead_callback_is_replaced_before_poll() {
    let (_dir, mut s, fake) = fixture();
    allow(&mut s);
    s.state.track = None;
    assert_eq!(
        send(
            &mut s,
            1,
            json!({"op":"connect_midi_port","port":IN,
            "targets":["selected_track","missing"]})
        )["code"],
        "invalid"
    );
    connect(&mut s, IN, &["selected_track"]);
    s.audio = Some(Audio::input_only());
    fake.emit(IN, &[0x90, 60, 93]);
    ok(&mut s, 1, json!({"op":"select","track":"pad"}));
    fake.emit(IN, &[0x90, 62, 95]);
    s.poll_midi_ports();
    assert!(held_tracks(&mut s, 60).is_empty());
    assert_eq!(held_tracks(&mut s, 62), ["pad"]);
    assert_eq!(s.ports.error.as_deref(), Some("No selected track."));
    let old = s.ports.inputs[IN].number;
    fake.0.borrow_mut().sinks.remove(IN);
    connect(&mut s, IN, &["selected_track"]);
    assert_ne!(s.ports.inputs[IN].number, old);
    assert_eq!(s.live_input().len(), 0);
    fake.emit(IN, &[0x90, 62, 80]);
    s.poll_midi_ports();
    assert_eq!(held_tracks(&mut s, 62), ["pad"]);
    assert!(s.ports.error.is_none());
}
