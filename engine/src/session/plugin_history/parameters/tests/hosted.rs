//! The test worker contains no native loader or processing loop. Exercise the
//! registered example through the private pipe and the public session operations.
use super::*;
use crate::plugin_state::{StateRef, resources::Store};

const CLASS: &str = "0123456789ABCDEF0123456789ABCDEF";
const TRIM: &str = "plugin:fx:host.7.trim";
const WET: &str = "plugin:fx:host.7.mix";
const ACCESS: &str = "examples/adapters/host-access.json";
const PARTS: &str = "examples/adapters/host-parts.json";

fn example() -> (Demo, Value) {
    example_with("examples/adapters/host-range.json")
}

fn example_with(file: &str) -> (Demo, Value) {
    let state = Snapshot {
        component: [
            b"MAP1".as_slice(),
            &0.25f64.to_le_bytes(),
            &0.25f64.to_le_bytes(),
            &[255, 0],
        ]
        .concat(),
        controller: Some(vec![9, 8, 7]),
    };
    registered_example(file, state)
}

fn registered_example(file: &str, state: Snapshot) -> (Demo, Value) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("project.velto");
    let hash = "a".repeat(64);
    let reference = StateRef::capture(&format!("vst3_{CLASS}"), 1, &state).unwrap();
    reference.save(&Store::beside(&path), &state).unwrap();
    let (routing, declarations) = if file == PARTS {
        (
            "send part_bass a:1 low 0\nend\ntrack low \"Bass\"",
            "instrument_part piano fx keys 7 1 \"Piano\"\ninstrument_part bass fx low 1 2 \"Bass\""
                .to_owned(),
        )
    } else {
        (
            "insert b 0",
            format!(
                "plugin_device other keys b vst3 {CLASS} {hash} on\n{}",
                reference.declaration("other")
            ),
        )
    };
    fs::write(
        &path,
        format!(
            "velto 1
title \"Mapping\"
tempo 120
meter 4/4
bars 1
track keys \"Keys\"
insert a 0
{routing}
end
plugin_device fx keys a vst3 {CLASS} {hash} on
{declarations}
{} // keep this
finish",
            reference.declaration("fx"),
        )
        .replace('\n', "\r\n"),
    )
    .unwrap();
    let session = Session::open(path, dir.path().join("settings.json"));
    assert_eq!(session.doc.error, None);
    let store = dir.path().join("store");
    let demo = Demo {
        dir,
        store,
        session,
    };
    let review = demo.tool(&["inspect", file]);
    let mut register = vec![
        "register",
        file,
        "--approve",
        review["sha256"].as_str().unwrap(),
        "--allow",
        "plugins.load",
    ];
    if file == ACCESS {
        register.extend(["--allow", "windows.control"]);
    }
    demo.tool(&register);
    let plan = demo.tool(&[
        "match",
        "--instance-id",
        "fx",
        "--format",
        "vst3",
        "--class-id",
        CLASS,
        "--version",
        "1.2.3",
        "--module-id",
        "fixture",
        "--fingerprint",
        &hash,
    ]);
    (demo, plan)
}

fn bind(demo: &mut Demo, plan: &Value) -> Result<(), String> {
    bind_access(demo, plan, false)
}

fn bind_access(demo: &mut Demo, plan: &Value, access: bool) -> Result<(), String> {
    let path = demo.dir.path().join("match.json");
    let bytes = plan.to_string();
    fs::write(&path, &bytes).unwrap();
    demo.session.bind_adapter_host(
        demo.store.clone(),
        &path,
        &registry::digest(bytes.as_bytes()),
        access,
    )
}

fn start(demo: &mut Demo) -> &mut Session {
    let s = &mut demo.session;
    s.discovery.silent_mapping_module(CLASS);
    s.hosts
        .silent_chain(s.doc.project.as_ref().unwrap(), &s.plugins.index, &s.path);
    s
}

