//! No native DLL, audio device, processing request or rendering.
use super::*;
use crate::plugins::host::{Chain, Group, Hosts};
use velto_protocol::plugins::DeclaredIo;

mod launch;
#[cfg(windows)]
mod startup;

pub(super) fn device(id: &str) -> Device {
    Device {
        format: crate::model::plugins::PluginFormat::Vst3,
        buses: Default::default(),
        instance: id.into(),
        class_id: "0123456789ABCDEF0123456789ABCDEF".into(),
        module_id: "module".into(),
        path: "fixture".into(),
        slot: "s".into(),
        position: 0,
        fingerprint: "a".repeat(64),
        state: None,
    }
}

#[cfg(windows)]
pub(super) fn native_stdio_noise() -> io::Result<()> {
    unsafe extern "C" {
        fn _write(fd: i32, bytes: *const u8, len: u32) -> i32;
    }
    // A DLL may use either the process standard handle or the C runtime.
    // Replay the four bytes observed in place of the reply length.
    let bytes = b"## E";
    io::stdout().write_all(bytes)?;
    io::stdout().flush()?;
    // SAFETY: descriptor 1 is stdout and the buffer lives through the call.
    assert_eq!(unsafe { _write(1, bytes.as_ptr(), 4) }, 4);
    Ok(())
}

#[test]
fn headless_workers_reject_editor_claims_even_without_an_open_window() {
    assert!(!Info::default().reports_editor());
    for info in [
        Info {
            editor_supported: true,
            ..Default::default()
        },
        Info {
            editor_open: true,
            ..Default::default()
        },
        Info {
            editor_focused: true,
            ..Default::default()
        },
        Info {
            text_input: true,
            ..Default::default()
        },
        Info {
            keys: vec![crate::plugins::host::Key { epoch: 1, index: 0 }],
            ..Default::default()
        },
    ] {
        assert!(info.reports_editor());
    }
}

#[test]
fn client_measurements_require_an_approved_open_view_and_valid_pixels() {
    use velto_protocol::editor_surface::{EditorMetrics, ScaleStatus};
    let metrics = EditorMetrics {
        width: 1252,
        height: 730,
        dpi: 144,
        scale: 1.25,
        scale_status: ScaleStatus::Unsupported,
    };
    let mut info = Info {
        editor_supported: true,
        editor_open: true,
        editor_metrics: Some(metrics),
        ..Default::default()
    };
    assert!(
        Info {
            editor_metrics: Some(metrics),
            ..Default::default()
        }
        .reports_editor()
    );
    let mut wire = Vec::new();
    write_frame(&mut wire, &info).unwrap();
    let reply: Info = read_frame(&mut wire.as_slice()).unwrap();
    assert_eq!(reply.editor_metrics, Some(metrics));
    assert!(reply.valid_editor_metrics(true));
    assert!(!reply.valid_editor_metrics(false));
    info.editor_open = false;
    assert!(!info.valid_editor_metrics(true));
    info.editor_open = true;
    info.editor_supported = false;
    assert!(!info.valid_editor_metrics(true));
    info.editor_supported = true;
    info.editor_metrics.as_mut().unwrap().width = u32::MAX;
    assert!(!info.valid_editor_metrics(true));
}

#[test]
fn embedded_editor_waits_for_visible_placement_and_can_restore_before_it() {
    use super::super::worker::Rack;
    use crate::model::plugins::PluginFormat;
    use velto_protocol::editor_surface::EditorSurface;
    let visible: EditorSurface = serde_json::from_value(serde_json::json!({
        "x": 12, "y": 30, "width": 500, "height": 300, "visible": true, "scale": 1.0, "stream":{"nonce":vec![1;16],"width":640,"height":480}
    }))
    .unwrap();
    let mut offline = Rack::new(&[device("fx")], vec![None], 48000, true).unwrap();
    assert!(!offline.editor(0, "open_embedded"));
    assert!(offline.inspect().unwrap()[0].editor_metrics.is_none());
    for (format, class_id) in [
        (PluginFormat::Vst2, "FEED0042"),
        (PluginFormat::Clap, "org.example.editor"),
        (PluginFormat::Vst3, "0123456789ABCDEF0123456789ABCDEF"),
    ] {
        let mut fx = device("fx");
        fx.format = format;
        fx.class_id = class_id.into();
        let mut rack = Rack::new(&[fx, device("other")], vec![None, None], 48000, false).unwrap();
        assert!(rack.editor(0, "open_embedded"));
        assert!(rack.editor(1, "open"));
        assert!(rack.editor(1, "focus"));
        let info = &rack.inspect().unwrap()[0];
        assert!(info.editor_open && !info.editor_focused);
        assert!(info.editor_metrics.is_some_and(|m| m.is_valid()));
        assert!(!rack.editor(0, "focus"));
        assert!(!rack.editor(0, "open"));
        assert!(rack.place_editor(0, 0, None).is_err());
        assert!(
            rack.place_editor(
                0,
                42,
                Some(EditorSurface {
                    width: 0,
                    ..visible
                })
            )
            .is_err()
        );
        rack.place_editor(
            0,
            42,
            Some(EditorSurface {
                visible: false,
                ..visible
            }),
        )
        .unwrap();
        assert_eq!(rack.fixture_placement(0), None);
        assert!(!rack.editor(0, "focus"));
        rack.place_editor(0, 42, Some(visible)).unwrap();
        assert_eq!(rack.fixture_placement(0), Some((42, visible)));
        assert!(rack.editor(0, "focus"));
        assert!(rack.editor(0, "close"));
        assert!(rack.editor(0, "open_embedded"));
        rack.place_editor(0, 42, None).unwrap();
        assert!(rack.editor(0, "focus"));
        assert!(rack.editor(0, "close"));
        assert!(rack.editor(0, "open_embedded"));
        assert!(rack.editor(0, "close"));
        assert!(rack.place_editor(0, 42, Some(visible)).is_err());
        let infos = rack.inspect().unwrap();
        assert!(!infos[0].editor_open && infos[0].editor_metrics.is_none());
        assert!(infos[1].editor_open && infos[1].editor_focused);
        assert!(rack.editor(0, "open"));
        assert!(rack.editor(0, "focus"));
    }
}

#[test]
fn placement_batch_checks_all_targets_before_touching_a_fixture_window() {
    use super::super::worker::Rack;
    use velto_protocol::editor_surface::EditorSurface;
    let mut rack = Rack::new(
        &[device("fx"), device("other")],
        vec![None, None],
        48000,
        false,
    )
    .unwrap();
    assert!(rack.editor(0, "open"));
    assert!(rack.editor(0, "focus"));
    let area = EditorSurface {
        x: 10,
        y: 20,
        width: 300,
        height: 200,
        visible: true,
        scroll_x: 165,
        scroll_y: 42,
        occlusions: Default::default(),
        stream: Some(velto_protocol::editor_surface::EditorStream {
            nonce: [1; 16],
            width: 800,
            height: 600,
        }),
        scale: 1.25,
    };
    let update = |index| Update {
        index,
        desktop_pid: 42,
        surface: Some(area),
    };
    let mut failures = [false; 2];
    for invalid in [
        update(0),
        update(2),
        Update {
            desktop_pid: 0,
            ..update(1)
        },
        Update {
            surface: Some(EditorSurface {
                stream: None,
                ..area
            }),
            ..update(1)
        },
        Update {
            surface: Some(EditorSurface { width: 0, ..area }),
            ..update(1)
        },
    ] {
        assert!(
            apply_placements(&mut rack, vec![update(0), invalid], &mut failures, false).is_err()
        );
        assert_eq!(rack.fixture_placement(0), None);
    }
    assert!(apply_placements(&mut rack, vec![update(0)], &mut failures, true).is_err());
    assert_eq!(rack.fixture_placement(0), None);

    // The second view was dismissed. It cannot prevent the first view moving.
    assert!(rack.editor(1, "open"));
    assert!(rack.editor(1, "dismiss"));
    let mut wire = Vec::new();
    write_frame(&mut wire, &Call::PlaceEditors(vec![update(0), update(1)])).unwrap();
    let Call::PlaceEditors(batch) = read_frame(&mut wire.as_slice()).unwrap() else {
        panic!()
    };
    apply_placements(&mut rack, batch, &mut failures, false).unwrap();
    assert_eq!(take_placement_failures(&mut failures), [1]);
    assert_eq!(rack.fixture_placement(0), Some((42, area)));
    assert_eq!(rack.fixture_placement(1), None);
    for surface in [
        Some(EditorSurface {
            visible: false,
            ..area
        }),
        None,
    ] {
        let change = Update {
            surface,
            ..update(0)
        };
        apply_placements(&mut rack, vec![change], &mut failures, false).unwrap();
        assert!(take_placement_failures(&mut failures).is_empty());
        assert_eq!(rack.fixture_placement(0), surface.map(|s| (42, s)));
        let infos = rack.inspect().unwrap();
        assert!(infos[0].editor_open && infos[0].editor_focused);
        assert!(!infos[1].editor_open);
    }
}

