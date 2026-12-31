//! State and permissions only. The provider cannot start a stream or callback.
#[path = "tests/lifetime.rs"]
mod lifetime;

use super::*;
use crate::{
    audio::{Audio, capture::Capture, devices::Provider},
    model::{
        devices::{DeviceList, Endpoint, Format},
        keyboard::editor::DesktopReply,
    },
};
use std::{
    fs,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering::Relaxed},
    },
};

#[derive(Default, PartialEq)]
enum Fault {
    #[default]
    None,
    RefusedInput,
    ChangedInput,
    ExclusiveOutput,
    DifferentRates,
}

#[derive(Default)]
struct Fake {
    opens: Arc<AtomicUsize>,
    fault: Fault,
}

fn endpoint(id: &str, channels: u16) -> Endpoint {
    Endpoint {
        id: id.into(),
        name: "Same name".into(),
        is_default: id == "first",
        default_rate: Some(48000),
        formats: vec![Format {
            channels,
            min_rate: 44100,
            max_rate: 48000,
            sample_format: "f32".into(),
            buffer_frames: Some([64, 1024]),
        }],
    }
}

impl Provider for Fake {
    #[cfg(all(target_os = "windows", feature = "asio"))]
    fn refresh(&mut self) -> Result<DeviceList, String> {
        let mut list = self.list()?;
        list.warnings.push("Explicit refresh".into());
        Ok(list)
    }

    fn list(&self) -> Result<DeviceList, String> {
        let mut mic = endpoint("mic", 6);
        if self.fault == Fault::DifferentRates {
            mic.default_rate = Some(44100);
        }
        Ok(DeviceList {
            outputs: vec![endpoint("first", 2), endpoint("second", 8)],
            inputs: vec![mic],
            warnings: vec![],
        })
    }
    fn output(&self, settings: &AudioSettings) -> Result<Audio, String> {
        match self.fault {
            Fault::ExclusiveOutput => Err("Output in exclusive use".into()),
            Fault::DifferentRates => Ok(Audio::simulated_output(
                Direction::Output.select(&self.list()?, settings)?,
            )),
            _ => panic!("Unexpected output request"),
        }
    }
    fn input(&self, settings: &AudioSettings) -> Result<Capture, String> {
        self.opens.fetch_add(1, Relaxed);
        if self.fault == Fault::RefusedInput {
            return Err("Input refused".into());
        }
        let mut info = Direction::Input.select(&self.list()?, settings)?;
        if self.fault == Fault::ChangedInput {
            info.id = "other".into();
        }
        Ok(Capture::simulated(info))
    }
}

fn fixture() -> (tempfile::TempDir, Session, Arc<AtomicUsize>) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("test.velto");
    fs::write(&path, crate::package::sketch_source()).unwrap();
    let mut s = Session::open(path, dir.path().join("settings.json"));
    let fake = Fake::default();
    let count = fake.opens.clone();
    s.provider = Box::new(fake);
    (dir, s, count)
}

fn call(s: &mut Session, request: Value, source: &'static str) -> Value {
    serde_json::from_str(&s.dispatch_from(7, serde_json::from_value(request).unwrap(), source))
        .unwrap()
}

fn configure(s: &mut Session) {
    let result = call(
        s,
        json!({"op":"configure_audio","settings":{
            "output":"second","input":"mic","buffer_frames":128,"output_channels":[8,5],"input_channels":[3,4]
        }}),
        "cli",
    );
    assert_eq!(result["ok"], true, "{result}");
}

fn arm(monitor: bool) -> Value {
    json!({"op":"set_audio_input","input":"mic","track":"keys","armed":true,"monitor":monitor})
}

