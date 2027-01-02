//! A virtual clock drives the desktop queue. Keep the simulated worker
//! schedule and round trip identical when comparing polling policies.
use super::*;

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
enum Path {
    Reopen,
    Add,
    Cold,
}

#[derive(Default, Debug)]
struct Times {
    start: Option<Duration>,
    open: Option<Duration>,
    measured: Duration,
    full_host_reads: usize,
    probes: usize,
}

fn drive(path: Path, fixed: bool) -> Times {
    let (mut q, doc) = if path == Path::Add {
        placed(&Desktop::default())
    } else {
        let doc = document(42, "fx");
        let ctx = Context::default();
        let mut studio = Studio::default();
        ctx.data_mut(|d| {
            d.insert_temp(
                Id::new("velto-open-plugin"),
                (doc.revision, "fx".to_owned()),
            )
        });
        studio.open_plugin_from_panel(&ctx, &doc);
        (studio.plugin_launches, doc)
    };
    let ms = Duration::from_millis;
    let base = Instant::now();
    let mut now = base;
    let mut catalog = None;
    let mut host = None;
    let mut times = Times::default();
    for _ in 0..40 {
        let job = &q.jobs[0];
        let step = job.step;
        now = now.max(job.due);
        let (ticket, cmd) = q.next(&doc, now).unwrap();
        let op = cmd["op"].as_str().unwrap();
        assert!(q.next(&doc, now + ms(500)).is_none());
        let elapsed = now - base;
        let reply = match step {
            Step::LostEditor | Step::CheckRestart | Step::Restart { .. } | Step::Restarting => {
                panic!("the editor remained available throughout the timing fixture")
            }
            Step::Inspect | Step::Starting => {
                times.full_host_reads += 1;
                if path == Path::Reopen || host.is_some_and(|until| now >= until) {
                    running(false)
                } else {
                    hosts(host.is_some())
                }
            }
            Step::Catalog => json!({"ok":true,"result":{"discovered":false}}),
            Step::Discover => {
                assert_eq!(path, Path::Cold);
                assert!(catalog.replace(now + ms(55)).is_none());
                json!({"ok":true,"result":{"busy":true}})
            }
            Step::Discovering => {
                let busy = now < catalog.unwrap();
                json!({"ok":true,"result":{"busy":busy,"discovered":!busy,"modules":[
                    {"format":"vst3","fingerprint":"a".repeat(64),"classes":[{"cid":CID}]}
                ]}})
            }
            Step::Start => {
                assert!(times.start.replace(elapsed).is_none());
                assert_eq!(cmd["isolated"], true);
                assert!(host.replace(now + ms(45)).is_none());
                hosts(true)
            }
            Step::Waiting { .. } => {
                assert_eq!(op, "list_plugin_editors");
                times.probes += 1;
                starting(now < host.unwrap())
            }
            Step::Show { generation } => {
                assert_eq!(generation, 9);
                assert_eq!(cmd["embed_ticket"], ticket);
                assert!(times.open.replace(elapsed).is_none());
                editor_ack(true)
            }
            Step::Opening { .. } | Step::Preparing { .. } => {
                times.probes += 1;
                let age = elapsed - times.open.unwrap();
                let mut reply = editors(age >= ms(12), age < ms(12));
                if age < ms(30) {
                    reply["result"]["editors"]["fx"]["editor_metrics"] = Value::Null;
                }
                reply
            }
        };
        now += ms(8);
        let progress = q.receive_at(ticket, op, &reply, false, now).unwrap();
        if matches!(progress, Progress::Open { native: true, .. }) {
            assert_eq!(q.ready.len(), 1);
            assert!(q.jobs.is_empty());
            assert!(q.monitor_request(&doc, now).is_none());
            assert!(q.monitor_request(&doc, now + POLL).is_some());
            times.measured = now - base;
            return times;
        }
        assert!(matches!(progress, Progress::Next(_)));
        if fixed {
            // Previous desktop polled the full host list while starting and
            // waited 200 ms for every catalog, worker and editor observation.
            let job = &mut q.jobs[0];
            if let Step::Waiting { started } = job.step {
                job.step = if started {
                    Step::Starting
                } else {
                    Step::Inspect
                };
            }
            if matches!(
                job.step,
                Step::Discovering | Step::Starting | Step::Opening { .. } | Step::Preparing { .. }
            ) {
                job.due = now + ms(200);
            }
        }
    }
    panic!("Launch did not reach the measured handoff");
}

#[test]
fn editor_launch_virtual_clock_benchmark() {
    for path in [Path::Reopen, Path::Add, Path::Cold] {
        let before = drive(path, true);
        let after = drive(path, false);
        eprintln!("simulated {path:?} queue to measured view fixed={before:?} adaptive={after:?}");
        assert_eq!(after.start.is_some(), path != Path::Reopen);
        assert_eq!(
            after.full_host_reads,
            if path == Path::Reopen { 1 } else { 2 }
        );
        assert!(after.measured < before.measured);
        assert!(after.measured - after.open.unwrap() >= Duration::from_millis(30));
    }
}

#[test]
fn editor_launch_probes_back_off_and_cannot_replace_a_host_identity_check() {
    for invalid in ["project_id", "revision", "busy"] {
        let (mut q, doc) = placed(&Desktop::default());
        let (inspect, _) = take(&mut q, &doc);
        q.receive(inspect, "list_plugin_hosts", &hosts(false), false)
            .unwrap();
        let (start, _) = take(&mut q, &doc);
        let mut now = Instant::now();
        q.receive_at(start, "control_plugin_host", &hosts(true), false, now)
            .unwrap();
        for delay in [16, 32, 64, 100, 100] {
            now += Duration::from_millis(delay);
            assert!(q.next(&doc, now - Duration::from_micros(1)).is_none());
            let (ticket, cmd) = q.next(&doc, now).unwrap();
            assert_eq!(cmd["op"], "list_plugin_editors");
            q.receive_at(ticket, "list_plugin_editors", &starting(true), false, now)
                .unwrap();
        }
        now += Duration::from_millis(100);
        let (ticket, _) = q.next(&doc, now).unwrap();
        let mut reply = starting(false);
        reply["result"][invalid] = Value::Null;
        assert!(matches!(
            q.receive_at(ticket, "list_plugin_editors", &reply, false, now),
            Ok(Progress::Done)
        ));
        assert!(q.jobs.is_empty() && q.ready.is_empty());
    }
}