#[test]
fn pump_fallback_survives_idle_ticks_and_unrelated_placements() {
    use super::super::worker::Rack;
    use velto_protocol::editor_surface::EditorSurface;
    let mut rack = Rack::new(
        &[device("fx"), device("other")],
        vec![None, None],
        48000,
        false,
    )
    .unwrap();
    let update = |index| Update {
        index,
        desktop_pid: 42,
        surface: Some(EditorSurface {
            x: 0,
            y: 0,
            width: 300,
            height: 200,
            visible: true,
            scroll_x: 0,
            scroll_y: 0,
            occlusions: Default::default(),
            stream: Some(velto_protocol::editor_surface::EditorStream {
                nonce: [1; 16],
                width: 800,
                height: 600,
            }),
            scale: 1.0,
        }),
    };
    let mut failures = [false; 2];
    for index in 0..2 {
        assert!(rack.editor(index, "open"));
    }
    apply_placements(&mut rack, vec![update(0), update(1)], &mut failures, false).unwrap();
    rack.lose_surface(1);
    rack.pump(&mut failures);
    rack.pump(&mut failures);
    assert_eq!(rack.fixture_placement(1), None);
    assert!(rack.inspect().unwrap()[1].editor_open);
    assert_eq!(take_placement_failures(&mut failures), [1]);
    assert!(take_placement_failures(&mut failures).is_empty());

    // Both frames fall back before the next call. Only the second recovers.
    apply_placements(&mut rack, vec![update(1)], &mut failures, false).unwrap();
    rack.lose_surface(1);
    rack.pump(&mut failures);
    rack.lose_surface(0);
    rack.pump(&mut failures);
    apply_placements(&mut rack, vec![update(1)], &mut failures, false).unwrap();
    assert_eq!(take_placement_failures(&mut failures), [0]);
    assert!(rack.fixture_placement(1).is_some());
}

fn start() -> (tempfile::TempDir, Worker) {
    let dir = tempfile::tempdir().unwrap();
    let worker = start_beside(&dir.path().join("silent.velto"));
    (dir, worker)
}

fn start_beside(path: &std::path::Path) -> Worker {
    let mut worker = Worker::start(7, 48000, &[device("fx")], Store::beside(path)).unwrap();
    assert!(worker.wait().unwrap());
    worker
}

impl Hosts {
    pub(crate) fn silent_frame(&mut self, project: &std::path::Path) {
        let worker = start_beside(project);
        self.groups.push(Group {
            generation: 7,
            rate: 48000,
            chain: Chain {
                track: "keys".into(),
                devices: vec![device("fx")],
            },
            worker,
        });
        self.editor("fx", 7, "open").unwrap();
        self.editor("fx", 7, "focus").unwrap();
    }

    pub(crate) fn simulate_match(&mut self, epoch: u64) {
        let worker = &mut self.groups[0].worker;
        assert!(worker.bindings.is_some());
        worker.infos[0]
            .keys
            .push(super::super::Key { epoch, index: 0 });
    }
}

#[test]
fn stereo_bus_metadata_rejects_old_or_mismatched_transport() {
    let mut fx = device("fx");
    let base = transport_layout(std::slice::from_ref(&fx)).unwrap().bytes();
    fx.buses.inputs = vec![31];
    fx.buses.outputs = vec![1, 63];
    let wire = serde_json::to_value(&fx.buses).unwrap();
    assert_eq!(
        wire,
        serde_json::json!({"inputs": [31], "outputs": [1, 63]})
    );
    assert_eq!(
        serde_json::from_value::<super::super::Buses>(wire).unwrap(),
        fx.buses
    );
    let devices = std::slice::from_ref(&fx);
    let bytes = transport_layout(devices).unwrap().bytes();
    assert_ne!(bytes, base);
    assert!(check_transport(VERSION, bytes, devices).is_ok());
    assert_eq!(VERSION, 23);
    // IPC 22 has no independent processor reset request in the header.
    assert!(check_transport(22, bytes, devices).is_err());
    // IPC 21 had the same mapping size but a different interpretation of Note.
    assert!(check_transport(21, bytes, devices).is_err());
    assert!(check_transport(VERSION + 1, bytes, devices).is_err());
    for wrong in [base, bytes - 1, bytes + 1, u32::MAX] {
        assert!(check_transport(VERSION, wrong, devices).is_err());
    }
    assert!(transport_layout(&[]).is_err());
    assert!(transport_layout(&[device("other"), fx.clone()]).is_err());
    assert!(transport_layout(&[fx.clone(), device("other")]).is_err());
    fx.buses = Default::default();
    assert_eq!(
        transport_layout(&[fx, device("other")]).unwrap().bytes(),
        base
    );
}

#[test]
fn stereo_bus_metadata_rejects_invalid_lists_and_over_budget_routes() {
    use super::super::{Buses, shared::STAGES};
    let plain = Buses::default();
    assert!(!plain.valid(0));
    assert!(plain.valid(STAGES));
    assert!(!plain.valid(STAGES + 1));
    for list in [vec![0], vec![0, 63], vec![31, 31], vec![63, 31]] {
        for (inputs, outputs) in [(list.clone(), vec![]), (vec![], list)] {
            let invalid = Buses { inputs, outputs };
            assert!(!invalid.valid(1));
            assert!(invalid.check("fx", 64, 64).is_err());
        }
    }
    let mut fx = device("fx");
    fx.buses.outputs = (1..=256).collect();
    assert!(!fx.buses.valid(1));
    assert!(fx.buses.check("fx", 1, 257).unwrap_err().contains("64 MiB"));
    assert!(transport_layout(&[fx]).unwrap_err().contains("64 MiB"));
}

