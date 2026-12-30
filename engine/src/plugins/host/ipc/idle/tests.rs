//! Silent metadata fixtures only. No native loader or processing thread.
use super::super::Worker;
use super::*;
use crate::plugins::host::{
    CaptureResult, Index, PluginFormat, Project, SaveMode, Store, tests::fixture,
};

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

fn finish(hosts: &mut Hosts) {
    let end = Instant::now() + Duration::from_secs(10);
    while !hosts.release_idle() {
        assert!(Instant::now() < end, "{:?}", hosts.error);
        thread::sleep(Duration::from_millis(5));
    }
    assert!(!hosts.has_live_groups());
    assert!(!hosts.busy());
    assert!(hosts.failed.is_empty());
}

#[test]
fn idle_release_detaches_all_verified_groups_before_waiting_for_exit() {
    let (mut hosts, project, _dir) = groups();
    hosts.editor("one", 7, "open").unwrap();
    let map = hosts.groups[0].worker.map.clone();
    assert!(hosts.begin_idle_release());
    assert!(hosts.busy() && hosts.has_live_groups());
    assert!(!map.healthy());
    assert!(!hosts.contains("one", 7));
    assert!(!hosts.running("three"));
    assert!(hosts.editor("one", 7, "focus").is_err());
    assert!(hosts.prepare(&project, 48000).unwrap().is_none());
    assert_eq!(hosts.releasing.len(), 2);
    assert!(hosts.releasing.iter().all(|g| g.worker.stopping));
    finish(&mut hosts);
    assert!(hosts.release_idle());
}

#[test]
fn idle_release_does_not_publish_a_silent_controller_edit_or_stop_its_peers() {
    let (mut hosts, project, dir) = groups();
    let mut index = Index::new();
    for action in ["open", "silent_controller", "close"] {
        assert!(hosts.groups[1].worker.editor(1, action).unwrap());
    }
    assert!(!hosts.release_idle());
    assert!(hosts.contains("one", 7) && hosts.contains("three", 8));
    assert!(hosts.releasing.is_empty());
    assert!(hosts.take_gesture(&project, &index).is_none());
    // The first group had already voted to stop. Its gate was released.
    hosts.editor("one", 7, "open").unwrap();
    let saved = hosts
        .capture_state(&project, &index, "three", 8, SaveMode::Manual)
        .unwrap()
        .unwrap();
    assert_eq!(saved.state.controller, Some(vec![42]));
    saved
        .reference
        .save(
            &Store::beside(&dir.path().join("silent.velto")),
            &saved.state,
        )
        .unwrap();
    index.insert(saved.instance, saved.reference);
    assert!(hosts.groups[1].chain.current(&project, &index));
    finish(&mut hosts);
}

#[test]
fn idle_release_leaves_pending_edits_and_focus_loss_for_session_authorization() {
    let (mut hosts, project, _dir) = groups();
    let index = Index::new();
    hosts.editor("one", 7, "open").unwrap();
    hosts.set_auto_save("one", 7, true).unwrap();
    // The worker's actual view is unfocused. Its next reply is the first
    // time the engine learns about the transition, after preflight started.
    hosts.groups[0].worker.infos[0].editor_focused = true;
    assert!(!hosts.release_idle());
    assert_eq!(hosts.take_editor_blur(), Some(("one".into(), 7)));
    assert!(hosts.auto_save_enabled("one", 7));
    hosts.editor("one", 7, "focus").unwrap();
    hosts.silent_input(0, "begin");
    assert!(!hosts.release_idle());
    hosts.silent_input(0, "move");
    hosts.silent_input(0, "end");
    hosts.silent_input(0, "blur");
    assert!(!hosts.release_idle());
    let (generation, edit) = hosts.take_gesture(&project, &index).unwrap();
    assert_eq!(generation, 7);
    assert_eq!(edit.unwrap().state.component, [1, 255, 17]);
    assert!(!hosts.release_idle());
    assert_eq!(hosts.take_editor_blur(), Some(("one".into(), 7)));
    hosts.report_auto_save("one", 7, Some("Permission expired".into()));
    assert!(!hosts.release_idle());
    assert!(hosts.auto_save_enabled("one", 7));
    assert!(hosts.contains("two", 8));
    hosts.stop("one", Some(7)).unwrap();
    finish(&mut hosts);
}

#[test]
fn idle_release_rejects_incomplete_unknown_or_unstable_state_and_keeps_recovery() {
    let (mut hosts, project, _dir) = groups();
    hosts.begin_open_editor("one", 7, false).unwrap();
    assert!(!hosts.release_idle());
    assert!(hosts.opening_editor("one", 7));
    assert!(hosts.groups[0].worker.wait().unwrap());
    hosts.revoke_silent_view(0);
    assert!(!hosts.release_idle());
    hosts.groups[0].worker.approved_views[0] = true;
    let initial = hosts.groups[0].worker.infos[0].initial.take();
    assert!(!hosts.release_idle());
    hosts.groups[0].worker.infos[0].initial = initial;
    hosts.groups[0].worker.infos[0].history = false;
    assert!(!hosts.release_idle());
    hosts.groups[0].worker.infos[0].history = true;
    hosts.silent_input(0, "unstable");
    assert!(!hosts.release_idle());
    assert!(hosts.groups.iter().all(Group::ready));
    hosts.groups[0].worker.map.fail();
    assert!(hosts.poll(&project));
    assert!(!hosts.release_idle());
    assert!(hosts.failed[0].has_checkpoint());
    assert!(hosts.contains("two", 8));
    hosts.stop("one", Some(7)).unwrap();
    finish(&mut hosts);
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
    assert!(unchanged(&mut rack, &devices, &bindings, &expected));
    assert!(!unchanged(&mut rack, &devices, &bindings, &expected[..2]));
    expected.swap(0, 1);
    assert!(!unchanged(&mut rack, &devices, &bindings, &expected));
    expected.swap(0, 1);
    for i in 0..devices.len() {
        assert!(rack.editor(i, "open"));
        assert!(rack.editor(i, "silent"));
        assert!(!unchanged(&mut rack, &devices, &bindings, &expected));
        let CaptureResult::Changed(edit) = bindings[i]
            .gesture(&mut rack, i, Some(SaveMode::Manual))
            .unwrap()
        else {
            panic!("The idle check consumed the edit");
        };
        assert!(edit.before.is_none());
        assert!(!unchanged(&mut rack, &devices, &bindings, &expected));
        expected[i].1 = Some(edit.after);
        assert!(unchanged(&mut rack, &devices, &bindings, &expected));
    }
}
