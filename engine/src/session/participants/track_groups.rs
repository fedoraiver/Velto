//! Dispatch through the managed gate without authentication, a socket or a user profile.
use super::*;
use crate::{reload::Watcher, session::managed::Managed, settings::SettingsStore};
use std::fs;

struct Fixture {
    session: Session,
    _dir: tempfile::TempDir,
}

const ONE: u64 = 1;
const PAIR: u64 = 2;
const GLOBAL: u64 = 3;

impl Fixture {
    fn new(links: &str, switches: &str) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("project.velto");
        let source = format!(
            "velto 1 id synthetic\ntitle \"Group\"\ntempo 100\nmeter 4/4\nbars 2\n\
             track a \"A\"\ngain -10\npan 0\nend\ntrack b \"B\"\ngain -6\npan 0.25\n{switches}end\n\
             track c \"C\"\nend\ntrack_group pair active {links} b a // keep\nfinish\n"
        );
        fs::write(&path, &source).unwrap();
        let settings = SettingsStore::passive(dir.path().join("unused.json"));
        let mut session = Session::empty(path.clone(), settings, Watcher::passive());
        session.external(Ok(source));
        assert!(session.doc.error.is_none(), "{:?}", session.doc.error);
        session.managed = Some(Managed::for_track_group_tests(path));
        // Keep the project and track IDs fixed, including through undo and redo.
        for (id, actor) in [
            (ONE, identity("one", "contributor", &["a"])),
            (PAIR, identity("pair", "contributor", &["a", "b"])),
            (GLOBAL, identity("global", "editor", &[])),
        ] {
            session
                .participants
                .register(id, "groups", actor, &session.doc)
                .unwrap();
        }
        Self { session, _dir: dir }
    }

    fn send(&mut self, id: u64, mut body: Value) -> Value {
        if !matches!(body["op"].as_str(), Some("list_changes" | "query"))
            && body.get("revision").is_none()
        {
            body["revision"] = json!(self.session.doc.revision);
        }
        let reply = self.session.dispatch_from(id, command(body), "client");
        serde_json::from_str(&reply).unwrap()
    }

    fn accept(&mut self, id: u64, body: Value) -> Value {
        let reply = self.send(id, body);
        assert_eq!(reply["ok"], true, "{reply}");
        reply["result"].clone()
    }

    fn reject(&mut self, id: u64, body: Value, code: &str) {
        let s = &self.session;
        let before = json!([s.doc, s.undo, s.redo]);
        let file = fs::read(&s.path).unwrap();
        let reply = self.send(id, body);
        assert_eq!(reply["code"], code, "{reply}");
        let s = &self.session;
        assert_eq!(json!([s.doc, s.undo, s.redo]), before);
        assert_eq!(fs::read(&s.path).unwrap(), file);
    }
}

#[test]
fn managed_direct_and_nested_edits_deny_every_uncovered_member_before_writing() {
    let mut fx = Fixture::new("gain,pan,color,mute,solo", "");
    for edit in [
        json!({"op":"set_track","track":"a","gain":-8}),
        json!({"op":"set_parameter","address":"track:a:pan","value":0.25}),
        json!({"op":"edit_track","action":"update","track":"a","color":"#102030"}),
        json!({"op":"set_parameter","address":"track:a:mute","value":true}),
        json!({"op":"set_track","track":"a","solo":true}),
        json!({"op":"edit_track","action":"group","group":{"action":"update","id":"pair","paused":true}}),
    ] {
        fx.reject(ONE, edit.clone(), "denied");
        for op in [
            "transaction",
            "preview_transaction",
            "merge_transaction",
            "propose_transaction",
        ] {
            let mut body = json!({"op":op,"edits":[
                {"op":"edit_track","action":"update","track":"a","name":"Unpublished"}, edit
            ]});
            if op == "merge_transaction" {
                body["preview"] = json!(true);
            }
            if op == "propose_transaction" {
                body["title"] = json!("Test");
            }
            fx.reject(ONE, body, "denied");
        }
    }
    fx.reject(
        PAIR,
        json!({"op":"set_track","track":"a","solo":true}),
        "denied",
    );
    fx.reject(
        PAIR,
        json!({"op":"edit_track","action":"group","group":{"action":"delete","id":"pair"}}),
        "denied",
    );
    let result = fx.accept(
        ONE,
        json!({"op":"query","entity":"tracks","filter":{"track_group":"pair"},"fields":["id"]}),
    );
    assert_eq!(result["items"], json!([{"id":"a"},{"id":"b"}]));
    fx.accept(
        ONE,
        json!({"op":"set_parameter","address":"track:a:gain","record_at":1,"value":-5}),
    );
    assert!(
        fx.session.project().unwrap().tracks[1]
            .automation
            .is_empty()
    );
}