#[test]
fn stereo_bus_metadata_validates_each_direction_and_format() {
    for format in [PluginFormat::Vst3, PluginFormat::Clap] {
        let mut fx = device("fx");
        fx.format = format;
        fx.buses.inputs = vec![3, 31];
        fx.buses.outputs = vec![63];
        assert!(fx.buses.valid(1));
        assert!(!fx.buses.valid(2));
        let mut info = Info {
            audio_inputs: 32,
            audio_outputs: 64,
            ..Default::default()
        };
        info.check_layout(&fx).unwrap();
        let mut changed = info.clone();
        changed.audio_outputs += 1;
        changed.check_layout(&fx).unwrap();
        assert!(!info.accepts_update(&changed));
        changed = info.clone();
        changed.plugin_version = Some("different".into());
        assert!(!info.accepts_update(&changed));
        info.audio_inputs = 31;
        assert!(info.check_layout(&fx).unwrap_err().contains("input 31"));
        info.audio_inputs = 32;
        info.audio_outputs = 63;
        assert!(info.check_layout(&fx).unwrap_err().contains("output 63"));
        info.audio_outputs = 64;
        info.audio_inputs = 0;
        info.instrument = true;
        assert!(info.check_layout(&fx).is_err());
        fx.buses.inputs.clear();
        info.check_layout(&fx).unwrap();
        info.instrument = false;
        assert!(info.check_layout(&fx).is_err());
        info.audio_inputs = 1;
        info.declared_io = Some(DeclaredIo {
            inputs: 2,
            outputs: 128,
        });
        assert!(info.check_layout(&fx).is_err());
        info.declared_io = None;
        let row = info.listing(&fx, false, &AutoSave::default());
        assert_eq!(row.get("declared_io"), Some(&serde_json::Value::Null));
        info.audio_outputs = 0;
        assert!(info.check_layout(&fx).unwrap_err().contains("declaration"));
    }
    let invalid = Info {
        audio_inputs: u32::MAX,
        audio_outputs: u32::MAX,
        ..Default::default()
    };
    assert!(invalid.check_layout(&device("fx")).is_err());
}

fn vst2_device() -> Device {
    Device {
        format: PluginFormat::Vst2,
        class_id: "FEED0042".into(),
        ..device("multi")
    }
}

#[test]
fn vst2_ipc_requires_raw_channels_matching_buses_and_active_ports() {
    let mut d = vst2_device();
    let mut info = Info {
        audio_inputs: 1,
        audio_outputs: 1,
        ..Default::default()
    };
    assert!(info.check_layout(&d).is_err());
    for (inputs, outputs) in [(-1, 2), (17, 2), (2, 0), (2, 35), (3, 2), (2, 3)] {
        info.declared_io = Some(DeclaredIo { inputs, outputs });
        assert!(info.check_layout(&d).is_err());
    }
    for (inputs, outputs, instrument, buses) in [
        (0, 1, true, (0, 1)),
        (1, 1, false, (1, 1)),
        (2, 2, true, (1, 1)),
        (3, 5, false, (2, 3)),
        (7, 31, true, (4, 16)),
        (8, 32, false, (4, 16)),
        (16, 8, false, (8, 4)),
        (0, 34, true, (0, 17)),
        (15, 33, true, (8, 17)),
        (16, 34, false, (8, 17)),
        (63, 127, true, (32, 64)),
        (127, 63, false, (64, 32)),
        (128, 128, false, (64, 64)),
    ] {
        info.declared_io = Some(DeclaredIo { inputs, outputs });
        info.instrument = instrument;
        (info.audio_inputs, info.audio_outputs) = buses;
        info.check_layout(&d).unwrap();
        for (inputs, outputs, valid) in [
            (vec![1], vec![], buses.0 > 1),
            (vec![], vec![1], buses.1 > 1),
            (vec![3], vec![15], buses.0 > 3 && buses.1 > 15),
            (vec![7], vec![16], buses.0 > 7 && buses.1 > 16),
            (vec![31], vec![63], buses.0 > 31 && buses.1 > 63),
            (vec![63], vec![31], buses.0 > 63 && buses.1 > 31),
            (vec![buses.0], vec![], false),
            (vec![], vec![buses.1], false),
        ] {
            d.buses = super::super::Buses { inputs, outputs };
            assert_eq!(info.check_layout(&d).is_ok(), valid);
        }
        d.buses = Default::default();
    }
    d.position = 1;
    info.instrument = true;
    assert!(info.check_layout(&d).is_err());
}

#[test]
fn vst2_ipc_preserves_the_worker_declaration_on_restore_and_status_updates() {
    use super::super::worker::Rack;
    let mut d = vst2_device();
    d.buses.inputs = vec![3];
    d.buses.outputs = vec![15];
    let devices = std::slice::from_ref(&d);
    let mut rack = Rack::new(devices, vec![None], 48000, false).unwrap();
    let mut bindings = Binding::probe(&mut rack, devices).unwrap();
    let original = rack.inspect().unwrap().remove(0);
    original.check_layout(&d).unwrap();
    let state = Snapshot {
        component: vec![42],
        controller: None,
    };
    let reference = StateRef::capture(&d.plugin_id(), 1, &state).unwrap();
    let foreign = StateRef::capture("vst2_FEED0043", 1, &state).unwrap();
    assert!(
        bindings[0]
            .restore(
                &mut rack,
                0,
                &d.instance,
                None,
                Some(foreign),
                Some(state.clone())
            )
            .is_err()
    );
    bindings[0]
        .restore(
            &mut rack,
            0,
            &d.instance,
            None,
            Some(reference.clone()),
            Some(state),
        )
        .unwrap();
    bindings[0]
        .restore(&mut rack, 0, &d.instance, Some(reference), None, None)
        .unwrap();
    let mut wire = vec![];
    write_frame(&mut wire, &rack.inspect().unwrap()[0]).unwrap();
    let reply: Info = read_frame(&mut wire.as_slice()).unwrap();
    reply.check_layout(&d).unwrap();
    assert!(original.accepts_update(&reply));
    let row = reply.listing(&d, false, &AutoSave::default());
    assert_eq!(
        row["declared_io"],
        serde_json::json!({"inputs":7,"outputs":31})
    );
    assert_eq!(row["audio_inputs"], 4);
    assert_eq!(row["audio_outputs"], 16);
    for (inputs, outputs) in [(8, 31), (7, 32)] {
        let changed = Info {
            declared_io: Some(DeclaredIo { inputs, outputs }),
            ..reply.clone()
        };
        changed.check_layout(&d).unwrap();
        assert!(!original.accepts_update(&changed));
    }
    let changed = Info {
        instrument: true,
        ..reply
    };
    changed.check_layout(&d).unwrap();
    assert!(!original.accepts_update(&changed));
}

#[test]
fn changed_bus_counts_are_rejected_after_start() {
    let (_dir, mut worker) = start();
    worker.send(Call::Idle(None), DEADLINE).unwrap();
    let mut infos = worker.infos.clone();
    infos[0].initial = None;
    infos[0].audio_outputs = 3;
    assert!(
        worker
            .accept((
                worker.token.clone(),
                Ok(Response {
                    ara: None,
                    editor_error: None,
                    capture_error: None,
                    release_error: None,
                    placement_failures: vec![],
                    mapped: None,
                    infos,
                    accepted: true,
                    gesture: None
                })
            ))
            .is_err()
    );
}

#[test]
fn silent_child_negotiates_scope_status_and_editor_lifetimes() {
    let (_dir, mut worker) = start();
    assert_eq!(worker.token.seq, 1);
    worker.send(Call::Idle(None), DEADLINE).unwrap();
    assert!(worker.wait().unwrap());
    assert_eq!(worker.infos[0].latency_frames, 17);
    let mapping = worker.map.clone();
    let mut hosts = Hosts::default();
    hosts.groups.push(Group {
        generation: 7,
        rate: 48000,
        chain: Chain {
            track: "keys".into(),
            devices: vec![device("fx")],
        },
        worker,
    });
    assert!(hosts.contains("fx", 7));
    assert!(hosts.editor("fx", 6, "open").is_err());
    assert!(hosts.editor("wrong", 7, "open").is_err());
    assert!(hosts.editor("fx", 7, "focus").is_err());
    hosts.editor("fx", 7, "open").unwrap();
    hosts.editor("fx", 7, "focus").unwrap();
    hosts.bind_editor("fx", 7, 9, vec![[1, 2, 0, 0, 0, 0, 0, 0]]);
    let worker = &mut hosts.groups[0].worker;
    worker
        .send(Call::Idle(worker.bindings.clone()), DEADLINE)
        .unwrap();
    assert!(worker.wait().unwrap());
    assert!(hosts.editor_keys("fx", 7).is_none());
    let status = hosts.list(53);
    let group = &status["hosts"][0];
    assert_eq!(group["sample_rate"], 48_000);
    assert_eq!(group["instances"][0]["latency_frames"], 17);
    assert_eq!(group["pipeline_frames"], 512);
    assert_eq!(group["latency_frames"], 512 + 17);
    assert_eq!(group["instances"][0]["editor_open"], true);
    assert_eq!(group["instances"][0]["editor_focused"], true);
    assert!(group["instances"][0].get("keys").is_none());
    assert_eq!(hosts.editor_keys("fx", 6), None);
    hosts.editor("fx", 7, "close").unwrap();
    assert!(hosts.stop("fx", Some(6)).is_err());
    hosts.stop("fx", Some(7)).unwrap();
    assert!(!mapping.healthy());
    assert!(!hosts.contains("fx", 7));
}

