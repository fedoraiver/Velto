//! Authorization, inert files and route selection only. No decoder, output
//! device, playback plan, export worker or sample data is involved.
use super::*;
use crate::api::Command;
use std::fs;

const PROJECT: &str = r#"velto 1 id test
title "Offline"
tempo 120
meter 4/4
bars 8
media take "allowed/absent.wav" frames 480000 48000
track voice "Voice"
  media_clip first 2:1 take 1 2 reverse true stretch_ratio 2 warp middle:1:0.75
  media_clip second 4:1 take 0 1
  output group
end
track other "Other"
  output group
end
track group "Group"
end
finish"#;

fn fixture() -> (tempfile::TempDir, Session) {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir(dir.path().join("allowed")).unwrap();
    let path = dir.path().join("project.velto");
    fs::write(&path, PROJECT).unwrap();
    let s = Session::open(
        path.canonicalize().unwrap(),
        dir.path().join("settings.json"),
    );
    assert_eq!(s.doc.error, None);
    (dir, s)
}

#[test]
fn media_page_metadata_checks_bounds_and_unloaded_state() {
    let (_dir, mut s) = fixture();
    let revision = s.doc.revision;
    let request = json!({"op":"read_media_peaks","revision":revision,"clip_uid":"voice:first",
        "start":4,"end":12,"columns":1500});
    let run =
        |s: &mut Session, request| s.run_command(serde_json::from_value(request).unwrap(), "mcp");
    let reply = run(&mut s, request.clone()).unwrap();
    assert_eq!(reply["prepared"], false);
    assert_eq!(reply["id"], "take");
    assert_eq!(reply["peaks"], json!([]));
    assert!(reply["next_offset"].is_null());
    assert_eq!(reply["media_generation"], 0);
    for (key, value) in [
        ("start", json!(3.99)),
        ("end", json!(12.01)),
        ("end", json!(4)),
        ("columns", json!(0)),
        ("columns", json!(65537)),
        ("limit", json!(0)),
        ("limit", json!(1025)),
        ("offset", json!(1500)),
        ("clip_uid", json!("first")),
    ] {
        let mut invalid = request.clone();
        invalid[key] = value;
        assert_eq!(run(&mut s, invalid).unwrap_err().0, "invalid", "{key}");
    }
    let mut extra = request.clone();
    extra["path"] = json!("any.mock");
    assert!(serde_json::from_value::<Command>(extra).is_err());
    let mut stale = request;
    stale["revision"] = json!(revision - 1);
    assert_eq!(run(&mut s, stale).unwrap_err().0, "conflict");
    assert!(s.undo.is_empty() && s.redo.is_empty() && s.audio.is_none());
    assert_eq!(s.doc.revision, revision);
}

#[test]
fn media_page_metadata_invalidates_after_replacement_unload_and_relink() {
    let (_dir, mut s) = fixture();
    let project = s.project().unwrap().clone();
    let source = &project.media[0];
    let revision = s.doc.revision;
    let generation = |s: &mut Session| {
        let sync = json!({"op":"sync","since":revision});
        let reply = s.execute(serde_json::from_value(sync).unwrap()).unwrap();
        assert!(reply["document"].is_null());
        reply["media_generation"].as_u64().unwrap()
    };
    s.media.install_metadata(source.clone());
    let first = generation(&mut s);
    s.media.reconcile(&project);
    assert_eq!(generation(&mut s), first);
    s.media.install_metadata(source.clone());
    let second = generation(&mut s);
    assert_ne!(first, second);
    s.media.unload("take");
    assert_ne!(generation(&mut s), second);
    let stale = json!({"op":"read_media_peaks","revision":revision,"clip_uid":"voice:first",
        "start":4,"end":12,"columns":1500,"offset":1024,"media_generation":second});
    assert_eq!(
        s.execute(serde_json::from_value(stale).unwrap())
            .unwrap_err()
            .0,
        "conflict"
    );
    s.media.install_metadata(source.clone());
    let before = generation(&mut s);
    let mut relinked = project.clone();
    relinked.media[0].path = "other.mock".into();
    s.media.reconcile(&relinked);
    assert!(!s.media.prepared("take"));
    assert_ne!(generation(&mut s), before);
    assert_eq!(s.doc.revision, revision);
    assert!(s.undo.is_empty());
}

#[test]
fn path_echo_project_text_and_connection_kind_cannot_grant_access() {
    let (dir, mut s) = fixture();
    let revision = s.doc.revision;
    let load = || {
        serde_json::from_value::<Command>(json!({
        "op":"prepare_media","revision":revision,"action":"load","id":"take","path":"allowed/absent.wav"
    })).unwrap()
    };
    for origin in ["client", "cli", "mcp"] {
        assert_eq!(s.run_command(load(), origin).unwrap_err().0, "denied");
    }
    s.allow_media_dirs(vec![dir.path().join("allowed")])
        .unwrap();
    assert_eq!(s.run_command(load(), "client").unwrap_err().0, "io");
    assert_eq!(
        s.prepare_media(revision - 1, "take", PrepareAction::Load, None, None)
            .unwrap_err()
            .0,
        "conflict"
    );
    for (path, pin) in [
        (None, None),
        (Some("other.wav"), None),
        (Some("allowed/absent.wav"), Some("bad fingerprint")),
    ] {
        assert_eq!(
            s.prepare_media(revision, "take", PrepareAction::Load, path, pin)
                .unwrap_err()
                .0,
            "invalid"
        );
    }
    let row = s
        .execute(serde_json::from_value(json!({"op":"query","entity":"media"})).unwrap())
        .unwrap();
    assert_eq!(row["items"][0]["prepared"], false);
    assert_eq!(
        s.prepare_media(revision, "take", PrepareAction::Unload, None, None)
            .unwrap()["prepared"],
        false
    );
    assert_eq!(s.doc.revision, revision);
    assert!(s.undo.is_empty() && s.audio.is_none());
    assert_eq!(fs::read_to_string(&s.path).unwrap(), PROJECT);
}

