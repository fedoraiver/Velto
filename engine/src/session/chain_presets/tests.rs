//! No scan, adapter, worker or device. The two projects share only a
//! temporary settings namespace. Each has its own project resource store.
use super::*;
use crate::{
    api::Command,
    model::routing::Tap,
    plugin_state::{Snapshot, StateRef, resources::Store},
    reload::Watcher,
    settings::SettingsStore,
};
use std::{fs, path::Path};

const CLASS: &str = "0123456789ABCDEF0123456789ABCDEF";
const SOURCE: &str = r#"velto 1 id first
title "Source"
tempo 120
meter 4/4
bars 8
track voice "Voice"
    insert comp 32
    insert empty 1
    insert air 0
    output mix
    send aux comp:7 returns:room:12 -6.5
end
track key "Key"
    insert trigger 0
    send side trigger:4 voice:comp:38 -9
end
track returns "Return"
    insert room 0
end
track mix "Mix"
end
plugin_device fx voice comp vst3 0123456789ABCDEF0123456789ABCDEF PIN on
plugin_device color voice air clap "org.demo.//Air" - bypass
plugin_device driver key trigger clap "org.demo.Trigger" - on
plugin_device bus returns room clap "org.demo.Return" - on
instrument_key fx 48 name "C // low" keyswitch
curve_source shape 1
curve_point shape knot 0 0.625 linear
curve_instance lane shape 0 1 plugin:fx:vst3_7 scale 0 1
curve_instance second shape 4 1 plugin:color:clap_17 range 0 1 link value lane
finish"#;

const DESTINATION: &str = r#"velto 1 id second
title "Destination"
tempo 100
meter 4/4
bars 8
track lead "Lead"
    insert comp 4 // keep insert
    output @master // keep output
    send aux post room -12 // keep send
end
track kick "Kick"
    insert src 0
end
track room "Room"
    insert dst 0
end
track master "Mix"
end
plugin_device fx lead comp vst2 DEADBEEF - on
plugin_device local_src kick src clap "org.test.Source" - on
plugin_device local_dst room dst clap "org.test.Sink" - on
finish"#;

fn session(root: &Path, project: &str, text: &str) -> Session {
    let dir = root.join(project);
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("project.velto");
    fs::write(&path, text).unwrap();
    let mut session = Session::empty(
        path,
        SettingsStore::passive(root.join("settings.json")),
        Watcher::passive(),
    );
    let (project, index) = format::parse_document(text, &session.temporary_id).unwrap();
    session.doc.source = text.into();
    session.doc.project = Some(project);
    session.plugins.index = index;
    session
}

fn snapshot(component: &[u8]) -> Snapshot {
    Snapshot {
        component: component.to_vec(),
        controller: Some(vec![3, 0, 4]),
    }
}

fn source(root: &Path, component: &[u8]) -> Session {
    let bytes = snapshot(component);
    let state = StateRef::capture(&format!("vst3_{CLASS}"), 1, &bytes).unwrap();
    let text = SOURCE
        .replace("PIN", &"b".repeat(64))
        .replace("finish", &format!("{}\nfinish", state.declaration("fx")));
    let session = session(root, "source", &text);
    state.save(&Store::beside(&session.path), &bytes).unwrap();
    session
}

fn save(root: &Path) -> String {
    let s = source(root, &[0, 1, 2]);
    let revision = s.doc.revision;
    let one = s
        .save_chain_preset(revision, "voice", "Voice chain")
        .unwrap();
    let two = s
        .save_chain_preset(revision, "voice", "Voice chain")
        .unwrap();
    assert_eq!(one, two);
    assert_eq!(one["preset"]["states"], 1);
    assert_eq!(one["preset"]["parameter_curves"], 2);
    assert_eq!(one["preset"]["sends"], 2);
    assert_eq!(s.doc.revision, revision);
    assert!(s.undo.is_empty());
    assert_eq!(fs::read_to_string(&s.path).unwrap(), s.doc.source);
    one["preset"]["id"].as_str().unwrap().to_owned()
}