#[test]
fn realtime_modes_are_lazy_and_preserve_recovery_state() {
    let (_dir, mut s, opens) = fixture();
    let revision = s.doc.revision;
    let source = s.doc.source.clone();
    s.undo.push(crate::session::history::Step {
        source: "previous".into(),
        id: 1,
        ..Default::default()
    });
    s.redo.push(crate::session::history::Step {
        source: "next".into(),
        id: 2,
        ..Default::default()
    });
    s.state.beat = 3.25;
    let original = s.realtime_status();
    assert_eq!(original["mode"], "foreground");
    assert_eq!(original["owns_devices"], false);
    assert_eq!(s.set_realtime_mode("unknown").unwrap_err().0, "invalid");
    assert_eq!(s.realtime_status(), original);
    for mode in ["background", "sleeping", "foreground"] {
        let status = s.set_realtime_mode(mode).unwrap();
        assert_eq!(status["mode"], mode);
        assert_eq!(status["owns_devices"], false);
        assert!(s.audio.is_none() && s.capture.is_none());
        assert_eq!(call(&mut s, json!({"op":"status"}), "cli")["ok"], true);
        if mode == "sleeping" {
            assert_eq!(s.realtime.acquire().unwrap_err().0, "busy");
            assert_eq!(s.realtime_status(), status);
        }
    }
    assert_eq!(s.doc.source, source);
    assert_eq!(s.doc.revision, revision);
    assert_eq!(s.state.beat, 3.25);
    assert_eq!(
        s.undo
            .iter()
            .map(|step| step.source.as_str())
            .collect::<Vec<_>>(),
        ["previous"]
    );
    assert_eq!(
        s.redo
            .iter()
            .map(|step| step.source.as_str())
            .collect::<Vec<_>>(),
        ["next"]
    );
    assert_eq!(opens.load(Relaxed), 0);
}

#[cfg(all(windows, target_arch = "x86_64"))]
#[test]
fn realtime_reservation_rejects_a_peer_before_open_and_releases_on_drop() {
    let (_dir, mut owner, first) = fixture();
    let (_other, mut peer, second) = fixture();
    configure(&mut peer);
    peer.allow_audio_input(true);
    for _ in 0..2 {
        let status = owner.set_realtime_mode("realtime").unwrap();
        assert_eq!(status["owns_devices"], true);
        assert_eq!(status["active"], false);
    }
    assert_eq!(call(&mut peer, arm(false), "cli")["code"], "busy");
    assert_eq!(second.load(Relaxed), 0);
    let asleep = peer.set_realtime_mode("sleeping").unwrap();
    assert_eq!(peer.set_realtime_mode("realtime").unwrap_err().0, "busy");
    assert_eq!(peer.realtime_status(), asleep);
    assert_eq!(owner.realtime_status()["owns_devices"], true);
    assert_eq!(first.load(Relaxed), 0);
    drop(owner);
    let awake = peer.set_realtime_mode("realtime").unwrap();
    assert_eq!(awake["owns_devices"], true);
    assert_eq!(
        peer.set_realtime_mode("sleeping").unwrap()["owns_devices"],
        false
    );
    assert_eq!(second.load(Relaxed), 0);
}

#[test]
fn realtime_arm_blocks_sleep_and_defers_shared_device_preferences() {
    let (_dir, mut s, count) = fixture();
    configure(&mut s);
    s.allow_audio_input(true);
    assert_eq!(call(&mut s, arm(false), "cli")["ok"], true);
    let status = s.set_realtime_mode("background").unwrap();
    assert_eq!(status["owns_devices"], true);
    assert_eq!(status["can_sleep"], false);
    assert_eq!(s.set_realtime_mode("sleeping").unwrap_err().0, "busy");
    assert_eq!(s.realtime_status(), status);
    s.settings
        .configure_audio(AudioSettings::default())
        .unwrap();
    s.apply_audio_settings();
    assert_eq!(s.state.devices.settings.input.as_deref(), Some("mic"));
    assert!(s.capture.is_some());
    assert_eq!(count.load(Relaxed), 1);
    let disarm = json!({"op":"set_audio_input","armed":false});
    assert_eq!(call(&mut s, disarm, "cli")["ok"], true);
    assert_eq!(s.realtime_status()["owns_devices"], false);
    s.apply_audio_settings();
    assert_eq!(s.state.devices.settings, AudioSettings::default());
    assert!(s.capture.is_none());
    assert_eq!(count.load(Relaxed), 1);
}