fn rows(s: &mut Session) -> Vec<Value> {
    ok(
        s,
        json!({"op":"query","entity":"parameters","filter":{"instance_id":"fx"}}),
    )["items"]
        .as_array()
        .unwrap()
        .clone()
}

fn part_rows(s: &mut Session, part: &str) -> Vec<Value> {
    ok(
        s,
        json!({"op":"query","entity":"parameters","filter":{"part_id":part}}),
    )["items"]
        .as_array()
        .unwrap()
        .clone()
}

#[test]
fn part_controls_share_state_and_history_but_only_native_addresses_accept_curves() {
    let (mut demo, plan) = example_with(PARTS);
    bind(&mut demo, &plan).unwrap();
    assert!(part_rows(&mut demo.session, "bass").is_empty());
    assert_eq!(
        request(
            &mut demo.session,
            set("plugin:fx:host.7.bass.level", json!(75))
        )["code"],
        "denied"
    );
    let s = start(&mut demo);
    let original = s.doc.source.clone();
    let revision = s.doc.revision;
    let fields = part_rows(s, "bass");
    assert_eq!(fields.len(), 1, "{fields:?}");
    let row = &fields[0];
    assert_eq!(row["instance_id"], "fx");
    assert_eq!(row["midi_channel"], 1);
    assert_eq!(row["output"], 2);
    assert_eq!(row["param_id"], 43);
    assert_eq!(row["unit"], "%");
    assert_eq!(row["value"], 25.);
    assert_eq!(row["normalized_value"], 0.25);
    assert_eq!(row["automatable"], false);
    assert_eq!(row["realtime"], false);
    let address = row["address"].as_str().unwrap();
    let native = row["native_address"].as_str().unwrap();
    assert_eq!(address, "plugin:fx:host.7.bass.level");
    assert_eq!(native, "plugin:fx:vst3_43");
    let raw = ok(s, json!({"op":"get_parameter","address":native}));
    assert_eq!(raw["parameter"]["generation"], row["generation"]);
    assert_eq!(raw["parameter"]["value_source"], "host_start");
    assert_eq!(raw["parameter"]["automatable"], true);
    assert_eq!(raw["parameter"]["writable"], false);
    assert!(part_rows(s, "unknown").is_empty());
    assert_eq!(request(s, set(native, json!(0.75)))["code"], "denied");
    ok(s, set(address, json!(75)));
    assert_eq!(s.doc.revision, revision + 1);
    assert_eq!(s.plugins.index.len(), 1);
    assert_eq!(s.undo.len(), 1);
    assert_eq!(get(s, address), 75.);
    assert_eq!(part_rows(s, "piano")[0]["value"], 25.);
    assert_eq!(get(s, native), 0.25);
    let curve = |target: &str| {
        json!({"op":"transaction","edits":[{"op":"edit_curves","changes":[
            {"action":"add_source","source":{"id":"rise","length":2,"points":[
                {"id":"a","beat":0,"value":0},{"id":"b","beat":2,"value":1}]}},
            {"action":"add_instance","instance":{"id":"lane","source":"rise","start":0,"length":2,
                "target":target,"transform":{"id":"range","from":0,"to":1}}}
        ]}]})
    };
    assert_eq!(request(s, curve(address))["ok"], false);
    ok(s, curve(native));
    assert_eq!(
        ok(s, json!({"op":"get_parameter","address":native,"beat":1}))["value"],
        0.5
    );
    assert_eq!(s.undo.len(), 2);
    ok(s, json!({"op":"undo"}));
    assert_eq!(get(s, address), 75.);
    ok(s, json!({"op":"undo"}));
    assert_eq!(get(s, address), 25.);
    assert_eq!(fs::read_to_string(&s.path).unwrap(), original);
    assert!(s.undo.is_empty());
    ok(s, json!({"op":"redo"}));
    assert_eq!(get(s, address), 75.);
}

