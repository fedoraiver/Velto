//! Two persistent local clients, a private silent worker and an explicitly
//! registered adapter. Only the Session control thread handles requests.
use super::*;
use crate::{
    Call, ENDPOINT, client,
    plugin_state::{StateRef, resources::Store},
};
use std::{
    net::{Ipv4Addr, TcpListener, TcpStream},
    sync::mpsc,
    thread,
};
use tungstenite::{Message, WebSocket, client::IntoClientRequest};

const SYNTH: &str = "0123456789ABCDEF0123456789ABCDEF";
const DEPTH: &str = "plugin:synth:vst3_42";
const ORDER: &str = "plugin:fx:modules.order";

struct Peer {
    socket: WebSocket<TcpStream>,
    calls: mpsc::Receiver<Call>,
    worker: thread::JoinHandle<()>,
}

impl Peer {
    fn connect(id: u64, source: &'static str) -> Self {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let addr = listener.local_addr().unwrap();
        let stream = TcpStream::connect(addr).unwrap();
        let timeout = Some(Duration::from_secs(10));
        stream.set_read_timeout(timeout).unwrap();
        stream.set_write_timeout(timeout).unwrap();
        stream.set_nodelay(true).unwrap();
        let (tx, calls) = mpsc::sync_channel(1);
        let server = listener.accept().unwrap().0;
        let worker = thread::spawn(move || client(server, &tx, id, &Default::default()));
        let mut request = format!("ws://{addr}{ENDPOINT}")
            .into_client_request()
            .unwrap();
        request
            .headers_mut()
            .insert("velto-client", source.parse().unwrap());
        let (socket, _) = tungstenite::client(request, stream).unwrap();
        Self {
            socket,
            calls,
            worker,
        }
    }

    fn call(&mut self, s: &mut Session, body: Value) -> Value {
        self.socket.send(Message::text(body.to_string())).unwrap();
        self.calls
            .recv_timeout(Duration::from_secs(10))
            .unwrap()
            .handle(s);
        serde_json::from_str(&self.socket.read().unwrap().into_text().unwrap()).unwrap()
    }

    fn ok(&mut self, s: &mut Session, body: Value) -> Value {
        let reply = self.call(s, body.clone());
        assert_eq!(reply["ok"], true, "{body} -> {reply}");
        reply["result"].clone()
    }

    fn edit(&mut self, s: &mut Session, mut body: Value) -> Value {
        body["revision"] = s.doc.revision.into();
        self.ok(s, body)
    }

    fn run_action(&mut self, s: &mut Session, id: &str) -> Value {
        let job = self.edit(s, json!({"op":"execute_action","id":id}));
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            s.poll_automation();
            let reply = self.ok(s, json!({"op":"get_actions_status","job":job["job"]}));
            let task = &reply["tasks"][0];
            if task["state"] != "running" {
                return task.clone();
            }
            assert!(Instant::now() < deadline, "Action did not finish: {id}");
            thread::sleep(Duration::from_millis(10));
        }
    }

    fn close(self, s: &mut Session) {
        drop(self.socket);
        let call = self.calls.recv_timeout(Duration::from_secs(10)).unwrap();
        assert!(matches!(call, Call::Disconnect(_)));
        call.handle(s);
        self.worker.join().unwrap();
    }
}

// The LFO's private points and the project's public depth lane are independent.
fn synth(step: usize) -> Snapshot {
    let (peak, selected) = match step {
        0 | 1 => (20, 0),
        2..=5 => (50, 1),
        6 => (90, 2),
        _ => unreachable!(),
    };
    Snapshot {
        component: vec![b'L', b'F', b'O', 0, 0, 50, peak, 100, 0, 0x80, 0xff],
        controller: Some(vec![selected, 0xff, 0, 0x80]),
    }
}

fn effect(step: usize) -> Snapshot {
    let mix = if step >= 3 { "0.75" } else { "0.5" };
    let order = if step >= 5 {
        r#"["a","b"]"#
    } else {
        r#"["b","a"]"#
    };
    let mut component = format!(
        "Velto.MockState/1\n42\t{mix}\nvoiceCount\t4\nmacro.1\t\"free\"\nenabled\ttrue\n\
         label\t\"Demo\"\nmodelName\t\"Offline\"\n\
         lfoPoints\t[{{\"id\":\"start\",\"x\":0,\"y\":0.5}},{{\"id\":\"end\",\"x\":1,\"y\":0.5}}]\n\
         moduleOrder\t{order}\n"
    )
    .into_bytes();
    component.extend_from_slice(b"future\t\xff\x00\x80\n");
    Snapshot {
        component,
        controller: Some(vec![0xff, 0, 7]),
    }
}