#[test]
fn loading_and_opening_have_long_deadlines_but_idle_and_stalled_controls_are_bounded() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::beside(&dir.path().join("silent.velto"));
    let mut w = Worker::start(7, 48000, &[device("fx")], store).unwrap();
    assert!(w.deadline.unwrap() > Instant::now() + Duration::from_secs(90));
    assert!(w.wait().unwrap());
    w.send(Call::Idle(None), DEADLINE).unwrap();
    assert!(!w.can_open());
    assert!(w.deadline.unwrap() <= Instant::now() + Duration::from_secs(2));
    assert!(w.wait().unwrap());
    w.editor(0, "slow_editor").unwrap();
    w.begin_open(0, false).unwrap();
    assert!(w.deadline.unwrap() > Instant::now() + Duration::from_secs(90));
    assert!(!w.can_open());
    assert!(!w.ready_to_capture().unwrap());
    assert!(!w.approved_views[0]);
    w.deadline = Some(Instant::now());
    assert!(w.poll().unwrap_err().contains("editor timed out"));
}

#[test]
fn stalled_pipe_retires_mapping_and_fresh_worker_uses_another_scope() {
    let (_dir, mut worker) = start();
    let scope = worker.token.scope.clone();
    let map = worker.map.clone();
    worker.send(Call::Stall, Duration::from_millis(60)).unwrap();
    assert!(worker.wait().is_err());
    drop(worker);
    assert!(!map.healthy());
    let (_other, new) = start();
    assert_ne!(scope, new.token.scope);
}

#[test]
fn worker_exit_and_stale_generation_cannot_complete_an_idle_call() {
    let (_dir, mut worker) = start();
    let stale = Token {
        generation: 6,
        ..worker.token.clone()
    };
    worker.send(Call::Exit, DEADLINE).unwrap();
    let reply = Ok(Response {
        ara: None,
        editor_error: None,
        capture_error: None,
        release_error: None,
        placement_failures: vec![],
        mapped: None,
        infos: vec![Info::default()],
        accepted: true,
        gesture: None,
    });
    assert!(worker.accept((stale, reply)).is_err());
    assert!(worker.wait().is_err());
    let mapping = worker.map.clone();
    drop(worker);
    assert!(!mapping.healthy());
}

mod worker_recovery {
    use super::*;
    use crate::plugins::host::{Approval, Diagnostic, Index, LocalDecision, tests::fixture};

    fn group(generation: u64, chain: Chain, dir: &tempfile::TempDir) -> Group {
        let store = Store::beside(&dir.path().join("silent.velto"));
        let mut worker = Worker::start(generation, 48000, &chain.devices, store).unwrap();
        assert!(worker.wait().unwrap());
        Group {
            generation,
            chain,
            rate: 48000,
            worker,
        }
    }

    fn queue_error(worker: &mut Worker, generation: u64, error: &str) {
        let token = Token {
            generation,
            ..worker.token.clone()
        };
        let (tx, rx) = mpsc::channel();
        worker.rx = rx;
        worker.deadline = Some(Instant::now() + DEADLINE);
        assert!(tx.send((token, Err(error.into()))).is_ok());
    }

    #[test]
    fn stale_wire_error_reports_the_token_mismatch_without_the_payload() {
        let (_dir, mut worker) = start();
        let token = worker.token.clone();
        worker.send(Call::Stale, DEADLINE).unwrap();
        assert_eq!(
            worker.wait().unwrap_err(),
            "Plugin control transfer failed: Unexpected plugin response token"
        );
        assert_eq!(worker.token, token);
        assert!(worker.gesture.is_none() && !worker.approved_views.contains(&true));
    }

    #[test]
    fn invalid_frame_reports_its_location_without_quoting_private_data() {
        let mut frame = vec![];
        write_frame(&mut frame, &"private worker content").unwrap();
        let Err(error) = read_frame::<Wire>(&mut frame.as_slice()) else {
            panic!("Accepted a string instead of a reply");
        };
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        assert!(error.to_string().contains("line 1, column"));
        assert!(!error.to_string().contains("private worker content"));
    }

    #[test]
    fn delayed_exit_keeps_the_whole_group_visible_without_blocking_a_peer() {
        let (project, manager) = fixture();
        let index = Index::new();
        let dir = tempfile::tempdir().unwrap();
        let mut hosts = Hosts::default();
        for (generation, id, isolated) in [(7, "one", true), (8, "two", false)] {
            let chain = hosts
                .resolve(&project, &index, &manager, id, isolated)
                .unwrap();
            let mut g = group(generation, chain, &dir);
            g.worker = g.worker.track_exits(&hosts.retiring);
            hosts.groups.push(g);
        }
        let (defer, receipt) = mpsc::channel();
        let stalled = &mut hosts.groups[1].worker;
        let map = stalled.map.clone();
        stalled.defer_exit = Some(defer);
        stalled.send(Call::Stall, DEADLINE).unwrap();
        let start = Instant::now();
        assert!(!hosts.stop("two", Some(8)).unwrap());
        assert!(start.elapsed() < DEADLINE);
        assert!(!map.healthy() && !hosts.busy());
        assert!(!hosts.stop("three", Some(8)).unwrap());
        assert!(hosts.stop("two", Some(7)).is_err());
        let status = hosts.list(5);
        assert_eq!(status["hosts"][0]["generation"], 7);
        assert_eq!(
            status["stopping"],
            serde_json::json!([
                {"generation": 8, "instances": ["two", "three"]}
            ])
        );
        hosts.groups[0].worker.verify().unwrap();
        assert!(hosts.pending_exit_reason().unwrap().contains("stage=exit"));
        hosts.clear();
        assert!(hosts.has_live_groups() && hosts.needs_idle_check());
        assert!(
            hosts
                .resolve(&project, &index, &manager, "three", true)
                .is_err()
        );
        let adjacent = hosts
            .resolve(&project, &index, &manager, "one", false)
            .unwrap();
        assert_eq!(adjacent.devices.len(), 1);
        receipt
            .recv_timeout(Duration::from_secs(10))
            .unwrap()
            .send(())
            .unwrap();
        assert!(!hosts.has_live_groups());
        assert!(
            hosts
                .resolve(&project, &index, &manager, "three", true)
                .is_ok()
        );
    }

