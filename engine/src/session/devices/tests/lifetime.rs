//! Silent control-path checks. No callback produces or consumes frames.
use super::*;

fn start(s: &mut Session) -> String {
    let request = json!({"op":"audio_recording","action":"start","track":"keys","input":"mic",
        "revision":s.doc.revision,"project_id":s.project().unwrap().id,"beat":0});
    let reply = call(s, request, "cli");
    assert_eq!(reply["ok"], true, "{reply}");
    reply["result"]["take_id"].as_str().unwrap().to_owned()
}

#[test]
fn stream_loss_preserves_selection_and_recovery_until_the_next_take() {
    for cause in ["input", "output", "duplex", "plan"] {
        let (_dir, mut s, opens) = fixture();
        configure(&mut s);
        s.allow_audio_input(true);
        s.allow_audio_recording(true);
        let settings = s.state.devices.settings.clone();
        let revision = s.doc.revision;
        let output = Direction::Output
            .select(&s.provider.list().unwrap(), &settings)
            .unwrap();
        s.audio = Some(Audio::simulated_output(output));
        assert_eq!(call(&mut s, arm(true), "cli")["ok"], true);
        let previous = start(&mut s);
        s.state.playing = true;
        s.state.beat = 2.25;
        s.state.peaks = [0.2, 0.5];
        s.state.track_peaks.push([0.3, 0.1]);
        let input_failed = matches!(cause, "input" | "duplex");
        if input_failed {
            s.capture.as_ref().unwrap().simulate_disconnect();
        }
        if matches!(cause, "output" | "duplex") {
            s.audio.as_ref().unwrap().simulate_disconnect();
        }
        if cause == "plan" {
            // update_audio also closes both streams on a rejected output plan.
            s.state.audio_error = Some("Rejected output plan".into());
            s.close_devices();
        }
        let reply = call(&mut s, json!({"op":"status"}), "cli");
        assert_eq!(reply["result"]["status"]["devices"]["owns_input"], false);
        let state = &s.state.devices;
        assert_eq!(state.settings, settings);
        assert!(state.input_allowed && state.recording_allowed);
        assert_eq!(state.input_error.is_some(), input_failed);
        assert!(state.input.is_none() && state.armed_track.is_none());
        assert!(!state.monitoring && !state.monitoring_shared);
        assert!(s.input_owner.is_none() && s.capture.is_none());
        assert!(s.take.is_none() && state.recording.is_none());
        let notice = state.recording_error.clone().unwrap();
        assert!(
            notice.contains("No complete frames to recover."),
            "{notice}"
        );
        assert_eq!(s.state.beat, 2.25);
        let playing = cause == "input";
        assert_eq!(s.state.playing, playing);
        assert_eq!(s.audio.is_some(), playing);
        assert_eq!(state.output.is_some(), playing);
        assert_eq!(s.state.audio_error.is_some(), !playing);
        assert_eq!(s.realtime_status()["owns_devices"], playing);
        if !playing {
            assert_eq!(s.state.peaks, [0.; 2]);
            assert!(s.state.track_peaks.is_empty());
        }
        s.poll_devices();
        assert_eq!(opens.load(Relaxed), 1);
        assert_eq!(call(&mut s, arm(false), "cli")["ok"], true);
        assert_eq!(opens.load(Relaxed), 2);
        assert!(s.state.devices.input_error.is_none());
        assert_eq!(s.state.devices.recording_error.as_ref(), Some(&notice));
        assert!(s.take.is_none() && !s.state.devices.monitoring);
        assert_ne!(start(&mut s), previous);
        assert!(s.state.devices.recording_error.is_none());
        assert_eq!(s.doc.revision, revision);
        assert!(s.undo.is_empty() && s.redo.is_empty());
    }
}

