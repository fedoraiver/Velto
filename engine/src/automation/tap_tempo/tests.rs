use super::*;
use sha2::{Digest, Sha256};
use std::fs;

fn project() -> (tempfile::TempDir, Session) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("copy.velto");
    fs::write(&path, include_str!("../../../../examples/Sketch.velto")).unwrap();
    let session = Session::open(path, dir.path().join("settings.json"));
    (dir, session)
}

fn install_actions(dir: &tempfile::TempDir, session: &mut Session) {
    let source = r#"def run(ctx, mode=None):
    if mode:
        ctx.actions.invoke("velto.tap_tempo", mode=mode)
    t = ctx.trigger
    if "history" not in t:
        return sorted(t)
    return [t.id, t.window, t.panel, t.source, t.time_us,
            [[p.time_us, p.source, p.received_us] for p in t.history]]
"#;
    fs::write(dir.path().join("read.py"), source).unwrap();
    let entry = |id: &str, permissions: &[&str]| {
        json!({
            "id":id,"name":"Read trigger","description":"Inspect the input snapshot",
            "permissions":permissions,"path":"read.py","sha256":format!("{:x}",Sha256::digest(source)),
            "inputSchema":{"type":"object","properties":{"mode":{"type":"string"}}},
            "when":"window != blocked", "timeout_ms":30000
        })
    };
    let manifest = dir.path().join("actions.json");
    fs::write(
        &manifest,
        json!({"actions":[
            entry("user.read",&["ui.read","actions.invoke"]),
            entry("user.other",&["ui.read"]),
            entry("user.private",&[]),
            entry("user.apply",&["ui.read","actions.invoke","project.write"])
        ]})
        .to_string(),
    )
    .unwrap();
    session.trust_actions(manifest).unwrap();
}

