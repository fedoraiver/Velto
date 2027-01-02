//! Hold a real silent reply locally. No sleeps or changes to the wire protocol.
use super::*;

fn hold(w: &mut Worker) -> (Wire, mpsc::Sender<Wire>, mpsc::Receiver<Wire>) {
    let reply = w.rx.recv_timeout(DEADLINE).unwrap();
    let (tx, rx) = mpsc::channel();
    let original = std::mem::replace(&mut w.rx, rx);
    // The ordinary drain budget is exhausted while the pipe is still open.
    w.deadline = Some(Instant::now());
    (reply, tx, original)
}

#[test]
fn startup_heartbeat_deadline_is_fixed_across_replies_and_excludes_three_seconds() {
    let (_dir, mut w) = start();
    assert!(w.startup.is_none());
    let admitted = Instant::now();
    w.admitted(admitted);
    w.next = admitted;
    w.poll().unwrap();
    for seq in [1, 2] {
        if seq == 2 {
            w.heartbeat(admitted + Duration::from_secs(3) - Duration::from_nanos(1))
                .unwrap();
        }
        assert!(w.deadline.unwrap() <= Instant::now() + Duration::from_secs(2));
        let (reply, tx, original) = hold(&mut w);
        w.poll().unwrap();
        assert_eq!(w.token.seq, seq);
        assert_eq!(w.poll_deadline(), Some(admitted + Duration::from_secs(8)));
        assert!(tx.send(reply).is_ok());
        w.poll().unwrap();
        assert_eq!(w.token.seq, seq + 1);
        assert!(w.deadline.is_none());
        w.rx = original;
    }
    w.heartbeat(admitted + Duration::from_secs(3)).unwrap();
    assert_eq!(w.poll_deadline(), w.deadline);
    let (_reply, _tx, _original) = hold(&mut w);
    assert_eq!(
        w.poll().unwrap_err(),
        "Plugin control timeout or invalid response"
    );
}

#[test]
fn startup_heartbeat_rejects_expired_missing_and_foreign_replies() {
    for (expired, missing) in [(true, true), (true, false), (false, false)] {
        let (_dir, mut w) = start();
        let admitted = Instant::now() - Duration::from_secs(if expired { 8 } else { 0 });
        w.admitted(admitted);
        w.heartbeat(admitted + PING).unwrap();
        let (mut reply, tx, _original) = hold(&mut w);
        if !expired {
            reply.0.generation += 1;
        }
        if !missing {
            assert!(tx.send(reply).is_ok());
        }
        let error = w.poll().unwrap_err();
        assert_eq!(
            error,
            if missing {
                "Plugin control timeout or invalid response"
            } else {
                "Expired or stale plugin reply"
            }
        );
        assert_eq!(w.token.seq, 1);
    }
}

#[test]
fn startup_heartbeat_never_extends_a_synchronous_drain_or_an_explicit_idle() {
    let (_dir, mut w) = start();
    w.admitted(Instant::now());
    w.send(Call::Idle(None), DEADLINE).unwrap();
    assert_eq!(w.poll_deadline(), w.deadline);
    assert!(w.wait().unwrap());

    let (_dir, mut w) = start();
    let admitted = Instant::now();
    w.admitted(admitted);
    w.heartbeat(admitted + PING).unwrap();
    let (_reply, _tx, _original) = hold(&mut w);
    let before = Instant::now();
    assert_eq!(
        w.ready_to_capture().unwrap_err(),
        "Plugin timeout or broken pipe"
    );
    assert!(before.elapsed() < DEADLINE);
    assert!(!w.map.healthy());
}

#[test]
fn startup_heartbeat_is_limited_to_live_vst3_before_audio_or_editor_work() {
    let (_dir, mut w) = start();
    w.offline = true;
    w.admitted(Instant::now());
    assert!(w.startup.is_none());
    w.offline = false;
    for format in [PluginFormat::Vst2, PluginFormat::Clap] {
        let mut other = device("other");
        other.format = format;
        w.devices.push(other);
        w.admitted(Instant::now());
        assert!(w.startup.is_none());
        w.devices.pop();
    }
    let mut endpoint = w.map.endpoint(7, false).unwrap();
    let admitted = Instant::now();
    w.admitted(admitted);
    w.next = admitted;
    w.poll().unwrap();
    assert!(w.startup.is_some());
    let (_reply, _tx, _original) = hold(&mut w);
    endpoint.exchange(&mut [[0.; 2]], &mut [], 0, Default::default());
    assert_eq!(
        w.poll().unwrap_err(),
        "Plugin control timeout or invalid response"
    );

    let (_dir, mut w) = start();
    w.admitted(Instant::now());
    w.begin_open(0, false).unwrap();
    assert_eq!(w.poll_deadline(), w.deadline);
    assert!(w.wait().unwrap());
    assert!(w.startup.is_none());
}