fn fixture() -> Demo {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("timeline.velto");
    let save = |id, plugin: &str, state: Snapshot| {
        let reference = StateRef::capture(plugin, 1, &state).unwrap();
        reference.save(&Store::beside(&path), &state).unwrap();
        reference.declaration(id)
    };
    let plugin = format!("vst3_{SYNTH}");
    let source = format!(
        "velto 1
title \"Shared history\"
tempo 120
meter 4/4
bars 4
track keys \"Keys\"
  gain -9 // mixer
  clip verse 1:1 motif
  insert pre 0
  insert instrument 0
end
track bus \"Bus\"
  insert effect 0
end
pattern motif 1
  note 1:1 C4 1 id first
end
plugin_device synth keys instrument vst3 {SYNTH} {} on
plugin_device fx bus effect vst3 {CID} - on
  {} // opaque
{}
{}
curve_source shape 2
curve_point shape a 0 0 linear
curve_point shape b 1 1 linear
curve_point shape c 2 0 linear
curve_instance lane shape 0 2 {DEPTH} range 0.25 0.75
finish",
        "a".repeat(64),
        save("synth", &plugin, synth(0)),
        save("tone", &plugin, synth(6)),
        save("fx", "mock_state", effect(0)),
    );
    fs::write(&path, source.replace('\n', "\r\n")).unwrap();
    let mut demo = Demo::register(dir, path);
    demo.bind(demo.resolve("fx", "3.1.0")).unwrap();
    let script = r#"def run(ctx):
    row = next(p for p in ctx.project.parameters if p.address == 'plugin:fx:modules.order')
    with ctx.transaction() as tx:
        tx.edit_plugin_parameter(row.address, version=row.edit.version, binding_id=row.edit.binding_id,
                                 change=dict(action='move_item', id='a', position=0))
"#;
    fs::write(demo.dir.path().join("order.py"), script).unwrap();
    let action = |id: &str, permissions: &[&str]| {
        json!({"id":id,"name":id,"description":"Move module a to the first position",
            "path":"order.py","sha256":format!("{:x}",Sha256::digest(script)),
            "expose_to_mcp":true,"permissions":permissions})
    };
    let manifest = demo.dir.path().join("actions.json");
    let actions = json!({"actions":[
        action("user.order", &["project.read","plugins.read","project.write","plugins.write"]),
        action("user.denied", &["project.read","plugins.read","project.write"])
    ]});
    fs::write(&manifest, actions.to_string()).unwrap();
    let s = &mut demo.session;
    s.trust_actions(manifest).unwrap();
    s.hosts
        .silent_chain(s.doc.project.as_ref().unwrap(), &s.plugins.index, &s.path);
    s.hosts.editor("synth", 7, "open").unwrap();
    demo
}

fn gesture(s: &mut Session) {
    let revision = s.doc.revision;
    for _ in 0..3 {
        s.hosts.silent_input(0, "move_point");
        s.poll_hosts();
        assert_eq!(s.doc.revision, revision);
    }
    s.hosts.silent_input(0, "end");
    s.poll_hosts();
    assert_eq!(s.doc.revision, revision + 1);
}

fn order_edit(peer: &mut Peer, s: &mut Session) -> Value {
    let row = peer.ok(s, json!({"op":"get_parameter","address":ORDER}));
    let edit = &row["parameter"]["edit"];
    json!({"op":"edit_plugin_parameter","address":ORDER,"version":edit["version"],
        "binding_id":edit["binding_id"],"change":{"action":"move_item","id":"a","position":0}})
}

fn recall(preset: &Value) -> Value {
    json!({"op":"edit_plugin_device","action":"preset","instance":"synth","preset":preset})
}