fn request(s: &Session, id: &str) -> ChainLoad {
    serde_json::from_value(json!({
        "revision":s.doc.revision,"track":"lead","preset":id,"allow_missing":true,
        "mappings":{"key:trigger":"kick:src","returns:room":"room:dst","mix":"master"}
    }))
    .unwrap()
}

fn preview(s: &mut Session, mut load: ChainLoad) -> ChainLoad {
    let reply = s.load_chain_preset(load.clone(), true).unwrap();
    assert_eq!(reply["selection"], json!(load));
    assert!(reply["confirmation"].is_string(), "{reply}");
    load.confirmation = Some(reply["confirmation"].as_str().unwrap().into());
    load
}

#[test]
fn cross_project_append_remaps_slots_state_lanes_and_both_auxiliary_buses_in_one_step() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let id = save(root);
    let before = DESTINATION.replace('\n', "\r\n");
    let mut s = session(root, "destination", &before);
    let library = s.list_chain_presets().unwrap();
    assert_eq!(library["presets"].as_array().unwrap().len(), 1);
    assert_eq!(library["presets"][0]["id"], id);
    let load = request(&s, &id);
    let base = s.doc.revision;
    let approved = preview(&mut s, load);
    assert_eq!(s.doc.revision, base);
    assert_eq!(s.doc.source, before);
    assert!(s.undo.is_empty());
    assert!(!s.path.with_file_name(".velto-resources").exists());
    let result = s
        .execute(Command::ApplyChainPreset(approved.clone()))
        .unwrap();
    assert_eq!(s.doc.revision, base + 1);
    assert_eq!(s.undo.len(), 1);
    assert!(s.load_chain_preset(approved, false).is_err());
    let new = result["instances"]["fx"].as_str().unwrap();
    let other = result["instances"]["color"].as_str().unwrap();
    let slot = result["slot_ids"]["comp"].as_str().unwrap();
    assert_ne!(new, "fx");
    assert_ne!(slot, "comp");
    let project = s.project().unwrap();
    let lead = &project.tracks[0];
    assert_eq!(lead.output.as_deref(), Some("master"));
    assert_eq!(lead.inserts.len(), 4);
    assert_eq!(lead.inserts[1].latency_frames, 32);
    assert!(lead.inserts[2].device.is_none());
    assert!(lead.inserts[3].device.as_ref().unwrap().bypassed);
    assert_eq!(
        lead.inserts[3].device.as_ref().unwrap().class_id,
        "org.demo.//Air"
    );
    assert_eq!(
        lead.key_maps.instances[new]
            .get(48)
            .unwrap()
            .name
            .as_deref(),
        Some("C // low")
    );
    assert_eq!(lead.sends[0].id, "aux");
    assert_eq!(lead.sends[1].target, "room:dst:12");
    assert_eq!(
        lead.sends[1].tap,
        Tap::Output {
            insert: slot.into(),
            bus: 7
        }
    );
    assert_eq!(lead.sends[1].gain_db, -6.5);
    let side = &project.tracks[1].sends[0];
    assert_eq!(side.tap.key(), "src:4");
    assert_eq!(side.target, format!("lead:{slot}:38"));
    let lanes = &project.curves.instances;
    assert_eq!(lanes[0].target, format!("plugin:{new}:vst3_7"));
    assert_eq!(lanes[1].target, format!("plugin:{other}:clap_17"));
    assert_eq!(lanes[1].link.as_ref().unwrap().driver, lanes[0].id);
    assert_eq!(lanes[0].source, lanes[1].source);
    assert_eq!(project.curves.sources[0].points[0].value, 0.625);
    assert_eq!(
        s.plugins.index[new].load(&Store::beside(&s.path)).unwrap(),
        snapshot(&[0, 1, 2])
    );
    assert_eq!(
        s.list_plugin_devices().unwrap()["devices"][1]["load_authorized"],
        false
    );
    assert!(!s.hosts.has_live_groups());
    let after = s.doc.source.clone();
    assert!(after.contains("output master // keep output\r\n"));
    assert!(after.contains("send aux post room -12 // keep send\r\n"));
    assert!(!after.replace("\r\n", "").contains('\n'));
    assert_eq!(fs::read_to_string(&s.path).unwrap(), after);
    let receipt = s
        .execute(Command::Undo {
            revision: s.doc.revision,
            transaction_id: None,
        })
        .unwrap();
    assert_eq!(
        receipt["history"]["edit"]["operation"],
        "apply_chain_preset"
    );
    assert_eq!(receipt["history"]["edit"]["targets"], json!(["track:lead"]));
    assert_eq!(s.doc.source, before);
    assert!(s.plugins.index.is_empty());
    s.execute(Command::Redo {
        revision: s.doc.revision,
        transaction_id: None,
    })
    .unwrap();
    assert_eq!(s.doc.source, after);
    assert!(!s.hosts.has_live_groups());
    s.execute(Command::Undo {
        revision: s.doc.revision,
        transaction_id: None,
    })
    .unwrap();
    let again = request(&s, &id);
    let review = s
        .execute(Command::PreviewChainPreset(again.clone()))
        .unwrap();
    let mut chosen = again;
    chosen.confirmation = Some(review["confirmation"].as_str().unwrap().into());
    let imported = s.execute(Command::ApplyChainPreset(chosen)).unwrap();
    assert_eq!(imported["instances"], review["instances"]);
    assert_eq!(imported["slot_ids"], review["slot_ids"]);
    assert_ne!(imported["instances"]["fx"], new);
    assert_ne!(imported["slot_ids"]["comp"], slot);
    let imported_id = imported["instances"]["fx"].as_str().unwrap();
    assert_eq!(
        s.plugins.index[imported_id]
            .load(&Store::beside(&s.path))
            .unwrap(),
        snapshot(&[0, 1, 2])
    );
    assert_eq!(s.undo.len(), 1);
    assert!(s.redo.is_empty() && !s.hosts.has_live_groups());
    assert!(!root.join("settings.json").exists());
    assert_eq!(s.list_chain_presets().unwrap(), library);
}