#[test]
fn stream_loss_keeps_the_written_marker_until_and_after_an_explicit_retry() {
    for loss in ["input", "output", "duplex"] {
        let (dir, mut s, opens) = fixture();
        configure(&mut s);
        s.allow_audio_input(true);
        s.allow_audio_recording(true);
        let revision = s.doc.revision;
        let settings = s.state.devices.settings.clone();
        assert_eq!(call(&mut s, arm(false), "cli")["ok"], true);
        s.connection = Some(7);
        let previous = s.begin_marker_take();
        s.connection = None;
        let path = fs::read_dir(dir.path())
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .find(|path| {
                path.file_name()
                    .unwrap()
                    .to_string_lossy()
                    .contains(&previous)
            })
            .unwrap();
        let marker = fs::read(&path).unwrap();
        assert!(!marker.is_empty());
        if loss != "output" {
            s.capture.as_ref().unwrap().simulate_disconnect();
        }
        if loss != "input" {
            let output = Direction::Output
                .select(&s.provider.list().unwrap(), &settings)
                .unwrap();
            let audio = Audio::simulated_output(output);
            audio.simulate_disconnect();
            s.audio = Some(audio);
        }
        s.poll_devices();
        let notice = s.state.devices.recording_error.clone().unwrap();
        assert!(
            notice.contains("Recover 480 frames") && notice.contains(&previous),
            "{notice}"
        );
        assert!(s.capture.is_none() && s.input_owner.is_none() && s.take.is_none());
        assert_eq!(s.state.devices.input_error.is_some(), loss != "output");
        assert_eq!(s.state.audio_error.is_some(), loss != "input");
        s.poll_devices();
        assert_eq!(opens.load(Relaxed), 1);

        // The provider reports the same display name under a different ID.
        s.provider = Box::new(Fake {
            opens: opens.clone(),
            fault: Fault::ChangedInput,
        });
        assert_eq!(call(&mut s, arm(false), "cli")["code"], "audio");
        assert!(s.capture.is_none() && s.input_owner.is_none());
        assert_eq!(s.state.devices.settings, settings);
        assert_eq!(s.state.devices.recording_error.as_ref(), Some(&notice));
        s.provider = Box::new(Fake {
            opens: opens.clone(),
            ..Default::default()
        });
        assert_eq!(call(&mut s, arm(false), "cli")["ok"], true);
        assert_eq!(opens.load(Relaxed), 3);
        assert!(s.take.is_none() && !s.state.devices.monitoring);
        assert_eq!(s.state.devices.recording_error.as_ref(), Some(&notice));
        s.connection = Some(7);
        let next = s.begin_marker_take();
        assert_ne!(next, previous);
        assert!(s.state.devices.recording_error.is_none());
        s.disarm();
        assert_eq!(fs::read(path).unwrap(), marker);
        assert_eq!(s.doc.revision, revision);
        assert!(s.undo.is_empty() && s.redo.is_empty());
    }
}

#[test]
fn private_retry_rejects_a_changed_input_before_monitoring() {
    let (_dir, mut s, opens) = fixture();
    configure(&mut s);
    let _pipe = connect_desktop(&mut s);
    assert_eq!(desktop(&mut s, arm(false))["ok"], true);
    s.capture.as_ref().unwrap().simulate_disconnect();
    s.poll_devices();
    for request in [arm(false), json!({"op":"set_audio_input","armed":false})] {
        assert_eq!(s.socket_reply(8, "gui", None, request)["code"], "denied");
    }
    assert_eq!(
        s.state.devices.input_error.as_deref(),
        Some(INPUT_DISCONNECTED)
    );
    assert_eq!(opens.load(Relaxed), 1);
    s.provider = Box::new(Fake {
        opens: opens.clone(),
        fault: Fault::ChangedInput,
    });
    // The output hook panics if the mismatched capture reaches monitoring.
    assert_eq!(desktop(&mut s, arm(true))["code"], "audio");
    assert!(s.capture.is_none() && s.audio.is_none() && s.input_owner.is_none());
    assert!(s.state.devices.input.is_none() && !s.state.devices.monitoring);
    assert_eq!(s.realtime_status()["owns_devices"], false);
    assert_eq!(s.state.devices.settings.input.as_deref(), Some("mic"));
    assert!(!s.state.devices.input_allowed && !s.state.devices.recording_allowed);
    s.provider = Box::new(Fake {
        opens: opens.clone(),
        ..Default::default()
    });
    assert_eq!(desktop(&mut s, arm(false))["ok"], true);
    assert_eq!(s.input_owner, Some(7));
    assert_eq!(s.state.devices.input.as_ref().unwrap().route, [3, 4]);
    assert_eq!(opens.load(Relaxed), 3);
}