#[test]
fn part_controls_are_unavailable_when_the_worker_lacks_a_declared_param_id() {
    // This fixture advertises only ParamID 42. The approved manifest also needs 43.
    let state = Snapshot {
        component: b"LFO\0\0\0\0\0\0\0\0\0".to_vec(),
        controller: Some(vec![0]),
    };
    let (mut demo, plan) = registered_example(PARTS, state);
    bind(&mut demo, &plan).unwrap();
    let s = start(&mut demo);
    let fields = rows(s);
    assert_eq!(fields.len(), 1);
    assert_eq!(fields[0]["param_id"], 42);
    assert_eq!(fields[0]["fallback"], "adapter_unavailable");
    assert!(part_rows(s, "piano").is_empty());
    assert!(part_rows(s, "bass").is_empty());
    assert_eq!(
        request(s, set("plugin:fx:host.7.piano.level", json!(50)))["code"],
        "denied"
    );
    assert!(s.undo.is_empty());
}

#[test]
fn part_controls_recheck_project_routes_and_revoke_the_complete_match() {
    let (mut demo, plan) = example_with(PARTS);
    let mut forged = plan.clone();
    forged["binding"]["parameters"][1]["part"]["output"] = json!(3);
    assert!(bind(&mut demo, &forged).is_err());
    let parts = json!(demo.session.project().unwrap().instrument_parts);
    let change = |parts: &Value| {
        json!({"op":"transaction","edits":[
            {"op":"set_instrument_parts","instance":"fx","parts":parts}
        ]})
    };
    for (field, value) in [
        ("id", json!("lead")),
        ("output", json!(3)),
        ("midi_channel", json!(2)),
    ] {
        let mut changed = parts.clone();
        changed[1][field] = value;
        ok(&mut demo.session, change(&changed));
        assert!(
            bind(&mut demo, &plan)
                .unwrap_err()
                .contains("instrument part")
        );
        ok(&mut demo.session, json!({"op":"undo"}));
    }
    let s = start(&mut demo);
    assert!(part_rows(s, "bass").is_empty());
    assert_eq!(rows(s).len(), 2);
    bind(&mut demo, &plan).unwrap();
    let s = &mut demo.session;
    let bass = part_rows(s, "bass");
    let address = bass[0]["address"].as_str().unwrap();
    let mut changed = parts.clone();
    changed[0]["midi_channel"] = json!(8);
    ok(s, change(&changed));
    let revision = s.doc.revision;
    assert!(part_rows(s, "bass").is_empty());
    let fallback = rows(s);
    assert_eq!(fallback.len(), 2);
    assert!(fallback.iter().all(|r| r["writable"] == false
        && r["fallback"] == "adapter_unavailable"
        && r.get("part_id").is_none()));
    assert_eq!(
        request(s, json!({"op":"get_parameter","address":address}))["code"],
        "denied"
    );
    assert_eq!(request(s, set(address, json!(50)))["code"], "denied");
    assert_eq!(s.doc.revision, revision);
    ok(s, json!({"op":"undo"}));
    assert_eq!(get(s, address), 25.);
    demo.tool(&["disable", "demo.host-parts"]);
    let s = &mut demo.session;
    assert!(part_rows(s, "bass").is_empty());
    assert_eq!(request(s, set(address, json!(50)))["code"], "denied");
    assert!(s.undo.is_empty());
}