#[test]
fn missing_routes_identity_and_changed_choices_never_apply_a_stale_preview() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let id = save(root);
    let mut s = session(root, "destination", DESTINATION);
    let mut load = request(&s, &id);
    load.allow_missing = false;
    let reply = s.load_chain_preset(load.clone(), true).unwrap();
    assert!(reply["confirmation"].is_null());
    assert_eq!(reply["slots"][2]["pinned_module"], "unpinned");
    assert_eq!(reply["resolved"]["output"], "master");
    assert_eq!(reply["resolved"]["sends"][0][1]["target"], "room:dst:12");
    assert!(s.load_chain_preset(load.clone(), false).is_err());
    load.allow_missing = true;
    load.mappings.clear();
    let reply = s.load_chain_preset(load.clone(), true).unwrap();
    assert_eq!(reply["references"]["key:trigger"], false);
    assert!(reply["confirmation"].is_null());
    let mut original = request(&s, &id);
    let mut stale = preview(&mut s, original.clone());
    stale.mappings.insert("mix".into(), SKIP.into());
    assert_eq!(s.load_chain_preset(stale, false).unwrap_err().0, "conflict");
    original
        .mappings
        .insert("key:trigger".into(), "room:dst".into());
    let cycle = s.load_chain_preset(original.clone(), true).unwrap();
    assert!(cycle["confirmation"].is_null());
    assert_eq!(s.doc.source, DESTINATION);
    assert!(s.undo.is_empty());
    for dest in original.mappings.values_mut() {
        *dest = SKIP.into();
    }
    let approved = preview(&mut s, original);
    s.load_chain_preset(approved, false).unwrap();
    assert_eq!(s.project().unwrap().tracks[0].sends.len(), 1);
    assert!(s.project().unwrap().tracks[0].output.is_none());
    assert!(s.project().unwrap().tracks[1].sends.is_empty());
}

