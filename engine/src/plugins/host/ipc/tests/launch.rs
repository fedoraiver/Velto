//! Only generated state bytes and the metadata-only child fixture.
use super::*;
use crate::plugins::host::worker::Rack;
use velto_protocol::editor_surface::{EditorStream, EditorSurface};

fn saved(bytes: usize) -> (Device, Snapshot, Vec<u8>) {
    let mut fx = device("fx");
    let state = Snapshot {
        component: vec![17; bytes],
        controller: Some(vec![42, 0, 255]),
    };
    fx.state = Some(StateRef::capture(&fx.plugin_id(), 1, &state).unwrap());
    let mut wire = Vec::new();
    write_snapshot(&mut wire, &state).unwrap();
    (fx, state, wire)
}

#[test]
fn editor_launch_joins_both_checks_before_initialization_and_verifies_readback() {
    let (fx, state, mut wire) = saved(1024);
    let devices = [fx];
    let (tx, rx) = mpsc::channel();
    let (states, verified) = prepare_startup(
        true,
        || {
            rx.recv_timeout(Duration::from_secs(5)).unwrap();
            read_startup(&mut wire.as_slice(), &devices, &mut [])
        },
        || {
            tx.send(()).unwrap();
            thread::current().id()
        },
    )
    .unwrap();
    assert_ne!(verified, thread::current().id());
    assert_eq!(states, [Some(state)]);
    let mut rack = Rack::new(&devices, states.clone(), 48000, false).unwrap();
    let binding = Binding::probe(&mut rack, &devices).unwrap();
    assert!(binding[0].enabled && binding[0].initial.is_none());
    let mut changed = states;
    changed[0].as_mut().unwrap().controller = None;
    let mut rack = Rack::new(&devices, changed, 48000, false).unwrap();
    assert!(Binding::probe(&mut rack, &devices).is_err());

    for overlap in [false, true] {
        let mut input = wire.as_slice();
        let (_, rejected) = prepare_startup(
            overlap,
            || read_startup(&mut input, &devices, &mut []),
            || Err::<(), _>("changed binary"),
        )
        .unwrap();
        assert!(input.is_empty());
        assert_eq!(rejected, Err("changed binary"));
        for index in [0, wire.len() - 1] {
            wire[index] ^= 1;
            assert!(
                prepare_startup(
                    overlap,
                    || read_startup(&mut wire.as_slice(), &devices, &mut []),
                    || (),
                )
                .is_err()
            );
            wire[index] ^= 1;
        }
    }
}

#[test]
#[ignore = "silent startup benchmark with synthetic verification work"]
fn editor_launch_startup_benchmark() {
    let (fx, state, wire) = saved(1024 * 1024);
    let devices = [fx];
    let mut samples = [vec![], vec![]];
    // Alternate the order to reduce warm-up bias. Both branches verify
    // exactly the same two buffers. No file or vendor library is opened.
    for round in 0..11 {
        for overlap in [round % 2 == 0, round % 2 != 0] {
            let start = Instant::now();
            let (states, digest) = prepare_startup(
                overlap,
                || read_startup(&mut wire.as_slice(), &devices, &mut []),
                || StateRef::capture(&devices[0].plugin_id(), 1, &state).unwrap(),
            )
            .unwrap();
            let verified = Instant::now();
            assert_eq!(Some(&digest), devices[0].state.as_ref());
            let mut rack = Rack::new(&devices, states, 48000, false).unwrap();
            let initialized = Instant::now();
            let binding = Binding::probe(&mut rack, &devices).unwrap();
            let readback = Instant::now();
            assert!(binding[0].enabled);
            samples[usize::from(overlap)].push([
                verified - start,
                initialized - verified,
                readback - initialized,
                readback - start,
            ]);
        }
    }
    for (mode, samples) in ["serial", "overlap"].into_iter().zip(samples) {
        for (index, name) in ["two checks", "fixture init", "state readback", "total"]
            .into_iter()
            .enumerate()
        {
            let mut times: Vec<_> = samples.iter().map(|s| s[index]).collect();
            times.sort_unstable();
            eprintln!("synthetic 1 MiB {mode} {name} median={:?}", times[5]);
        }
    }
}

#[test]
#[ignore = "silent isolated process and editor handoff benchmark"]
fn editor_launch_worker_benchmark() {
    for restore in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::beside(&dir.path().join("silent.velto"));
        let fx = if restore {
            let (fx, state, _) = saved(1024 * 1024);
            fx.state.as_ref().unwrap().save(&store, &state).unwrap();
            fx
        } else {
            device("fx")
        };
        let start = Instant::now();
        let mut worker = Worker::start(7, 48000, &[fx], store).unwrap();
        let sent = Instant::now();
        assert!(worker.wait().unwrap());
        let ready = Instant::now();
        assert_eq!(worker.infos[0].initial.is_none(), restore);
        eprintln!(
            "silent restore={restore} spawn+dispatch={:?} init+IPC={:?}",
            sent - start,
            ready - sent
        );
        for nonce in [1, 2] {
            let begin = Instant::now();
            worker.begin_open(0, true).unwrap();
            assert!(worker.wait().unwrap());
            let measured = Instant::now();
            let m = worker.infos[0].editor_metrics.unwrap();
            let surface = EditorSurface {
                x: 10,
                y: 20,
                width: m.width,
                height: m.height,
                visible: true,
                scroll_x: 0,
                scroll_y: 0,
                scale: 1.,
                occlusions: Default::default(),
                stream: Some(EditorStream {
                    nonce: [nonce; 16],
                    width: m.width,
                    height: m.height,
                }),
            };
            worker
                .place_editors(vec![Update {
                    index: 0,
                    desktop_pid: 42,
                    surface: Some(surface),
                }])
                .unwrap();
            assert!(worker.wait().unwrap());
            let placed = Instant::now();
            assert!(worker.editor(0, "focus").unwrap());
            assert!(worker.infos[0].editor_focused);
            eprintln!(
                "silent restore={restore} reopen={} view+metrics={:?} placement={:?} focus={:?}",
                nonce == 2,
                measured - begin,
                placed - measured,
                placed.elapsed()
            );
            assert!(worker.editor(0, "close").unwrap());
        }
    }
}
