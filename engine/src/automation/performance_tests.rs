//! Only the input producer is present. No device, callback, or rendering.
use super::*;
use crate::audio::Audio;
use sha2::{Digest, Sha256};
use std::{fs, time::Duration};

fn fixture() -> (tempfile::TempDir, Session) {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("copy.velto");
    fs::write(&file, crate::package::sketch_source()).unwrap();
    let mut session = Session::open(file, dir.path().join("settings.json"));
    session.audio = Some(Audio::input_only());
    (dir, session)
}

fn call(s: &mut Session, request: Value) -> Outcome<Value> {
    s.execute(serde_json::from_value(request).unwrap())
}

fn action(id: &str, args: Value) -> Value {
    json!({"op":"execute_action","id":id,"arguments":args})
}

fn views(s: &mut Session) {
    let view = |window: &str, layer: &str| {
        json!({"window":window,"windowFocus":window=="main",
        "revision":s.doc.revision,"keyboard":{"active_layer":layer,"stack":[layer]}})
    };
    let request =
        json!({"op":"sync","view":{"windows":[view("main","piano"),view("other","drums")]}});
    let result: Value =
        serde_json::from_str(&s.dispatch_from(42, serde_json::from_value(request).unwrap(), "gui"))
            .unwrap();
    assert_eq!(result["ok"], true, "{result}");
}

fn install(dir: &tempfile::TempDir, s: &mut Session) {
    let source = r#"def run(ctx, mode, schedule=None):
    if mode == "setup":
        ctx.keyboard.create_layer("lead", "Lead", extends="piano", midi={"velocity": 72})
        ctx.keyboard.bind("lead", "Ctrl+K Ctrl+S", "midi.note", when="windowFocus",
                          id="key", args={"note": 60}, trigger="hold", physical=True)
        ctx.keyboard.activate_layer("lead")
        return [ctx.keyboard.window, ctx.keyboard.active_layer, ctx.keyboard.stack]
    if mode == "activate":
        ctx.keyboard.activate_layer("piano")
    if mode == "persist":
        ctx.keyboard.create_layer("saved")
    if mode == "blind":
        assert "keyboard" not in ctx and "midi" not in ctx and "ui" not in ctx
        assert not hasattr(ctx.keyboard, "layers") and not hasattr(ctx.midi, "time_us")
        ctx.actions.invoke("keyboard.bind", layer="default", key="k", command="velto.stop")
    if mode == "hidden":
        ctx.keyboard.bind("default", "k", "user.private", args={"mode":"activate"})
    if mode == "bad":
        ctx.keyboard.create_layer("bad")
        ctx.keyboard.bind("bad", "Escape", "midi.note", args={"note":60})
    if mode == "notes":
        ctx.midi.play_note(60, 50000, velocity=54, target="keys")
        ctx.midi.play_note(60, 50000, channel=2, delay_ms=40000)
        return ctx.midi.time_us
    if mode == "cancel":
        ctx.midi.cancel(schedule)
    if mode == "raw":
        ctx.actions.invoke("midi.play_note", note=60)
    if mode == "partial":
        ctx.midi.play_note(60)
        ctx.midi.play_note(128)
    if mode == "no_ui":
        with ctx.transaction() as tx:
            tx.set_track("keys", mute=True)
        ctx.ui.show_panel("mixer")
    if mode == "edit":
        with ctx.transaction() as tx:
            tx.set_track("keys", mute=True)
"#;
    let entry = |name: &str, permissions: Value| {
        json!({"id":format!("user.{name}"),"name":name,
         "description":"Test SDK permissions","permissions":permissions,"path":"action.py",
         "sha256":format!("{:x}",Sha256::digest(source)),"timeout_ms":30000,
         "inputSchema":{"type":"object","properties":{"mode":{"type":"string"},"schedule":{"type":"integer"}}},
         "expose_to_mcp":name=="sdk"})
    };
    let manifest = dir.path().join("actions.json");
    fs::write(dir.path().join("action.py"), source).unwrap();
    fs::write(&manifest,json!({"actions":[
        entry("sdk",json!(["ui.read","ui.write","keyboard.write","midi.write","project.write"])),
        entry("private",json!(["ui.write","transport.write","actions.invoke"])),
        entry("persist",json!(["keyboard.write"])),
        entry("other",json!(["midi.write"])),
        entry("blind",json!([]))
    ]}).to_string()).unwrap();
    s.trust_actions(manifest).unwrap();
}

