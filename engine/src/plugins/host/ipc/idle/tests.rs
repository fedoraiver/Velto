//! Silent metadata fixtures only. No native loader or processing thread.
use super::super::Worker;
use super::*;
use crate::plugins::host::{
    CaptureResult, EditorDesktop, EditorPlacement, Index, PluginFormat, Project, SaveMode, Store,
    tests::fixture,
};
use std::thread;

fn groups() -> (Hosts, Project, tempfile::TempDir) {
    let (project, manager) = fixture();
    let dir = tempfile::tempdir().unwrap();
    let mut hosts = Hosts::default();
    for (generation, id, isolated) in [(7, "one", true), (8, "two", false)] {
        let chain = hosts
            .resolve(&project, &Index::new(), &manager, id, isolated)
            .unwrap();
        let mut worker = Worker::start(
            generation,
            48000,
            &chain.devices,
            Store::beside(&dir.path().join("silent.velto")),
        )
        .unwrap();
        assert!(worker.wait().unwrap());
        hosts.groups.push(Group {
            generation,
            chain,
            rate: 48000,
            worker,
        });
    }
    (hosts, project, dir)
}

fn finish(hosts: &mut Hosts, project: &Project, index: &Index, store: &Store) {
    let end = Instant::now() + Duration::from_secs(10);
    while !hosts.release_idle(project, index, store) {
        assert!(Instant::now() < end, "{:?}", hosts.error);
        thread::sleep(Duration::from_millis(5));
    }
    assert!(!hosts.has_live_groups());
    assert!(!hosts.busy());
}

