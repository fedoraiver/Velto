//! Only the built-in offline editor is used. No native host is started.
use super::*;

fn fixture() -> Demo {
    let temp = tempfile::tempdir().unwrap();
    let (example, project) = Demo::copy_example(&temp, "editor", "Editor.velto");
    let store = temp.path().join("store");
    let path = temp.path().join("plan.json");
    let manifest = example.join("adapter.json");
    let digest = hash(&manifest);
    let grants = [
        "--approve",
        &digest,
        "--allow",
        "code.run",
        "--allow",
        "plugins.load",
        "--allow",
        "windows.control",
    ];
    tool(
        &store,
        &[&["register", manifest.to_str().unwrap()][..], &grants].concat(),
    );
    let run = tool(
        &store,
        &[
            &[
                "run",
                "--format",
                "vst3",
                "--class-id",
                "731EDCC112AB46CB9C983EAE210807F2",
                "--version",
                "1.0.0",
                "--instance-id",
                "fx",
                "--window",
                "depth",
                "read-write",
                "--window",
                "width",
                "read",
                "--timeout-ms",
                "30000",
                "--output",
                path.to_str().unwrap(),
            ][..],
            &grants,
        ]
        .concat(),
    );
    let session = Session::open(project, temp.path().join("settings.json"));
    assert_eq!(session.doc.error, None);
    Demo {
        session,
        store,
        path,
        pin: run["sha256"].as_str().unwrap().into(),
        _temp: temp,
    }
}

fn bind(demo: &mut Demo, instance: &str) -> Result<(), String> {
    demo.session
        .bind_adapter_runtime(demo.store.clone(), &demo.path, &demo.pin, Some(instance))
}

fn rows(demo: &mut Demo) -> Value {
    let page = demo.call(json!({"op":"query","entity":"parameters","filter":{"instance_id":"fx"}}));
    assert_eq!(page["ok"], true, "{page}");
    page["result"]["items"].clone()
}

fn read(address: &str) -> Value {
    json!({"op":"get_parameter","address":address})
}

fn write(address: &str, value: f64) -> Value {
    json!({"op":"set_parameter","address":address,"value":value})
}

#[test]
fn a_plan_never_approves_an_editor_or_a_different_instance() {
    let mut d = fixture();
    let before = d.session.doc.source.clone();
    assert!(bind(&mut d, "other").is_err());
    assert!(d.session.plugins.active.is_empty());
    d.bind().unwrap();
    let page = rows(&mut d);
    assert_eq!(page.as_array().unwrap().len(), 1);
    assert_eq!(page[0]["param_id"], 42);
    assert_eq!(page[0]["fallback"], "editor_unavailable");
    assert_eq!(page[0]["writable"], false);
    for cmd in [
        read("plugin:fx:depth"),
        write("plugin:fx:depth", 0.2),
        write("plugin:fx:mix", 0.2),
    ] {
        assert_eq!(d.call(cmd)["code"], "denied");
    }
    assert_eq!(fs::read_to_string(&d.session.path).unwrap(), before);
    assert!(d.session.undo.is_empty());
}

#[test]
fn removed_and_unplaced_devices_cannot_recover_an_editor_grant() {
    let mut d = fixture();
    let before = d.session.doc.source.clone();
    let unplaced = before
        .lines()
        .filter(|line| !line.starts_with("plugin_device "))
        .collect::<Vec<_>>()
        .join("\n");
    fs::write(&d.session.path, unplaced).unwrap();
    d.session = Session::open(d.session.path.clone(), d._temp.path().join("unplaced.json"));
    assert!(d.session.doc.error.is_none());
    assert!(bind(&mut d, "fx").is_err());
    assert!(d.session.plugins.active.is_empty());
    fs::write(&d.session.path, &before).unwrap();
    d.session = Session::open(d.session.path.clone(), d._temp.path().join("placed.json"));
    bind(&mut d, "fx").unwrap();
    let address = rows(&mut d)
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["source"] == "depthSlider")
        .unwrap()["address"]
        .as_str()
        .unwrap()
        .to_owned();
    let delete = d.call(json!({"op":"edit_plugin_device","action":"delete","instance":"fx"}));
    assert_eq!(delete["ok"], true, "{delete}");
    assert_eq!(d.call(json!({"op":"undo"}))["ok"], true);
    assert!(!d.session.plugins.active.contains_key("fx"));
    assert_eq!(d.call(read(&address))["code"], "denied");
    assert_eq!(d.call(write(&address, 0.6))["code"], "denied");
    assert_eq!(d.session.doc.source, before);
}