#[test]
fn managed_mute_requires_global_access_to_clear_even_a_masked_peer_solo() {
    for (switches, mute) in [("solo true\n", true), ("mute true\nsolo true\n", false)] {
        let mut fx = Fixture::new("mute", switches);
        for edit in [
            json!({"op":"set_track","track":"a","mute":mute}),
            json!({"op":"set_parameter","address":"track:a:mute","value":mute}),
        ] {
            fx.reject(PAIR, edit.clone(), "denied");
            fx.reject(PAIR, json!({"op":"transaction","edits":[edit]}), "denied");
        }
        let original = fx.session.doc.source.clone();
        fx.accept(GLOBAL, json!({"op":"set_track","track":"a","mute":mute}));
        assert!(!fx.session.doc.source.contains("solo true"));
        assert_eq!(fx.session.undo.len(), 1);
        let undo = fx.accept(GLOBAL, json!({"op":"undo"}));
        assert_eq!(fx.session.doc.source, original);
        assert!(fx.session.undo.is_empty());
        assert!(
            undo["history"]["edit"]["targets"]
                .as_array()
                .unwrap()
                .contains(&json!("track:b:mute"))
        );
    }
}

#[test]
fn managed_relative_targets_commit_once_and_selective_undo_rechecks_scope() {
    let mut fx = Fixture::new("gain,pan", "");
    let original = fx.session.doc.source.clone();
    let rev = fx.session.doc.revision;
    let edits = json!([
        {"op":"set_track","track":"a","gain":-8,"pan":0.25},
        {"op":"set_parameter","address":"track:b:gain","value":-4},
        {"op":"set_track","track":"b","pan":0.5},
        {"op":"set_track","track":"a","gain":-8,"pan":0.25}
    ]);
    fx.accept(PAIR, json!({"op":"transaction","edits":edits}));
    let tracks = &fx.session.project().unwrap().tracks;
    assert_eq!((tracks[0].gain_db, tracks[1].gain_db), (-8., -4.));
    assert_eq!((tracks[0].pan, tracks[1].pan), (0.25, 0.5));
    assert_eq!(fx.session.doc.revision, rev + 1);
    assert_eq!(fx.session.undo.len(), 1);
    let list = fx.accept(PAIR, json!({"op":"list_changes"}));
    let change = &list["changes"][0];
    assert_eq!(change["can_undo"], true, "{list}");
    assert_eq!(
        change["parameters"],
        json!(["track:a:gain", "track:a:pan", "track:b:gain", "track:b:pan"])
    );
    let undo = json!({"op":"undo_change","transaction_id":change["transaction_id"]});
    let restricted = Grant::new(&fx.session.doc, "contributor", &["a".into()], None).unwrap();
    fx.session.participants.update("pair", &restricted);
    fx.reject(PAIR, undo.clone(), "denied");
    let restored = Grant::new(
        &fx.session.doc,
        "contributor",
        &["a".into(), "b".into()],
        None,
    )
    .unwrap();
    fx.session.participants.update("pair", &restored);
    fx.accept(PAIR, undo);
    assert_eq!(fx.session.doc.source, original);
}

#[test]
fn managed_group_changes_are_structural_and_pause_is_reversible() {
    let mut fx = Fixture::new("gain", "");
    let edit = json!({"op":"set_track","track":"a","gain":-8});
    fx.reject(ONE, edit.clone(), "denied");
    fx.accept(GLOBAL, json!({"op":"edit_track","action":"group","group":{"action":"update","id":"pair","paused":true}}));
    let list = fx.accept(GLOBAL, json!({"op":"list_changes"}));
    assert_eq!(list["changes"][0]["objects"], json!(["track_group:pair"]));
    let receipt = fx.accept(GLOBAL, json!({"op":"undo"}));
    assert_eq!(receipt["history"]["edit"]["operation"], "edit_track_group");
    assert_eq!(
        receipt["history"]["edit"]["targets"],
        json!(["track_group:pair"])
    );
    fx.reject(ONE, edit.clone(), "denied");
    fx.accept(GLOBAL, json!({"op":"redo"}));
    fx.accept(ONE, edit);
    assert_eq!(fx.session.project().unwrap().tracks[1].gain_db, -6.);
}

#[test]
fn managed_replay_rechecks_new_members_and_the_switch_a_peer_would_lose() {
    let mut fx = Fixture::new("gain,solo", "");
    let preview = |edits: Value| json!({"op":"merge_transaction","preview":true,"edits":edits});
    let mut solo = preview(json!([{"op":"set_parameter","address":"track:a:solo","value":true}]));
    let base = fx.accept(GLOBAL, solo.clone());
    solo["preview"] = json!(false);
    solo["base"] = base["base"].clone();
    solo["revision"] = base["revision"].clone();
    fx.accept(PAIR, json!({"op":"set_track","track":"b","mute":true}));
    fx.reject(GLOBAL, solo, "conflict");

    let mut gain = preview(json!([{"op":"set_track","track":"a","gain":-8}]));
    let base = fx.accept(PAIR, gain.clone());
    gain["preview"] = json!(false);
    gain["base"] = base["base"].clone();
    gain["revision"] = base["revision"].clone();
    fx.accept(
        GLOBAL,
        json!({"op":"edit_track","action":"group","group":{
            "action":"update","id":"pair","tracks":["a","b","c"]
        }}),
    );
    fx.reject(PAIR, gain, "denied");
}