fn wait_for_stops(hosts: &mut Hosts) {
    let end = Instant::now() + Duration::from_secs(10);
    while !hosts.releasing.is_empty() {
        hosts.reap_idle();
        assert!(Instant::now() < end);
        thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn idle_release_detaches_all_verified_groups_before_waiting_for_exit() {
    let (mut hosts, project, dir) = groups();
    let store = Store::beside(&dir.path().join("silent.velto"));
    let index = Index::new();
    hosts.editor("one", 7, "open").unwrap();
    let map = hosts.groups[0].worker.map.clone();
    hosts.check_idle_state().unwrap();
    assert!(map.healthy());
    assert!(!hosts.release_idle(&project, &index, &store));
    assert!(hosts.busy() && hosts.has_live_groups());
    assert!(hosts.needs_idle_check() && !hosts.idle_release_busy());
    let reason = hosts.pending_exit_reason().unwrap();
    assert!(
        reason.contains("one") && reason.contains("Stop"),
        "{reason}"
    );
    assert!(!map.healthy());
    assert!(!hosts.contains("one", 7));
    assert!(!hosts.running("three"));
    assert!(hosts.editor("one", 7, "focus").is_err());
    assert!(hosts.prepare(&project, 48000).unwrap().is_none());
    assert_eq!(hosts.releasing.len(), 2);
    assert!(hosts.releasing.iter().all(|g| g.worker.stopping));
    finish(&mut hosts, &project, &index, &store);
    assert!(!hosts.needs_idle_check());
    assert!(hosts.release_idle(&project, &index, &store));
}

#[test]
fn idle_release_rechecks_after_preflight_and_only_stops_the_unchanged_peer() {
    let (mut hosts, project, dir) = groups();
    let store = Store::beside(&dir.path().join("silent.velto"));
    let mut index = Index::new();
    assert!(hosts.groups[1].worker.editor(1, "open").unwrap());
    hosts.check_idle_state().unwrap();
    for action in ["silent_controller", "close"] {
        assert!(hosts.groups[1].worker.editor(1, action).unwrap());
    }
    let reason = hosts.check_idle_state().unwrap_err();
    assert!(
        reason.contains("three") && reason.contains("changed"),
        "{reason}"
    );
    assert!(hosts.contains("one", 7) && hosts.contains("three", 8));
    assert!(hosts.releasing.is_empty());
    assert!(hosts.take_gesture(&project, &index).is_none());
    assert!(!hosts.release_idle(&project, &index, &store));
    assert!(!hosts.contains("one", 7) && hosts.contains("three", 8));
    let saved = hosts
        .capture_state(&project, &index, "three", 8, SaveMode::Manual)
        .unwrap()
        .unwrap();
    assert_eq!(saved.state.controller, Some(vec![42]));
    index.insert(saved.instance, saved.reference.clone());
    hosts.confirm_capture(&index);
    assert!(!hosts.release_idle(&project, &index, &store));
    assert!(hosts.contains("three", 8));
    saved.reference.save(&store, &saved.state).unwrap();
    assert!(hosts.groups[0].chain.current(&project, &index));
    finish(&mut hosts, &project, &index, &store);
    assert!(hosts.failed.is_empty());
}

#[test]
fn idle_release_leaves_pending_edits_and_focus_loss_for_session_authorization() {
    let (mut hosts, project, dir) = groups();
    let store = Store::beside(&dir.path().join("silent.velto"));
    let index = Index::new();
    hosts.editor("one", 7, "open").unwrap();
    hosts.set_auto_save("one", 7, true).unwrap();
    hosts.check_idle_state().unwrap();
    assert!(hosts.auto_save_enabled("one", 7));
    // The worker's actual view is unfocused. Its next reply is the first
    // time the engine learns about the transition, after preflight started.
    hosts.groups[0].worker.infos[0].editor_focused = true;
    assert!(!hosts.release_idle(&project, &index, &store));
    assert!(!hosts.contains("two", 8));
    assert_eq!(hosts.take_editor_blur(), Some(("one".into(), 7)));
    assert!(hosts.auto_save_enabled("one", 7));
    hosts.editor("one", 7, "focus").unwrap();
    hosts.silent_input(0, "begin");
    assert!(!hosts.release_idle(&project, &index, &store));
    hosts.silent_input(0, "move");
    hosts.silent_input(0, "end");
    hosts.silent_input(0, "blur");
    assert!(!hosts.release_idle(&project, &index, &store));
    let (generation, edit) = hosts.take_gesture(&project, &index).unwrap();
    assert_eq!(generation, 7);
    assert_eq!(edit.unwrap().state.component, [1, 255, 17]);
    hosts.cancel_capture(&index);
    assert!(!hosts.release_idle(&project, &index, &store));
    assert_eq!(hosts.take_editor_blur(), Some(("one".into(), 7)));
    hosts.report_auto_save("one", 7, Some("Permission expired".into()));
    assert!(!hosts.release_idle(&project, &index, &store));
    assert!(hosts.auto_save_enabled("one", 7));
    wait_for_stops(&mut hosts);
    assert!(hosts.check_idle_state().unwrap_err().contains("auto-save"));
    hosts.stop("one", Some(7)).unwrap();
    finish(&mut hosts, &project, &index, &store);
    assert!(hosts.failed.is_empty());
}

#[test]
fn idle_release_rejects_incomplete_unknown_or_unstable_state() {
    let (mut hosts, project, dir) = groups();
    let store = Store::beside(&dir.path().join("silent.velto"));
    let index = Index::new();
    hosts.begin_open_editor("one", 7, false).unwrap();
    assert!(hosts.check_idle_state().unwrap_err().contains("opening"));
    assert!(hosts.opening_editor("one", 7));
    assert!(hosts.groups[0].worker.wait().unwrap());
    hosts.revoke_silent_view(0);
    assert!(hosts.check_idle_state().unwrap_err().contains("approval"));
    hosts.groups[0].worker.approved_views[0] = true;
    let initial = hosts.groups[0].worker.infos[0].initial.take();
    assert!(hosts.check_idle_state().unwrap_err().contains("checkpoint"));
    hosts.groups[0].worker.infos[0].initial = initial;
    hosts.groups[0].worker.infos[0].history = false;
    assert!(hosts.check_idle_state().unwrap_err().contains("snapshot"));
    hosts.groups[0].worker.infos[0].history = true;
    hosts.silent_input(0, "unstable");
    assert!(hosts.check_idle_state().unwrap_err().contains("unstable"));
    let initial = hosts.groups[0].worker.infos[0].initial.take();
    assert!(!hosts.release_idle(&project, &index, &store));
    assert!(hosts.contains("one", 7) && !hosts.contains("two", 8));
    hosts.groups[0].worker.infos[0].initial = initial;
    assert!(!hosts.release_idle(&project, &index, &store));
    assert!(hosts.contains("one", 7) && !hosts.contains("two", 8));
    hosts.stop("one", Some(7)).unwrap();
    finish(&mut hosts, &project, &index, &store);
}

#[test]
fn idle_release_keeps_failed_memory_checkpoint_but_stops_healthy_group() {
    let (mut hosts, project, dir) = groups();
    let store = Store::beside(&dir.path().join("silent.velto"));
    let index = Index::new();
    hosts.groups[0].worker.map.fail();
    assert!(hosts.poll(&project));
    let reason = hosts.check_idle_state().unwrap_err();
    assert!(
        reason.contains("one") && reason.contains("recovery"),
        "{reason}"
    );
    assert!(hosts.contains("two", 8));
    assert!(!hosts.release_idle(&project, &index, &store));
    assert!(hosts.failed[0].has_checkpoint());
    assert!(!hosts.contains("two", 8));
    wait_for_stops(&mut hosts);
    assert!(hosts.needs_idle_check());
    assert!(!hosts.release_idle(&project, &index, &store));
    let checkpoint = hosts.failed[0].initial[0].take();
    assert!(!hosts.release_idle(&project, &index, &store));
    assert!(!hosts.failed[0].has_checkpoint());
    hosts.failed[0].initial[0] = checkpoint;
    hosts.stop("one", Some(7)).unwrap();
    finish(&mut hosts, &project, &index, &store);
}

#[test]
fn idle_release_checks_failed_references_even_after_the_last_worker_exits() {
    let (mut hosts, project, dir) = groups();
    let store = Store::beside(&dir.path().join("silent.velto"));
    let saved = hosts
        .capture_state(&project, &Index::new(), "one", 7, SaveMode::Manual)
        .unwrap()
        .unwrap();
    let index = Index::from([(saved.instance, saved.reference.clone())]);
    hosts.confirm_capture(&index);
    hosts.groups[0].worker.map.fail();
    assert!(hosts.poll(&project));
    // The current and startup checkpoints agree, but neither has been
    // persisted. An unrelated group must still be able to shut down.
    let reason = hosts
        .verify_idle_references(&project, &index, &store)
        .unwrap_err();
    assert!(
        reason.contains("one") && reason.contains("reference"),
        "{reason}"
    );
    assert!(!hosts.release_idle(&project, &index, &store));
    assert!(!hosts.contains("two", 8));
    saved.reference.save(&store, &saved.state).unwrap();
    finish(&mut hosts, &project, &index, &store);
    assert!(hosts.needs_idle_check());
    assert!(hosts.failed[0].has_checkpoint());
    hosts
        .verify_idle_references(&project, &index, &store)
        .unwrap();
    hosts.check_idle_state().unwrap();
    assert!(!hosts.release_idle(&project, &Index::new(), &store));
    let missing = Store::beside(&dir.path().join("missing").join("silent.velto"));
    assert!(!hosts.release_idle(&project, &index, &missing));
    assert!(hosts.failed[0].has_checkpoint());
    assert!(hosts.release_idle(&project, &index, &store));
    // A plugin started from a persisted state has no startup bytes.
    hosts.failed[0].initial[0] = None;
    assert!(hosts.release_idle(&project, &index, &store));
}

#[test]
fn idle_release_preserves_a_distinct_undo_checkpoint_after_a_saved_edit() {
    let (mut hosts, project, dir) = groups();
    let store = Store::beside(&dir.path().join("silent.velto"));
    hosts.editor("one", 7, "open").unwrap();
    hosts.silent_input(0, "silent_controller");
    let saved = hosts
        .capture_state(&project, &Index::new(), "one", 7, SaveMode::Manual)
        .unwrap()
        .unwrap();
    saved.reference.save(&store, &saved.state).unwrap();
    let index = Index::from([(saved.instance, saved.reference)]);
    hosts.confirm_capture(&index);
    hosts.groups[0].worker.map.fail();
    assert!(hosts.poll(&project));
    hosts
        .verify_idle_references(&project, &index, &store)
        .unwrap();
    assert!(hosts.check_idle_state().unwrap_err().contains("memory"));
    assert!(!hosts.release_idle(&project, &index, &store));
    assert!(!hosts.contains("two", 8));
    assert!(hosts.failed[0].initial[0].as_ref().unwrap().bytes.is_some());
    hosts.stop("one", Some(7)).unwrap();
    finish(&mut hosts, &project, &index, &store);
}

#[test]
fn idle_release_preflights_an_embedded_view_and_drains_heartbeats_without_stopping() {
    let (mut hosts, project, dir) = groups();
    let store = Store::beside(&dir.path().join("silent.velto"));
    let index = Index::new();
    let desktop = EditorDesktop {
        connection: 5,
        pid: 42,
    };
    hosts.begin_open_editor("one", 7, true).unwrap();
    assert!(hosts.groups[0].worker.wait().unwrap());
    let surface = serde_json::from_value(serde_json::json!({
        "x": 12, "y": 30, "width": 500, "height": 300, "visible": true,
        "scale": 1.0, "stream":{"nonce":vec![1;16],"width":640,"height":480}
    }))
    .unwrap();
    hosts
        .place_editor(
            &project,
            &index,
            "one",
            7,
            EditorPlacement {
                desktop,
                revision: 1,
                surface: Some(surface),
            },
        )
        .unwrap();
    hosts.poll_editor_surfaces(Some(desktop), 1);
    assert!(hosts.has_editor_surfaces());
    hosts.groups[1]
        .worker
        .send(Call::Idle(None), DEADLINE)
        .unwrap();
    hosts.check_idle_state().unwrap();
    assert!(
        hosts
            .groups
            .iter()
            .all(|g| g.worker.can_open() && !g.worker.preparing_release)
    );
    assert!(hosts.editor_info("one", 7).is_some());
    assert!(!hosts.release_idle(&project, &index, &store));
    assert!(hosts.contains("one", 7) && hosts.contains("two", 8));
    hosts.poll_editor_surfaces(None, 1);
    assert!(!hosts.has_editor_surfaces());
    finish(&mut hosts, &project, &index, &store);
}

#[test]
fn idle_release_late_vote_resumes_on_poll_and_cannot_stop_a_reconnected_editor() {
    let (mut hosts, project, dir) = groups();
    let store = Store::beside(&dir.path().join("silent.velto"));
    let group = &mut hosts.groups[0];
    group.prepare_release(Instant::now(), true).unwrap();
    // Skip finish_release as if the shared wait budget had expired. Even a
    // positive vote must now resume dispatch without waiting for a new request.
    let end = Instant::now() + DEADLINE;
    while group.worker.preparing_release {
        group.worker.poll().unwrap();
        assert!(Instant::now() < end);
        thread::yield_now();
    }
    assert!(group.worker.deadline.is_some());
    assert!(group.worker.wait().unwrap());
    hosts.editor("one", 7, "open").unwrap();
    hosts.silent_input(0, "silent");
    assert!(hosts.check_idle_state().unwrap_err().contains("changed"));
    let index = Index::new();
    assert!(!hosts.release_idle(&project, &index, &store));
    assert!(hosts.contains("one", 7) && !hosts.contains("two", 8));
    hosts.stop("one", Some(7)).unwrap();
    finish(&mut hosts, &project, &index, &store);
}

#[test]
fn idle_release_waits_through_slow_and_unknown_exits_and_retains_abnormal_recovery() {
    #[cfg(unix)]
    use std::os::unix::process::ExitStatusExt;
    #[cfg(windows)]
    use std::os::windows::process::ExitStatusExt;

    let (mut hosts, project, dir) = groups();
    let store = Store::beside(&dir.path().join("silent.velto"));
    let index = Index::new();
    assert!(!hosts.release_idle(&project, &index, &store));
    assert!(!hosts.reap_exits(|_| Ok(None)));
    assert!(!hosts.reap_exits(|_| Err(std::io::Error::other("Exit status unavailable"))));
    assert_eq!(hosts.releasing.len(), 2);
    assert!(hosts.pending_exit_reason().unwrap().contains("Stop"));
    let end = Instant::now() + Duration::from_secs(10);
    while !hosts.releasing.is_empty() {
        // Change only the observed exit code after the real fixture exited.
        hosts.reap_exits(|child| child.try_wait().map(|s| s.map(|_| ExitStatus::from_raw(1))));
        assert!(Instant::now() < end);
        thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(hosts.failed.len(), 2);
    assert!(hosts.failed.iter().all(|f| f.has_checkpoint()));
    assert!(matches!(&hosts.error, Some(HostError::Other(s)) if s.contains("stage=exit")));
    hosts.error = None;
    for group in &hosts.failed {
        let instance = if group.generation == 7 { "one" } else { "two" };
        let cause = group.error.as_deref().unwrap();
        assert!(cause.starts_with(&format!("{instance} [stage=exit] Plugin shutdown failed:")));
    }
    assert!(!hosts.release_idle(&project, &index, &store));
}

#[test]
fn idle_release_compares_each_format_and_the_exact_saved_reference() {
    let (project, manager) = fixture();
    let mut devices = Hosts::default()
        .resolve(&project, &Index::new(), &manager, "one", false)
        .unwrap()
        .devices;
    devices[1].format = PluginFormat::Clap;
    devices[1].class_id = "org.example.editor".into();
    devices[2].format = PluginFormat::Vst2;
    devices[2].class_id = "FEED0042".into();
    let mut rack = Rack::new(&devices, vec![None; 3], 48000, false).unwrap();
    let mut bindings = Binding::probe(&mut rack, &devices).unwrap();
    let mut expected: Vec<_> = devices.iter().map(|d| (d.instance.clone(), None)).collect();
    unchanged(&mut rack, &devices, &bindings, &expected).unwrap();
    assert!(unchanged(&mut rack, &devices, &bindings, &expected[..2]).is_err());
    expected.swap(0, 1);
    assert!(unchanged(&mut rack, &devices, &bindings, &expected).is_err());
    expected.swap(0, 1);
    for i in 0..devices.len() {
        assert!(rack.editor(i, "open"));
        assert!(rack.editor(i, "silent"));
        assert!(unchanged(&mut rack, &devices, &bindings, &expected).is_err());
        let CaptureResult::Changed(edit) =
            bindings[i].gesture(&mut rack, i, Some(SaveMode::Manual))
        else {
            panic!("The idle check consumed the edit");
        };
        assert!(edit.before.is_none());
        assert!(unchanged(&mut rack, &devices, &bindings, &expected).is_err());
        expected[i].1 = Some(edit.after.clone());
        assert!(unchanged(&mut rack, &devices, &bindings, &expected).is_err());
        bindings[i].finish_capture(&edit, false).unwrap();
        assert!(bindings[i].finish_capture(&edit, true).is_err());
        let CaptureResult::Changed(edit) =
            bindings[i].gesture(&mut rack, i, Some(SaveMode::Manual))
        else {
            panic!("The cancelled edit must remain available");
        };
        assert!(edit.before.is_none());
        bindings[i].finish_capture(&edit, true).unwrap();
        assert!(bindings[i].finish_capture(&edit, true).is_err());
        expected[i].1 = Some(edit.after);
        unchanged(&mut rack, &devices, &bindings, &expected).unwrap();
    }
}
