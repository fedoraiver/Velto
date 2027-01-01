use super::*;

const KEYS: &str = "KL Essential 61 mk3 MIDI";

fn input(id: &str, name: &str) -> MidiPort {
    MidiPort {
        id: id.into(),
        name: name.into(),
        direction: Direction::Input,
        connected: false,
        targets: vec![],
    }
}

fn desktop() -> MidiPorts {
    MidiPorts {
        desktop: true,
        auto_connect: true,
        enabled: true,
        ..Default::default()
    }
}

fn project() -> Project {
    serde_json::from_value(json!({
        "id":"demo","id_persisted":true,"title":"Demo","tempo":120.0,"meter":[4,4],"bars":4,"sections":[],
        "tracks":[{"id":"keys","name":"Keys","color":[80,90,100],"line":1,"sound":"sine",
            "gain_db":-6.0,"pan":0.0,"mute":false,"solo":false,"clips":[]}]
    })).unwrap()
}

fn next(ports: &mut Ports, now: Instant) -> Option<Value> {
    let mut request = None;
    ports.poll(now, Some(&project()), false, |cmd| {
        request = Some(cmd);
        true
    });
    request
}

fn sync(ports: &mut Ports, catalog: &MidiPorts) {
    ports.port_reply(json!({"ok":true,"result":catalog}));
    ports.update(catalog.clone());
}

#[test]
fn trusted_discovery_is_bounded_even_for_an_empty_catalog() {
    let mut p = Ports::default();
    let now = Instant::now();
    let mut catalog = desktop();
    catalog.desktop = false;
    p.update(catalog.clone());
    assert_eq!(next(&mut p, now), None);
    catalog.desktop = true;
    catalog.auto_connect = false;
    p.update(catalog.clone());
    assert_eq!(next(&mut p, now), None);
    catalog.auto_connect = true;
    p.update(catalog.clone());
    p.poll(now, None, false, |_| false);
    let list = json!({"op":"list_midi_ports"});
    assert_eq!(next(&mut p, now), Some(list.clone()));
    assert_eq!(next(&mut p, now + INTERVAL), None);
    sync(&mut p, &catalog);
    assert!(p.scanned);
    assert_eq!(next(&mut p, now), None);
    assert_eq!(next(&mut p, now + INTERVAL), Some(list));
}

#[test]
fn first_connection_requires_one_unambiguous_performance_input() {
    let d = Discovery::default();
    let mut catalog = desktop();
    for name in [
        "KL Essential 61 mk3 MCU/HUI",
        "KL Essential 61 mk3 DIN",
        "LoopMIDI",
        "Virtual Keyboard",
        "MIDI",
        "IAC Driver",
        "KL Essential 61 mk3 MIDI Loopback",
    ] {
        catalog.ports.push(input(name, name));
    }
    catalog.ports.push(MidiPort {
        direction: Direction::Output,
        ..input("out", KEYS)
    });
    assert_eq!(d.candidate(&catalog, &project()), None);
    catalog.ports.push(input("in", KEYS));
    assert_eq!(
        d.candidate(&catalog, &project()),
        Some(json!({
            "op":"connect_midi_port","port":"in","automatic":true,"targets":["selected_track"]
        }))
    );
    catalog.ports.push(input("other", "MIDI Keyboard"));
    assert_eq!(d.candidate(&catalog, &project()), None);
}

#[test]
fn hotplug_saves_once_and_disconnect_disables_recovery_even_on_save_error() {
    let mut p = Ports::default();
    let now = Instant::now();
    let mut catalog = desktop();
    p.update(catalog.clone());
    assert_eq!(next(&mut p, now).unwrap()["op"], "list_midi_ports");
    catalog.ports.push(input("in", KEYS));
    sync(&mut p, &catalog);
    let connect = next(&mut p, now).unwrap();
    assert_eq!(connect["automatic"], true);
    catalog.ports[0].connected = true;
    catalog.ports[0].targets = vec!["selected_track".into()];
    p.port_reply(json!({"ok":true,"result":catalog}));
    assert_eq!(next(&mut p, now), None);
    p.update(catalog.clone());
    p.poll(now, None, true, |_| panic!("Concurrent settings write"));
    let save = next(&mut p, now).unwrap();
    assert_eq!(
        save,
        json!({"op":"remember_midi_input","port":"in","targets":["selected_track"],"reconnect":true})
    );
    catalog.remembered.push(RememberedInput {
        name: KEYS.into(),
        targets: vec!["selected_track".into()],
        reconnect: true,
    });
    sync(&mut p, &catalog);
    assert_eq!(next(&mut p, now + INTERVAL), None);
    catalog.ports.clear();
    p.update(catalog.clone());
    catalog.ports.push(input("moved", KEYS));
    p.update(catalog.clone());
    let restored = next(&mut p, now).unwrap();
    assert_eq!(restored["port"], "moved");
    catalog.ports[0].connected = true;
    catalog.ports[0].targets = vec!["selected_track".into()];
    sync(&mut p, &catalog);
    assert_eq!(next(&mut p, now), None);
    p.discovery.queued = Some(json!({"op":"disconnect_midi_port","port":"moved"}));
    assert_eq!(next(&mut p, now).unwrap()["op"], "disconnect_midi_port");
    catalog.ports[0].connected = false;
    catalog.ports[0].targets.clear();
    sync(&mut p, &catalog);
    assert_eq!(next(&mut p, now).unwrap()["reconnect"], false);
    p.port_reply(json!({"ok":false,"error":"Simulated conflict"}));
    p.update(catalog);
    assert_eq!(next(&mut p, now), None);
    assert_eq!(p.error.as_deref(), Some("Simulated conflict"));
}