#[test]
fn an_external_axis_becomes_local_without_persisting_the_other_device() {
    let dir = tempfile::tempdir().unwrap();
    let text = SOURCE.replace("PIN", "-").replace(
        "link value lane",
        "link value outside stage invert on invert\ncurve_source original 1\ncurve_point original p 0 0.375 linear\ncurve_instance outside original 0 1 plugin:driver:clap_1 x 0 1",
    );
    let s = session(dir.path(), "source", &text);
    let saved = s
        .save_chain_preset(s.doc.revision, "voice", "Linked")
        .unwrap();
    let library = Library::new(s.settings.path()).unwrap();
    let chain = library
        .read(saved["preset"]["id"].as_str().unwrap())
        .unwrap();
    assert_eq!(chain.parameters.instances.len(), 2);
    let lane = &chain.parameters.instances[1];
    assert!(lane.link.is_none());
    assert_eq!(lane.chain.len(), 1);
    let local = chain.parameters.source(&lane.source).unwrap();
    assert_eq!(local.points[0].value, 0.375);
}

#[test]
fn changed_catalog_pin_requires_a_new_confirmation_and_never_selects_another_build() {
    let dir = tempfile::tempdir().unwrap();
    let id = save(dir.path());
    let mut s = session(dir.path(), "destination", DESTINATION);
    let load = request(&s, &id);
    let previously_reviewed = preview(&mut s, load.clone());
    s.discovery.set_test_catalog(
        serde_json::from_value(json!({
            "busy":false,"discovered":true,"modules":[{
                "format":"vst3","id":"other","path":"inert","fingerprint":"a".repeat(64),
                "source":"cache","duplicates":[],"scan":{"outcome":"success"},
                "classes":[{"cid":CLASS,"name":"Other","vendor":"Test","role":"effect"}]
            }]
        }))
        .unwrap(),
    );
    assert_eq!(
        s.load_chain_preset(previously_reviewed, false)
            .unwrap_err()
            .0,
        "conflict"
    );
    assert_eq!(s.doc.source, DESTINATION);
    let reply = s.load_chain_preset(load, true).unwrap();
    assert_eq!(reply["slots"][0]["pinned_module"], "missing");
    assert_eq!(reply["slots"][0]["class_fingerprint"], "mismatch");
    assert_eq!(reply["slots"][0]["device"]["fingerprint"], "b".repeat(64));
    assert!(s.undo.is_empty() && !s.hosts.has_live_groups());
}

#[test]
fn corrupt_controller_or_external_save_preserves_destination_and_history() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let id = save(root);
    let mut s = session(root, "destination", DESTINATION);
    let load = request(&s, &id);
    let approved = preview(&mut s, load);
    fs::write(&s.path, "external change").unwrap();
    assert_eq!(
        s.load_chain_preset(approved.clone(), false).unwrap_err().0,
        "conflict"
    );
    assert_eq!(fs::read_to_string(&s.path).unwrap(), "external change");
    fs::write(&s.path, DESTINATION).unwrap();
    let library = Library::new(s.settings.path()).unwrap();
    let chain = library.read(&id).unwrap();
    let hash = chain.states["fx"].controller.as_ref().unwrap().digest();
    fs::write(
        root.join("settings.json.chains/.velto-resources")
            .join(format!("{hash}.blob")),
        b"bad",
    )
    .unwrap();
    assert!(s.load_chain_preset(approved, false).is_err());
    assert!(s.undo.is_empty() && s.plugins.index.is_empty());
    assert_eq!(fs::read_to_string(&s.path).unwrap(), DESTINATION);
    assert!(!s.path.with_file_name(".velto-resources").exists());
}