    #[test]
    fn delayed_exit_keeps_the_original_failure_and_defers_restart() {
        let (project, manager) = fixture();
        let index = Index::new();
        let dir = tempfile::tempdir().unwrap();
        let mut hosts = Hosts::default();
        let chain = hosts
            .resolve(&project, &index, &manager, "one", true)
            .unwrap();
        let mut g = group(7, chain, &dir);
        g.worker = g.worker.track_exits(&hosts.retiring);
        let (defer, receipt) = mpsc::channel();
        g.worker.defer_exit = Some(defer);
        g.worker.send(Call::Stall, Duration::ZERO).unwrap();
        hosts.groups.push(g);
        assert!(hosts.poll(&project));
        let failed = &hosts.list(5)["failed"][0];
        assert!(
            failed["error"]
                .as_str()
                .unwrap()
                .contains("control timeout")
        );
        assert_eq!(failed["restartable"], false);
        let retry = |hosts: &Hosts| {
            hosts.requested_chain(&project, &index, &manager, "one", false, Some(7))
        };
        assert!(retry(&hosts).is_err());
        receipt
            .recv_timeout(Duration::from_secs(10))
            .unwrap()
            .send(())
            .unwrap();
        assert!(retry(&hosts).is_ok());
        let recovered = &hosts.list(5)["failed"][0];
        assert_eq!(recovered["restartable"], true);
        assert_eq!(recovered["error"], failed["error"]);
    }

    #[test]
    fn exit_and_timeout_keep_separate_causes_and_require_new_consent() {
        let (project, manager) = fixture();
        let index = Index::new();
        let dir = tempfile::tempdir().unwrap();
        let mut hosts = Hosts::default();
        for (generation, id) in [(7, "one"), (8, "two")] {
            let chain = hosts.resolve(&project, &index, &manager, id, true).unwrap();
            hosts.groups.push(group(generation, chain, &dir));
        }
        let exited = &mut hosts.groups[0].worker;
        let old_map = exited.map.clone();
        // Exit between requests, with no outstanding reply deadline.
        let exit = (exited.token.clone(), Call::Exit);
        assert!(exited.tx.try_send(exit).is_ok());
        let end = Instant::now() + Duration::from_secs(10);
        while exited.child.as_mut().unwrap().try_wait().unwrap().is_none() {
            assert!(Instant::now() < end);
            thread::sleep(Duration::from_millis(5));
        }
        let stalled = &mut hosts.groups[1].worker;
        let stalled_map = stalled.map.clone();
        stalled.send(Call::Stall, Duration::ZERO).unwrap();
        assert!(hosts.poll(&project));
        assert!(!old_map.healthy() && !stalled_map.healthy());
        assert!(!hosts.busy() && !hosts.has_live_groups());
        assert!(!hosts.poll(&project));
        let list = hosts.list(5);
        let failed = list["failed"].as_array().unwrap();
        assert_eq!(failed.len(), 2);
        for (row, generation, id, reason) in [
            (&failed[0], 7, "one", "exited unexpectedly"),
            (&failed[1], 8, "two", "control timeout"),
        ] {
            assert_eq!(row["generation"], generation);
            assert_eq!(row["instances"], serde_json::json!([id]));
            assert!(row["error"].as_str().unwrap().contains(reason));
            assert_eq!(row["restartable"], true);
            assert_eq!(row["fallback"], "dry");
            assert!(
                hosts
                    .requested_chain(&project, &index, &manager, id, false, None)
                    .is_err()
            );
        }
        assert!(hosts.stop("two", Some(7)).is_err());
        let chain = hosts
            .requested_chain(&project, &index, &manager, "one", false, Some(7))
            .unwrap();
        hosts.approval = Some(Approval {
            generation: 9,
            project_id: project.id.clone(),
            #[cfg(all(windows, target_arch = "x86_64"))]
            warm: None,
            restart: Some(7),
            revision: 5,
            chain,
            isolated: false,
            instance: "one".into(),
            decision: LocalDecision::Prompt(thread::spawn(|| None)),
        });
        let store = Store::beside(&dir.path().join("silent.velto"));
        hosts.launch(
            |revision, id| revision == 5 && id == "one",
            &project,
            &index,
            &manager,
            48000,
            store,
        );
        let denied = hosts.list(5);
        assert_eq!(denied["error_kind"], "approval_denied");
        assert_eq!(denied["failed"], list["failed"]);
        assert!(!hosts.busy() && !hosts.has_live_groups());
    }

    #[test]
    fn synchronous_editor_and_capture_failures_survive_polling_without_losing_a_peer() {
        let (project, manager) = fixture();
        let index = Index::new();
        let dir = tempfile::tempdir().unwrap();
        let mut hosts = Hosts::default();
        for (generation, id) in [(7, "one"), (8, "two"), (9, "three")] {
            let chain = hosts.resolve(&project, &index, &manager, id, true).unwrap();
            hosts.groups.push(group(generation, chain, &dir));
        }
        let healthy = hosts.groups[2].worker.map.clone();
        let editor = "Plugin control transfer failed: Unexpected plugin response token";
        hosts.groups[0].worker.send(Call::Stale, DEADLINE).unwrap();
        assert_eq!(hosts.editor("one", 7, "focus").unwrap_err(), editor);
        let capture = "two: VST3 [stage=inspect reason=io_changed flags=0x0000000A] Bus change.";
        queue_error(&mut hosts.groups[1].worker, 8, capture);
        let result = hosts.capture_state(&project, &index, "two", 8, SaveMode::Manual);
        assert_eq!(result.err().as_deref(), Some(capture));

        hosts.poll(&project);
        hosts.error = None;
        let list = hosts.list(5);
        assert_eq!(list["failed"].as_array().unwrap().len(), 2);
        for (generation, cause) in [(7, editor), (8, capture)] {
            let row = list["failed"]
                .as_array()
                .unwrap()
                .iter()
                .find(|row| row["generation"] == generation)
                .unwrap();
            assert_eq!(row["error"], cause);
            assert_eq!(row["restartable"], true);
        }
        assert!(!list.to_string().contains("Stale payload"));
        assert_eq!(list["diagnostics"][0]["instance"], "two");
        assert_eq!(list["hosts"].as_array().unwrap().len(), 1);
        assert_eq!(
            list["track_load"]["keys"]["host_generations"],
            serde_json::json!([9])
        );
        assert_eq!(
            list["track_load"]["keys"]["host_mapping_bytes"],
            healthy.mapping_bytes()
        );
        assert!(healthy.healthy() && Arc::ptr_eq(&healthy, &hosts.groups[0].worker.map));
    }

    #[test]
    fn state_rollback_keeps_the_failure_only_on_its_own_generation() {
        let (project, manager) = fixture();
        let index = Index::new();
        let dir = tempfile::tempdir().unwrap();
        let mut hosts = Hosts::default();
        for (generation, id) in [(7, "one"), (8, "two")] {
            let chain = hosts.resolve(&project, &index, &manager, id, true).unwrap();
            hosts.groups.push(group(generation, chain, &dir));
        }
        let reason = "two: VST3 [stage=restore reason=exception flags=0x00000000] Restore failed.";
        hosts.retire_states(&[7, 8], &index, reason.into());
        let status = hosts.list(5);
        assert_eq!(status["failed"][0]["generation"], 7);
        assert!(status["failed"][0]["error"].is_null());
        assert_eq!(status["failed"][1]["generation"], 8);
        assert_eq!(status["failed"][1]["error"], reason);
        assert_eq!(status["diagnostics"][0]["generation"], 8);
        assert!(hosts.failed.iter().all(|group| group.has_checkpoint()));
    }

    #[test]
    fn rollback_uses_the_workers_own_control_failure_and_never_blames_a_bystander() {
        let (project, manager) = fixture();
        let index = Index::new();
        let dir = tempfile::tempdir().unwrap();
        let mut hosts = Hosts::default();
        for (generation, id) in [(7, "one"), (8, "two"), (9, "three")] {
            let chain = hosts.resolve(&project, &index, &manager, id, true).unwrap();
            hosts.groups.push(group(generation, chain, &dir));
        }
        let reason = format!("Plugin timeout or broken pipe {}", "…".repeat(2100));
        let failing = &mut hosts.groups[1].worker;
        queue_error(failing, 8, &reason);
        assert_eq!(failing.wait().unwrap_err(), reason);
        hosts.retire_states(&[7, 8], &index, reason.clone());
        hosts.retire_states(&[9], &index, "Project publication failed".into());
        assert_eq!(hosts.failed.len(), 3);
        assert!(hosts.failed[0].error.is_none());
        assert_eq!(
            hosts.failed[1].error,
            Some(reason.chars().take(2048).collect())
        );
        assert!(hosts.failed[2].error.is_none());
    }