#[test]
fn part_controls_require_script_read_and_write_grants_in_addition_to_host_approval() {
    let (mut demo, plan) = example_with(PARTS);
    bind(&mut demo, &plan).unwrap();
    let source = r#"def run(ctx):
    rows = [p for p in ctx.project.parameters if p.get('part_id') == 'bass']
    if 'plugins.read' not in ctx.capabilities:
        assert not rows and 'instrument_parts' not in ctx.project
        try:
            ctx.get_parameter('plugin:fx:host.7.bass.level')
        except ValueError:
            return
        raise AssertionError('Unexpected plugin read')
    row, = rows
    part = next(p for p in ctx.project.instrument_parts if p.id == row.part_id)
    assert (row.instance_id, row.midi_channel, row.output) == (part.instance, part.midi_channel, part.output)
    assert ctx.get_parameter(row.address).value == 25
    assert row.native_address == 'plugin:fx:vst3_43'
    with ctx.transaction() as tx:
        tx.set_parameter(row.address, 50)
"#;
    fs::write(demo.dir.path().join("parts.py"), source).unwrap();
    let script = |id: &str, permissions: &[&str]| {
        json!({
            "id":id, "name":id, "description":"Check shared instrument controls",
            "path":"parts.py", "sha256":format!("{:x}", Sha256::digest(source)), "permissions":permissions
        })
    };
    let path = demo.dir.path().join("actions.json");
    fs::write(&path, json!({"actions":[
        script("user.hidden",&["project.read","windows.control"]),
        script("user.project",&["project.read","plugins.read","project.write","windows.control"]),
        script("user.plugin",&["project.read","plugins.read","plugins.write"]),
        script("user.allowed",&["project.read","plugins.read","project.write","plugins.write"])
    ]}).to_string()).unwrap();
    let s = start(&mut demo);
    s.trust_actions(path).unwrap();
    let hidden = run_script(s, "user.hidden", false);
    assert_eq!(hidden["state"], "completed", "{hidden}");
    for id in ["user.project", "user.plugin"] {
        let denied = run_script(s, id, false);
        assert_eq!(denied["code"], "denied", "{denied}");
    }
    assert!(s.undo.is_empty());
    let allowed = run_script(s, "user.allowed", false);
    assert_eq!(allowed["state"], "completed", "{allowed}");
    assert_eq!(part_rows(s, "bass")[0]["value"], 50.);
    assert_eq!(s.undo.len(), 1);
}

#[test]
fn window_access_is_read_only_scoped_and_independent_from_standard_mappings() {
    let (mut demo, plan) = example_with(ACCESS);
    assert!(bind(&mut demo, &plan).is_err());
    let mut tampered = plan.clone();
    tampered["binding"]["parameters"][0]["source"] = json!("AnotherControl");
    assert!(bind_access(&mut demo, &tampered, true).is_err());
    bind_access(&mut demo, &plan, true).unwrap();
    let store = demo.store.clone();
    let s = start(&mut demo);
    let original = s.doc.source.clone();
    let read = json!({"op":"get_parameter","address":TRIM});
    assert_eq!(request(s, read.clone())["ok"], false);
    assert_eq!(get(s, WET), 25.);
    assert!(s.hosts.editor("fx", 8, "open").is_err());
    s.hosts.editor("fx", 7, "open").unwrap();
    let row = ok(s, read.clone());
    assert_eq!(row["value"], -6.);
    assert_eq!(row["parameter"]["provider"], "window");
    assert_eq!(row["parameter"]["value_source"], "editor_range");
    assert_eq!(row["parameter"]["editor_generation"], 7);
    assert_eq!(row["parameter"]["writable"], false);
    assert!(s.check_script_parameter(TRIM).is_err());
    assert!(s.check_script_parameter(WET).is_ok());
    assert!(
        s.plugin_parameters(Some("fx"), false)
            .unwrap()
            .iter()
            .all(|r| r["address"] != TRIM)
    );
    assert!(rows(s).iter().any(|r| r["address"] == TRIM));
    assert_eq!(request(s, set(TRIM, json!(0)))["ok"], false);
    assert_eq!(
        request(
            s,
            json!({"op":"transaction","edits":[set(WET,json!(75)),set(TRIM,json!(3))]})
        )["ok"],
        false
    );
    assert_eq!(get(s, WET), 25.);
    s.hosts.editor("fx", 7, "close").unwrap();
    assert_eq!(request(s, read.clone())["ok"], false);
    assert_eq!(get(s, WET), 25.);
    s.hosts.editor("fx", 7, "open").unwrap();
    fs::write(store.join(".lock"), "").unwrap();
    assert_eq!(request(s, read)["ok"], false);
    assert!(s.undo.is_empty());
    assert_eq!(s.doc.source, original);
}

