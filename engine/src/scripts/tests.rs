use super::*;
use serde_json::json;

fn context() -> Value {
    json!({
        "revision": 14,
        "project": {"id":"project", "title":"Test", "tracks":[{"id":"keys","gain_db":-6}]},
        "transport": {"beat":3.0, "master_gain": -3},
        "selection": {"track":"keys", "clip":"verse", "notes":[
            {"id":"a","source_id":"p:0","track":"keys","clip":"verse","velocity":1},
            {"id":"b","source_id":"p:1","track":"keys","clip":"verse","velocity":127}
        ]},
        "events":[{"type":"selection"}],
        "graph":{"outputs":["master"]}, "ui":{"panel":"piano"}
    })
}

fn finish(mut job: Job) -> Reply {
    let end = Instant::now() + Duration::from_secs(8);
    loop {
        if let Some(result) = job.poll() {
            assert!(job.poll().is_none());
            return result;
        }
        assert!(Instant::now() < end, "Worker failed to terminate");
        thread::sleep(Duration::from_millis(5));
    }
}

fn run(source: &str, args: Value) -> Reply {
    finish(launch(source.into(), context(), args, 5000).unwrap())
}

#[test]
fn settings_only_worker_keeps_queries_separate_from_its_final_reply() {
    let job = launch(
        "def run(ctx): return ctx.keyboard.get_keymaps(command='velto.settings').active".into(),
        json!({"capabilities":["ui.read"]}),
        json!({}),
        5000,
    )
    .unwrap();
    let request = job.requests.recv_timeout(Duration::from_secs(5)).unwrap();
    let events::ReadQuery::Keymaps(query) = request.query else {
        panic!("Expected a keymap query");
    };
    assert_eq!(query.command.as_deref(), Some("velto.settings"));
    request
        .reply
        .send(json!({"jsonrpc":"2.0","id":2,"result":{"active":"mine"}}))
        .unwrap();
    assert_eq!(finish(job).unwrap()["result"], "mine");
}

#[test]
fn example_returns_deterministic_selection_only_changes_at_both_limits() {
    let source = include_str!("../../../examples/actions/humanize_notes.py");
    let run_once = || run(source, json!({"amount":9,"seed":123})).unwrap();
    let body = run_once();
    assert_eq!(body, run_once());
    assert_eq!(body["result"], json!({"changed":2,"amount":9,"seed":123}));
    assert_eq!(body["edits"].as_array().unwrap().len(), 2);
    for (i, id, range) in [(0, "a", 2..=10), (1, "b", 118..=126)] {
        let edit = &body["edits"][i];
        assert!(range.contains(&edit["velocity"].as_u64().unwrap()));
        assert_eq!(
            *edit,
            json!({
                "op":"edit_note","action":"update","track":"keys","clip":"verse",
                "note_id":id,"velocity":edit["velocity"],
            })
        );
    }
    assert_eq!(body["actions"], json!([]));
    let error = finish(
        launch(
            source.into(),
            json!({"selection":{"notes":[]}}),
            json!({}),
            5000,
        )
        .unwrap(),
    )
    .unwrap_err();
    assert!(error.contains("Select one or more notes"), "{error}");
}

#[test]
fn snapshot_is_immutable_and_failed_blocks_do_not_enqueue_anything() {
    let source = r#"
import os, sys
from velto_sdk import Context
def run(ctx: Context):
    assert sys.flags.isolated and sys.flags.no_site
    assert "" not in sys.path and os.getcwd() not in sys.path
    assert ctx.selection.notes[0].source_id == "p:0"
    assert ctx.mixer.master_gain == -3 and ctx.mixer.tracks[0].id == "keys"
    assert ctx.graph.outputs == ("master",) and ctx.events[0].type == "selection"
    try:
        with ctx.transaction("discard") as tx:
            tx.update_note(ctx.selection.notes[0], velocity=8)
            ctx.actions.stop()
            ctx.selection.notes[0].velocity = 42
    except AttributeError:
        pass
    try:
        tx.set_track("keys", mute=True)
    except RuntimeError:
        pass
    else:
        raise AssertionError("Closed transaction was writable.")
    print("Action started")
    print("diagnostic", file=sys.stderr)
    ctx.actions.seek(1.25)
    ctx.ui.show_panel("mixer")
    ctx.ui.set_tool("draw")
    return ctx.selection.notes[0]
"#;
    let body = run(source, json!({})).unwrap();
    assert_eq!(body["edits"], json!([]));
    assert_eq!(
        body["actions"],
        json!([
            {"id":"velto.seek","arguments":{"beat":1.25}},
            {"id":"ui.show_panel","arguments":{"panel":"mixer"}},
            {"id":"ui.set_tool","arguments":{"tool":"draw"}},
        ])
    );
    assert_eq!(body["result"], context()["selection"]["notes"][0]);
    assert_eq!(body["logs"], json!(["Action started", "diagnostic"]));
}

#[test]
fn replies_are_bounded_and_exceptions_include_the_action_line() {
    let error = run(
        "def run(ctx):\n    raise ValueError('bad argument')",
        json!({}),
    )
    .unwrap_err();
    assert!(
        error.contains("line 2") && error.contains("bad argument"),
        "{error}"
    );
    let logs = run(
        "def run(ctx):\n    for _ in range(100): print('x'*2000)",
        json!({}),
    )
    .unwrap();
    assert_eq!(logs["logs"].as_array().unwrap().len(), 64);
    assert_eq!(logs["logs"][0].as_str().unwrap().len(), 512);
    let error = run("def run(ctx): return 'x' * 1200000", json!({})).unwrap_err();
    assert!(error.contains("1 MiB"), "{error}");
    assert!(launch(" ".repeat(256 * 1024 + 1), context(), json!({}), 1).is_err());
    assert!(launch(String::new(), context(), json!([]), 1).is_err());
    assert!(decode(br#"{"jsonrpc":"2.0","id":2,"result":{}}"#).is_err());
}

#[test]
fn timeout_cancellation_and_drop_release_the_supervisor() {
    let sleeping = "def run(ctx):\n    import time\n    time.sleep(30)";
    let timeout = launch(sleeping.into(), context(), json!({}), 300).unwrap();
    assert!(finish(timeout).unwrap_err().contains("timed out"));
    let mut job = launch(sleeping.into(), context(), json!({}), 5000).unwrap();
    assert!(job.poll().is_none());
    job.cancel();
    assert_eq!(finish(job).unwrap_err(), CANCELLED);
    let job = launch(sleeping.into(), context(), json!({}), 5000).unwrap();
    let flag = Arc::clone(&job.cancelled);
    drop(job);
    let end = Instant::now() + Duration::from_secs(3);
    while Arc::strong_count(&flag) > 1 {
        assert!(Instant::now() < end);
        thread::sleep(Duration::from_millis(5));
    }
    assert!(flag.load(Ordering::Relaxed));
}
