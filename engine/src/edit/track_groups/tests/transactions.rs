//! Temporary documents only. Never start transport or connect a device.
use super::*;
use crate::session::Session;
use std::fs;
use tempfile::TempDir;

struct Fixture {
    session: Session,
    dir: TempDir,
}

impl Fixture {
    fn open(source: &str) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("groups.velto");
        fs::write(&path, source.replace('\n', "\r\n")).unwrap();
        let session = Session::open(path, dir.path().join("test-settings.json"));
        Self { session, dir }
    }

    fn send(&mut self, fields: Value) -> Value {
        let command = serde_json::from_value(fields).unwrap();
        serde_json::from_str(&self.session.dispatch_from(0, command, "client")).unwrap()
    }

    fn document(&mut self) -> Value {
        self.send(json!({"op":"get"}))["result"]["document"].take()
    }

    fn write(&mut self, mut fields: Value) -> Value {
        fields["revision"] = self.document()["revision"].clone();
        let reply = self.send(fields);
        assert_eq!(reply["ok"], true, "{reply}");
        self.document()
    }

    fn file(&self) -> String {
        fs::read_to_string(self.dir.path().join("groups.velto")).unwrap()
    }
}

#[test]
fn preview_and_commit_stage_new_members_before_linked_edits_and_undo_once() {
    let mut fx = Fixture::open(SOURCE);
    let before = fx.document();
    let rev = before["revision"].as_u64().unwrap();
    let edits = json!([
        {"op":"edit_track","action":"group","group":{
            "action":"create","id":"strings","tracks":["a","b"],"links":["gain","color"]}},
        {"op":"set_parameter","address":"track:a:gain","value":-7},
        {"op":"edit_track","action":"update","track":"b","color":"#6789ab"}
    ]);
    let preview = fx.send(json!({"op":"preview_transaction","revision":rev,"edits":edits}));
    assert_eq!(preview["ok"], true, "{preview}");
    assert_eq!(fx.document(), before);
    assert_eq!(fx.file(), before["source"]);
    let after = fx.write(json!({"op":"transaction","edits":edits}));
    assert_eq!(after["revision"], rev + 1);
    assert_eq!(after["source"], preview["result"]["source"]);
    assert_eq!(after["project"]["tracks"][1]["gain_db"], -3.);
    assert_eq!(
        after["project"]["tracks"][0]["color"],
        json!([103, 137, 171])
    );
    assert_eq!(fx.file(), after["source"]);
    assert!(!fx.file().replace("\r\n", "").contains('\n'));
    let stale = fx.send(json!({"op":"transaction","revision":rev,"edits":edits}));
    assert_eq!(stale["ok"], false);
    assert_eq!(fx.document(), after);
    assert_eq!(fx.write(json!({"op":"undo"}))["source"], before["source"]);
    assert_eq!(fx.write(json!({"op":"redo"}))["source"], after["source"]);
    let Fixture { session, dir } = fx;
    drop(session);
    let session = Session::open(
        dir.path().join("groups.velto"),
        dir.path().join("test-settings.json"),
    );
    let mut reopened = Fixture { session, dir };
    let doc = reopened.document();
    assert_eq!(
        doc["project"]["track_groups"],
        after["project"]["track_groups"]
    );
    assert_eq!(doc["source"], after["source"]);
}

#[test]
fn failed_linked_member_or_range_check_cannot_commit_the_batch_prefix() {
    let mut fx = Fixture::open(&grouped("gain,pan,mute"));
    let before = fx.document();
    for edit in [
        json!({"op":"set_track","track":"a","gain":12,"mute":true}),
        json!({"op":"set_parameter","address":"track:a:pan","value":1}),
        json!({"op":"set_track","track":"a","mute":true,"solo":true}),
        json!({"op":"edit_track","action":"group","group":{"action":"update","id":"pair","tracks":["b","missing"]}}),
    ] {
        for op in ["transaction", "preview_transaction"] {
            let reply = fx.send(json!({"op":op,"revision":before["revision"],"edits":[
                {"op":"edit_track","action":"update","track":"a","name":"Do not publish"}, edit
            ]}));
            assert_eq!(reply["code"], "invalid", "{reply}");
            assert_eq!(fx.document(), before);
            assert_eq!(fx.file(), before["source"]);
        }
    }
}

#[test]
fn permissions_follow_the_current_members_after_leave_join_ungroup_delete_and_undo() {
    let mut fx = Fixture::open(&grouped("gain"));
    let gain = json!({"op":"set_track","track":"a","gain":-9});
    let check = |text: &str, only_a, with_b| {
        assert_eq!(allowed(text, gain.clone(), &["a"]), only_a);
        assert_eq!(allowed(text, gain.clone(), &["a", "b"]), with_b);
    };
    let update = |tracks: Value| {
        json!({"op":"edit_track","action":"group",
        "group":{"action":"update","id":"pair","tracks":tracks}})
    };
    check(&fx.file(), false, true);
    fx.write(update(json!(["a", "b", "c"])));
    check(&fx.file(), false, false);
    fx.write(update(json!(["a", "b"])));
    check(&fx.file(), false, true);
    fx.write(json!({"op":"undo"}));
    check(&fx.file(), false, false);
    fx.write(json!({"op":"undo"}));
    check(&fx.file(), false, true);
    for remove in [
        json!({"op":"edit_track","action":"group","group":{"action":"delete","id":"pair"}}),
        json!({"op":"edit_track","action":"delete","track":"b"}),
    ] {
        let before = fx.file();
        fx.write(remove);
        check(&fx.file(), true, true);
        fx.write(json!({"op":"undo"}));
        assert_eq!(fx.file(), before);
        check(&fx.file(), false, true);
    }
}

#[test]
fn multi_selection_toggles_only_once_per_active_link_and_respects_explicit_order() {
    for key in ["mute", "solo"] {
        let other = if key == "mute" { "solo" } else { "mute" };
        for (links, paused, mixed) in [
            (key, false, true),
            (key, false, false),
            (key, true, true),
            (other, false, true),
        ] {
            let text = grouped(links)
                .replace("mute true", &format!("{key} {mixed}"))
                .replace(" active ", if paused { " paused " } else { " active " });
            let mut fx = Fixture::open(&text);
            let before = fx.file();
            let doc = fx.write(
                json!({"op":"execute_action","id":format!("velto.toggle_{key}"),
                "selection":{"tracks":["b","a"]}}),
            );
            let tracks = &doc["project"]["tracks"];
            assert_eq!(tracks[0][key], true);
            assert_eq!(tracks[1][key], !mixed || (!paused && links == key));
            fx.write(json!({"op":"undo"}));
            assert_eq!(fx.file(), before);
        }
        let mut fx = Fixture::open(&grouped(key).replace("mute true", &format!("{key} true")));
        let doc = fx.write(json!({"op":"transaction","edits":[
            {"op":"set_track","track":"a",(key):true},
            {"op":"set_track","track":"b",(key):false}
        ]}));
        let tracks = &doc["project"]["tracks"];
        assert_eq!(tracks[0][key], false);
        assert_eq!(tracks[1][key], false);
    }
}