#[test]
fn only_successful_route_edits_update_memory_and_keep_reconnect_disabled() {
    let mut p = Ports::default();
    let now = Instant::now();
    let mut catalog = desktop();
    catalog.ports.push(MidiPort {
        connected: true,
        targets: vec!["keys".into()],
        ..input("in", KEYS)
    });
    catalog.remembered.push(RememberedInput {
        name: KEYS.into(),
        targets: vec!["keys".into()],
        reconnect: false,
    });
    p.update(catalog.clone());
    let edit = json!({"op":"connect_midi_port","port":"in","targets":[]});
    p.discovery.queued = Some(edit.clone());
    assert_eq!(next(&mut p, now), Some(edit.clone()));
    p.port_reply(json!({"ok":false,"error":"Simulated failure"}));
    p.update(catalog.clone());
    assert_eq!(next(&mut p, now), None);
    p.discovery.queued = Some(edit.clone());
    assert_eq!(next(&mut p, now), Some(edit));
    catalog.ports[0].targets.clear();
    sync(&mut p, &catalog);
    assert_eq!(
        next(&mut p, now),
        Some(json!({
            "op":"remember_midi_input","port":"in","targets":[],"reconnect":false
        }))
    );
}

#[test]
fn remembered_routes_require_every_destination_and_preserve_monitor_only() {
    let d = Discovery::default();
    let mut catalog = desktop();
    catalog.ports.push(input("in", "Controller"));
    catalog.remembered.push(RememberedInput {
        name: "Controller".into(),
        targets: vec![],
        reconnect: true,
    });
    for targets in [
        vec![],
        vec!["keys".to_owned()],
        vec!["keys".into(), "selected_track".into()],
    ] {
        catalog.remembered[0].targets = targets.clone();
        assert_eq!(
            d.candidate(&catalog, &project()).unwrap()["targets"],
            json!(targets)
        );
    }
    catalog.remembered[0].targets = vec!["missing".into()];
    assert_eq!(d.candidate(&catalog, &project()), None);
    catalog.remembered[0].targets = vec!["keys".into(), "midi:out:b".into()];
    assert_eq!(d.candidate(&catalog, &project()), None);
    catalog.ports.push(MidiPort {
        direction: Direction::Output,
        connected: true,
        ..input("midi:out:b", "Cable")
    });
    assert_eq!(
        d.candidate(&catalog, &project()).unwrap()["targets"],
        json!(["keys", "midi:out:b"])
    );
    catalog.ports.push(input("second", "Controller"));
    assert_eq!(d.candidate(&catalog, &project()), None);
    catalog.ports.pop();
    catalog.remembered[0].reconnect = false;
    assert_eq!(d.candidate(&catalog, &project()), None);
}

#[test]
fn console_reservation_blocks_saved_and_first_use_by_name_until_released() {
    let mut catalog = desktop();
    catalog.ports = vec![input("replacement", KEYS)];
    catalog.console = Some(velto_protocol::midi_ports::MidiConsole {
        input: "old".into(),
        input_name: KEYS.into(),
        output: "feedback".into(),
        ..Default::default()
    });
    let d = Discovery::default();
    assert!(d.candidate(&catalog, &project()).is_none());
    catalog.remembered.push(RememberedInput {
        name: KEYS.into(),
        targets: vec![],
        reconnect: true,
    });
    assert!(d.candidate(&catalog, &project()).is_none());
    catalog.console = None;
    assert_eq!(
        d.candidate(&catalog, &project()).unwrap()["port"],
        "replacement"
    );
}