#[test]
fn controller_reads_detached_preview_and_global_history_share_the_same_instance() {
    let (mut demo, plan) = example();
    bind(&mut demo, &plan).unwrap();
    assert_eq!(
        request(&mut demo.session, set(TRIM, json!(0)))["code"],
        "denied"
    );
    let s = start(&mut demo);
    let initial = s.doc.source.clone();
    let revision = s.doc.revision;
    let page = s.list_plugin_devices().unwrap();
    let version = &page["devices"][0]["diagnostics"]["plugin_version"];
    assert_eq!(version["adapter_target"], "1.2.3");
    assert_eq!(version["running"], "1.2.3");
    assert_eq!(version["generation"], 7);
    assert_eq!(version["adapter_comparison"], "match");
    let other = &page["devices"][1]["diagnostics"]["plugin_version"];
    assert_eq!(other["running"], "1.2.3");
    assert!(other["adapter_target"].is_null());
    assert_eq!(other["adapter_comparison"], "unknown");
    let fields = rows(s);
    assert_eq!(fields.len(), 4, "{fields:?}");
    let trim = fields.iter().find(|row| row["address"] == TRIM).unwrap();
    assert_eq!(trim["value_source"], "host_controller");
    assert_eq!(trim["module_id"], "fixture");
    assert_eq!(trim["generation"], 7);
    assert_eq!(trim["plugin_version"], "1.2.3");
    assert_eq!(trim["adapter_version"], "1.0.0");
    assert_eq!(trim["param_id"], 42);
    assert_eq!(trim["unit"], "dB");
    assert_eq!(trim["value"], -12.0);
    assert_eq!(trim["writable"], true);
    assert_eq!(trim["automatable"], false);
    let edits = json!([
        set(TRIM, json!(0)),
        set(WET, json!(100)),
        set(TRIM, json!(12))
    ]);
    let preview = ok(s, json!({"op":"preview_transaction","edits":edits}));
    assert_eq!(preview["changed"], true);
    assert_eq!(get(s, TRIM), -12.0);
    assert_eq!(s.doc.revision, revision);
    assert_eq!(fs::read_to_string(&s.path).unwrap(), initial);
    assert!(s.undo.is_empty());
    let saved = ok(s, json!({"op":"transaction","edits":edits}));
    assert_eq!(saved["changed"], true);
    assert_eq!(s.doc.revision, revision + 1);
    assert_eq!(s.doc.source, preview["source"]);
    assert!(s.doc.source.contains(" // keep this\r\n"));
    assert_eq!(s.undo.len(), 1);
    assert_eq!(get(s, TRIM), 12.0);
    assert_eq!(get(s, WET), 100.0);
    assert_eq!(get(s, "plugin:fx:vst3_42"), 0.25);
    let store = Store::beside(&s.path);
    let state = s.plugins.index["fx"].load(&store).unwrap();
    assert!(state.component.ends_with(&[255, 0]));
    assert_eq!(state.controller, Some(vec![9, 8, 7]));
    assert_ne!(s.plugins.index["other"], s.plugins.index["fx"]);
    ok(s, json!({"op":"undo"}));
    assert_eq!(s.doc.source, initial);
    assert_eq!(get(s, TRIM), -12.0);
    assert_eq!(get(s, WET), 25.0);
    let same = ok(
        s,
        json!({"op":"transaction","edits":[set(WET,json!(50)),set(WET,json!(25))]}),
    );
    assert_eq!(same["changed"], false);
    assert_eq!(s.redo.len(), 1);
    ok(s, json!({"op":"redo"}));
    assert_eq!(get(s, WET), 100.0);
    ok(s, set(TRIM, json!(-24)));
    assert_eq!(get(s, TRIM), -24.0);
}