#[test]
fn rejects_ara_envelopes_mismatched_state_and_non_library_paths() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = source(dir.path(), b"VELTARA1document");
    assert!(
        s.save_chain_preset(s.doc.revision, "voice", "Archive")
            .is_err()
    );
    assert!(
        s.list_chain_presets().unwrap()["presets"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    s.plugins.index.get_mut("fx").unwrap().plugin = "vst3_FFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF".into();
    assert!(
        s.save_chain_preset(s.doc.revision, "voice", "Wrong class")
            .is_err()
    );
    assert!(
        Library::new(s.settings.path())
            .unwrap()
            .read("../settings.json")
            .is_err()
    );
}

#[test]
fn shared_instrument_returns_require_a_mapping_and_keep_their_part_identity() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let source = r#"velto 1
title "Rack"
tempo 120
meter 4/4
bars 1
instrument_part main rack keys 1 1 "Keys"
instrument_part low rack bass 2 3 "Bass"
track keys "Keys"
  insert instrument 0
  send part_low instrument:2 bass -6
end
track bass "Bass"
end
plugin_device rack keys instrument clap org.example.Rack - on
finish"#;
    let original = session(root, "source", source);
    let saved = original
        .save_chain_preset(original.doc.revision, "keys", "Rack")
        .unwrap();
    let mut s = session(
        root,
        "destination",
        "velto 1\ntitle \"New\"\ntempo 120\nmeter 4/4\nbars 1\ntrack lead \"Lead\"\nend\ntrack low \"Low\"\nend\nfinish",
    );
    let mut load: ChainLoad = serde_json::from_value(json!({
        "revision":s.doc.revision,"track":"lead","preset":saved["preset"]["id"],
        "allow_missing":true, "mappings":{"bass":SKIP}
    }))
    .unwrap();
    let blocked = s.load_chain_preset(load.clone(), true).unwrap();
    assert_eq!(blocked["references"]["bass"], true);
    assert!(blocked["confirmation"].is_null());
    load.mappings.insert("bass".into(), "low".into());
    let approved = preview(&mut s, load);
    let result = s.load_chain_preset(approved, false).unwrap();
    let project = s.project().unwrap();
    let part = &project.instrument_parts[1];
    assert_eq!(part.track, "low");
    assert_ne!(part.id, "low");
    assert_eq!(result["instances"]["rack"], part.instance);
    let back = &project.tracks[0].sends[0];
    assert_eq!(back.id, part.send_id());
    assert_eq!(back.gain_db, -6.);
    assert_eq!(back.target, part.track);
}