fn admitted_hosts() -> (tempfile::TempDir, Hosts, crate::model::Project) {
    use crate::plugins::host::{Index, tests::fixture};
    let (project, manager) = fixture();
    let dir = tempfile::tempdir().unwrap();
    let mut hosts = Hosts::default();
    let chain = hosts
        .resolve(&project, &Index::new(), &manager, "one", true)
        .unwrap();
    let worker = Worker::start(
        7,
        48000,
        &chain.devices,
        Store::beside(&dir.path().join("silent.velto")),
    )
    .unwrap();
    hosts.groups.push(Group {
        generation: 7,
        rate: 48000,
        chain,
        worker,
    });
    let end = Instant::now() + Duration::from_secs(10);
    while !hosts.poll(&project) {
        assert!(Instant::now() < end);
        thread::yield_now();
    }
    (dir, hosts, project)
}

#[test]
fn startup_heartbeat_ends_on_an_editor_request_before_open_dispatch() {
    let (_dir, mut hosts, project) = admitted_hosts();
    let w = &mut hosts.groups[0].worker;
    let admitted = w.startup.unwrap();
    w.heartbeat(admitted + PING).unwrap();
    let (_reply, _tx, _original) = hold(w);
    assert!(!hosts.can_open_editor("one", 6));
    assert_eq!(hosts.groups[0].worker.startup, Some(admitted));
    assert!(!hosts.can_open_editor("one", 7));
    assert!(hosts.groups[0].worker.startup.is_none());
    assert!(hosts.poll(&project));
    assert!(
        hosts.failed[0]
            .error
            .as_deref()
            .unwrap()
            .contains("control timeout")
    );
}

#[test]
fn startup_heartbeat_cannot_extend_a_shutdown_drain_or_hide_a_closed_pipe() {
    let (_dir, mut hosts, _project) = admitted_hosts();
    let w = &mut hosts.groups[0].worker;
    w.heartbeat(w.startup.unwrap() + PING).unwrap();
    let (reply, tx, _original) = hold(w);
    assert!(tx.send(reply).is_ok());
    assert!(
        hosts
            .check_idle_state()
            .unwrap_err()
            .contains("stage=drain")
    );
    assert!(hosts.groups[0].worker.startup.is_none());

    let (_dir, mut w) = start();
    let admitted = Instant::now();
    w.admitted(admitted);
    w.heartbeat(admitted + PING).unwrap();
    let (_reply, tx, _original) = hold(&mut w);
    drop(tx);
    assert!(w.poll().unwrap_err().contains("pipe closed"));
}

#[test]
fn startup_heartbeat_cannot_mask_a_processing_fault_or_worker_exit() {
    let (_dir, mut w) = start();
    let admitted = Instant::now();
    w.admitted(admitted);
    w.heartbeat(admitted + PING).unwrap();
    let (_reply, _tx, _original) = hold(&mut w);
    w.map.processor_failed(0);
    assert_eq!(w.poll().unwrap_err(), processing_error(&w.devices, 0));

    let (_dir, mut w) = start();
    let admitted = Instant::now();
    w.admitted(admitted);
    w.heartbeat(admitted + PING).unwrap();
    let (_reply, _tx, _original) = hold(&mut w);
    // Close the request pipe while keeping the local reply channel open.
    let (tx, _rx) = mpsc::sync_channel(1);
    w.tx = tx;
    let end = Instant::now() + DEADLINE;
    while w.child.as_mut().unwrap().try_wait().unwrap().is_none() {
        assert!(Instant::now() < end);
        thread::yield_now();
    }
    assert!(w.poll().unwrap_err().contains("exited unexpectedly"));
}