#[test]
fn rejected_monitor_releases_only_new_streams_and_keeps_the_existing_take() {
    for (fault, code) in [
        (Fault::ExclusiveOutput, "audio"),
        (Fault::DifferentRates, "invalid"),
    ] {
        let (_dir, mut s, opens) = fixture();
        configure(&mut s);
        s.allow_audio_input(true);
        s.allow_audio_recording(true);
        s.provider = Box::new(Fake {
            opens: opens.clone(),
            fault,
        });
        let settings = s.state.devices.settings.clone();
        assert_eq!(call(&mut s, arm(true), "cli")["code"], code);
        assert!(s.audio.is_none() && s.capture.is_none() && s.input_owner.is_none());
        assert_eq!(s.realtime_status()["owns_devices"], false);
        if code == "audio" {
            assert!(s.state.devices.input_error.is_none());
            assert_eq!(
                s.state.audio_error.as_deref(),
                Some("Output in exclusive use")
            );
        }
        assert_eq!(call(&mut s, arm(false), "cli")["ok"], true);
        let take = start(&mut s);
        assert_eq!(call(&mut s, arm(true), "cli")["code"], code);
        assert_eq!(s.input_owner, Some(7));
        assert!(s.capture.is_some() && s.audio.is_none());
        assert!(s.state.devices.output.is_none() && !s.state.devices.monitoring);
        assert_eq!(s.state.devices.settings, settings);
        assert_eq!(s.realtime_status()["owns_devices"], true);
        assert_eq!(s.state.devices.recording.as_ref().unwrap().take_id, take);
        assert_eq!(opens.load(Relaxed), 2);
    }
}

#[cfg(all(target_os = "windows", feature = "asio"))]
#[test]
fn native_refresh_requires_a_direct_idle_desktop_request() {
    let (_dir, mut s, opens) = fixture();
    configure(&mut s);
    let _pipe = connect_desktop(&mut s);
    let list = json!({"op":"list_audio_devices"});
    let warnings = |reply: Value| reply["result"]["warnings"].clone();
    for (source, nonce) in [("gui", None), ("gui", Some(72)), ("cli", Some(71))] {
        let reply = s.socket_reply(8, source, nonce, list.clone());
        assert_eq!(warnings(reply), json!([]));
    }
    let indirect = json!({"op":"execute_action","id":"velto.list_audio_devices"});
    assert!(
        !desktop(&mut s, indirect)
            .to_string()
            .contains("Explicit refresh")
    );
    assert_eq!(
        warnings(desktop(&mut s, list.clone())),
        json!(["Explicit refresh"])
    );
    assert_eq!(s.realtime_status()["owns_devices"], false);
    #[cfg(target_arch = "x86_64")]
    {
        let (_peer_dir, mut peer, _) = fixture();
        peer.set_realtime_mode("realtime").unwrap();
        assert_eq!(warnings(desktop(&mut s, list.clone())), json!([]));
        assert_eq!(desktop(&mut s, arm(false))["code"], "busy");
        assert_eq!(peer.realtime_status()["owns_devices"], true);
    }
    s.set_realtime_mode("background").unwrap();
    assert_eq!(warnings(desktop(&mut s, list.clone())), json!([]));
    s.set_realtime_mode("foreground").unwrap();
    assert_eq!(opens.load(Relaxed), 0);
    assert_eq!(desktop(&mut s, arm(false))["ok"], true);
    assert_eq!(warnings(desktop(&mut s, list)), json!([]));
    assert_eq!(opens.load(Relaxed), 1);
}
