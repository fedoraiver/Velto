//! Desktop discovery, route ownership and recovery using the in-memory driver.
use super::*;

#[test]
fn port_snapshots_require_explicit_desktop_and_reconnect_state() {
    let ports = MidiPorts::default();
    assert!(!ports.desktop && !ports.auto_connect);
    assert!(ports.remembered.is_empty());
    let snapshot = json!(ports);
    assert_eq!(
        serde_json::from_value::<MidiPorts>(snapshot.clone()).unwrap(),
        ports
    );
    for field in ["desktop", "auto_connect", "remembered"] {
        let mut incomplete = snapshot.clone();
        incomplete.as_object_mut().unwrap().remove(field);
        assert!(serde_json::from_value::<MidiPorts>(incomplete).is_err());
    }
}

#[test]
fn remembered_inputs_require_a_unique_name_and_stay_private_on_every_reply() {
    use crate::model::keyboard::editor::DesktopReply;
    let (_dir, mut s, fake) = fixture();
    s.allow_midi_ports(vec![IN.into()]).unwrap();
    let pipe = s.simulated_desktop();
    pipe.send(Ok(DesktopReply::Connected(71))).unwrap();
    s.poll_editor_bindings();
    let desktop = |s: &mut Session, cmd| s.socket_reply(11, "gui", Some(71), cmd);
    let remember = json!({"op":"remember_midi_input","port":IN,"targets":["pad"],"reconnect":true});
    let connect = json!({"op":"connect_midi_port","port":IN,"targets":["pad"]});
    let disconnect = json!({"op":"disconnect_midi_port","port":IN});
    let list = json!({"op":"list_midi_ports"});
    let sync = json!({"op":"sync"});
    let revision = s.doc.revision;

    // Explicit IDs can disambiguate an input for this session. The name
    // alone is insufficient for restoring either of two matching inputs.
    assert_eq!(desktop(&mut s, connect.clone())["ok"], true);
    assert_eq!(desktop(&mut s, remember.clone())["ok"], false);
    assert!(s.settings.midi_inputs().is_empty());
    fake.0.borrow_mut().ports[1].name = "Other input".into();
    assert_eq!(desktop(&mut s, list.clone())["ok"], true);
    assert_eq!(send(&mut s, 8, remember.clone())["ok"], false);
    assert_eq!(
        s.socket_reply(9, "gui", None, remember.clone())["ok"],
        false
    );
    assert!(s.settings.midi_inputs().is_empty());
    let saved = desktop(&mut s, remember);
    assert_eq!(saved["ok"], true, "{saved}");
    let expected = json!([{"name":"Virtual cable","targets":["pad"],"reconnect":true}]);
    let snapshot = desktop(&mut s, sync.clone());
    assert_eq!(snapshot["result"]["midi_ports"]["remembered"], expected);
    for request in [list.clone(), disconnect.clone(), connect.clone()] {
        let reply = desktop(&mut s, request);
        assert_eq!(reply["result"]["remembered"], expected, "{reply}");
    }
    // Even an explicitly shared port grants no access to the desktop's
    // saved routes. A background desktop can still view its own preferences.
    let remote = ok(&mut s, 8, sync.clone());
    assert_eq!(remote["midi_ports"]["remembered"], json!([]));
    for request in [list, disconnect, connect] {
        assert_eq!(ok(&mut s, 8, request)["remembered"], json!([]));
    }
    s.set_realtime_mode("background").unwrap();
    let background = desktop(&mut s, sync);
    assert_eq!(background["result"]["midi_ports"]["auto_connect"], false);
    assert_eq!(background["result"]["midi_ports"]["remembered"], expected);
    assert_eq!(s.doc.revision, revision);
    assert!(s.audio.is_none() && s.undo.is_empty());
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
        desktop(&mut s, sync.clone())["result"]["midi_ports"]["auto_connect"],
        true
    );
    s.set_realtime_mode("foreground").unwrap();
    let output = desktop(&mut s, json!({"op":"connect_midi_port","port":OUT}));
    assert_eq!(output["result"]["auto_connect"], true);
    assert_eq!(s.realtime_status()["owns_devices"], true);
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
    fake.0.borrow_mut().ports[1].name = "MIDI Keyboard".into();
    assert_eq!(desktop(&mut s, restore.clone())["code"], "invalid");
    assert_eq!(s.ports.inputs[IN].number, stream);
    fake.0.borrow_mut().ports[1].name = "Other controller".into();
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