fn check(s: &mut Session, peer: &mut Peer, step: usize, revision: u64, redo: usize, id: &str) {
    // Poll again after restore and re-submit an unchanged end notification.
    // Neither can append a snapshot or spend a second history entry.
    s.hosts.silent_input(0, "end");
    s.poll_hosts();
    assert!(s.hosts.contains("synth", 7));
    assert!(s.audio.is_none() && s.capture.is_none() && !s.state.playing);
    assert_eq!((s.undo.len(), s.redo.len()), (step, redo));
    assert_eq!(s.doc.revision, revision);
    assert_eq!(s.state.can_undo, step != 0);
    assert_eq!(s.state.can_redo, redo != 0);
    let get = peer.ok(s, json!({"op":"get"}));
    assert_eq!(get["revision"], revision);
    assert_eq!(get["status"]["can_undo"], step != 0);
    assert_eq!(get["status"]["can_redo"], redo != 0);
    assert_eq!(get["document"]["source"], s.doc.source);
    assert_eq!(fs::read(&s.path).unwrap(), s.doc.source.as_bytes());
    assert!(s.doc.source.contains(" // opaque\r\n"));
    assert!(!s.doc.source.replace("\r\n", "").contains('\n'));
    let project = &get["document"]["project"];
    assert_eq!(project["id"], id);
    let track = &project["tracks"][0];
    assert_eq!(track["id"], "keys");
    assert_eq!(track["gain_db"], if step >= 4 { -3. } else { -9. });
    let clip = &track["clips"][0];
    assert_eq!(clip["uid"], "keys:verse");
    assert_eq!(clip["pattern"], "motif");
    assert_eq!(clip["notes"][0]["id"], "keys:verse:first");
    assert_eq!(clip["start"], if step == 0 { 0. } else { 4. });
    let list = peer.ok(s, json!({"op":"list_plugin_devices"}));
    assert_eq!(list["project_id"], id);
    assert_eq!(list["revision"], revision);
    let devices = list["devices"].as_array().unwrap();
    assert_eq!(devices.len(), 2);
    for (row, instance, track, slot, position, class, expected) in [
        (
            &devices[0],
            "synth",
            "keys",
            "instrument",
            1,
            SYNTH,
            synth(step),
        ),
        (&devices[1], "fx", "bus", "effect", 0, CID, effect(step)),
    ] {
        assert_eq!(row["instance_id"], instance);
        assert_eq!(row["track"], track);
        assert_eq!(row["slot"], slot);
        assert_eq!(row["position"], position);
        assert_eq!(row["class_id"], class);
        assert_eq!(row["bound"], instance == "fx");
        assert_eq!(row["load_authorized"], instance == "synth");
        let bytes = s.plugins.index[instance]
            .load(&Store::beside(&s.path))
            .unwrap();
        assert_eq!(bytes, expected, "step {step}, instance {instance}");
    }
    assert_eq!(s.plugins.active["fx"].capture().unwrap(), effect(step));
    let depth = peer.ok(s, json!({"op":"get_parameter","address":DEPTH,"beat":1.0}));
    assert_eq!(depth["value"], 0.75);
    assert_eq!(depth["parameter"]["value"], 0.125);
    assert_eq!(depth["parameter"]["writable"], false);
    let mix = peer.ok(s, json!({"op":"get_parameter","address":MIX}));
    assert_eq!(mix["parameter"]["param_id"], 42);
    assert_eq!(mix["value"], if step >= 3 { 0.75 } else { 0.5 });
    let order = peer.ok(s, json!({"op":"get_parameter","address":ORDER}));
    assert_eq!(
        order["value"],
        if step >= 5 {
            json!(["a", "b"])
        } else {
            json!(["b", "a"])
        }
    );
}

#[test]
fn six_edits_round_trip_across_loopback_clients_and_the_silent_worker() {
    let mut demo = fixture();
    let s = &mut demo.session;
    let mut cli = Peer::connect(1, "cli");
    let mut mcp = Peer::connect(2, "mcp");
    let id = s.project().unwrap().id.clone();
    let base = s.doc.revision;
    let devices = cli.ok(s, json!({"op":"list_plugin_devices"}));
    let tone = &devices["unplaced"][0];
    assert_eq!(tone["instance_id"], "tone");
    let mut texts = vec![s.doc.source.clone()];
    check(s, &mut mcp, 0, base, 0, &id);
    for step in 1..=6 {
        match step {
            1 => {
                cli.edit(
                    s,
                    json!({"op":"edit_clip","action":"update","track":"keys",
                "clip":"keys:verse","start":4.0}),
                );
            }
            2 => gesture(s),
            3 => {
                mcp.edit(s, set(MIX, json!(0.75)));
            }
            4 => {
                cli.edit(s, set("track:keys:gain", json!(-3)));
            }
            5 => {
                let edit = order_edit(&mut mcp, s);
                let preview = mcp.edit(s, json!({"op":"preview_transaction","edits":[edit]}));
                check(s, &mut cli, 4, base + 4, 0, &id);
                let task = mcp.run_action(s, "user.order");
                assert_eq!(task["state"], "completed", "{task}");
                assert_eq!(s.doc.source, preview["source"]);
            }
            6 => {
                cli.edit(s, recall(&tone["preset"]));
            }
            _ => unreachable!(),
        }
        let reader = if step == 3 || step == 5 {
            &mut cli
        } else {
            &mut mcp
        };
        check(s, reader, step, base + step as u64, 0, &id);
        texts.push(s.doc.source.clone());
    }
    for (i, step) in (0..6).rev().chain(1..=6).enumerate() {
        let op = if i < 6 { "undo" } else { "redo" };
        let (writer, reader) = if i % 2 == 0 {
            (&mut mcp, &mut cli)
        } else {
            (&mut cli, &mut mcp)
        };
        let result = writer.edit(s, json!({"op":op}));
        assert_eq!(result["status"]["can_undo"], step != 0);
        assert_eq!(result["status"]["can_redo"], step != 6);
        check(s, reader, step, base + 7 + i as u64, 6 - step, &id);
        assert_eq!(s.doc.source, texts[step]);
    }
    cli.close(s);
    mcp.close(s);
}

