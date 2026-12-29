//! No host, capture or file decoding. All streams and projects are disposable.
use super::*;

const CLASS: &str = "0123456789ABCDEF0123456789ABCDEF";
const FX: Target<'static> = Target {
    instance: "fx",
    plugin: "vst3_0123456789ABCDEF0123456789ABCDEF",
    version: 7,
};

fn snapshot(controller: Option<Vec<u8>>) -> Snapshot {
    Snapshot {
        component: vec![0xff, 0, 1],
        controller,
    }
}

fn device(s: &mut Session, mut request: Value) {
    request["op"] = json!("edit_plugin_device");
    edit(s, request);
}

#[test]
fn preset_references_follow_slots_and_history_without_counting_devices_twice() {
    let (_dir, mut s) = fixture();
    let first = snapshot(Some(vec![7, 3]));
    s.insert_plugin_state(s.doc.revision, FX, first.clone())
        .unwrap();
    let unplaced = s.list_plugin_devices().unwrap()["unplaced"][0].clone();
    let id = unplaced["preset"].as_str().unwrap();
    let initial = item(&s, id);
    assert_eq!(initial["version"], unplaced["preset_version"]);
    assert_eq!(initial["references"][0]["placed"], false);
    assert_eq!(initial["state_version"], 7);
    assert_eq!(initial["component_bytes"], 3);
    assert_eq!(initial["controller_bytes"], 2);
    assert_eq!(initial["users"], 1);
    device(
        &mut s,
        json!({"action":"place","instance":"fx","class_id":CLASS,"track":"a"}),
    );
    device(
        &mut s,
        json!({"action":"copy","instance":"fx","new_instance":"other","track":"b"}),
    );
    device(
        &mut s,
        json!({"action":"move","instance":"fx","track":"b","position":0}),
    );
    device(
        &mut s,
        json!({"action":"bypass","instance":"fx","bypassed":true}),
    );
    let page = s.list_plugin_devices().unwrap();
    let linked = item(&s, id);
    assert_eq!(page["presets"], json!([linked]));
    assert_eq!(linked["users"], 2);
    assert_eq!(linked["versions"], initial["versions"]);
    assert_ne!(page["devices"][0]["slot"], page["devices"][1]["slot"]);
    for device in page["devices"].as_array().unwrap() {
        let reference = linked["references"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["instance"] == device["instance_id"])
            .unwrap();
        assert_eq!(reference["placed"], true);
        for key in ["track", "slot", "position", "bypassed"] {
            assert_eq!(reference[key], device[key]);
        }
        assert_eq!(device["preset"], id);
        assert_eq!(device["preset_version"], initial["version"]);
        assert_eq!(device["bound"], false);
    }
    let second = Target {
        instance: "empty",
        ..FX
    };
    let empty = snapshot(Some(vec![]));
    s.insert_plugin_state(s.doc.revision, second, empty.clone())
        .unwrap();
    let next = s.list_plugin_devices().unwrap()["unplaced"][0]["preset"].clone();
    assert_ne!(next, id);
    assert_eq!(item(&s, next.as_str().unwrap())["controller_bytes"], 0);
    device(
        &mut s,
        json!({"action":"preset","instance":"fx","preset":next}),
    );
    assert_eq!(s.plugin_snapshot(s.doc.revision, FX).unwrap(), empty);
    assert_eq!(item(&s, id)["users"], 1);
    assert_eq!(item(&s, next.as_str().unwrap())["users"], 2);
    edit(&mut s, json!({"op":"set_tempo","tempo":111}));
    edit(&mut s, json!({"op":"undo"}));
    edit(&mut s, json!({"op":"undo"}));
    assert_eq!(s.plugin_snapshot(s.doc.revision, FX).unwrap(), first);
    assert_eq!(item(&s, id), linked);
    edit(
        &mut s,
        json!({"op":"protect_resource","id":id,"protected":true}),
    );
    assert_eq!(s.redo.len(), 2);
    edit(&mut s, json!({"op":"redo"}));
    edit(&mut s, json!({"op":"redo"}));
    device(&mut s, json!({"action":"delete","instance":"other"}));
    assert_eq!(item(&s, id)["users"], 0);
    assert_eq!(item(&s, id)["protected"], true);
    let preview = run(
        &mut s,
        json!({"op":"preview_purge_unused_data","include_history":true}),
    )
    .unwrap();
    let retained = preview["resources"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == id)
        .unwrap();
    assert_eq!(retained["candidate"], false);
    assert_eq!(retained["shared_dependencies"].as_array().unwrap().len(), 1);
    assert!(
        retained["history"]
            .as_array()
            .unwrap()
            .contains(&json!("undo:1"))
    );
    edit(
        &mut s,
        json!({"op":"reuse_resource","id":id,"version":initial["version"],"instance":"restored"}),
    );
    assert_eq!(item(&s, id)["references"][0]["placed"], false);
    let restored = Target {
        instance: "restored",
        ..FX
    };
    assert_eq!(s.plugin_snapshot(s.doc.revision, restored).unwrap(), first);
    assert_eq!(
        s.edit_plugin_state(s.doc.revision, restored, |_| panic!())
            .unwrap_err()
            .0,
        "denied"
    );
}