    #[test]
    fn first_processor_fault_survives_a_second_fault_and_map_shutdown() {
        let (project, manager) = fixture();
        let dir = tempfile::tempdir().unwrap();
        let mut hosts = Hosts::default();
        let chain = hosts
            .resolve(&project, &Index::new(), &manager, "one", false)
            .unwrap();
        let mut g = group(7, chain, &dir);
        g.worker.map.processor_failed(1);
        g.worker.map.processor_failed(0);
        g.worker.map.fail();
        queue_error(&mut g.worker, 7, "one: Another slot reported an error.");
        hosts.groups.push(g);
        assert!(hosts.poll(&project));
        let status = hosts.list(5);
        assert_eq!(status["diagnostics"][0]["instance"], "two");
        assert_eq!(status["diagnostics"][0]["reason"], "processing_failed");
        assert!(
            status["failed"][0]["error"]
                .as_str()
                .unwrap()
                .starts_with("two: VST3 ")
        );
    }

    #[test]
    fn stale_restart_error_cannot_replace_the_original_fault_or_checkpoint() {
        let (project, manager) = fixture();
        let index = Index::new();
        let dir = tempfile::tempdir().unwrap();
        let mut hosts = Hosts::default();
        let chain = hosts
            .resolve(&project, &index, &manager, "two", false)
            .unwrap();
        let mut old = group(7, chain, &dir);
        let original = "two: VST3 [stage=inspect reason=io_changed flags=0x0000000A] Bus change.";
        let checkpoint = old.worker.infos[1].initial.clone().unwrap().bytes.unwrap();
        queue_error(&mut old.worker, 7, original);
        hosts.groups.push(old);
        assert!(hosts.poll(&project));
        let before = hosts.list(5);
        assert_eq!(before["failed"][0]["error"], original);
        assert_eq!(before["diagnostics"][0]["instance"], "two");
        assert_eq!(before["diagnostics"][0]["flags"], 10);
        let chain = hosts
            .requested_chain(&project, &index, &manager, "two", false, Some(7))
            .unwrap();
        hosts.approval = Some(Approval {
            generation: 9,
            project_id: project.id.clone(),
            #[cfg(all(windows, target_arch = "x86_64"))]
            warm: None,
            restart: Some(7),
            revision: 5,
            chain,
            isolated: false,
            instance: "two".into(),
            decision: LocalDecision::TrustedDesktop(Some(crate::plugins::trust::Permit::once())),
        });
        let store = Store::beside(&dir.path().join("silent.velto"));
        hosts.launch(
            |revision, id| revision == 5 && id == "two",
            &project,
            &index,
            &manager,
            48000,
            store,
        );
        let replacement = &mut hosts.groups[0].worker;
        assert_ne!(replacement.token.generation, 7);
        let stale = "one: VST3 [stage=create reason=exception flags=0x00000000] Stale.";
        queue_error(replacement, 7, stale);
        assert!(hosts.poll(&project));
        let after = hosts.list(5);
        assert_eq!(after["failed"], before["failed"]);
        assert_eq!(after["error_kind"], "startup_failed");
        assert_eq!(after["error"], "Expired or stale plugin reply");
        assert!(!after.to_string().contains("Stale."));
        let retained = hosts.failed[0].initial[1].as_ref().unwrap();
        assert!(Arc::ptr_eq(&checkpoint, retained.bytes.as_ref().unwrap()));
        assert!(!hosts.has_live_groups() && !hosts.busy());
    }

    #[test]
    fn latched_processor_owns_the_fault_even_when_another_slot_reports_first() {
        let (project, manager) = fixture();
        let dir = tempfile::tempdir().unwrap();
        let chain = Hosts::default()
            .resolve(&project, &Index::new(), &manager, "one", false)
            .unwrap();
        let Group {
            chain, mut worker, ..
        } = group(7, chain, &dir);
        let other = "one: VST3 [stage=inspect reason=io_changed flags=0x0000000A] Bus change.";
        queue_error(&mut worker, 7, other);
        let error = worker.poll_fault(1).unwrap_err();
        let row = serde_json::to_value(Diagnostic::parse(&chain, 7, &error).unwrap()).unwrap();
        assert_eq!(row["instance"], "two");
        assert_eq!(row["reason"], "processing_failed");
        assert_eq!(row["flags"], 0);
        assert!(row["message"].as_str().unwrap().contains(other));

        let own = "two: VST3 [stage=process reason=exception flags=0x00000001] Failed.";
        queue_error(&mut worker, 7, own);
        assert_eq!(worker.poll_fault(1).unwrap_err(), own);
        let fallback = processing_error(&chain.devices, 1);
        queue_error(&mut worker, 6, own);
        assert_eq!(worker.poll_fault(1).unwrap_err(), fallback);
        queue_error(&mut worker, 7, own);
        worker.deadline = Some(Instant::now());
        assert_eq!(worker.poll_fault(1).unwrap_err(), fallback);
        assert_eq!(worker.token.seq, 1);
        assert!(worker.gesture.is_none() && !worker.approved_views.contains(&true));
    }
}

#[test]
fn invalid_length_stops_at_the_header_even_if_a_valid_frame_follows() {
    let mut bytes = b"## E".to_vec();
    write_frame(&mut bytes, &Call::Stop).unwrap();
    let mut input = bytes.as_slice();
    let error = read_frame::<Call>(&mut input).err().unwrap();
    assert_eq!(error.to_string(), "Invalid plugin frame length");
    assert_eq!(input, &bytes[4..]);
}

#[test]
fn reject_invalid_frame_lengths_and_snapshot_bytes_before_loading() {
    for bytes in [
        0u32.to_le_bytes(),
        (LIMIT as u32 + 1).to_le_bytes(),
        42u32.to_le_bytes(),
    ] {
        assert!(read_frame::<Wire>(&mut bytes.as_slice()).is_err())
    }
    let state = Snapshot {
        component: vec![1, 2, 3],
        controller: Some(vec![]),
    };
    let reference = StateRef::capture("fixture", 1, &state).unwrap();
    assert_eq!(
        read_snapshot(&mut &[1, 2, 3][..], &reference).unwrap(),
        state
    );
    assert!(read_snapshot(&mut &[1, 2, 4][..], &reference).is_err());
}

#[test]
fn explicit_capture_views_require_approval_for_each_open() {
    for (format, class_id) in [
        (PluginFormat::Clap, "org.example.editor"),
        (PluginFormat::Vst2, "FEED0042"),
    ] {
        check_view_approval(format, class_id);
    }
}