#[test]
fn rejected_changes_preserve_redo_until_an_offline_branch_is_committed() {
    let mut demo = fixture();
    let mut cli = Peer::connect(1, "cli");
    let mut mcp = Peer::connect(2, "mcp");
    let s = &mut demo.session;
    let original = s.doc.source.clone();
    gesture(s);
    cli.edit(s, set(MIX, json!(0.75)));
    mcp.edit(s, json!({"op":"undo"}));
    let rev = s.doc.revision;
    let before = s.doc.source.clone();
    let undo = s.undo.clone();
    let redo = s.redo.clone();
    assert_eq!((undo.len(), redo.len()), (1, 1));
    let unchanged = |s: &Session| {
        assert_eq!(s.doc.revision, rev);
        assert_eq!(s.doc.source, before);
        assert_eq!(fs::read_to_string(&s.path).unwrap(), before);
        assert_eq!(s.undo, undo);
        assert_eq!(s.redo, redo);
        assert_eq!(s.plugins.active["fx"].capture().unwrap(), effect(0));
        assert_eq!(
            s.plugins.index["synth"]
                .load(&Store::beside(&s.path))
                .unwrap(),
            synth(2)
        );
    };
    let devices = cli.ok(s, json!({"op":"list_plugin_devices"}));
    let mut wrong_preset = recall(&devices["devices"][1]["preset"]);
    wrong_preset["revision"] = rev.into();
    let mut order = order_edit(&mut mcp, s);
    order["revision"] = rev.into();
    let denied = mcp.run_action(s, "user.denied");
    assert_eq!(denied["code"], "denied", "{denied}");
    unchanged(s);
    let mut forged = order.clone();
    forged["binding_id"] = json!("0".repeat(64));
    for (code, body) in [
        ("conflict", json!({"op":"undo","revision":rev-1})),
        ("conflict", json!({"op":"redo","revision":rev-1})),
        ("invalid", wrong_preset),
        ("denied", forged),
        (
            "denied",
            json!({"op":"control_plugin_editor","instance":"synth","generation":7,
            "revision":rev,"action":"focus"}),
        ),
        (
            "denied",
            json!({"op":"control_plugin_host","instance":"synth","generation":7,
            "revision":rev,"action":"stop"}),
        ),
    ] {
        let reply = mcp.call(s, body);
        assert_eq!(reply["code"], code, "{reply}");
        unchanged(s);
    }
    // A previously valid descriptor confers no rights after revocation.
    demo.tool(&["disable", "demo.state"]);
    let s = &mut demo.session;
    assert_eq!(mcp.call(s, order)["code"], "denied");
    unchanged(s);
    assert!(s.hosts.contains("synth", 7));
    s.hosts.silent_input(0, "bad_restore");
    let failed = cli.call(s, json!({"op":"undo","revision":rev}));
    assert_eq!(failed["code"], "invalid", "{failed}");
    unchanged(s);
    assert!(!s.hosts.running("synth"));
    let get = mcp.ok(s, json!({"op":"get"}));
    assert_eq!(get["status"]["can_undo"], true);
    assert_eq!(get["status"]["can_redo"], true);
    mcp.edit(s, json!({"op":"undo"}));
    assert_eq!(s.doc.source, original);
    cli.edit(s, json!({"op":"redo"}));
    assert_eq!(s.doc.source, before);
    assert_eq!(s.redo, redo);
    cli.edit(s, set("track:keys:gain", json!(-2)));
    let branch = s.doc.source.clone();
    assert_eq!(s.doc.revision, rev + 3);
    assert!(s.redo.is_empty());
    let reply = mcp.call(s, json!({"op":"redo","revision":rev+3}));
    assert_eq!(reply["code"], "invalid", "{reply}");
    assert_eq!(s.doc.source, branch);
    mcp.edit(s, json!({"op":"undo"}));
    assert_eq!(s.doc.source, before);
    cli.edit(s, json!({"op":"redo"}));
    assert_eq!(fs::read_to_string(&s.path).unwrap(), branch);
    assert_eq!(s.project().unwrap().tracks[0].gain_db, -2.);
    assert_eq!(s.plugins.active["fx"].capture().unwrap(), effect(0));
    assert!(!s.hosts.running("synth"));
    assert!(s.audio.is_none() && s.capture.is_none());
    cli.close(s);
    mcp.close(s);
}