#[test]
fn authorized_generation_round_trips_only_the_requested_slider() {
    let mut d = fixture();
    bind(&mut d, "fx").unwrap();
    let page = rows(&mut d);
    let field = |source: &str| {
        page.as_array()
            .unwrap()
            .iter()
            .find(|f| f["source"] == source)
            .unwrap()
    };
    let depth = field("depthSlider");
    let width = field("widthSlider");
    let generation = depth["editor_generation"].as_u64().unwrap();
    assert_eq!(depth["provider"], "window");
    assert_eq!(depth["value"], 0.25);
    assert_eq!(depth["writable"], true);
    assert_eq!(depth["write_source"]["id"], "depth");
    assert_eq!(depth["automatable"], false);
    assert_eq!(width["editor_generation"], generation);
    assert_eq!(width["writable"], false);
    assert!(width.get("write_source").is_none());
    let address = depth["address"].as_str().unwrap();
    assert_eq!(address, format!("plugin:fx:depth@{generation}"));
    assert_eq!(
        address,
        format!("plugin:fx:{}", depth["key"].as_str().unwrap())
    );
    let before = d.session.doc.source.clone();
    for bad in [
        "plugin:fx:depth".into(),
        format!("plugin:other:depth@{generation}"),
        format!("plugin:fx:depth@{}", generation + 1),
    ] {
        assert_eq!(d.call(read(&bad))["ok"], false);
        assert_eq!(d.call(write(&bad, 0.4))["ok"], false);
    }
    let denied = write(width["address"].as_str().unwrap(), 0.7);
    assert_eq!(
        d.call(json!({"op":"transaction","edits":[write(address,0.9),denied]}))["code"],
        "denied"
    );
    assert_eq!(d.call(write(address, 1.1))["ok"], false);
    let edits = [write(address, 0.625), write("plugin:fx:mix", 0.35)];
    assert_eq!(
        d.call(json!({"op":"preview_transaction","edits":edits}))["ok"],
        true
    );
    assert_eq!(d.session.doc.source, before);
    assert!(d.session.undo.is_empty());
    let reply = d.call(json!({"op":"transaction","edits":edits}));
    assert_eq!(reply["ok"], true, "{reply}");
    assert_eq!(d.call(read(address))["result"]["value"], 0.625);
    assert!(
        d.session.plugins.active["fx"]
            .capture()
            .unwrap()
            .component
            .ends_with(b"\n0.35\n0.625\n0.75\n")
    );
    assert_eq!(d.session.undo.len(), 1);
    assert_eq!(d.call(json!({"op":"undo"}))["ok"], true);
    assert_eq!(d.session.doc.source, before);
    assert_eq!(d.call(read(address))["result"]["value"], 0.25);
    assert_eq!(d.call(json!({"op":"redo"}))["ok"], true);
    let saved = d.session.doc.source.clone();
    let index = d.store.join("adapters.json");
    let registry = fs::read(&index).unwrap();
    tool(&d.store, &["disable", "demo.editor"]);
    assert_eq!(d.call(read(address))["code"], "denied");
    assert_eq!(d.call(write(address, 0.5))["code"], "denied");
    assert_eq!(
        rows(&mut d)[0]["fallback"],
        "registry_changed_or_unavailable"
    );
    fs::write(index, registry).unwrap();
    assert_eq!(rows(&mut d)[0]["fallback"], "editor_unavailable");
    assert_eq!(d.call(read(address))["code"], "denied");
    assert_eq!(d.call(write(address, 0.4))["code"], "denied");
    assert_eq!(d.session.doc.source, saved);
}

#[test]
fn a_rehashed_plan_cannot_widen_routes_or_redirect_a_control() {
    let mut d = fixture();
    let original: Value = serde_json::from_slice(&fs::read(&d.path).unwrap()).unwrap();
    let find = |key: &str| {
        original["routes"]
            .as_array()
            .unwrap()
            .iter()
            .position(|r| r["key"] == key)
            .unwrap()
    };
    let depth = format!("/routes/{}/write", find("depth"));
    let width = format!("/routes/{}/write", find("width"));
    for (path, value) in [
        ("/windows", json!({"depth":"read-write"})),
        (
            "/windows",
            json!({"depth":"read-write","width":"read","mix":"read"}),
        ),
        ("/windows/depth", json!("read")),
        (depth.as_str(), json!("width")),
        (width.as_str(), json!("width")),
        ("/binding/parameters/1/source", json!("widthSlider")),
    ] {
        let mut plan = original.clone();
        *plan.pointer_mut(path).unwrap() = value;
        fs::write(&d.path, plan.to_string()).unwrap();
        d.pin = hash(&d.path);
        assert!(bind(&mut d, "fx").is_err(), "{path}");
        assert!(d.session.plugins.active.is_empty());
    }
}