fn wait(session: &mut Session, job: &Value) -> Value {
    let deadline = Instant::now() + std::time::Duration::from_secs(35);
    loop {
        session.poll_automation();
        let task = session
            .automation
            .tasks(job["job"].as_u64(), false)
            .unwrap()["tasks"][0]
            .clone();
        if task["state"] != "running" {
            return task;
        }
        assert!(Instant::now() < deadline);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

#[test]
fn script_inputs_are_scoped_frozen_and_permission_checked() {
    let (dir, mut s) = project();
    install_actions(&dir, &mut s);
    let request = |id: &str, window: &str, time: u64| {
        let mut req = tap(window, time);
        req["id"] = json!(id);
        req
    };
    assert_eq!(
        run(&mut s, request("user.read", "blocked", 0))
            .unwrap_err()
            .0,
        "unavailable"
    );
    let mut first = request("user.read", "a", 100);
    first["ui"] = json!({"window":"a","panel":"piano","revision":s.doc.revision});
    let a = run(&mut s, first).unwrap();
    let b = run(&mut s, request("user.read", "b", 100)).unwrap();
    let c = run(&mut s, request("user.other", "a", 100)).unwrap();
    let mut next = request("user.read", "a", 500_100);
    next["input"]["source"] = json!("keyboard");
    let d = run(&mut s, next).unwrap();
    let first = wait(&mut s, &a);
    assert_eq!(first["result"][2], "piano", "{first}");
    for job in [a, b, c] {
        let task = wait(&mut s, &job);
        assert_eq!(task["result"][5].as_array().unwrap().len(), 1);
    }
    let task = wait(&mut s, &d);
    let result = &task["result"];
    assert_eq!(result[0], "user.read");
    assert_eq!(result[1], "a");
    assert_eq!(result[3], "keyboard");
    assert_eq!(result[4], 500_100);
    assert_eq!(result[5][0][0], 100);
    assert_eq!(result[5][1][0], 500_100);
    assert!(result[5][1][2].is_u64());
    let private = run(&mut s, request("user.private", "a", 200)).unwrap();
    assert_eq!(wait(&mut s, &private)["result"], json!(["id", "origin"]));
}

#[test]
fn deferred_taps_use_the_trigger_and_require_write_permission_to_apply() {
    let (dir, mut s) = project();
    install_actions(&dir, &mut s);
    let mut invoke = |id: &str, time: u64, mode: &str| {
        let mut req = tap("pad", time);
        req["id"] = json!(id);
        req["arguments"] = json!({"mode":mode});
        let job = run(&mut s, req).unwrap();
        wait(&mut s, &job)
    };
    assert_eq!(invoke("user.other", 0, "tap")["code"], "denied");
    assert_eq!(invoke("user.read", 100, "tap")["tap_tempo"]["count"], 1);
    assert_eq!(
        invoke("user.read", 500_100, "tap")["tap_tempo"]["bpm"],
        120.
    );
    assert_eq!(invoke("user.read", 800_000, "apply")["code"], "denied");
    assert_eq!(invoke("user.apply", 900_000, "apply")["state"], "completed");
    assert_eq!(s.project().unwrap().tempo, 120.);
    assert_eq!(s.undo.len(), 1);
}

fn run(session: &mut Session, request: Value) -> Outcome<Value> {
    session.run_command(serde_json::from_value(request).unwrap(), "cli")
}

fn tap(window: &str, time_us: u64) -> Value {
    json!({"op":"execute_action","id":TAP_TEMPO,"window":window,
        "input":{"time_us":time_us,"source":"pointer"}})
}

fn mode(window: &str, mode: &str) -> Value {
    json!({"op":"execute_action","id":TAP_TEMPO,"window":window,"arguments":{"mode":mode}})
}

#[test]
fn five_taps_preview_then_apply_and_undo_once() {
    let (_dir, mut s) = project();
    let original = s.doc.source.clone();
    let revision = s.doc.revision;
    for i in 0..5 {
        let mut request = tap("main", i * 500_000);
        if i % 2 == 1 {
            request["input"]["source"] = json!("keyboard");
        }
        let preview = run(&mut s, request).unwrap();
        assert_eq!(preview["count"], i + 1);
        if i > 0 {
            assert_eq!(preview["bpm"], 120.0);
        } else {
            assert!(preview["bpm"].is_null());
        }
        assert_eq!(s.doc.revision, revision);
        assert!(s.undo.is_empty());
    }
    assert_eq!(fs::read_to_string(&s.path).unwrap(), original);
    let mut apply = mode("main", "apply");
    assert_eq!(run(&mut s, apply.clone()).unwrap_err().0, "invalid");
    apply["revision"] = json!(revision);
    apply["arguments"]["last_time_us"] = json!(2_000_000);
    let result = run(&mut s, apply.clone()).unwrap();
    assert_eq!(result["revision"], revision + 1);
    assert_eq!(s.project().unwrap().tempo, 120.);
    assert_eq!(s.undo.len(), 1);
    assert_eq!(run(&mut s, apply).unwrap_err().0, "conflict");
    assert_eq!(run(&mut s, mode("main", "status")).unwrap()["count"], 0);
    run(&mut s, json!({"op":"undo","revision":revision+1})).unwrap();
    assert_eq!(fs::read_to_string(&s.path).unwrap(), original);
    assert!(s.undo.is_empty());
}

#[test]
fn independent_windows_sources_and_restarts() {
    let (_dir, mut s) = project();
    let mut mcp = tap("main", 100);
    mcp["origin"] = json!("mcp");
    run(&mut s, tap("main", 0)).unwrap();
    run(&mut s, tap("detached", 0)).unwrap();
    assert_eq!(run(&mut s, mcp).unwrap()["count"], 1);
    assert_eq!(run(&mut s, tap("detached", 750_000)).unwrap()["bpm"], 80.);
    for time in [500_000, 950_000, 1_500_000, 2_000_000] {
        run(&mut s, tap("main", time)).unwrap();
    }
    assert_eq!(run(&mut s, mode("main", "status")).unwrap()["bpm"], 120.);
    assert_eq!(run(&mut s, mode("main", "reset")).unwrap()["count"], 0);
    assert_eq!(run(&mut s, mode("detached", "status")).unwrap()["count"], 2);
    assert_eq!(run(&mut s, tap("detached", 3_750_001)).unwrap()["count"], 1);
    assert!(s.undo.is_empty());
}

#[test]
fn invalid_inputs_and_stale_previews_cannot_write() {
    let (_dir, mut s) = project();
    let mut mismatch = tap("a", 10);
    mismatch["ui"] = json!({"window":"b","revision":s.doc.revision});
    for bad in [
        mismatch,
        tap("", 10),
        mode("a", "tap"),
        mode("a", "unknown"),
    ] {
        assert_eq!(run(&mut s, bad).unwrap_err().0, "invalid");
    }
    run(&mut s, tap("a", 100)).unwrap();
    for time in [0, 100, 150_099] {
        assert_eq!(run(&mut s, tap("a", time)).unwrap_err().0, "invalid");
    }
    assert_eq!(run(&mut s, tap("a", 150_100)).unwrap()["bpm"], 400.);
    let mut apply = mode("a", "apply");
    apply["revision"] = json!(s.doc.revision);
    apply["arguments"]["last_time_us"] = json!(150_100);
    run(&mut s, tap("a", 300_100)).unwrap();
    assert_eq!(run(&mut s, apply.clone()).unwrap_err().0, "conflict");
    apply["arguments"]["last_time_us"] = json!(300_100);
    let external = s.doc.source.replace("tempo 108", "tempo 105");
    fs::write(&s.path, &external).unwrap();
    assert_eq!(run(&mut s, apply).unwrap_err().0, "conflict");
    assert_eq!(fs::read_to_string(&s.path).unwrap(), external);
    assert!(s.undo.is_empty());
}