#[test]
fn routes_use_ids_one_based_channels_and_joint_format_limits() {
    let mut list = Fake::default().list().unwrap();
    let mut settings = AudioSettings::default();
    let first = Direction::Output.select(&list, &settings).unwrap();
    assert_eq!(first.id, "first");
    assert_eq!(first.route, [1, 2]);
    assert!(Direction::Input.select(&list, &settings).is_err());
    settings.input = Some("mic".into());
    assert_eq!(
        Direction::Input.select(&list, &settings).unwrap().route,
        [1]
    );
    settings.output = Some("second".into());
    settings.output_channels = vec![8, 5];
    settings.buffer_frames = Some(1024);
    let info = Direction::Output.select(&list, &settings).unwrap();
    assert_eq!(info.route, [8, 5]);
    assert_eq!(info.requested_frames, Some(1024));
    assert_eq!(info.callback_frames, None);
    list.outputs[1].formats.push(Format {
        channels: 2,
        min_rate: 96000,
        max_rate: 96000,
        buffer_frames: None,
        sample_format: "i16".into(),
    });
    settings.sample_rate = Some(96000);
    assert!(Direction::Output.select(&list, &settings).is_err());
    settings.output_channels = vec![2];
    assert_eq!(
        Direction::Output
            .select(&list, &settings)
            .unwrap()
            .sample_format,
        "i16"
    );
    settings.output = Some("gone".into());
    assert!(Direction::Output.select(&list, &settings).is_err());
}