#[test]
fn plugin_details_are_filtered_before_matching_script_queries() {
    let (_dir, mut s) = fixture();
    s.insert_plugin_state(s.doc.revision, FX, snapshot(None))
        .unwrap();
    device(
        &mut s,
        json!({"action":"place","instance":"fx","class_id":CLASS,"track":"a"}),
    );
    let filter = Some(json!({"kind":"plugin_state"}));
    let full = s.resource_page(filter.clone(), None, None, true).unwrap()["resources"][0].clone();
    assert_eq!(full["controller_bytes"], Value::Null);
    assert_eq!(full["references"][0]["slot"], "fx");
    let basic = s.resource_page(filter, None, None, false).unwrap()["resources"][0].clone();
    assert_eq!(basic["users"], 1);
    assert_eq!(basic["references"][0]["instance"], "fx");
    assert_eq!(basic["references"][0].as_object().unwrap().len(), 2);
    assert!(basic.get("state_version").is_none());
    for filter in [
        json!({"references":full["references"]}),
        json!({"state_version":7}),
    ] {
        assert_eq!(
            s.resource_page(Some(filter.clone()), None, None, false)
                .unwrap()["total"],
            0
        );
        assert_eq!(
            s.resource_page(Some(filter), None, None, true).unwrap()["total"],
            1
        );
    }
}

#[test]
fn same_store_copy_checks_retained_streams_and_refuses_existing_manifest() {
    let (dir, mut s) = fixture();
    s.insert_plugin_state(s.doc.revision, FX, snapshot(Some(vec![9, 2])))
        .unwrap();
    edit(&mut s, json!({"op":"undo"}));
    let path = dir.path().join("copy.veltopack");
    let before = s.doc.source.clone();
    let foreign = dir.path().join("other.velto-template");
    copy_resources(&before, &s.path, &foreign, &before).unwrap();
    assert!(copy_resources(&before, &s.path, &foreign, &before).is_err());
    let controller = fs::read_dir(dir.path().join(".velto-resources"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .find(|p| fs::read(p).unwrap() == [9, 2])
        .unwrap();
    let mut request = json!({"op":"pack_project","path":"copy.veltopack"});
    let plan = run(&mut s, request.clone()).unwrap();
    fs::write(&controller, [3, 4]).unwrap();
    assert!(run(&mut s, request.clone()).is_err());
    request["preview_id"] = plan["preview_id"].clone();
    assert!(run(&mut s, request).is_err());
    assert!(!path.exists());
    assert_eq!(s.redo.len(), 1);
    assert_eq!(fs::read(&controller).unwrap(), [3, 4]);
    assert_eq!(fs::read_to_string(&s.path).unwrap(), before);
}

#[test]
fn imported_frame_metadata_grants_no_recording_or_shared_owner_rights() {
    let (dir, mut s) = fixture();
    edit(&mut s, json!({"op":"persist_project_id"}));
    let id = "take_0123456789abcdef0123456789abcdef";
    let resource = format!("media:{id}");
    edit(
        &mut s,
        json!({"op":"edit_media","action":"add","id":id,"path":format!("{id}.wav"),
        "frames":44101,"sample_rate":44100}),
    );
    let row = item(&s, &resource);
    assert_eq!(row["recording"], false);
    assert!(row["recording_version"].is_null());
    assert_eq!(row["media_versions"][0]["frames"], 44101);
    edit(
        &mut s,
        json!({"op":"protect_resource","id":resource,"protected":true}),
    );
    fs::copy(&s.path, dir.path().join("manual.velto")).unwrap();
    let revision = s.doc.revision;
    assert!(s.protect_resource(revision, &resource, false).is_err());
    assert_eq!(s.doc.revision, revision);
    assert_eq!(item(&s, &resource)["protected"], true);
}