fn check_view_approval(format: PluginFormat, class_id: &str) {
    let dir = tempfile::tempdir().unwrap();
    let mut d = device("fx");
    d.format = format;
    d.class_id = class_id.into();
    let store = Store::beside(&dir.path().join("silent.velto"));
    let mut worker = Worker::start(7, 48000, &[d], store).unwrap();
    assert!(worker.wait().unwrap());
    assert!(worker.infos[0].editor_supported);
    assert_eq!(worker.approved_views, [false]);
    assert!(worker.editor(0, "open").unwrap());
    assert_eq!(worker.approved_views, [true]);
    assert!(worker.editor(0, "focus").unwrap());
    assert!(worker.infos[0].editor_focused);
    assert!(worker.editor(0, "close").unwrap());
    assert_eq!(worker.approved_views, [false]);
    assert!(!worker.editor(0, "focus").unwrap());

    let mut info = worker.infos[0].clone();
    info.initial = None;
    info.parameters.clear();
    worker.send(Call::Idle(None), DEADLINE).unwrap();
    let mut opened = info.clone();
    opened.editor_open = true;
    let mut injected = info.clone();
    injected.keys.push(super::super::Key { epoch: 1, index: 0 });
    let mut changed = info.clone();
    changed.editor_supported = false;
    let mut stray = info;
    stray.editor_focused = true;
    for invalid in [opened, injected, changed, stray] {
        let reply = Ok(Response {
            ara: None,
            editor_error: None,
            capture_error: None,
            release_error: None,
            placement_failures: vec![],
            mapped: None,
            infos: vec![invalid],
            accepted: true,
            gesture: None,
        });
        assert!(worker.accept((worker.token.clone(), reply)).is_err());
        assert_eq!(worker.approved_views, [false]);
    }
    assert!(worker.wait().unwrap());
}

#[test]
fn clap_rejects_foreign_checkpoints_editors_and_missing_main_output() {
    let dir = tempfile::tempdir().unwrap();
    let mut d = device("fx");
    d.format = crate::model::plugins::PluginFormat::Clap;
    d.class_id = "org.example.fx".into();
    let store = Store::beside(&dir.path().join("silent.velto"));
    let mut worker = Worker::start(7, 48000, &[d], store).unwrap();
    assert!(worker.wait().unwrap());
    let mut info = worker.infos.remove(0);
    let mut wrong = info.clone();
    wrong.initial.as_mut().unwrap().reference.plugin = device("fx").plugin_id();
    let mut editor = info.clone();
    editor.editor_open = true;
    info.audio_outputs = 0;
    worker.send(Call::Idle(None), DEADLINE).unwrap();
    for invalid in [wrong, editor, info] {
        let reply = Ok(Response {
            ara: None,
            editor_error: None,
            capture_error: None,
            release_error: None,
            placement_failures: vec![],
            mapped: None,
            infos: vec![invalid],
            accepted: true,
            gesture: None,
        });
        assert!(worker.accept((worker.token.clone(), reply)).is_err());
    }
    assert!(worker.infos.is_empty());
    assert_eq!(worker.approved_views, [false]);
}

#[test]
fn vst2_offline_worker_has_no_editor_or_project_state_authority() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::beside(&dir.path().join("offline.velto"));
    let mut d = device("fx");
    d.format = PluginFormat::Vst2;
    d.class_id = "FEED0042".into();
    d.buses.outputs = vec![15];
    let mut worker =
        Worker::launch(7, 48000, std::slice::from_ref(&d), store, true, vec![]).unwrap();
    assert!(worker.wait().unwrap());
    assert_eq!(worker.infos[0].audio_outputs, 16);
    assert!(!worker.infos[0].editor_supported);
    assert!(worker.infos[0].initial.is_none());
    assert!(!worker.editor(0, "open").unwrap());
    assert!(worker.restore(0, &d, None).is_err());
    assert!(worker.capture(0, SaveMode::Manual).is_err());
}

#[test]
fn worker_metadata_cannot_approve_a_state_edit() {
    let (_dir, mut worker) = start();
    worker.infos[0].editor_open = true;
    let state = Snapshot {
        component: vec![1],
        controller: None,
    };
    let reply = Ok(Response {
        ara: None,
        editor_error: None,
        capture_error: None,
        release_error: None,
        placement_failures: vec![],
        mapped: None,
        infos: worker.infos.clone(),
        accepted: true,
        gesture: Some(Gesture {
            index: 0,
            instance: "fx".into(),
            before: None,
            after: StateRef::capture("fixture", 1, &state).unwrap(),
            state: Some(state),
        }),
    });
    worker.send(Call::Idle(None), DEADLINE).unwrap();
    assert!(worker.accept((worker.token.clone(), reply)).is_err());
    assert!(worker.gesture.is_none());
}

#[test]
fn binary_gesture_round_trips_beyond_the_control_frame_limit() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::beside(&dir.path().join("silent.velto"));
    let mut d = device("fx");
    let mut original = Snapshot {
        component: vec![0x7e; LIMIT + 1],
        controller: Some(vec![0, 0xff, 0x80]),
    };
    let key = StateRef::capture(&format!("vst3_{}", d.class_id), 1, &original).unwrap();
    key.save(&store, &original).unwrap();
    d.state = Some(key.clone());
    let mut worker = Worker::start(7, 48000, &[d], store).unwrap();
    assert!(worker.wait().unwrap());
    for action in ["open", "move", "end"] {
        assert!(worker.editor(0, action).unwrap());
    }
    let edit = worker.gesture.take().unwrap();
    original.component[0] += 1;
    assert_eq!(edit.before, Some(key));
    assert!(edit.state.as_ref() == Some(&original));
    assert_eq!(
        edit.after,
        StateRef::capture(&edit.after.plugin, 1, &original).unwrap()
    );
}

#[test]
fn scoped_status_diagnostics_retain_the_affected_instance_and_clear_on_retry() {
    use crate::plugins::host::Diagnostic;
    let a = Chain {
        track: "six".into(),
        devices: vec![device("first")],
    };
    let b = Chain {
        track: "seven".into(),
        devices: vec![device("second")],
    };
    let mut hosts = Hosts::default();
    let first = "first: VST3 [stage=inspect reason=io_changed flags=0x0000000A] Check the layout.";
    assert!(Diagnostic::parse(&b, 17, first).is_none());
    assert!(Diagnostic::parse(&a, 17, &first.replace("0000000A", "bad")).is_none());
    Diagnostic::parse(&a, 17, first)
        .unwrap()
        .remember(&mut hosts.diagnostics);
    Diagnostic::parse(&b, 19, &processing_error(&b.devices, 0))
        .unwrap()
        .remember(&mut hosts.diagnostics);
    let list = hosts.list_with_formats(9, |_| Ok(()));
    assert!(list["error"].is_null());
    let rows = &list["diagnostics"];
    assert_eq!(rows[0]["flags"], 10);
    assert_eq!(rows[0]["instance"], "first");
    assert_eq!(rows[0]["generation"], 17);
    assert_eq!(rows[1]["track"], "seven");
    assert_eq!(rows[1]["stage"], "process");
    let restore = "second: VST3 [stage=restore reason=exception flags=0x00000000] Restore failed.";
    let groups = [(17, &a), (19, &b)];
    assert!(Diagnostic::for_state_change(groups.into_iter(), &[17], restore).is_none());
    let own = Diagnostic::for_state_change(groups.into_iter(), &[17, 19], restore).unwrap();
    let value = serde_json::to_value(own).unwrap();
    assert_eq!(value["track"], "seven");
    assert_eq!(value["generation"], 19);
    assert_eq!(value["stage"], "restore");
    hosts.diagnostics.retain(|d| !d.belongs_to(&a));
    let list = hosts.list_with_formats(9, |_| Ok(()));
    assert_eq!(list["diagnostics"], serde_json::json!([rows[1]]));
}