#[test]
fn script_grants_are_additional_to_local_approval() {
    use std::time::{Duration, Instant};
    let mut d = fixture();
    bind(&mut d, "fx").unwrap();
    let page = rows(&mut d);
    let address = page
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["source"] == "depthSlider")
        .unwrap()["address"]
        .as_str()
        .unwrap();
    let s = &mut d.session;
    let source = format!(
        r#"def run(ctx):
    address = '{address}'
    if ctx.trigger.id == 'user.nested':
        ctx.actions.invoke('user.approved')
        return
    allowed = 'windows.control' in ctx.capabilities
    assert any(p.address == address for p in ctx.project.parameters) == allowed
    assert ctx.get_parameter('plugin:fx:mix').value == 0.5
    try:
        value = ctx.get_parameter(address).value
    except ValueError as error:
        assert not allowed and 'not permitted' in str(error)
    else:
        assert allowed and value == 0.25
"#
    );
    fs::write(d._temp.path().join("check.py"), &source).unwrap();
    let script = |id: &str, permissions: &[&str]| {
        json!({"id":id,"name":id,
        "description":"Check editor permissions","path":"check.py","timeout_ms":30000,
        "sha256":format!("{:x}",Sha256::digest(source.as_bytes())),"permissions":permissions})
    };
    let action = |id: &str, permissions: &[&str]| {
        json!({"id":id,"name":id,"description":"Edit an offline field",
        "permissions":permissions,"edits":[write(address,0.9)]})
    };
    let path = d._temp.path().join("actions.json");
    fs::write(
        &path,
        json!({"actions":[
            script("user.read",&["project.read","plugins.read"]),
            script("user.window",&["project.read","plugins.read","windows.control"]),
            script("user.nested",&["project.write","plugins.write","actions.invoke"]),
            action("user.missing",&["project.write","plugins.write"]),
            action("user.only",&["project.write","windows.control"]),
            action("user.approved",&["project.write","plugins.write","windows.control"])
        ]})
        .to_string(),
    )
    .unwrap();
    s.trust_actions(path).unwrap();
    for id in ["user.read", "user.window", "user.nested"] {
        let run =
            serde_json::from_value(json!({"op":"execute_action","id":id,"preview":true})).unwrap();
        let job = s.execute(run).unwrap();
        let until = Instant::now() + Duration::from_secs(35);
        loop {
            s.poll_automation();
            let status = s
                .execute(
                    serde_json::from_value(json!({"op":"get_actions_status","job":job["job"]}))
                        .unwrap(),
                )
                .unwrap();
            let task = &status["tasks"][0];
            if task["state"] != "running" {
                if id == "user.nested" {
                    assert_eq!(task["code"], "denied", "{task}");
                } else {
                    assert_eq!(task["state"], "completed", "{task}");
                }
                break;
            }
            assert!(Instant::now() < until);
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    for id in ["user.missing", "user.only", "user.approved"] {
        let cmd = serde_json::from_value(json!({"op":"execute_action","id":id})).unwrap();
        let reply: Value = serde_json::from_str(&s.dispatch_from(2, cmd, "cli")).unwrap();
        if id == "user.approved" {
            assert_eq!(reply["ok"], true, "{reply}");
        } else {
            assert_eq!(reply["code"], "denied", "{reply}");
            assert!(s.undo.is_empty());
        }
    }
    assert_eq!(d.call(read(address))["result"]["value"], 0.9);
}

fn load(d: &Demo) -> (plan::Plan, Snapshot) {
    let plan = plan::Plan::load(&d.store, &d.path, &d.pin).unwrap();
    let state = d
        .session
        .plugin_snapshot(
            d.session.doc.revision,
            Target {
                instance: "fx",
                plugin: PLUGIN,
                version: 1,
            },
        )
        .unwrap();
    (plan, state)
}

#[test]
fn incompatible_version_or_ambiguous_accessibility_id_retains_standard_state() {
    let d = fixture();
    for duplicate in [false, true] {
        let (plan, mut state) = load(&d);
        let text = String::from_utf8(state.component).unwrap();
        state.component = if duplicate {
            text.replace("widthSlider", "depthSlider")
        } else {
            text.replace("1.0.0", "9.0.0")
        }
        .into_bytes();
        let grant = Grant::new(d.store.clone(), plan, &state, Some("fx")).unwrap();
        let offline = Offline {
            grant: Rc::new(grant),
            state: state.clone(),
        };
        let binding = offline.binding().unwrap();
        assert_eq!(binding.fallback, Some("editor_unavailable"));
        assert_eq!(binding.fields.len(), 1);
        let standard = binding.field("mix").unwrap();
        assert!(!standard.writable);
        assert_eq!(
            offline.read(&state, standard).unwrap(),
            ParameterValue::Number(0.5)
        );
        assert_eq!(offline.capture().unwrap(), state);
    }
}

pub(in crate::session::plugin_history::parameters::runtime) fn mock() -> (Grant, Snapshot, TempDir)
{
    let d = fixture();
    let (plan, state) = load(&d);
    (
        Grant::new(d.store, plan, &state, Some("fx")).unwrap(),
        state,
        d._temp,
    )
}