#[test]
fn network_source_and_generated_track_reject_both_save_and_append() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let id = save(root);
    let net = serde_json::from_value(json!({
        "id":"rack","source":"lead","target":null,"groups":[],
        "nodes":[{"id":"stage","name":"Stage","kind":"effect","device":{
            "format":"clap","class_id":"org.demo.Stage","instance_id":"net_fx",
            "bypassed":false,"fingerprint":"a".repeat(64)}}],
        "edges":[{"id":"inlet","from":"input","to":"stage"},
                 {"id":"outlet","from":"stage","to":"output"}]
    }))
    .unwrap();
    let original = format::parse(DESTINATION).unwrap();
    let text = crate::edit::edit_network(&original, DESTINATION, net)
        .unwrap()
        .source;
    let mut s = session(root, "network", &text);
    for track in ["lead", "stage"] {
        let mut load = request(&s, &id);
        load.track = track.into();
        let reply = s.load_chain_preset(load.clone(), true).unwrap();
        assert_eq!(
            reply["problem"],
            "Choose a linear track outside a mixer network."
        );
        assert!(reply["resolved"].is_null() && reply["confirmation"].is_null());
        load.confirmation = Some("unavailable".into());
        assert!(s.load_chain_preset(load, false).is_err());
        assert!(
            s.save_chain_preset(s.doc.revision, track, "Blocked")
                .is_err()
        );
    }
    assert_eq!(fs::read_to_string(&s.path).unwrap(), text);
    assert!(s.undo.is_empty() && !s.path.with_file_name(".velto-resources").exists());
    assert_eq!(
        s.list_chain_presets().unwrap()["presets"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn bound_archive_digest_is_rejected_even_without_an_envelope() {
    use crate::model::media::AraBinding;

    let dir = tempfile::tempdir().unwrap();
    let s = source(dir.path(), b"ordinary bytes");
    let binding = AraBinding {
        module_id: "b".repeat(64),
        class_id: CLASS.into(),
        fingerprint: "d".repeat(64),
        source_id: AraBinding::source_id("mic", &"a".repeat(64)),
        source_fingerprint: "a".repeat(64),
        sample_rate: 48000,
        source_frames: 480000,
        channels: 1,
        modification_id: "take_edit".into(),
        archive_digest: Some(s.plugins.index["fx"].component.digest().into()),
        bypassed: false,
    };
    let text = s.doc.source.replace("finish", &format!(
        "track other \"Other\"\nmedia_clip take 1:1 mic 0 1 uid other:take ara {binding}\nend\nmedia mic \"inert.mock\" frames 480000 48000\nfinish"
    ));
    let s = session(dir.path(), "source", &text);
    let error = s
        .save_chain_preset(s.doc.revision, "voice", "Blocked")
        .unwrap_err();
    assert_eq!(error.1, "ARA documents cannot be used as chain state.");
    assert!(!dir.path().join("settings.json.chains").exists());
}

#[test]
fn failed_project_commit_keeps_history_and_allows_a_fresh_import() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    // Without curves the pool is first opened by project publication, after blob preparation.
    let original = source(root, &[0, 1, 2]);
    let plain = original
        .doc
        .source
        .lines()
        .filter(|line| !line.starts_with("curve_"))
        .collect::<Vec<_>>()
        .join("\n");
    let mut origin = session(root, "source", &plain);
    let summary = origin
        .execute(Command::SaveChainPreset {
            revision: origin.doc.revision,
            track: "voice".into(),
            name: "Plain".into(),
        })
        .unwrap();
    let id = summary["preset"]["id"].as_str().unwrap();
    let mut s = session(root, "destination", DESTINATION);
    let revision = s.doc.revision;
    let load = request(&s, id);
    let checked = preview(&mut s, load.clone());
    let index = root
        .join("destination")
        .join(crate::resource_pool::PackagePool::path(Some("second")));
    fs::create_dir_all(index.parent().unwrap()).unwrap();
    fs::write(&index, b"unreadable pool").unwrap();
    assert!(s.execute(Command::ApplyChainPreset(checked)).is_err());
    assert_eq!(s.doc.revision, revision);
    assert!(s.undo.is_empty() && s.redo.is_empty() && s.plugins.index.is_empty());
    assert_eq!(s.doc.source, DESTINATION);
    assert_eq!(fs::read_to_string(&s.path).unwrap(), DESTINATION);
    assert_eq!(fs::read(&index).unwrap(), b"unreadable pool");
    assert_eq!(
        origin.plugins.index["fx"]
            .load(&Store::beside(&s.path))
            .unwrap(),
        snapshot(&[0, 1, 2])
    );
    fs::remove_file(index).unwrap();
    let checked = preview(&mut s, load);
    s.execute(Command::ApplyChainPreset(checked)).unwrap();
    assert_eq!(s.doc.revision, revision + 1);
    assert_eq!(s.undo.len(), 1);
    assert_eq!(fs::read_to_string(&origin.path).unwrap(), plain);
    assert!(!root.join("settings.json").exists());
}