#[test]
fn scoped_status_large_vst3_tables_cross_the_pipe_whole_with_bounded_replies() {
    use crate::plugins::host::Param;
    let mut fx = device("fx");
    let limit = reply_limit(std::slice::from_ref(&fx));
    let mut info = Info {
        parameters: (0..8192)
            .rev()
            .map(|id| Param {
                id,
                value: 0.25,
                steps: 0,
                automatable: true,
                declared_automatable: true,
                // Each code unit needs six bytes in JSON.
                title: "\u{1}".repeat(128),
            })
            .collect(),
        ..Info::default()
    };
    let mut wire = Vec::new();
    write_bounded_frame(&mut wire, &info, limit).unwrap();
    assert!(wire.len() > LIMIT && wire.len() <= 8 * 1024 * 1024 + 4);
    let mut request = wire.as_slice();
    assert!(read_frame::<Info>(&mut request).is_err());
    assert_eq!(request.len(), wire.len() - 4);
    let mut decoded: Info = read_bounded_frame(&mut wire.as_slice(), limit).unwrap();
    decoded.check_parameters(PluginFormat::Vst3).unwrap();
    assert_eq!(decoded.parameters.len(), 8192);
    assert_eq!(decoded.parameters[8191].id, 8191);
    assert_eq!(decoded.parameters[8191].title, info.parameters[0].title);
    decoded.check_titles(PluginFormat::Vst3, &mut info).unwrap();
    for format in [PluginFormat::Vst2, PluginFormat::Clap] {
        fx.format = format;
        assert_eq!(reply_limit(std::slice::from_ref(&fx)), LIMIT);
        assert!(info.check_parameters(format).is_err());
    }
    let mut extra = info.parameters[0].clone();
    extra.id = 8192;
    info.parameters.push(extra);
    assert!(info.check_parameters(PluginFormat::Vst3).is_err());

    wire.clear();
    assert!(write_bounded_frame(&mut wire, &[&decoded, &decoded], limit).is_err());
    assert!(wire.is_empty());
    let header = (limit as u32 + 1).to_le_bytes();
    let mut oversized = header.as_slice().chain(io::repeat(0));
    assert_eq!(
        read_bounded_frame::<Info>(&mut oversized, limit)
            .err()
            .unwrap()
            .to_string(),
        "Invalid plugin frame length"
    );
}

#[test]
fn scoped_status_titles_refresh_without_changing_ids_or_startup_values() {
    use crate::plugins::host::Param;
    let parameter = |id| Param {
        id,
        value: 0.35,
        steps: 12,
        automatable: true,
        declared_automatable: true,
        title: "First".into(),
    };
    let mut original = Info::default();
    original.parameters = vec![parameter(4), parameter(42)];
    let mut changed = original.clone();
    changed.parameters.reverse();
    changed.parameters[0].title = "New label".into();
    changed.parameters[0].value = 0.9;
    original
        .check_titles(PluginFormat::Vst3, &mut changed)
        .unwrap();
    assert_eq!(changed.parameters[1].value, 0.35);
    assert_eq!(changed.parameters[1].title, "New label");
    for field in 0..5 {
        let mut bad = changed.clone();
        match field {
            0 => bad.parameters[0].id = 42,
            1 => bad.parameters[0].steps = 0,
            2 => bad.parameters[0].automatable = false,
            3 => bad.parameters[0].value = f64::NAN,
            _ => bad.parameters.truncate(1),
        }
        assert!(original.check_titles(PluginFormat::Vst3, &mut bad).is_err());
    }
    assert!(
        original
            .check_titles(PluginFormat::Clap, &mut changed)
            .is_err()
    );
}

#[test]
fn scoped_status_optional_probe_never_weakens_saved_state_verification() {
    let mut d = device("fx");
    let failure =
        "fx: VST3 [stage=capture reason=recheck_failed flags=0x00000000] State unavailable.";
    assert!(
        Binding::startup_state(&d, Err(failure.into()))
            .unwrap()
            .is_none()
    );
    let mut state = Snapshot {
        component: vec![12],
        controller: None,
    };
    d.state = Some(StateRef::capture(&d.plugin_id(), 1, &state).unwrap());
    assert!(matches!(Binding::startup_state(&d, Err(failure.into())),Err(e) if e==failure));
    assert!(Binding::startup_state(&d, Ok(None)).is_err());
    assert!(Binding::startup_state(&d, Ok(Some(state.clone()))).is_ok());
    state.component[0] = 13;
    assert!(Binding::startup_state(&d, Ok(Some(state))).is_err());
}

#[test]
fn editor_attachment_refusal_keeps_the_same_host_and_allows_embedded_retry() {
    let (_dir, mut worker) = start();
    let pid = worker.child().id();
    assert!(worker.editor(0, "reject_next_open").unwrap());
    worker.begin_open(0, true).unwrap();
    assert!(!worker.wait().unwrap());
    assert_eq!(
        worker.editor_error,
        Some((0, "VST3 editor failed during attachment".into()))
    );
    assert!(!worker.approved_views[0] && !worker.infos[0].editor_open);
    assert!(worker.map.healthy());
    worker.begin_open(0, true).unwrap();
    assert!(worker.wait().unwrap());
    assert!(worker.editor_error.is_none());
    assert!(worker.approved_views[0] && worker.infos[0].editor_open);
    assert!(worker.editor(0, "close").unwrap());
    worker.begin_open(0, true).unwrap();
    assert!(worker.wait().unwrap());
    assert_eq!(worker.child().id(), pid);
    assert!(worker.map.healthy());
}

#[cfg(target_os = "macos")]
#[test]
fn cocoa_reply_needs_approval_matching_focus_and_live_metrics() {
    use velto_protocol::editor_surface::{EditorMetrics, ScaleStatus};
    let mut info = Info {
        editor_supported: true,
        ..Default::default()
    };
    assert!(info.valid_cocoa_editor(PluginFormat::Clap, false));
    assert!(!info.valid_cocoa_editor(PluginFormat::Vst3, true));
    assert!(Info::default().valid_cocoa_editor(PluginFormat::Vst3, false));
    info.editor_open = true;
    assert!(!info.valid_cocoa_editor(PluginFormat::Clap, true));
    info.editor_metrics = Some(EditorMetrics {
        width: 640,
        height: 480,
        dpi: 192,
        scale: 1.,
        scale_status: ScaleStatus::Applied,
    });
    assert!(!info.valid_cocoa_editor(PluginFormat::Clap, false));
    assert!(info.valid_cocoa_editor(PluginFormat::Clap, true));
    info.editor_focused = true;
    assert!(!info.valid_cocoa_editor(PluginFormat::Clap, true));
    info.text_input = true;
    assert!(info.valid_cocoa_editor(PluginFormat::Clap, true));
    info.keys
        .push(crate::plugins::host::Key { epoch: 1, index: 1 });
    assert!(!info.valid_cocoa_editor(PluginFormat::Clap, true));
    info.keys.clear();
    info.editor_open = false;
    assert!(!info.valid_cocoa_editor(PluginFormat::Clap, true));
}

#[test]
fn audio_unit_status_refuses_editors_bad_layouts_and_foreign_state() {
    for format in [PluginFormat::Auv2, PluginFormat::Auv3] {
        let mut d = device("keys");
        d.format = format;
        d.class_id = "61756D756162436476656E64".into();
        let mut info = Info {
            instrument: true,
            audio_outputs: 1,
            ..Default::default()
        };
        assert!(info.check_layout(&d).is_ok());
        info.editor_supported = true;
        assert!(!info.platform_editor_allowed(format, true));
        info.editor_supported = false;
        assert!(info.platform_editor_allowed(format, false));
        d.position = 1;
        assert!(info.check_layout(&d).is_err());
        d.position = 0;
        info.audio_outputs = 257;
        assert!(info.check_layout(&d).is_err());
        let mut state = StateRef::capture(
            &d.plugin_id(),
            1,
            &Snapshot {
                component: vec![1],
                controller: None,
            },
        )
        .unwrap();
        assert!(d.state_matches(&state));
        state.controller = Some(state.component.clone());
        assert!(!d.state_matches(&state));
        state.controller = None;
        state.version = 2;
        assert!(!d.state_matches(&state));
        state.version = 1;
        state.plugin = PluginFormat::Vst3.plugin_id(&d.class_id);
        assert!(!d.state_matches(&state));
    }
}