fn finish(s: &mut Session, started: Value) -> Value {
    let deadline = Instant::now() + Duration::from_secs(32);
    loop {
        s.poll_automation();
        let task = s.automation.tasks(started["job"].as_u64(), false).unwrap()["tasks"][0].clone();
        if task["state"] != "running" {
            return task;
        }
        assert!(Instant::now() < deadline, "{task}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn worker(s: &mut Session, id: &str, mode: &str) -> Value {
    let mut request = action(id, json!({"mode":mode}));
    request["window"] = json!("other");
    let job = call(s, request).unwrap();
    finish(s, job)
}

#[test]
fn registry_window_context_and_disconnect_are_scoped() {
    let (_dir, mut s) = fixture();
    let tools = call(&mut s, json!({"op":"describe"})).unwrap();
    for id in [
        "keyboard.activate_layer",
        "keyboard.create_layer",
        "keyboard.bind",
        "midi.play_note",
        "midi.cancel",
    ] {
        let info = call(
            &mut s,
            json!({"op":"describe_action","id":id,"origin":"mcp"}),
        )
        .unwrap();
        let tool = tools["extensions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|v| v["name"] == id)
            .unwrap();
        assert_eq!(info["inputSchema"], tool["inputSchema"]);
    }
    let ctx = json!({"op":"get_context","fields":["keyboard","midi"]});
    let headless = call(&mut s, ctx.clone()).unwrap();
    assert_eq!(headless["keyboard"]["available"], false);
    assert!(headless["midi"]["time_us"].is_u64());
    let activate = action("keyboard.activate_layer", json!({"layer":"piano"}));
    assert_eq!(call(&mut s, activate.clone()).unwrap_err().0, "unavailable");
    views(&mut s);
    assert_eq!(
        call(&mut s, ctx.clone()).unwrap()["keyboard"]["active_layer"],
        "piano"
    );
    assert_eq!(
        call(&mut s, json!({"op":"get_context","window":"other"})).unwrap()["keyboard"]["active_layer"],
        "drums"
    );
    assert_eq!(call(&mut s, activate.clone()).unwrap()["window"], "main");
    let revision = s.doc.revision;
    let req = json!({"op":"sync","view":{"windows":[{"window":"main","windowFocus":true,"revision":revision,"keyboard":{"active_layer":"default"}}]}});
    s.dispatch_from(42, serde_json::from_value(req).unwrap(), "gui");
    assert_eq!(
        call(&mut s, json!({"op":"get_context","window":"other"})).unwrap()["keyboard"]["available"],
        false
    );
    s.disconnect(42);
    assert_eq!(call(&mut s, activate).unwrap_err().0, "unavailable");
    assert_eq!(call(&mut s, ctx).unwrap()["keyboard"]["available"], false);
}

#[test]
fn keyboard_worker_validates_whole_batch_and_installs_only_settings() {
    let (dir, mut s) = fixture();
    install(&dir, &mut s);
    let revision = s.doc.revision;
    let path = s.settings.path().to_owned();
    call(
        &mut s,
        json!({"op":"set_settings","desktop":{"grid":0.5,"workspace":{"custom":123}}}),
    )
    .unwrap();
    let original = fs::read(&path).unwrap();
    assert_eq!(worker(&mut s, "user.sdk", "setup")["code"], "unavailable");
    assert_eq!(worker(&mut s, "user.sdk", "bad")["code"], "invalid");
    assert_eq!(fs::read(&path).unwrap(), original);
    views(&mut s);
    let task = worker(&mut s, "user.sdk", "setup");
    assert_eq!(
        task["result"],
        json!(["other", "drums", ["drums"]]),
        "{task}"
    );
    assert_eq!(task["keyboard"]["requested_layer"], "lead");
    assert_eq!(task["keyboard"]["window"], "other");
    let prefs: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    assert_eq!(prefs["desktop"]["workspace"]["custom"], 123);
    let layer = &prefs["desktop"]["layers"][2];
    assert_eq!(layer["id"], "lead");
    assert_eq!(layer["midi"]["velocity"], 72);
    let b = &layer["bindings"][0];
    assert_eq!(b["key"], "Ctrl+K Ctrl+S");
    assert_eq!(b["command"], "midi.note");
    assert_eq!(b["when"], "windowFocus");
    assert_eq!(b["id"], "key");
    assert_eq!(b["physical"], true);
    assert_eq!(b["trigger"], "hold");
    let events = call(
        &mut s,
        json!({"op":"sync","view":{"window":"main"},"cursor":0}),
    )
    .unwrap();
    let event = events["automation"]["events"]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["topic"] == "ui")
        .unwrap();
    assert_eq!(event["data"]["window"], "other");
    assert_eq!(event["data"]["arguments"]["layer"], "lead");
    assert_eq!(s.doc.revision, revision);
    assert!(s.undo.is_empty());
    fs::write(&path, r#"{"language":"zh"}"#).unwrap();
    assert_eq!(
        call(
            &mut s,
            action("keyboard.create_layer", json!({"id":"conflict"}))
        )
        .unwrap_err()
        .0,
        "settings"
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), r#"{"language":"zh"}"#);
}

#[test]
fn headless_edits_and_grants_stay_independent_of_layout_and_mcp() {
    let (dir, mut s) = fixture();
    install(&dir, &mut s);
    let rev = s.doc.revision;
    call(&mut s,json!({"op":"set_settings","desktop":{"permissions":["keyboard.write","midi.write"],"layouts":{"grant":true}}})).unwrap();
    for (id, mode, code) in [
        ("user.blind", "blind", "denied"),
        ("user.private", "persist", "denied"),
        ("user.private", "raw", "denied"),
        ("user.persist", "activate", "denied"),
        ("user.private", "activate", "unavailable"),
        ("user.sdk", "no_ui", "unavailable"),
    ] {
        let task = worker(&mut s, id, mode);
        assert_eq!(task["code"], code, "{task}");
    }
    let mut req = action("user.sdk", json!({"mode":"hidden"}));
    req["origin"] = json!("gui");
    let start: Value =
        serde_json::from_str(&s.dispatch_from(6, serde_json::from_value(req).unwrap(), "mcp"))
            .unwrap();
    assert_eq!(finish(&mut s, start["result"].clone())["code"], "denied");
    for req in [
        json!({"op":"describe_action","id":"user.private","origin":"gui"}),
        json!({"op":"sync","view":{"window":"fake"}}),
        action("user.private", json!({"mode":"persist"})),
    ] {
        let result: Value =
            serde_json::from_str(&s.dispatch_from(6, serde_json::from_value(req).unwrap(), "mcp"))
                .unwrap();
        assert_eq!(result["code"], "denied", "{result}");
    }
    assert_eq!(
        worker(&mut s, "user.persist", "persist")["state"],
        "completed"
    );
    assert_eq!(s.doc.revision, rev);
    assert!(s.undo.is_empty());
    assert_eq!(worker(&mut s, "user.sdk", "edit")["state"], "completed");
    assert_eq!(s.doc.revision, rev + 1);
    assert_eq!(s.undo.len(), 1);
}

fn held(s: &Session) -> usize {
    s.audio.as_ref().unwrap().live.len()
}

#[test]
fn timed_worker_is_atomic_cancellable_and_revocable() {
    let (dir, mut s) = fixture();
    install(&dir, &mut s);
    let revision = s.doc.revision;
    let mut preview = action("user.sdk", json!({"mode":"notes"}));
    preview["preview"] = json!(true);
    let start = call(&mut s, preview).unwrap();
    assert_eq!(finish(&mut s, start)["code"], "invalid");
    assert_eq!(worker(&mut s, "user.sdk", "partial")["code"], "invalid");
    assert_eq!(held(&s), 0);
    let task = worker(&mut s, "user.sdk", "notes");
    assert_eq!(task["state"], "completed", "{task}");
    let notes = &task["midi"]["notes"];
    assert_eq!(notes[0]["velocity"], 54);
    assert_eq!(notes[1]["channel"], 2);
    assert!(notes[0]["at_us"].as_u64() >= task["result"].as_u64());
    assert_eq!(
        notes[1]["at_us"].as_u64().unwrap() - notes[0]["at_us"].as_u64().unwrap(),
        40_000_000
    );
    assert_eq!(held(&s), 1);
    let schedule = &notes[0]["schedule"];
    for (id, count) in [("user.other", 0), ("user.sdk", 1), ("user.sdk", 0)] {
        let start = call(
            &mut s,
            action(id, json!({"mode":"cancel","schedule":schedule})),
        )
        .unwrap();
        assert_eq!(finish(&mut s, start)["midi"]["cancelled"], count);
    }
    assert_eq!(held(&s), 0);
    let start = call(&mut s, action("user.sdk", json!({"mode":"notes"}))).unwrap();
    call(&mut s, json!({"op":"stop"})).unwrap();
    assert_eq!(finish(&mut s, start)["code"], "cancelled");
    let task = worker(&mut s, "user.sdk", "notes");
    assert_eq!(held(&s), 1);
    s.automation.catalog += 1;
    s.poll_timed(task["midi"]["notes"][1]["at_us"].as_u64().unwrap());
    assert_eq!(held(&s), 0);
    assert_eq!(s.doc.revision, revision);
    assert!(s.undo.is_empty());
}

fn live(s: &mut Session, id: u64) -> Value {
    let packet = json!({"op":"midi_input","action":"note_on","source":"keyboard","window":"main",
        "target":"keys","note":60,"channel":1,"velocity":88,"trigger_id":id.to_string()});
    serde_json::from_str(&s.dispatch_from(8, serde_json::from_value(packet).unwrap(), "client"))
        .unwrap()
}

#[test]
fn timed_releases_preserve_socket_notes_until_transport_stop() {
    let (_dir, mut s) = fixture();
    assert_eq!(live(&mut s, 0)["ok"], true);
    let now = s.midi_time_us();
    let r = call(
        &mut s,
        action(
            "midi.play_note",
            json!({"note":60,"duration_ms":50,"at_us":now+5000000}),
        ),
    )
    .unwrap();
    let note = &r["notes"][0];
    assert_eq!(note["target"], "keys");
    assert_eq!(note["release_us"], now + 5050000);
    call(&mut s, json!({"op":"select","track":"pad"})).unwrap();
    s.poll_timed(now + 4999999);
    assert_eq!(held(&s), 1);
    s.poll_timed(now + 5000000);
    assert_eq!(held(&s), 2);
    s.disconnect(0);
    assert_eq!(held(&s), 2);
    s.poll_timed(now + 5050000);
    assert_eq!(held(&s), 1);
    let delayed = call(
        &mut s,
        action("midi.play_note", json!({"note":60,"delay_ms":50000})),
    )
    .unwrap();
    let cancel = action(
        "midi.cancel",
        json!({"schedule":delayed["notes"][0]["schedule"]}),
    );
    assert_eq!(call(&mut s, cancel).unwrap()["cancelled"], 1);
    for delay in [0, 40000] {
        call(
            &mut s,
            action(
                "midi.play_note",
                json!({"note":60,"duration_ms":60000,"delay_ms":delay}),
            ),
        )
        .unwrap();
    }
    assert_eq!(held(&s), 2);
    call(&mut s, json!({"op":"stop"})).unwrap();
    assert_eq!(held(&s), 0);
    s.poll_timed(now + 50_000_000);
    assert_eq!(held(&s), 0);
    assert_eq!(live(&mut s, 1)["ok"], true);
    assert_eq!(held(&s), 1);
    s.disconnect(8);
    assert_eq!(held(&s), 0);
}

#[test]
fn scheduled_capacity_is_bounded_and_reserved_before_admission() {
    let (_dir, mut s) = fixture();
    for args in [
        json!({"note":128}),
        json!({"note":60,"duration_ms":0}),
        json!({"note":60,"delay_ms":60001}),
        json!({"note":60,"at_us":1,"delay_ms":2}),
        json!({"note":60,"channel":17}),
        json!({"note":60,"target":"external:1"}),
        json!({"note":60,"velocity":0}),
        json!({"note":60,"source":"keyboard"}),
    ] {
        assert_eq!(
            call(&mut s, action("midi.play_note", args)).unwrap_err().0,
            "invalid"
        );
    }
    let note = action(
        "midi.play_note",
        json!({"note":60,"duration_ms":20000,"delay_ms":40000}),
    );
    let now = s.midi_time_us();
    for _ in 0..timed_midi::LIMIT {
        call(&mut s, note.clone()).unwrap();
    }
    assert_eq!(call(&mut s, note.clone()).unwrap_err().0, "busy");
    assert_eq!(live(&mut s, 1)["code"], "busy");
    s.poll_timed(now + 45_000_000);
    assert_eq!(held(&s), timed_midi::LIMIT);
    s.poll_timed(now + 65_000_000);
    assert_eq!(held(&s), 0);
    assert_eq!(live(&mut s, 1)["ok"], true);
    s.disconnect(8);
    // The input-only producer never drains. Even under this pressure every
    // accepted scheduled press can still start and release.
    let note = call(&mut s, note).unwrap();
    for i in 0..256 {
        if live(&mut s, i)["code"] == "busy" {
            break;
        }
        s.disconnect(8);
    }
    let at = note["notes"][0]["at_us"].as_u64().unwrap();
    s.poll_timed(at);
    assert_eq!(held(&s), 1);
    s.poll_timed(at + 20_000_000);
    assert_eq!(held(&s), 0);
}

#[test]
fn keyboard_binding_validation_preserves_defaults_and_scope() {
    let (_dir, mut s) = fixture();
    let request = |args| action("keyboard.bind", args);
    for args in [
        json!({"layer":"missing","key":"a","command":"velto.stop"}),
        json!({"layer":"piano","key":"bogus","command":"velto.stop"}),
        json!({"layer":"piano","key":"a","command":"midi.note","args":{"note":128}}),
        json!({"layer":"default","key":"k","command":"velto.stop","when":"unknown"}),
        json!({"layer":"default","key":"k","command":"layer.activate","args":{"layer":"no"}}),
        json!({"layer":"default","key":"k","command":"velto.set_settings"}),
    ] {
        assert!(call(&mut s, request(args)).is_err());
    }
    assert!(s.settings.desktop().is_none());
    let args = json!({"layer":"default","key":"ctrl+k ctrl+j","command":"layer.activate","args":{"layer":"piano"}});
    let id = call(&mut s, request(args.clone())).unwrap()["saved"][0]["binding"].clone();
    assert!(id.is_string());
    let mut duplicate = args;
    duplicate["id"] = id;
    assert_eq!(call(&mut s, request(duplicate)).unwrap_err().0, "invalid");
    let keys = &s.settings.desktop().unwrap()["keys"];
    assert_eq!(
        keys.as_array().unwrap().len(),
        crate::model::keyboard::keys().len() + 1
    );
}

#[test]
fn pending_deadlines_protect_capacity_against_chords_and_latched_controls() {
    let (_dir, mut s) = fixture();
    let timed = call(
        &mut s,
        action(
            "midi.play_note",
            json!({"note":70, "duration_ms":500, "delay_ms":60000}),
        ),
    )
    .unwrap();
    let send = |s: &mut Session, msg: Value| -> Value {
        serde_json::from_str(&s.dispatch_from(8, serde_json::from_value(msg).unwrap(), "client"))
            .unwrap()
    };
    let mut chord = json!({"op":"midi_input","action":"chord","source":"keyboard",
        "window":"main","targets":["keys","pad"],"channel":1,"velocity":100,
        "notes":(0..32).collect::<Vec<_>>(),"trigger_id":"chord"});
    assert_eq!(send(&mut s, chord.clone())["code"], "busy");
    assert_eq!(held(&s), 0);
    chord["notes"] = json!([60, 64, 67]);
    assert_eq!(send(&mut s, chord)["ok"], true);
    assert_eq!(held(&s), 6);
    let mut busy = false;
    for counter in 0..300 {
        let r = send(
            &mut s,
            json!({"op":"midi_input","action":"cc","source":"keyboard",
            "window":"main","target":"keys","controller":11,"channel":1,"value":counter%128,
            "trigger_id":format!("cc-{counter}")}),
        );
        if r["code"] == "busy" {
            busy = true;
            break;
        }
        assert_eq!(r["ok"], true, "{r}");
    }
    assert!(busy);
    let at = timed["notes"][0]["at_us"].as_u64().unwrap();
    s.poll_timed(at);
    assert_eq!(held(&s), 7);
    s.disconnect(8);
    assert_eq!(held(&s), 1);
    s.poll_timed(at + 500_000);
    assert_eq!(held(&s), 0);
}

#[test]
fn keyboard_actions_share_scale_routes_and_tap_hold_validation() {
    let (_dir, mut s) = fixture();
    call(&mut s,action("keyboard.create_layer",json!({"id":"lead","name":"Lead",
        "midi":{"targets":["keys","pad"]},"mapping":{"layout":"home_row","root":2,"octave":3,"scale":"major"}}))).unwrap();
    let mut bind = json!({"layer":"lead","key":"space","command":"velto.play",
        "tap_hold":{"layer":"missing","threshold_ms":320}});
    let before = s.settings.desktop().cloned();
    assert!(call(&mut s, action("keyboard.bind", bind.clone())).is_err());
    assert_eq!(before.as_ref(), s.settings.desktop());
    bind["tap_hold"]["layer"] = json!("drums");
    call(&mut s, action("keyboard.bind", bind)).unwrap();
    let layers: Vec<crate::model::keyboard::Layer> =
        serde_json::from_value(s.settings.desktop().unwrap()["layers"].clone()).unwrap();
    let lead = layers.iter().find(|x| x.id == "lead").unwrap();
    assert_eq!(
        lead.mapping.as_ref().unwrap().bindings()[0].args["note"],
        50
    );
    assert_eq!(
        lead.bindings[0].tap_hold.as_ref().unwrap().threshold_ms,
        320
    );
    assert_eq!(lead.midi.targets.as_ref().unwrap(), &["keys", "pad"]);
}
