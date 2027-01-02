//! Metadata-only copies of the test executable. No native module, audio
//! request, editor, project on disk or saved state is needed.
use super::*;
use crate::plugins::host::{Hosts, Index, Store, ipc::Worker, tests::fixture};
use std::os::windows::io::{AsHandle, OwnedHandle};
use windows_sys::Win32::{Foundation::WAIT_OBJECT_0, System::Threading::WaitForSingleObject};

mod benchmark;

#[test]
fn prewarm_checkout_rechecks_every_transition_without_starting_a_process() {
    use std::cell::Cell;
    for reject in 1..=4 {
        let mut checks = 0;
        let claimed = Cell::new(false);
        let created = Cell::new(false);
        let result = checkout(
            Some(|| {
                assert!(!claimed.replace(true));
                Some("expired")
            }),
            || {
                checks += 1;
                if checks == reject {
                    Err("Grant changed".into())
                } else {
                    Ok(())
                }
            },
            |_| false,
            || {
                assert!(!created.replace(true));
                Ok("cold")
            },
        );
        assert_eq!(claimed.get(), reject > 1);
        assert_eq!(created.get(), reject > 2);
        assert_eq!(checks, reject.min(3));
        assert_eq!(
            result,
            if reject < 4 {
                Err("Grant changed".into())
            } else {
                Ok("cold")
            }
        );
    }
}

#[test]
fn prewarm_checkout_accepts_one_current_request_and_never_retries_a_denial() {
    use std::cell::Cell;
    for changed in [true, false] {
        let grant = Cell::new(7);
        let result = checkout(
            Some(|| {
                if changed {
                    grant.set(8);
                }
                Some(17)
            }),
            || {
                (grant.get() == 7)
                    .then_some(())
                    .ok_or_else(|| "Stale request".into())
            },
            |_| true,
            || panic!("Neither a hit nor a refusal may be retried"),
        );
        assert_eq!(
            result,
            if changed {
                Err("Stale request".into())
            } else {
                Ok(17)
            }
        );
    }
}

const LIMIT: Duration = Duration::from_secs(10);

// Wait outside the operation under test. Do not consume its readiness signal.
fn published<T>(pending: &Pending, inspect: impl FnOnce(&mut Process) -> T) -> T {
    let end = Instant::now() + LIMIT;
    loop {
        if let Some(empty) = pending.slot.lock().unwrap().as_mut() {
            return inspect(empty.process.as_mut().unwrap());
        }
        assert!(Instant::now() < end, "Empty fixture was not published");
        thread::sleep(Duration::from_millis(1));
    }
}

fn handle(process: &mut Process) -> OwnedHandle {
    process.child.as_handle().try_clone_to_owned().unwrap()
}

fn released(gate: &AtomicBool) {
    let end = Instant::now() + LIMIT;
    while gate.load(Ordering::Acquire) {
        assert!(Instant::now() < end, "Prewarm reservation was not released");
        thread::sleep(Duration::from_millis(1));
    }
}

fn reaped(process: OwnedHandle, gate: &AtomicBool) {
    released(gate);
    // SAFETY: this duplicate stays valid even after the owner closed its handle.
    let state = unsafe { WaitForSingleObject(process.as_raw_handle(), 0) };
    assert_eq!(state, WAIT_OBJECT_0);
}

fn launch(
    warm: Option<Pending>,
    revalidate: impl FnMut() -> Result<(), String>,
) -> Result<Worker, String> {
    let (project, manager) = fixture();
    let chain =
        Hosts::default().requested_chain(&project, &Index::new(), &manager, "one", true, None)?;
    let dir = tempfile::tempdir().unwrap();
    Worker::launch_live(
        17,
        48000,
        &chain.devices,
        Store::beside(&dir.path().join("silent.velto")),
        vec![],
        warm,
        revalidate,
        crate::plugins::trust::Permit::once(),
    )
}

#[test]
fn native_stdio_cannot_corrupt_cold_or_prewarmed_control_frames() {
    static GATE: AtomicBool = AtomicBool::new(false);
    let dir = tempfile::tempdir().unwrap();
    for (warm, vst2) in [(false, false), (true, false), (false, true), (true, true)] {
        let pending = warm.then(|| Pending::start(&GATE, LIMIT, spawn).unwrap());
        let pid = pending
            .as_ref()
            .map(|p| published(p, |process| process.child.id()));
        let mut device = super::super::tests::device("noisy");
        if vst2 {
            device.format = crate::model::plugins::PluginFormat::Vst2;
            device.class_id = "FEED0042".into();
        }
        let mut worker = Worker::launch_live(
            17,
            48000,
            &[device],
            Store::beside(&dir.path().join("silent.velto")),
            vec![],
            pending,
            || Ok(()),
            crate::plugins::trust::Permit::once(),
        )
        .unwrap();
        if let Some(pid) = pid {
            assert_eq!(worker.child().id(), pid);
        }
        assert!(worker.wait().unwrap());
        assert!(worker.editor(0, "open").unwrap());
        worker.verify().unwrap();
        assert!(worker.infos[0].editor_open);
    }
}