#[test]
fn directory_containment_and_fingerprint_apply_to_an_inert_file() {
    let (dir, mut s) = fixture();
    let root = dir.path().join("allowed");
    s.allow_media_dirs(vec![root.clone()]).unwrap();
    let path = root.join("marker.wav");
    fs::write(&path, b"plain text marker").unwrap();
    let read = |name: &str, pin: Option<&str>| s.media_dirs.read(&s.path, name, pin);
    let (_, hash) = read("allowed/marker.wav", None).unwrap();
    fs::write(&path, b"changed marker").unwrap();
    assert!(
        read("allowed/marker.wav", Some(&hash))
            .unwrap_err()
            .to_string()
            .contains("changed")
    );
    for name in [
        "allowed-neighbor/marker.wav",
        "allowed/../outside.wav",
        "outside.wav",
        "allowed/child/../../outside.wav",
    ] {
        assert_eq!(
            read(name, None).unwrap_err().kind(),
            ErrorKind::PermissionDenied
        );
    }
    fs::hard_link(&path, dir.path().join("outside.wav")).unwrap();
    assert_eq!(
        read("allowed/marker.wav", None).unwrap_err().kind(),
        ErrorKind::PermissionDenied
    );
    assert_eq!(fs::read_to_string(path).unwrap(), "changed marker");
}

#[test]
fn offline_intersections_follow_warped_output_bounds_and_isolated_routes() {
    let (_dir, s) = fixture();
    let p = s.project().unwrap();
    let check = |index: usize, range| {
        let mut route = p.routing().unwrap();
        route.isolate(&p.tracks, index, true);
        assert!(
            crate::plugins::host::offline::required(p, &route)
                .unwrap()
                .is_empty()
        );
        s.media.freeze(p, &route, 48000., range)
    };
    // The source lasts two seconds, but its first placement spans [2,6).
    assert!(check(0, 0..96000).is_ok());
    assert!(check(0, 287999..288000).is_err());
    assert!(check(0, 288000..288001).is_err()); // the second placement starts at 6 s
    assert!(check(0, 336000..336001).is_ok());
    assert!(check(1, 0..336000).is_ok());
    assert!(check(2, 96000..96001).is_err());
}

#[test]
fn offline_batch_is_rejected_before_any_worker_or_destination() {
    let (dir, mut s) = fixture();
    let error = s.execute(serde_json::from_value(json!({
        "op":"queue_exports","revision":s.doc.revision,"start":12,"end":14,
        "outputs":[{"source":"other","path":"first.wav"},{"source":"group","path":"second.wav"}]
    })).unwrap()).unwrap_err();
    assert!(error.1.contains("take") && error.1.contains("prepare_media"));
    assert!(s.state.exports.is_empty());
    assert!(!dir.path().join("first.wav").exists() && !dir.path().join("second.wav").exists());
    assert!(s.audio.is_none());
}

#[test]
fn query_and_export_admission_support_warp_stretch_and_automated_pitch() {
    let (_dir, mut s) = fixture();
    let rows = |s: &mut Session| {
        s.execute(
            serde_json::from_value(
                json!({"op":"query","entity":"clips","filter":{"track":"voice"}}),
            )
            .unwrap(),
        )
        .unwrap()["items"]
            .clone()
    };
    let clips = rows(&mut s);
    assert_eq!(clips[0]["unsupported_processing"], json!([]));
    assert_eq!(clips[0]["output_seconds"], 4.);
    assert_eq!(clips[0]["media"]["warp"][0]["id"], "middle");
    assert_eq!(clips[1]["unsupported_processing"], json!([]));
    let error = s
        .execute(
            serde_json::from_value(json!({
                "op":"queue_exports","revision":s.doc.revision,"start":4,"end":5,
                "outputs":[{"source":"voice","path":"blocked.wav"}]
            }))
            .unwrap(),
        )
        .unwrap_err();
    assert!(error.1.contains("take") && error.1.contains("prepare_media"));
    assert!(s.state.exports.is_empty() && s.audio.is_none());
    s.execute(serde_json::from_value(json!({
        "op":"edit_curves","revision":s.doc.revision,"changes":[
        {"action":"add_source","source":{"id":"slide","length":1,"points":[
            {"id":"a","beat":0,"value":0},{"id":"b","beat":1,"value":1}]}},
        {"action":"add_instance","instance":{"id":"pitch","source":"slide","start":12,"length":1,
            "target":"clip:voice:second:pitch_semitones","transform":{"id":"depth","from":0,"to":1}}}]
    })).unwrap()).unwrap();
    assert_eq!(rows(&mut s)[1]["unsupported_processing"], json!([]));
    let error = s
        .execute(
            serde_json::from_value(json!({
                "op":"queue_exports","revision":s.doc.revision,"start":12,"end":13,
                "outputs":[{"source":"voice","path":"blocked.wav"}]
            }))
            .unwrap(),
        )
        .unwrap_err();
    assert!(error.1.contains("take") && error.1.contains("prepare_media"));
    // Freeze exactly the ranges requested above, without running an export.
    let project = s.project().unwrap().clone();
    s.media.install_metadata(project.media[0].clone());
    let mut route = project.routing().unwrap();
    route.isolate(&project.tracks, 0, true);
    for start in [4., 12.] {
        let range = project.frame_at(start, 48000.)..project.frame_at(start + 1., 48000.);
        s.media.freeze(&project, &route, 48000., range).unwrap();
    }
    assert!(s.state.exports.is_empty() && s.audio.is_none());
}