#[test]
fn stale_addresses_bad_batches_and_revocation_never_retarget_a_write() {
    let (mut demo, plan) = example();
    bind(&mut demo, &plan).unwrap();
    let store = demo.store.clone();
    let s = start(&mut demo);
    let original = s.doc.source.clone();
    for bad in [
        set("plugin:fx:host.8.trim", json!(1)),
        set("plugin:fx:vst3_42", json!(0.5)),
        set("plugin:other:host.7.trim", json!(0)),
        set(TRIM, json!(25)),
        set(TRIM, json!("12")),
    ] {
        let response = request(
            s,
            json!({"op":"transaction","edits":[set(WET,json!(50)),bad,set(TRIM,json!(2))]}),
        );
        assert_eq!(response["ok"], false, "{response}");
    }
    let mut stale = set(TRIM, json!(0));
    stale["revision"] = json!(s.doc.revision + 1);
    assert_eq!(request(s, stale)["code"], "conflict");
    assert_eq!(get(s, TRIM), -12.0);
    fs::write(store.join(".lock"), "").unwrap();
    let fallback = rows(s);
    assert_eq!(fallback.len(), 2);
    assert!(
        fallback
            .iter()
            .all(|r| r["writable"] == false && r["fallback"] == "adapter_unavailable")
    );
    assert_eq!(request(s, set(TRIM, json!(0)))["code"], "denied");
    fs::remove_file(store.join(".lock")).unwrap();
    demo.tool(&["disable", "demo.host-range"]);
    let s = &mut demo.session;
    assert_eq!(
        request(s, json!({"op":"get_parameter","address":TRIM}))["code"],
        "denied"
    );
    assert_eq!(request(s, set(WET, json!(50)))["code"], "denied");
    assert_eq!(s.doc.source, original);
    assert!(s.undo.is_empty());
}

#[test]
fn live_changes_are_visible_and_block_stale_state_overwrites() {
    let (mut demo, plan) = example();
    bind(&mut demo, &plan).unwrap();
    let s = start(&mut demo);
    s.hosts.editor("fx", 7, "open").unwrap();
    s.hosts.silent_input(0, "mapped_silent");
    assert_eq!(get(s, TRIM), 6.0);
    assert_eq!(request(s, set(TRIM, json!(0)))["ok"], false);
    assert_eq!(get(s, TRIM), 6.0);
    assert!(s.undo.is_empty());
    s.hosts.stop("fx", Some(7)).unwrap();
    assert_eq!(request(s, set(TRIM, json!(1)))["code"], "denied");
    s.external(s.read());
    assert!(s.plugins.hosted.is_empty());
}

#[test]
fn saving_a_native_change_unblocks_mapped_edits_in_the_same_history() {
    let (mut demo, plan) = example();
    bind(&mut demo, &plan).unwrap();
    let s = start(&mut demo);
    let original = s.doc.source.clone();
    s.hosts.editor("fx", 7, "open").unwrap();
    s.hosts.silent_input(0, "mapped_silent");
    assert_eq!(get(s, TRIM), 6.0);
    assert_eq!(request(s, set(TRIM, json!(0)))["ok"], false);
    let snapshot = json!({"op":"control_plugin_host","revision":s.doc.revision,
                          "instance":"fx","generation":7,"action":"save_state"});
    assert_eq!(request(s, snapshot.clone())["code"], "denied");
    let reply: Value =
        serde_json::from_str(&s.dispatch_from(2, serde_json::from_value(snapshot).unwrap(), "gui"))
            .unwrap();
    assert_eq!(reply["ok"], true, "{reply}");
    let saved = s.doc.source.clone();
    assert_ne!(saved, original);
    ok(s, set(TRIM, json!(0)));
    assert_eq!(s.undo.len(), 2);
    assert_eq!(get(s, TRIM), 0.0);
    for (action, expected, source) in [
        ("undo", 6.0, &saved),
        ("undo", -12.0, &original),
        ("redo", 6.0, &saved),
    ] {
        ok(s, json!({"op":action}));
        assert_eq!(get(s, TRIM), expected);
        assert_eq!(&fs::read_to_string(&s.path).unwrap(), source);
    }
    ok(s, json!({"op":"redo"}));
    assert_eq!(get(s, TRIM), 0.0);
    assert!(s.hosts.contains("fx", 7));
}