#[test]
fn dropping_an_approval_retires_the_process_and_next_request_gets_a_fresh_scope() {
    static GATE: AtomicBool = AtomicBool::new(false);
    let first = Pending::start(&GATE, LIMIT, spawn).unwrap();
    let process = published(&first, handle);
    assert!(Pending::start(&GATE, LIMIT, spawn).is_none());
    drop(first);
    reaped(process, &GATE);

    let next = Pending::start(&GATE, LIMIT, spawn).unwrap();
    let pid = published(&next, |process| process.child.id());
    let mut checks = 0;
    let mut warm = launch(Some(next), || {
        checks += 1;
        Ok(())
    })
    .unwrap();
    assert_eq!(checks, 3);
    assert_eq!(warm.child().id(), pid);
    assert!(warm.wait().unwrap());
    assert_eq!(warm.token.generation, 17);
    assert_eq!(warm.token.seq, 1);
    assert!(!GATE.load(Ordering::Acquire));
    let mut cold = launch(None, || Ok(())).unwrap();
    assert!(cold.wait().unwrap());
    assert_ne!(cold.child().id(), pid);
    assert_ne!(cold.token.scope, warm.token.scope);
}

#[test]
fn switching_projects_during_checkout_rejects_even_an_identical_chain() {
    static GATE: AtomicBool = AtomicBool::new(false);
    let (original, manager) = fixture();
    let mut replacement = original.clone();
    replacement.id.push_str("-other");
    let hosts = Hosts::default();
    let states = Index::new();
    let resolve = |project| hosts.requested_chain(project, &states, &manager, "one", true, None);
    let approved = resolve(&original).unwrap();
    assert!(approved == resolve(&replacement).unwrap());

    let pending = Pending::start(&GATE, LIMIT, spawn).unwrap();
    let process = published(&pending, handle);
    let mut projects = [&original, &replacement].into_iter();
    let result = launch(Some(pending), || {
        let current = projects.next().unwrap();
        if current.id != original.id || resolve(current)? != approved {
            return Err("Request changed".into());
        }
        Ok(())
    });
    assert_eq!(result.err().as_deref(), Some("Request changed"));
    reaped(process, &GATE);
}

#[test]
fn revoked_request_before_or_after_checkout_never_retries() {
    static GATE: AtomicBool = AtomicBool::new(false);
    for warm in [false, true] {
        for reject_at in [1, 2] {
            let pending = warm.then(|| Pending::start(&GATE, LIMIT, spawn).unwrap());
            let process = pending.as_ref().map(|p| published(p, handle));
            let mut checks = 0;
            let result = launch(pending, || {
                checks += 1;
                if checks == reject_at {
                    return Err("Request no longer authorized".into());
                }
                Ok(())
            });
            assert_eq!(
                result.err().as_deref(),
                Some("Request no longer authorized")
            );
            assert_eq!(checks, reject_at);
            if let Some(process) = process {
                reaped(process, &GATE);
            }
        }
    }
}

#[test]
fn exit_and_lost_pipe_fall_back_only_before_start() {
    static GATE: AtomicBool = AtomicBool::new(false);
    for exited in [true, false] {
        let pending = Pending::start(&GATE, LIMIT, spawn).unwrap();
        let process = published(&pending, |process| {
            let owned = handle(process);
            if exited {
                process.child.kill().unwrap();
                process.child.wait().unwrap();
            } else {
                // Replace the reply endpoint with a disconnected pipe.
                process.output = io::pipe().unwrap().0;
            }
            owned
        });
        let mut checks = 0;
        let mut worker = launch(Some(pending), || {
            checks += 1;
            Ok(())
        })
        .unwrap();
        assert_eq!(checks, 4, "The new cold process needs its own check");
        reaped(process, &GATE);
        assert!(worker.wait().unwrap());
    }
}

#[test]
fn expiry_and_failed_creation_free_the_slot_without_a_claim() {
    static GATE: AtomicBool = AtomicBool::new(false);
    let failed = Pending::start(&GATE, LIMIT, || Err(io::Error::other("fixture failure"))).unwrap();
    released(&GATE);
    assert!(failed.take(Duration::ZERO).is_none());

    let expired = Pending::start(&GATE, LIFETIME, spawn).unwrap();
    let process = published(&expired, handle);
    reaped(process, &GATE);
    assert!(expired.take(Duration::ZERO).is_none());
}

#[test]
fn late_creation_cannot_replace_the_cold_worker_or_serve_another_request() {
    static GATE: AtomicBool = AtomicBool::new(false);
    let (started, process) = mpsc::channel();
    let (resume, wait) = mpsc::channel();
    let pending = Pending::start(&GATE, LIMIT, move || {
        let mut process = spawn()?;
        started.send(handle(&mut process)).unwrap();
        let _ = wait.recv_timeout(LIMIT);
        Ok(process)
    })
    .unwrap();
    let process = process.recv_timeout(LIMIT).unwrap();
    let mut worker = launch(Some(pending), || Ok(())).unwrap();
    assert!(Pending::start(&GATE, LIMIT, spawn).is_none());
    resume.send(()).unwrap();
    reaped(process, &GATE);
    assert!(worker.wait().unwrap());
}