#[test]
fn invalid_preferences_preserve_file_revision_and_last_selection() {
    let (dir, mut s, count) = fixture();
    let rev = s.doc.revision;
    configure(&mut s);
    let path = dir.path().join("settings.json");
    let saved = fs::read(&path).unwrap();
    for settings in [
        json!({"output_channels":[0]}),
        json!({"input_channels":[1]}),
        json!({"input":"mic","input_channels":[2,2]}),
        json!({"output_channels":[1,2,3]}),
        json!({"output":"missing"}),
        json!({"output_channels":[3]}),
        json!({"output":""}),
        json!({"input":"mic","input_channels":[7]}),
        json!({"sample_rate":0}),
        json!({"sample_rate":96000}),
        json!({"buffer_frames":0}),
        json!({"buffer_frames":63}),
        json!({"buffer_frames":65537}),
    ] {
        let result = call(
            &mut s,
            json!({"op":"configure_audio","settings":settings}),
            "mcp",
        );
        assert_eq!(result["ok"], false, "{result}");
        assert_eq!(fs::read(&path).unwrap(), saved);
    }
    assert!(
        serde_json::from_value::<crate::api::Command>(
            json!({"op":"configure_audio","settings":{"armed":true}})
        )
        .is_err()
    );
    assert_eq!(s.doc.revision, rev);
    assert!(s.undo.is_empty() && s.redo.is_empty());
    assert_eq!(
        s.settings.describe()["settings"]["audio"]["output_channels"],
        json!([8, 5])
    );
    fs::write(&path, r#"{"language":"en","external":true}"#).unwrap();
    assert_eq!(
        s.configure_audio(AudioSettings::default()).unwrap_err().0,
        "settings"
    );
    assert_eq!(s.state.devices.settings.input.as_deref(), Some("mic"));
    assert_eq!(count.load(Relaxed), 0);
}

#[test]
fn reopening_settings_and_layouts_never_authorizes_input() {
    let (dir, mut s, count) = fixture();
    configure(&mut s);
    let reply = call(
        &mut s,
        json!({"op":"set_settings","desktop":{"audio":{"input_allowed":true}}}),
        "mcp",
    );
    assert_eq!(reply["ok"], true);
    let mut restored = Session::open(
        dir.path().join("test.velto"),
        dir.path().join("settings.json"),
    );
    restored.provider = Box::new(Fake {
        opens: count.clone(),
        ..Default::default()
    });
    assert_eq!(s.state.devices.settings, restored.state.devices.settings);
    assert!(restored.capture.is_none() && restored.audio.is_none());
    for source in ["cli", "gui", "mcp"] {
        assert_eq!(call(&mut restored, arm(false), source)["code"], "denied");
        let mut args = arm(true);
        args.as_object_mut().unwrap().remove("op");
        assert_eq!(
            call(
                &mut restored,
                json!({"op":"execute_action","id":"velto.set_audio_input","arguments":args}),
                source
            )["code"],
            "denied"
        );
    }
    assert_eq!(count.load(Relaxed), 0);
}

fn connect_desktop(s: &mut Session) -> std::sync::mpsc::SyncSender<Result<DesktopReply, ()>> {
    let pipe = s.simulated_desktop();
    pipe.send(Ok(DesktopReply::Connected(71))).unwrap();
    s.poll_editor_bindings();
    pipe
}

fn desktop(s: &mut Session, request: Value) -> Value {
    s.socket_reply(7, "gui", Some(71), request)
}

#[test]
fn input_only_monitoring_is_shared_in_both_directions_without_transferring_ownership() {
    for opener in ["desktop", "cli", "script"] {
        let (_dir, mut s, count) = fixture();
        configure(&mut s);
        let _pipe = connect_desktop(&mut s);
        s.allow_audio_input(true);
        s.audio = Some(Audio::input_only());
        let cli = |s: &mut Session, cmd| s.socket_reply(8, "cli", None, cmd);
        // A deferred script reaches the command handler without a live connection.
        let script = |s: &mut Session, enabled| {
            s.execute_from(serde_json::from_value(arm(enabled)).unwrap(), "gui")
                .unwrap()
        };
        let desktop_first = opener == "desktop";
        if desktop_first {
            assert_eq!(desktop(&mut s, arm(false))["ok"], true);
            assert_eq!(cli(&mut s, arm(true))["result"]["monitoring"], true);
        } else {
            if opener == "cli" {
                assert_eq!(cli(&mut s, arm(false))["ok"], true);
            } else {
                assert_eq!(script(&mut s, false)["armed_track"], "keys");
            }
            assert_eq!(desktop(&mut s, arm(true))["result"]["monitoring"], true);
        }
        assert_eq!(script(&mut s, false)["monitoring"], false);
        let status = desktop(&mut s, json!({"op":"status"}));
        let devices = &status["result"]["status"]["devices"];
        assert_eq!(devices["recording_allowed"], true);
        assert_eq!(devices["monitoring_shared"], true);
        assert_eq!(devices["owns_input"], desktop_first);
        assert_eq!(s.input_owner, desktop_first.then_some(7));
        let start = json!({"op":"audio_recording","action":"start","track":"keys","input":"mic",
            "revision":s.doc.revision,"project_id":s.project().unwrap().id,"beat":0});
        assert_eq!(cli(&mut s, start.clone())["code"], "denied");
        if !desktop_first {
            assert_eq!(desktop(&mut s, start)["code"], "denied");
        }
        assert_eq!(count.load(Relaxed), 1);
        assert!(s.take.is_none());
        let disarm = json!({"op":"set_audio_input","armed":false});
        assert_eq!(cli(&mut s, disarm)["ok"], true);
        assert!(s.capture.is_none() && !s.state.devices.monitoring_shared);
    }
}

#[test]
fn recording_grant_keeps_monitoring_exclusive_to_the_arming_connection() {
    let (_dir, mut s, _) = fixture();
    configure(&mut s);
    let _pipe = connect_desktop(&mut s);
    s.allow_audio_input(true);
    s.allow_audio_recording(true);
    assert_eq!(s.socket_reply(8, "cli", None, arm(false))["ok"], true);
    assert_eq!(desktop(&mut s, arm(true))["code"], "busy");
    assert!(!s.state.devices.monitoring_shared);
    assert_eq!(s.input_owner, Some(8));
    let reset = json!({"op":"configure_audio","settings":{}});
    assert_eq!(desktop(&mut s, reset)["ok"], true);
    assert!(s.capture.is_none());
}

#[test]
fn private_desktop_input_rejects_remote_disarm_and_reconfiguration() {
    let (dir, mut s, count) = fixture();
    configure(&mut s);
    let _pipe = connect_desktop(&mut s);
    assert_eq!(desktop(&mut s, arm(false))["ok"], true);
    let path = dir.path().join("settings.json");
    let saved = fs::read(&path).unwrap();
    let reset = json!({"op":"configure_audio","settings":{}});
    let disarm = json!({"op":"set_audio_input","armed":false});
    for request in [
        disarm.clone(),
        reset.clone(),
        json!({"op":"configure_audio","settings":{"input":"mic","output":"first"}}),
        arm(true),
    ] {
        let reply = s.socket_reply(8, "gui", None, request.clone());
        assert_eq!(reply["code"], "denied", "{reply}");
        let mut args = request;
        let op = args.as_object_mut().unwrap().remove("op").unwrap();
        let alias = json!({"op":"execute_action","id":format!("velto.{}",op.as_str().unwrap()),
            "arguments":args});
        assert_eq!(desktop(&mut s, alias)["code"], "denied");
    }
    assert_eq!(fs::read(path).unwrap(), saved);
    assert_eq!(s.input_owner, Some(7));
    assert!(s.capture.is_some() && !s.state.devices.monitoring_shared);
    assert_eq!(count.load(Relaxed), 1);
    assert_eq!(desktop(&mut s, disarm)["ok"], true);
    assert!(s.capture.is_none());
    assert_eq!(desktop(&mut s, arm(false))["ok"], true);
    assert_eq!(desktop(&mut s, reset)["ok"], true);
    assert!(s.capture.is_none() && s.state.devices.settings.input.is_none());
}

#[test]
fn verified_desktop_devices_are_direct_only_and_arming_never_starts_a_take() {
    let (_dir, mut s, count) = fixture();
    let pipe = s.simulated_desktop();
    let sync = json!({"op":"sync","view":{"window":"main"}});
    assert_eq!(
        desktop(&mut s, sync.clone())["result"]["status"]["devices"]["input_allowed"],
        false
    );
    pipe.send(Ok(DesktopReply::Connected(71))).unwrap();
    s.poll_editor_bindings();
    for cmd in [
        sync,
        json!({"op":"status"}),
        json!({"op":"get"}),
        json!({"op":"get_context","fields":["transport"]}),
    ] {
        let result = desktop(&mut s, cmd);
        let devices = result["result"]
            .pointer("/status/devices")
            .or_else(|| result["result"].pointer("/transport/devices"))
            .unwrap();
        assert_eq!(devices["input_allowed"], true);
        assert_eq!(devices["recording_allowed"], true);
        assert_eq!(devices["owns_input"], false);
    }
    let prefs = json!({"op":"configure_audio","settings":{"input":"mic"}});
    assert_eq!(desktop(&mut s, prefs)["ok"], true);
    assert_eq!(count.load(Relaxed), 0);
    assert!(s.capture.is_none() && s.audio.is_none() && s.take.is_none());
    for (label, nonce) in [
        ("gui", None),
        ("gui", Some(72)),
        ("client", Some(71)),
        ("mcp", Some(71)),
        ("cli", Some(71)),
    ] {
        let reply = s.socket_reply(8, label, nonce, json!({"op":"status"}));
        assert_eq!(reply["result"]["status"]["devices"]["input_allowed"], false);
        assert_eq!(
            reply["result"]["status"]["devices"]["recording_allowed"],
            false
        );
        assert_eq!(
            s.socket_reply(8, label, nonce, arm(false))["code"],
            "denied"
        );
    }
    let alias = json!({"op":"execute_action","origin":"gui","id":"velto.set_audio_input",
        "arguments":{"armed":true,"input":"mic","track":"keys"}});
    assert_eq!(desktop(&mut s, alias)["code"], "denied");
    let status = json!({"op":"audio_recording","action":"status"});
    let start = json!({"op":"audio_recording","action":"start","track":"keys","input":"mic",
        "revision":s.doc.revision,"project_id":s.project().unwrap().id,"beat":0});
    assert_eq!(desktop(&mut s, start.clone())["code"], "denied");
    assert_eq!(desktop(&mut s, arm(false))["ok"], true);
    assert_eq!(count.load(Relaxed), 1);
    assert!(s.take.is_none() && s.audio.is_none() && !s.state.devices.monitoring);
    let reply = desktop(&mut s, status.clone());
    assert_eq!(reply["result"]["allowed"], true);
    assert_eq!(reply["result"]["owns_input"], true);
    let other = s.socket_reply(8, "gui", None, status);
    assert_eq!(other["result"]["allowed"], false);
    assert_eq!(other["result"]["owns_input"], false);
    assert!(!s.state.devices.input_allowed && !s.state.devices.recording_allowed);
    let mut arguments = start.clone();
    arguments.as_object_mut().unwrap().remove("op");
    let alias = json!({"op":"execute_action","origin":"gui","id":"velto.audio_recording","arguments":arguments});
    assert_eq!(desktop(&mut s, alias)["code"], "denied");
    // The simulated capture has no producer. Cancel with zero frames.
    let take = desktop(&mut s, start);
    assert_eq!(take["result"]["frames"], 0, "{take}");
    let cancel =
        json!({"op":"audio_recording","action":"cancel","take_id":take["result"]["take_id"]});
    assert_eq!(
        s.socket_reply(8, "gui", None, cancel.clone())["code"],
        "denied"
    );
    assert_eq!(desktop(&mut s, cancel)["result"]["cancelled"], true);
    pipe.send(Err(())).unwrap();
    s.poll_editor_bindings();
    assert!(s.capture.is_none() && s.input_owner.is_none() && s.take.is_none());
    assert_eq!(desktop(&mut s, arm(false))["code"], "denied");
    assert!(s.undo.is_empty() && s.redo.is_empty());
}

#[test]
fn explicit_device_grants_stay_in_the_originating_session_without_arming() {
    let (_dir, mut s, count) = fixture();
    s.allow_audio_input(true);
    let status = json!({"op":"status"});
    let reply = call(&mut s, status.clone(), "client");
    assert_eq!(reply["result"]["status"]["devices"]["input_allowed"], true);
    assert_eq!(
        reply["result"]["status"]["devices"]["recording_allowed"],
        false
    );
    s.allow_audio_recording(true);
    let (_root, mut second) = s.packed_test_copy("second.veltopack");
    second.provider = Box::new(Fake {
        opens: count.clone(),
        ..Default::default()
    });
    let other = call(&mut second, status.clone(), "mcp");
    let devices = &other["result"]["status"]["devices"];
    assert_eq!(devices["input_allowed"], false);
    assert_eq!(devices["recording_allowed"], false);
    assert_eq!(call(&mut second, arm(false), "cli")["code"], "denied");
    assert!(second.capture.is_none() && second.take.is_none());
    let result = call(&mut s, status, "mcp");
    assert_eq!(result["result"]["status"]["devices"]["input_allowed"], true);
    assert_eq!(
        result["result"]["status"]["devices"]["recording_allowed"],
        true
    );
    assert_eq!(count.load(Relaxed), 0);
    assert!(s.capture.is_none() && s.take.is_none());
}

#[test]
fn fake_arming_monitor_toggle_and_owner_disconnect_are_session_only() {
    let (_dir, mut s, count) = fixture();
    configure(&mut s);
    s.allow_audio_input(true);
    let revision = s.doc.revision;
    let list = call(&mut s, json!({"op":"list_audio_devices"}), "mcp");
    assert_eq!(list["result"]["inputs"][0]["id"], "mic");
    for (key, bad) in [("input", "changed"), ("track", "missing")] {
        let mut args = arm(false);
        args[key] = json!(bad);
        assert_eq!(call(&mut s, args, "gui")["code"], "invalid");
    }
    assert_eq!(count.load(Relaxed), 0);
    assert_eq!(
        call(&mut s, arm(false), "gui")["result"]["armed_track"],
        "keys"
    );
    assert!(s.audio.is_none());
    assert_eq!(s.state.devices.input.as_ref().unwrap().route, [3, 4]);
    let _independent_reader = s.capture.as_mut().unwrap().feeds[1].subscribe(128);
    s.audio = Some(Audio::input_only());
    for enabled in [true, true, false, true] {
        let result = call(&mut s, arm(enabled), "gui");
        assert_eq!(result["result"]["monitoring"], enabled, "{result}");
    }
    let mut second = arm(false);
    second["track"] = json!("pad");
    assert_eq!(call(&mut s, second, "client")["code"], "busy");
    s.capture.as_mut().unwrap().feeds[1].unsubscribe();
    s.disconnect(1);
    assert!(s.state.devices.monitoring);
    s.disconnect(7);
    assert!(s.capture.is_none() && !s.state.devices.monitoring);
    assert_eq!(s.doc.revision, revision);
    assert!(s.undo.is_empty() && s.redo.is_empty());
    assert_eq!(count.load(Relaxed), 1);
}

#[test]
fn refused_input_and_reconfiguration_leave_no_stale_arm() {
    let (_dir, mut s, count) = fixture();
    configure(&mut s);
    s.allow_audio_input(true);
    s.provider = Box::new(Fake {
        opens: count,
        fault: Fault::RefusedInput,
    });
    assert_eq!(call(&mut s, arm(false), "cli")["code"], "audio");
    assert_eq!(
        s.state.devices.input_error.as_deref(),
        Some("Input refused")
    );
    assert!(s.capture.is_none() && s.state.devices.armed_track.is_none());
    s.provider = Box::new(Fake::default());
    assert_eq!(call(&mut s, arm(false), "cli")["ok"], true);
    assert!(s.state.devices.input_error.is_none());
    configure(&mut s);
    assert!(s.capture.is_some());
    s.configure_audio(AudioSettings::default()).unwrap();
    assert!(s.capture.is_none() && s.state.devices.input.is_none());
    assert_eq!(
        call(
            &mut s,
            json!({"op":"set_audio_input","armed":false,"monitor":true}),
            "cli"
        )["code"],
        "invalid"
    );
}

#[test]
fn incompatible_rates_never_enable_monitoring_or_leak_a_new_arm() {
    let (_dir, mut s, _) = fixture();
    configure(&mut s);
    s.allow_audio_input(true);
    let mut config = s.state.devices.settings.clone();
    config.sample_rate = Some(44100);
    s.configure_audio(config).unwrap();
    s.audio = Some(Audio::input_only());
    assert_eq!(call(&mut s, arm(true), "cli")["code"], "invalid");
    assert!(s.capture.is_none() && !s.state.devices.monitoring);
    assert_eq!(call(&mut s, arm(false), "cli")["ok"], true);
    assert_eq!(call(&mut s, arm(true), "cli")["code"], "invalid");
    assert!(s.capture.is_some() && !s.state.devices.monitoring);
    assert_eq!(
        call(&mut s, json!({"op":"set_audio_input","armed":false}), "cli")["ok"],
        true
    );
    assert!(s.capture.is_none());
}

#[test]
fn failed_source_and_removed_track_disarm_without_auto_reconnect() {
    let (_dir, mut s, count) = fixture();
    configure(&mut s);
    s.allow_audio_input(true);
    assert_eq!(call(&mut s, arm(false), "cli")["ok"], true);
    s.capture.as_ref().unwrap().simulate_disconnect();
    s.poll_devices();
    assert!(s.state.devices.input_error.is_some());
    assert!(s.capture.is_none() && s.state.devices.armed_track.is_none());
    s.poll_devices();
    assert_eq!(count.load(Relaxed), 1);
    assert_eq!(call(&mut s, arm(false), "cli")["ok"], true);
    let mut project = s.doc.project.clone().unwrap();
    project.tracks.retain(|t| t.id != "keys");
    s.install(project);
    assert!(s.capture.is_none() && s.state.devices.armed_track.is_none());
    assert_eq!(count.load(Relaxed), 2);
}

#[test]
fn catalog_reports_separate_permissions_and_effects() {
    let (_dir, mut s, _) = fixture();
    let capabilities = call(&mut s, json!({"op":"list_capabilities"}), "mcp");
    for (op, grant, undo) in [
        ("list_audio_devices", "devices.read", "none"),
        ("configure_audio", "devices.write", "external"),
        ("set_audio_input", "audio.input", "session"),
    ] {
        let description = call(
            &mut s,
            json!({"op":"describe_action","id":format!("velto.{op}")}),
            "mcp",
        );
        assert_eq!(description["result"]["permissions"], json!([grant]));
        assert_eq!(description["result"]["undo"], undo);
        assert!(
            capabilities["result"]["permissions"]
                .as_array()
                .unwrap()
                .iter()
                .any(|p| p == grant)
        );
    }
}

#[test]
fn scripts_require_invocation_and_input_grants_and_cannot_arm_in_preview() {
    use sha2::{Digest, Sha256};
    use std::time::{Duration, Instant};
    let (dir, mut s, count) = fixture();
    configure(&mut s);
    s.allow_audio_input(true);
    let source = r#"def run(ctx):
    assert "devices" not in ctx.transport
    ctx.actions.invoke("velto.set_audio_input", armed=True, input="mic", track="keys")
"#;
    fs::write(dir.path().join("access.py"), source).unwrap();
    let manifest = dir.path().join("actions.json");
    for (invoke, input, preview, code) in [
        (true, false, false, "denied"),
        (false, true, false, "denied"),
        (true, true, true, "invalid"),
        (true, true, false, ""),
    ] {
        let mut grants = vec!["transport.read", "transport.write"];
        if invoke {
            grants.push("actions.invoke");
        }
        if input {
            grants.push("audio.input");
        }
        let entry = json!({"id":"user.access","name":"Access","description":"Test input permissions",
            "path":"access.py","sha256":format!("{:x}",Sha256::digest(source.as_bytes())),
            "permissions":grants,"timeout_ms":30000});
        fs::write(&manifest, json!({"actions":[entry]}).to_string()).unwrap();
        s.trust_actions(manifest.clone()).unwrap();
        let started = call(
            &mut s,
            json!({"op":"execute_action","id":"user.access","preview":preview}),
            "client",
        );
        assert_eq!(started["ok"], true, "{started}");
        let deadline = Instant::now() + Duration::from_secs(40);
        let job = loop {
            s.poll_automation();
            let reply = call(
                &mut s,
                json!({"op":"get_actions_status","job":started["result"]["job"]}),
                "client",
            );
            let job = &reply["result"]["tasks"][0];
            if job["state"] != "running" {
                break job.clone();
            }
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(25));
        };
        if code.is_empty() {
            assert_eq!(job["devices"]["armed_track"], "keys", "{job}");
            assert_eq!(count.load(Relaxed), 1);
            fs::write(&manifest, r#"{"actions":[]}"#).unwrap();
            s.trust_actions(manifest.clone()).unwrap();
            s.poll_automation();
            assert!(s.capture.is_none());
        } else {
            assert_eq!(job["code"], code, "{job}");
            assert_eq!(count.load(Relaxed), 0);
        }
    }
}