#[test]
fn failed_state_restore_retires_the_worker_without_publishing() {
    for fault in ["bad_restore", "stale_controller"] {
        let (mut demo, plan) = example();
        bind(&mut demo, &plan).unwrap();
        let s = start(&mut demo);
        let original = s.doc.source.clone();
        s.hosts.silent_input(0, fault);
        assert_eq!(request(s, set(TRIM, json!(0)))["ok"], false);
        assert_eq!(fs::read_to_string(&s.path).unwrap(), original);
        assert!(!s.hosts.running("fx"));
        assert!(s.undo.is_empty());
    }
}

#[test]
fn action_writes_require_both_grants_and_round_trips_keep_history() {
    let (mut demo, plan) = example();
    bind(&mut demo, &plan).unwrap();
    let path = demo.dir.path().join("actions.json");
    let entry = |id: &str, permissions: &[&str]| {
        json!({
            "id":id, "name":id, "description":"Change a mapped parameter",
            "permissions":permissions, "edits":[set(TRIM,json!(-19.2))]
        })
    };
    fs::write(
        &path,
        json!({"actions":[
            entry("user.project",&["project.write"]),
            entry("user.plugin",&["plugins.write"]),
            entry("user.allowed",&["project.write","plugins.write"])
        ]})
        .to_string(),
    )
    .unwrap();
    let s = start(&mut demo);
    s.trust_actions(path).unwrap();
    let run = |s: &mut Session, id: &str| -> Value {
        let cmd = serde_json::from_value(json!({"op":"execute_action","id":id})).unwrap();
        serde_json::from_str(&s.dispatch_from(2, cmd, "cli")).unwrap()
    };
    for id in ["user.project", "user.plugin"] {
        assert_eq!(run(s, id)["code"], "denied");
    }
    assert!(s.undo.is_empty());
    let result = run(s, "user.allowed");
    assert_eq!(result["ok"], true, "{result}");
    let value = get(s, TRIM);
    assert!((value.as_f64().unwrap() + 19.2).abs() < 1e-12);
    ok(s, set(TRIM, value));
    assert_eq!(s.undo.len(), 1);
}

#[test]
fn match_pin_does_not_override_the_registry_or_the_approved_module() {
    let (mut demo, plan) = example();
    for (pointer, value) in [
        ("/fingerprint", json!("b".repeat(64))),
        ("/version", json!(2)),
        ("/binding/plugin_version", json!("1.2.4")),
        ("/binding/adapter_version", json!("1.0.1")),
        ("/binding/parameters/0/source", json!(44)),
        ("/binding/parameters/0/max", json!(36)),
        ("/binding/permissions", json!([])),
        ("/binding/instance_id", json!("missing")),
    ] {
        let mut changed = plan.clone();
        *changed.pointer_mut(pointer).unwrap() = value;
        assert!(bind(&mut demo, &changed).is_err(), "{pointer}");
    }
    let mut wrong = plan;
    wrong["module_id"] = json!("replacement");
    bind(&mut demo, &wrong).unwrap();
    let s = start(&mut demo);
    let page = s.list_plugin_devices().unwrap();
    let version = &page["devices"][0]["diagnostics"]["plugin_version"];
    assert_eq!(version["running"], "1.2.3");
    assert!(version["adapter_target"].is_null());
    assert_eq!(version["adapter_comparison"], "unknown");
    assert_eq!(rows(s).len(), 2);
    assert_eq!(request(s, set(TRIM, json!(0)))["code"], "denied");
}
