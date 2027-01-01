//! Real temporary packages with marker bytes and metadata-only workers.
use super::*;
use crate::plugins::host::offline::required;

const TRACKS: &str = r#"velto 1 id freeze_test
title "Instrument"
tempo 120
meter 4/4
bars 4
media other "Media/offline.wav" frames 48000 48000
track keys "Piano"
    sound triangle
    gain -8
    pan 0.25
    point gain fade 4 -6 linear
    mute true
    clip clip1 1:1 shared repeat 2 transpose 3 uid original:a // keep me
    clip   c 3:1 solo
end
track bass "Bass"
    solo true
    clip b 1:1 shared
    media_clip off 1:1 other 0 1
end
pattern shared 1
    note 1:1 C4 1 id n
end
pattern solo 1
    note 1:1 A3 2
end
finish"#;

fn marker(source: &str, job: &ExportJob, progress: &Progress, _: &Snapshot) -> wav::Output {
    let selection = job.consolidation.as_ref().unwrap();
    assert_eq!(selection.freeze_track.as_deref(), Some("keys"));
    assert_eq!(selection.clips, ["original:a", "keys:c"]);
    assert_eq!(job.source.as_deref(), Some("keys"));
    assert!(!job.through_master);
    assert_eq!(
        (job.first_frame, job.start, job.end, job.tail_frames),
        (0, 0., 16., 0)
    );
    assert_eq!((job.format, job.bit_depth), (ExportFormat::Wav, 32));
    let mut p = format::parse(source)?;
    crate::media::isolate_selection(&mut p, selection, job.start, job.end, job.sample_rate)?;
    assert!(p.media.is_empty() && p.tracks.len() == 1);
    let t = &p.tracks[0];
    assert!(!t.mute && !t.solo && t.automation.is_empty() && t.inserts.is_empty());
    assert_eq!((t.gain_db, t.pan), (0., 0.));
    assert_eq!(t.clips[0].notes.len(), 2);
    assert_eq!(t.clips[0].notes[0].midi, 63);
    assert!(progress.package_freeze);
    progress.begin_publication()?;
    let source = wav::freeze_source(job).unwrap();
    assert_eq!(source.path, job.path);
    assert!(crate::package::freeze_path(&job.path));
    Ok(Some(wav::FreezeOutput {
        target: wav::FreezeTarget::Package(b"mock freeze".to_vec()),
        loaded: crate::audio::media::Loaded::metadata(source, true),
    }))
}

fn setup(text: &str) -> (tempfile::TempDir, Session) {
    let (dir, path) = write_package(text, "copy");
    (dir, open_package(&path))
}

fn write_package(text: &str, mode: &str) -> (tempfile::TempDir, std::path::PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("source");
    fs::create_dir_all(root.join("Media")).unwrap();
    fs::write(root.join("project.velto"), text.replace('\n', "\r\n")).unwrap();
    for source in format::parse(text).unwrap().media {
        fs::write(root.join(source.path), b"unprepared marker").unwrap();
    }
    if mode == "symlink" {
        fs::write(
            root.join(crate::package::LINKS),
            br#"{"version":1,"files":[]}"#,
        )
        .unwrap();
    }
    let path = dir
        .path()
        .canonicalize()
        .unwrap()
        .join("instrument.veltopack");
    crate::package::write(&root, &mut fs::File::create_new(&path).unwrap(), mode).unwrap();
    (dir, path)
}

fn run(s: &mut Session, mut request: Value) -> Outcome<Value> {
    if request.get("revision").is_none() {
        request["revision"] = json!(s.doc.revision);
    }
    s.run_command(serde_json::from_value(request).unwrap(), "mcp")
}

fn submit(s: &mut Session) -> Outcome<Value> {
    run(
        s,
        json!({"op":"freeze_track","track":"keys","sample_rate":44100}),
    )
}

fn finish(s: &mut Session) {
    wait_for(s, |jobs| jobs.iter().all(|j| j.state.finished()));
    assert!(s.audio.is_none() && s.export.hosted.is_empty());
    assert!(s.export.snapshots.is_empty() && s.export.media.is_empty());
}

fn resource(s: &Session, id: &str) -> Value {
    s.resource_pool()
        .unwrap()
        .rows()
        .find(|row| row["id"] == id)
        .unwrap()
}

#[test]
fn freeze_and_thaw_preserve_identities_resources_and_history() {
    let (_dir, mut s) = setup(TRACKS);
    let before = s.doc.source.clone();
    let original = s.project().unwrap().tracks[0].clips.clone();
    let revision = s.doc.revision;
    let reply = submit(&mut s).unwrap();
    assert_eq!(s.doc.source, before);
    assert!(s.undo.is_empty());
    finish(&mut s);
    let job = &s.state.exports[0];
    assert_eq!(reply["jobs"], json!([job.id]));
    assert_eq!(job.state, Completed, "{:?}", job.error);
    assert_eq!(job.frames, 8 * 44100);
    let result = job.consolidation.as_ref().unwrap();
    assert_eq!(result.error, None);
    assert_eq!(result.committed_revision, Some(revision + 1));
    assert_eq!(result.clip_uid.as_deref(), Some("keys:clip2"));
    let media = result.media_id.clone();
    let resource_id = format!("media:{media}");
    assert!(s.media.prepared(&media));
    let generation = s.media.generation();
    assert_eq!(generation, 1);
    let t = &s.project().unwrap().tracks[0];
    assert_eq!(t.clips.len(), 1);
    assert_eq!(t.clips[0].media.as_ref().unwrap().source, media);
    assert_eq!(t.frozen_clips.len(), 2);
    assert!(t.mute && t.gain_db == -8. && t.pan == 0.25 && t.automation.len() == 1);
    assert_eq!(resource(&s, "pattern:shared")["users"], 2);
    assert_eq!(
        resource(&s, "pattern:solo")["references"][0]["frozen"],
        true
    );
    assert_eq!(resource(&s, &resource_id)["users"], 1);
    assert_eq!(s.undo.len(), 1);
    let frozen = s.doc.source.clone();
    assert!(frozen.contains(
        "frozen_clip clip1 1:1 shared repeat 2 transpose 3 uid original:a // keep me\r\n"
    ));
    assert!(frozen.contains("frozen_clip   c 3:1 solo\r\n"));
    assert!(
        frozen.contains(
            before
                .split_once("track bass")
                .unwrap()
                .1
                .split_once("end")
                .unwrap()
                .0
        )
    );
    assert!(submit(&mut s).unwrap_err().1.contains("already frozen"));
    assert_eq!(
        run(
            &mut s,
            json!({"op":"thaw_track","revision":revision,"track":"keys"})
        )
        .unwrap_err()
        .0,
        "conflict"
    );
    run(&mut s, json!({"op":"undo"})).unwrap();
    assert_eq!(s.doc.source, before);
    assert!(!s.media.prepared(&media));
    assert_eq!(s.media.generation(), generation + 1);
    assert_eq!(resource(&s, &resource_id)["unused"], true);
    run(&mut s, json!({"op":"redo"})).unwrap();
    assert_eq!(s.doc.source, frozen);
    assert!(s.media.prepared(&media));
    assert_eq!(s.media.generation(), generation + 2);
    run(&mut s, json!({"op":"thaw_track","track":"keys"})).unwrap();
    assert!(s.media.prepared(&media));
    let thawed = s.doc.source.clone();
    assert_eq!(s.undo.len(), 2);
    assert_eq!(
        thawed
            .split_once("track keys")
            .unwrap()
            .1
            .split_once("track bass")
            .unwrap()
            .0,
        before
            .split_once("track keys")
            .unwrap()
            .1
            .split_once("track bass")
            .unwrap()
            .0
    );
    let track = &s.project().unwrap().tracks[0];
    assert!(track.frozen_clips.is_empty());
    for (now, old) in track.clips.iter().zip(&original) {
        assert_eq!(
            (&now.uid, &now.pattern, &now.notes),
            (&old.uid, &old.pattern, &old.notes)
        );
    }
    let row = resource(&s, &resource_id);
    assert_eq!(
        (row["unused"].as_bool(), row["in_source"].as_bool()),
        (Some(true), Some(true))
    );
    assert!(run(&mut s, json!({"op":"thaw_track","track":"keys"})).is_err());
    run(&mut s, json!({"op":"undo"})).unwrap();
    assert_eq!(s.doc.source, frozen);
    run(&mut s, json!({"op":"redo"})).unwrap();
    assert_eq!(s.doc.source, thawed);
    assert_eq!(
        s.read_project_media(&s.state.exports[0].path, None)
            .unwrap()
            .0,
        b"mock freeze"
    );
}

#[test]
fn freeze_without_a_workspace_never_queues_an_external_export() {
    let (dir, mut s) = setup(TRACKS);
    let _workspace = s.workspace.take().unwrap();
    let before = fs::read(s.output_base()).unwrap();
    assert!(submit(&mut s).unwrap_err().1.contains("open package"));
    assert!(s.state.exports.is_empty() && s.export.active.is_none());
    assert!(s.undo.is_empty() && !dir.path().join("Media").exists());
    assert_eq!(fs::read(s.output_base()).unwrap(), before);
}

#[test]
fn package_freeze_reload_needs_no_grant_and_does_not_authorize_external_files() {
    let (dir, mut s) = setup(TRACKS);
    let external = dir.path().join("outside.wav");
    fs::write(&external, b"external marker").unwrap();
    submit(&mut s).unwrap();
    finish(&mut s);
    let result = s.state.exports[0].consolidation.as_ref().unwrap();
    let id = result.media_id.clone();
    let path = result.media_path.clone();
    assert!(s.media.prepared(&id));
    run(
        &mut s,
        json!({"op":"prepare_media","action":"unload","id":id}),
    )
    .unwrap();
    run(&mut s, json!({"op":"undo"})).unwrap();
    run(&mut s, json!({"op":"redo"})).unwrap();
    assert!(!s.media.prepared(&id));
    let load = |path: &str| json!({"op":"prepare_media","action":"load","id":id,"path":path});
    let external = external.to_str().unwrap();
    assert!(run(&mut s, load(external)).is_err());
    run(&mut s, load(&path)).unwrap();
    assert!(s.media.prepared(&id));
    assert_eq!(
        s.read_project_media(external, None).unwrap_err().kind(),
        std::io::ErrorKind::PermissionDenied
    );
}

#[test]
fn occupied_member_or_mismatched_worker_output_cannot_commit() {
    let (_dir, mut s) = setup(TRACKS);
    let before = s.doc.source.clone();
    let package = fs::read(s.output_base()).unwrap();
    submit(&mut s).unwrap();
    let occupied = s.path.with_file_name(&s.state.exports[0].path);
    fs::write(&occupied, b"competing marker").unwrap();
    finish(&mut s);
    assert_eq!(fs::read(&occupied).unwrap(), b"competing marker");
    assert!(
        s.state.exports[0]
            .error
            .as_deref()
            .unwrap()
            .contains("occupied")
    );
    s.export.render = |source, job, progress, media| {
        let mut output = marker(source, job, progress, media)?.unwrap();
        let mut wrong = wav::freeze_source(job).unwrap();
        wrong.id = "other".into();
        output.loaded = crate::audio::media::Loaded::metadata(wrong, true);
        Ok(Some(output))
    };
    submit(&mut s).unwrap();
    finish(&mut s);
    assert!(
        s.state.exports[1]
            .error
            .as_deref()
            .unwrap()
            .contains("does not match")
    );
    for job in &s.state.exports {
        assert_eq!(job.state, Failed);
        assert!(
            job.consolidation
                .as_ref()
                .unwrap()
                .committed_revision
                .is_none()
        );
    }
    assert_eq!(s.media.generation(), 0);
    assert_eq!(s.doc.source, before);
    assert_eq!(fs::read(s.output_base()).unwrap(), package);
    assert!(s.undo.is_empty());
}

fn package_fixture(mode: &str) -> (tempfile::TempDir, std::path::PathBuf) {
    let text = TRACKS
        .lines()
        .filter(|s| !s.trim_start().starts_with("media"))
        .collect::<Vec<_>>()
        .join("\n");
    write_package(&text, mode)
}

fn open_package(path: &Path) -> Session {
    open_with_decoder(path, true)
}

fn open_with_decoder(path: &Path, available: bool) -> Session {
    let lease = crate::project_lock::ProjectLock::acquire(path).unwrap();
    let workspace = crate::package_workspace::Workspace::open(path).unwrap();
    let mut s = Session::open(
        workspace.project().to_owned(),
        path.with_extension("prefs.json"),
    );
    assert_eq!(s.doc.error, None);
    s.export.render = marker;
    s.media.mock_decode = Some(|source, bytes, hash| {
        assert_eq!(bytes, b"mock freeze");
        assert_eq!(hash.len(), 64);
        Ok(crate::audio::media::Loaded::metadata(source, false))
    });
    if !available {
        s.media.mock_decode = Some(|_, _, _| Err("Simulated unavailable freeze.".into()));
    }
    s.attach_project(path.to_owned(), lease, Some(workspace), None, 0);
    s
}

fn submit_default_rate(s: &mut Session) -> Outcome<Value> {
    run(s, json!({"op":"freeze_track","track":"keys"}))
}

#[test]
fn package_freeze_embeds_prepares_and_reopens_in_both_modes() {
    for mode in ["copy", "symlink"] {
        let (_dir, package) = package_fixture(mode);
        let mut s = open_package(&package);
        run(&mut s, json!({"op":"set_track","track":"keys","pan":0.5})).unwrap();
        assert!(s.package_dirty);
        let before = s.doc.source.clone();
        submit_default_rate(&mut s).unwrap();
        finish(&mut s);
        let job = &s.state.exports[0];
        assert_eq!(job.state, Completed, "{:?}", job.error);
        let result = job.consolidation.as_ref().unwrap();
        assert_eq!(result.committed_revision, Some(s.doc.revision));
        let id = result.media_id.clone();
        let name = result.media_path.clone();
        assert_eq!(
            name,
            format!("Media/freeze_{}.wav", id.strip_prefix("frozen_").unwrap())
        );
        assert!(s.media.prepared(&id));
        assert!(!s.package_dirty && !s.workspace.as_ref().unwrap().dirty());
        assert_eq!(s.undo.len(), 2);
        let frozen = s.doc.source.clone();
        run(&mut s, json!({"op":"undo"})).unwrap();
        assert_eq!(s.doc.source, before);
        assert!(!s.media.prepared(&id));
        assert_eq!(resource(&s, &format!("media:{id}"))["unused"], true);
        run(&mut s, json!({"op":"redo"})).unwrap();
        assert!(s.media.prepared(&id));
        assert_eq!(s.doc.source, frozen);
        run(&mut s, json!({"op":"thaw_track","track":"keys"})).unwrap();
        run(&mut s, json!({"op":"undo"})).unwrap();
        assert_eq!(s.doc.source, frozen);
        assert!(s.media.prepared(&id));
        s.save_package(s.doc.revision).unwrap();
        drop(s);
        let s = open_package(&package);
        assert_eq!(s.doc.source, frozen);
        assert_eq!(s.package_error, None);
        assert!(s.media.prepared(&id));
        assert_eq!(s.read_project_media(&name, None).unwrap().0, b"mock freeze");
        assert!(s.undo.is_empty() && s.redo.is_empty() && !s.package_dirty);
        assert!(s.audio.is_none());
    }
}

#[test]
fn refreeze_saves_new_member_without_overwriting_or_loading_the_retained_take() {
    let (_dir, package) = package_fixture("symlink");
    let mut s = open_package(&package);
    submit_default_rate(&mut s).unwrap();
    finish(&mut s);
    let first = s.project().unwrap().media[0].clone();
    drop(s);
    let mut s = open_package(&package);
    assert!(s.media.prepared(&first.id));
    run(&mut s, json!({"op":"thaw_track","track":"keys"})).unwrap();
    submit_default_rate(&mut s).unwrap();
    finish(&mut s);
    assert_eq!(s.state.exports[0].state, Completed);
    drop(s);
    let s = open_package(&package);
    let media = &s.project().unwrap().media;
    assert_eq!(media.len(), 2);
    let second = media.iter().find(|m| m.id != first.id).unwrap();
    assert_ne!(second.path, first.path);
    assert!(s.media.prepared(&second.id));
    assert!(!s.media.prepared(&first.id));
    assert_eq!(
        s.read_project_media(&first.path, None).unwrap().0,
        b"mock freeze"
    );
    assert_eq!(
        s.read_project_media(&second.path, None).unwrap().0,
        b"mock freeze"
    );
}

#[test]
fn package_revision_conflict_does_not_leave_private_files_or_preparation() {
    let (_dir, package) = package_fixture("copy");
    let mut s = open_package(&package);
    let before = fs::read(&package).unwrap();
    submit_default_rate(&mut s).unwrap();
    run(&mut s, json!({"op":"set_track","track":"keys","pan":0.5})).unwrap();
    finish(&mut s);
    let job = &s.state.exports[0];
    assert_eq!(job.state, Failed);
    assert!(job.error.as_deref().unwrap().contains("Project changed"));
    assert_eq!(s.media.generation(), 0);
    assert!(s.project().unwrap().media.is_empty());
    assert_eq!(
        fs::read_dir(s.path.with_file_name("Media"))
            .unwrap()
            .count(),
        0
    );
    assert_eq!(fs::read(&package).unwrap(), before);
    assert_eq!(s.undo.len(), 1);
    assert!(s.package_dirty);
}

#[test]
fn package_freeze_rolls_back_text_and_index_on_late_save_conflict() {
    use crate::session::transaction::Publication;
    for existing_index in [false, true] {
        let (_dir, package) = package_fixture("copy");
        let mut s = open_package(&package);
        if existing_index {
            run(
                &mut s,
                json!({"op":"protect_resource","id":"pattern:shared","protected":true}),
            )
            .unwrap();
        }
        let revision = s.doc.revision;
        let before = s.doc.source.clone();
        let stamp = s.resource_pool().unwrap().manifest_stamp();
        assert_eq!(stamp.is_some(), existing_index);
        let dirty = s.package_dirty;
        // Simulate replacement after admission. Exercise the same publication
        // path with an opaque worker result and no renderer or decoder.
        fs::write(&package, b"competing package").unwrap();
        let id = "frozen_0123456789abcdef0123456789abcdef";
        let path = "Media/freeze_0123456789abcdef0123456789abcdef.wav";
        let source = crate::model::media::Source {
            id: id.into(),
            path: path.into(),
            frames: Some(384000),
            sample_rate: Some(48000),
            duration_seconds: Some(8.),
            line: 0,
        };
        let output = wav::FreezeOutput {
            target: wav::FreezeTarget::Package(b"mock freeze".to_vec()),
            loaded: crate::audio::media::Loaded::metadata(source, true),
        };
        let request = vec![
            json!({"op":"edit_media","action":"add","id":id,"path":path,"frames":384000,"sample_rate":48000}),
            json!({"op":"edit_clip","action":"add","track":"keys","start":0,"media_id":id,"duration_seconds":8}),
        ];
        let error = s
            .transaction_with_publication(
                revision,
                request,
                false,
                Some(Publication::Freeze {
                    track: "keys",
                    media_id: id,
                    output: Some(&output),
                }),
            )
            .unwrap_err();
        assert_eq!(error.0, "conflict", "{error:?}");
        assert_eq!(s.doc.revision, revision);
        assert_eq!(s.doc.source, before);
        assert_eq!(fs::read_to_string(&s.path).unwrap(), before);
        assert_eq!(s.resource_pool().unwrap().manifest_stamp(), stamp);
        assert_eq!(s.package_dirty, dirty);
        assert_eq!(s.media.generation(), 0);
        assert!(s.undo.is_empty() && s.redo.is_empty());
        assert_eq!(fs::read(&package).unwrap(), b"competing package");
        assert!(!s.path.with_file_name(path).exists());
        assert!(submit_default_rate(&mut s).is_err());
        assert!(s.state.exports.is_empty());
    }
}

#[test]
fn cancelled_package_freeze_never_publishes() {
    let (_dir, package) = package_fixture("symlink");
    let mut s = open_package(&package);
    let before = fs::read(&package).unwrap();
    s.export.render = |_, _, progress, _| {
        let deadline = Instant::now() + Duration::from_secs(5);
        while !progress.cancelled() && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(1));
        }
        Err("Cancelled mock freeze.".into())
    };
    let job = submit_default_rate(&mut s).unwrap()["jobs"][0]
        .as_u64()
        .unwrap();
    s.cancel_export(job).unwrap();
    finish(&mut s);
    assert_eq!(s.state.exports[0].state, Cancelled);
    assert!(s.retry_export(job, None, None).is_err());
    assert!(!s.package_dirty && !s.workspace.as_ref().unwrap().dirty());
    assert_eq!(fs::read(&package).unwrap(), before);
    assert_eq!(s.media.generation(), 0);
    assert!(s.undo.is_empty());
}

#[test]
fn retained_offline_versions_reserve_their_paths() {
    let first = "Media/freeze_00000000000000000000000000000001.wav";
    let second = "Media/freeze_00000000000000000000000000000002.wav";
    let text = TRACKS.replace("Media/offline.wav", first).replace(
        "track keys",
        &format!("media later \"{second}\" frames 48000 48000\ntrack keys"),
    );
    let (_dir, mut s) = setup(&text);
    run(
        &mut s,
        json!({"op":"edit_media","action":"relink","id":"other","path":second}),
    )
    .unwrap();
    assert_eq!(
        resource(&s, "media:other")["versions"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    for path in [first, second] {
        assert!(s.resource_pool().unwrap().media_paths().any(|p| p == path));
        assert!(s.workspace.as_ref().unwrap().check_freeze(path, 1).is_err());
        assert_eq!(
            s.read_project_media(path, None).unwrap().0,
            b"unprepared marker"
        );
    }
    submit(&mut s).unwrap();
    finish(&mut s);
    assert_eq!(s.state.exports[0].state, Completed);
    for path in [first, second] {
        assert_ne!(s.state.exports[0].path, path);
        assert_eq!(
            s.read_project_media(path, None).unwrap().0,
            b"unprepared marker"
        );
    }
}

#[test]
fn shared_edits_keep_the_inactive_pattern_and_other_users_of_the_wav() {
    let (_dir, mut s) = setup(TRACKS);
    submit(&mut s).unwrap();
    finish(&mut s);
    let media = s.state.exports[0]
        .consolidation
        .as_ref()
        .unwrap()
        .media_id
        .clone();
    let id = format!("media:{media}");
    run(
        &mut s,
        json!({"op":"protect_resource","id":id,"protected":true}),
    )
    .unwrap();
    run(&mut s, json!({"op":"transaction","edits":[
        {"op":"edit_note","action":"update","track":"bass","clip":"b","note_id":"bass:b:n","midi":69},
        {"op":"edit_clip","action":"add","track":"bass","media_id":media,"start":0,"duration_seconds":1},
        {"op":"set_track","track":"keys","pan":-0.25}
    ]})).unwrap();
    let p = s.project().unwrap();
    assert_ne!(p.tracks[1].clips[0].pattern, "shared");
    assert_eq!(p.tracks[0].frozen_clips[0].notes[0].midi, 63);
    assert_eq!(resource(&s, &id)["users"], 2);
    let before = s.doc.source.clone();
    assert!(
        run(
            &mut s,
            json!({"op":"edit_clip","action":"delete","track":"keys","clip":"clip2"})
        )
        .is_err()
    );
    assert_eq!(s.doc.source, before);
    run(&mut s, json!({"op":"thaw_track","track":"keys"})).unwrap();
    let p = s.project().unwrap();
    assert_eq!(p.tracks[0].clips[0].notes[0].midi, 63);
    assert_eq!(p.tracks[0].pan, -0.25);
    assert_eq!(p.tracks[1].clips[0].notes[0].midi, 69);
    let row = resource(&s, &id);
    assert_eq!(row["protected"], true);
    assert_eq!(row["users"], 1);
    assert_eq!(row["references"][0]["track"], "bass");
    assert_eq!(
        s.read_project_media(&s.state.exports[0].path, None)
            .unwrap()
            .0,
        b"mock freeze"
    );
}

#[test]
fn stale_freeze_and_thaw_leave_disk_and_history_alone() {
    let (_dir, mut s) = setup(TRACKS);
    submit(&mut s).unwrap();
    run(&mut s, json!({"op":"set_track","track":"keys","pan":0.5})).unwrap();
    let before = s.doc.source.clone();
    finish(&mut s);
    let job = &s.state.exports[0];
    assert_eq!(job.state, Failed);
    assert!(job.error.as_deref().unwrap().contains("Project changed"));
    assert!(!s.path.with_file_name(&job.path).exists());
    assert_eq!(s.undo.len(), 1);
    assert_eq!(s.doc.source, before);
    submit(&mut s).unwrap();
    finish(&mut s);
    assert_eq!(s.state.exports[1].state, Completed);
    let frozen = s.doc.source.clone();
    fs::write(&s.path, "external save").unwrap();
    assert_eq!(
        run(&mut s, json!({"op":"thaw_track","track":"keys"}))
            .unwrap_err()
            .0,
        "conflict"
    );
    assert_eq!(fs::read_to_string(&s.path).unwrap(), "external save");
    assert_eq!(s.doc.source, frozen);
    assert_eq!(s.undo.len(), 2);
}

#[test]
fn trusted_actions_can_thaw_after_reopening_with_an_unavailable_freeze() {
    let (_dir, mut s) = setup(TRACKS);
    let status = s
        .simulate_media_action("velto.freeze_track", json!({"track":"keys"}))
        .unwrap();
    assert_eq!(status["export_jobs"], json!([s.state.exports[0].id]));
    finish(&mut s);
    let media = s.state.exports[0]
        .consolidation
        .as_ref()
        .unwrap()
        .media_id
        .clone();
    let path = s.output_base().to_owned();
    drop(s);
    let mut s = open_with_decoder(&path, false);
    assert!(
        s.package_error
            .as_deref()
            .unwrap()
            .contains("Simulated unavailable freeze")
    );
    assert!(!s.media.prepared(&media));
    let tracks = s
        .query("tracks", Some(json!({"frozen":true})), None, 0, 10, false)
        .unwrap();
    assert_eq!(tracks["items"][0]["id"], "keys");
    assert_eq!(tracks["total"], 1);
    s.simulate_media_action("velto.thaw_track", json!({"track":"keys"}))
        .unwrap();
    assert_eq!(s.undo.len(), 1);
    assert_eq!(s.project().unwrap().tracks[0].clips[0].uid, "original:a");
    assert_eq!(resource(&s, &format!("media:{media}"))["unused"], true);
    assert!(s.audio.is_none() && s.state.exports.is_empty());
}

#[test]
fn no_replacement_on_failure_missing_result_or_racing_save() {
    let (_dir, mut s) = setup(TRACKS);
    let before = s.doc.source.clone();
    let package = fs::read(s.output_base()).unwrap();
    s.export.render = |_, _, _, _| Err("Simulated failure".into());
    submit(&mut s).unwrap();
    finish(&mut s);
    assert_eq!(
        s.state.exports[0].error.as_deref(),
        Some("Simulated failure")
    );
    s.export.render = |_, _, progress, _| {
        progress.begin_publication()?;
        Ok(None)
    };
    submit(&mut s).unwrap();
    finish(&mut s);
    assert_eq!(
        s.state.exports[1].error.as_deref(),
        Some("Missing freeze result.")
    );
    s.export.render = marker;
    submit(&mut s).unwrap();
    let external = before.replace("Instrument", "External save");
    fs::write(&s.path, &external).unwrap();
    finish(&mut s);
    assert!(
        s.state.exports[2]
            .error
            .as_deref()
            .unwrap()
            .contains("Project changed")
    );
    for job in &s.state.exports {
        assert_eq!(job.state, Failed);
        assert!(
            job.consolidation
                .as_ref()
                .unwrap()
                .committed_revision
                .is_none()
        );
        assert!(!s.path.with_file_name(&job.path).exists());
    }
    assert_eq!(fs::read_to_string(&s.path).unwrap(), external);
    assert_eq!(fs::read(s.output_base()).unwrap(), package);
    assert_eq!(s.doc.source, before);
    assert_eq!(s.media.generation(), 0);
    assert!(s.undo.is_empty());
}

#[test]
fn reject_unsupported_sources_routes_processing_and_delegated_authority() {
    let curves = "curve_source rise 2\ncurve_point rise a 0 0 linear\ncurve_point rise b 2 1 linear\ncurve_instance mod rise 2 6 midi:keys:1:cc:1 m1 20 110\nfinish";
    for (source, diagnostic) in [
        (TRACKS.replace("gain -8", "output bass"), "direct master"),
        (
            TRACKS.replace("gain -8", "send room post bass -9"),
            "direct master",
        ),
        (TRACKS.replace("solo true", "output keys"), "direct master"),
        (
            TRACKS.replace("solo true", "send room pre keys -9"),
            "direct master",
        ),
        (
            TRACKS.replace("gain -8", "media_clip take 1:1 other 0 1"),
            "no media",
        ),
        (TRACKS.replace("finish", curves), "MIDI"),
        (
            TRACKS.replace("gain -8", "insert slot 1024").replace(
                "finish",
                "plugin_device fx keys slot vst3 0123456789ABCDEF0123456789ABCDEF - on\nfinish",
            ),
            "plug-ins",
        ),
    ] {
        let (_dir, mut s) = setup(&source);
        let error = submit(&mut s).unwrap_err();
        assert!(error.1.contains(diagnostic), "{error:?}");
        assert!(s.state.exports.is_empty() && s.export.hosted.is_empty() && s.undo.is_empty());
    }
    let (dir, s) = setup(TRACKS);
    fs::write(dir.path().join("original.wav"), "original").unwrap();
    for path in [
        json!("outside.wav"),
        json!("original.wav"),
        json!("Media/offline.wav"),
        json!("../escape.wav"),
        json!("bad.aiff"),
        Value::Null,
    ] {
        assert!(
            serde_json::from_value::<Command>(json!({
                "op":"freeze_track","revision":s.doc.revision,"track":"keys","path":path
            }))
            .is_err()
        );
    }
    for extra in ["tail_frames", "through_master", "freeze_track"] {
        assert!(
            serde_json::from_value::<Command>(json!({"op":"freeze_track","revision":1,
            "track":"keys",(extra):true}))
            .is_err()
        );
    }
    assert_eq!(
        fs::read_to_string(dir.path().join("original.wav")).unwrap(),
        "original"
    );
    assert!(s.state.exports.is_empty() && s.undo.is_empty());
}

// Deliberately unpinned devices. These tests exercise topology, publication
// and permission checks without a bridge, a native processor or an audio file.
const HOSTED: &str = r#"velto 1 id freeze_test
title "Hosted"
tempo 120
meter 4/4
bars 4
track key "Detector"
    gain -3
    insert input 0
    send detector pre keys:fx:2 -8
    clip side 1:1 shared
end
track keys "Keys"
    gain -9
    pan 0.5
    point gain base 4 -6 linear
    mute true
    output bus
    send dry pre room -3
    send wet post room -6
    insert instrument 0
    insert fx 0
    insert unused 0
    clip line 1:1 shared uid original:line // retain
end
track bus "Group"
    insert unrelated 0
end
track room "Room"
    solo true
end
pattern shared 1
    note 1:1 C4 1 id n
end
plugin_device gate key input vst2 DEADBEEF - on
plugin_device piano keys instrument vst3 0123456789ABCDEF0123456789ABCDEF - on
plugin_device comp keys fx clap "org.example.Compressor" - on // keep
plugin_device off keys unused vst2 1234ABCD - bypass
plugin_device group bus unrelated clap org.example.Other - on
curve_source rise 1
curve_point rise a 0 0 linear
curve_point rise b 1 1 linear
curve_instance fader rise 0 4 track:keys:gain g -12 0
curve_instance pan rise 0 4 track:keys:pan p -1 1
curve_instance control rise 0 4 plugin:comp:clap_7 c 0 1 link value fader
curve_instance key_gain rise 0 4 track:key:gain k -12 0
curve_instance mod rise 0 4 midi:keys:1:cc:1 m 0 120
curve_instance expression rise note original:line:n track:keys:velocity v 1 127
finish"#;

#[test]
fn hosted_freeze_isolates_only_the_insert_chain_and_its_keys_before_the_fader() {
    let mut p = format::parse(HOSTED).unwrap();
    let selection = Consolidation {
        freeze_track: Some("keys".into()),
        clips: vec!["original:line".into()],
        media_id: "rendered".into(),
        media_path: "Media/rendered.wav".into(),
        clip_uid: None,
        committed_revision: None,
        error: None,
    };
    crate::media::isolate_selection(&mut p, &selection, 0., 16., 48000).unwrap();
    let t = &p.tracks[1];
    assert_eq!(t.id, "keys");
    assert!(!t.mute && t.sends.is_empty() && t.output.is_none());
    // The graph takes a pre-fader output. Keep the shared drivers valid.
    p.curves.validate(&p).unwrap();
    assert_eq!(p.curves.at("track:keys:gain", 2.), Some(-6.));
    assert_eq!(p.curves.at("track:keys:pan", 2.), Some(0.));
    assert_eq!(p.curves.at("track:key:gain", 2.), Some(-6.));
    assert_eq!(p.curves.at("plugin:comp:clap_7", 2.), Some(0.5));
    assert_eq!(p.curves.at("midi:keys:1:cc:1", 2.), Some(60.));
    assert_eq!(
        p.curves
            .at_for_note("track:keys:velocity", 0.5, Some("original:line:n")),
        Some(64.)
    );
    let route = wav::isolate(&mut p, "keys", false).unwrap();
    assert_eq!(route.sources, [true, true, false, false]);
    assert!(!route.edges[0][0].enabled && route.edges[0][1].enabled);
    assert_eq!(route.timing[1].inserts[1].input_buses, [2]);
    assert_eq!(required(&p, &route).unwrap(), ["gate", "piano", "comp"]);
}

#[test]
fn hosted_freeze_preserves_state_switches_wiring_and_inactive_media_bindings() {
    let staged = HOSTED
        .replace("mute true", "mute false")
        .replace("solo true", "solo false")
        .replace(
            "track key ",
            "media take \"Media/source.wav\" frames 48000 48000\nmedia print \"Media/print.wav\" frames 384000 48000\ntrack key ",
        )
        .replace(
            "    clip line",
            "    media_clip old 1:1 take 0 1 uid copy:take // retain audio\n    media_clip rendered 1:1 print 0 8\n    clip line",
        )
        .replace(
            "finish",
            &format!(
                "plugin_state piano vst3_0123456789ABCDEF0123456789ABCDEF 1 sha256:1:{}\nplugin_state off vst2_1234ABCD 1 sha256:1:{}\ncurve_instance local rise 0 1 clip:copy:take:gain_db l -9 0\nfinish",
                "a".repeat(64),
                "b".repeat(64)
            ),
        )
        .replace('\n', "\r\n");
    let (p, states) = format::parse_with_states(&staged).unwrap();
    let frozen = crate::edit::freeze(&p, &staged, "keys", "print")
        .unwrap()
        .source;
    assert!(
        frozen.contains("frozen_media_clip old 1:1 take 0 1 uid copy:take // retain audio\r\n")
    );
    let (p, retained) = format::parse_with_states(&frozen).unwrap();
    assert_eq!(retained, states);
    let t = &p.tracks[1];
    assert_eq!(t.clips.len(), 1);
    assert_eq!(t.clips[0].id, "rendered");
    assert_eq!(t.frozen_clips.len(), 2);
    assert!(
        t.inserts
            .iter()
            .all(|s| s.device.as_ref().unwrap().bypassed)
    );
    assert_eq!(t.sends.len(), 2);
    assert_eq!(t.output.as_deref(), Some("bus"));
    let address = "clip:copy:take:gain_db";
    assert_eq!(p.curve_target(address).unwrap().track(), "keys");
    assert!(crate::model::media::ClipParameter::resolve(&p, address).is_none());
    let route = p.routing().unwrap();
    assert!(!route.edges[0][1].enabled);
    assert_eq!(required(&p, &route).unwrap(), ["gate", "group"]);
    let restored = crate::edit::thaw(&p, &frozen, "keys").unwrap().source;
    assert_eq!(
        restored,
        staged.replace("    media_clip rendered 1:1 print 0 8\r\n", "")
    );
    let p = format::parse(&restored).unwrap();
    assert!(p.routing().unwrap().edges[0][1].enabled);
    assert_eq!(
        p.tracks[1]
            .inserts
            .iter()
            .map(|s| s.device.as_ref().unwrap().bypassed)
            .collect::<Vec<_>>(),
        [false, false, true]
    );
}

#[test]
fn hosted_freeze_denies_unapproved_or_unpinned_hosts_and_unsafe_routes_before_queueing() {
    let (_dir, path) = write_package(HOSTED, "copy");
    let mut s = passive_package(&path);
    let before = s.doc.source.clone();
    let package = fs::read(s.output_base()).unwrap();
    assert_eq!(submit(&mut s).unwrap_err().0, "denied");
    let request = json!({"op":"freeze_track","revision":s.doc.revision,"track":"keys",
        "request_plugin_hosts":true});
    assert_eq!(run(&mut s, request.clone()).unwrap_err().0, "denied");
    s.set_realtime_mode("background").unwrap();
    assert_eq!(
        s.run_command(serde_json::from_value(request.clone()).unwrap(), "gui")
            .unwrap_err()
            .0,
        "busy"
    );
    s.set_realtime_mode("foreground").unwrap();
    let err = s
        .run_command(serde_json::from_value(request).unwrap(), "cli")
        .unwrap_err();
    assert!(err.1.contains("fingerprint"), "{err:?}");
    assert_eq!(s.doc.source, before);
    assert_eq!(fs::read(s.output_base()).unwrap(), package);
    assert!(s.state.exports.is_empty() && s.export.hosted.is_empty() && s.undo.is_empty());
    for (source, diagnostic) in [
        (
            HOSTED.replace("send wet post room -6", "send split fx:1 room -6"),
            "separate plug-in outputs",
        ),
        (HOSTED.replace("gain -3", "output keys"), "incoming main"),
        (
            HOSTED.replace("gain -3", "send direct post keys -3"),
            "incoming main",
        ),
        (
            HOSTED
                .replace("keys:fx:2", "keys:empty")
                .replace("insert fx 0", "insert fx 0\n    insert empty 0"),
            "sidechain inputs to placed devices",
        ),
    ] {
        let (_dir, path) = write_package(&source, "copy");
        let mut s = passive_package(&path);
        assert!(submit(&mut s).unwrap_err().1.contains(diagnostic));
        assert!(s.state.exports.is_empty() && s.undo.is_empty());
    }
}

#[test]
fn hosted_freeze_keeps_original_media_through_package_history_and_reopen() {
    let source = r#"velto 1 id media_test
title "Media with inserts"
tempo 120
meter 4/4
bars 4
media other "Media/offline.wav" frames 48000 48000
track bus "Group"
    insert live 0
end
track keys "Keys"
    output bus
    insert fx 0
    media_clip take 2:1 other 0 1 uid original:audio // source
end
plugin_device group bus live vst2 1234ABCD - on
plugin_device comp keys fx clap org.example.Comp - bypass
finish"#;
    let (_dir, package) = write_package(source, "copy");
    let mut s = open_package(&package);
    let original = s.doc.source.clone();
    assert!(submit(&mut s).unwrap_err().1.contains("prepare_media"));
    assert!(s.state.exports.is_empty() && s.undo.is_empty());
    let media = s.project().unwrap().media[0].clone();
    s.media.install_metadata(media);
    s.export.render = |_, job, progress, _| {
        let selection = job.consolidation.as_ref().unwrap();
        assert_eq!(selection.clips, ["original:audio"]);
        assert_eq!(job.source.as_deref(), Some("keys"));
        assert_eq!((job.frames, job.tail_frames), (8 * 44100, 0));
        let mut mismatched = job.clone();
        mismatched.tail_frames = 1;
        assert!(wav::freeze_source(&mismatched).is_none());
        mismatched.tail_frames = 0;
        mismatched.source = Some("bus".into());
        assert!(wav::freeze_source(&mismatched).is_none());
        let source = wav::freeze_source(job).unwrap();
        progress.begin_publication()?;
        Ok(Some(wav::FreezeOutput {
            target: wav::FreezeTarget::Package(b"mock freeze".to_vec()),
            loaded: crate::audio::media::Loaded::metadata(source, true),
        }))
    };
    submit(&mut s).unwrap();
    finish(&mut s);
    let job = &s.state.exports[0];
    assert_eq!(job.state, Completed, "{:?}", job.error);
    let id = job.consolidation.as_ref().unwrap().media_id.clone();
    let frozen = s.doc.source.clone();
    assert!(frozen.contains("frozen_media_clip take 2:1 other 0 1 uid original:audio // source"));
    assert_eq!(s.undo.len(), 1);
    assert_eq!(resource(&s, "media:other")["references"][0]["frozen"], true);
    assert_eq!(resource(&s, &format!("media:{id}"))["users"], 1);
    run(&mut s, json!({"op":"undo"})).unwrap();
    assert_eq!(s.doc.source, original);
    assert!(!s.media.prepared(&id));
    run(&mut s, json!({"op":"redo"})).unwrap();
    assert_eq!(s.doc.source, frozen);
    s.save_package(s.doc.revision).unwrap();
    drop(s);
    let mut s = open_package(&package);
    assert_eq!(s.doc.source, frozen);
    assert_eq!(resource(&s, "media:other")["users"], 1);
    assert!(s.media.prepared(&id));
    run(&mut s, json!({"op":"thaw_track","track":"keys"})).unwrap();
    let t = &s.project().unwrap().tracks[1];
    assert_eq!(t.clips[0].uid, "original:audio");
    assert_eq!(t.clips[0].media.as_ref().unwrap().source, "other");
    assert!(t.inserts[0].device.as_ref().unwrap().bypassed);
    assert_eq!(resource(&s, &format!("media:{id}"))["unused"], true);
    assert_eq!(
        s.read_project_media("Media/offline.wav", None).unwrap().0,
        b"unprepared marker"
    );
}

// No watchers, settings loads, actor store, queue worker or decoder. A reopened
// package is inspected as text and opaque member bytes only.
fn passive_package(package: &Path) -> Session {
    let workspace = crate::package_workspace::Workspace::open(package).unwrap();
    let path = workspace.project().to_owned();
    let mut s = Session::empty(
        path.clone(),
        crate::settings::SettingsStore::passive(package.with_extension("unused.json")),
        crate::reload::Watcher::passive(),
    );
    let text = fs::read_to_string(&path).unwrap();
    let (project, index) = format::parse_document(&text, &s.temporary_id).unwrap();
    s.doc.source = text;
    s.doc.project = Some(project);
    s.plugins.index = index;
    s.workspace = Some(workspace);
    s.package_path = Some(package.to_owned());
    s
}

fn terminal_fixture(s: &mut Session, epoch: u64) -> (ExportJob, wav::FreezeOutput) {
    let nonce = "0123456789abcdef0123456789abcdef";
    let path = format!("Media/freeze_{nonce}.wav");
    let mut job = ExportJob {
        id: 17,
        attempt: 1,
        state: Queued,
        priority: 0,
        project: s.output_base().to_string_lossy().into_owned(),
        revision: s.doc.revision,
        realtime: false,
        realtime_input: None,
        source: Some("keys".into()),
        through_master: false,
        master_gain: 0.,
        start: 0.,
        end: 16.,
        sample_rate: 48000,
        format: ExportFormat::Wav,
        bit_depth: 32,
        first_frame: 0,
        tail_frames: 0,
        loudness: None,
        frames: 384000,
        written: 0,
        path: path.clone(),
        error: None,
        consolidation: Some(Consolidation {
            freeze_track: Some("keys".into()),
            clips: s.project().unwrap().tracks[1]
                .clips
                .iter()
                .map(|c| c.uid.clone())
                .collect(),
            media_id: format!("frozen_{nonce}"),
            media_path: path,
            clip_uid: None,
            committed_revision: None,
            error: None,
        }),
    };
    s.automation.register_freeze_fixture(&job, epoch);
    job.state = Completed;
    job.written = job.frames;
    let output = wav::FreezeOutput {
        target: wav::FreezeTarget::Package(b"inert member".to_vec()),
        loaded: crate::audio::media::Loaded::metadata(wav::freeze_source(&job).unwrap(), true),
    };
    (job, output)
}

#[test]
fn hosted_freeze_terminal_metadata_round_trips_enabled_devices_and_reopens() {
    let text = HOSTED
        .replace(
            "track key ",
            "media input \"Media/input.wav\" frames 48000 48000\ntrack key ",
        )
        .replace(
            "    clip line",
            "    media_clip old 2:1 input 0 1 uid kept:take // original\n    clip line",
        );
    let (_dir, package) = write_package(&text, "copy");
    let mut s = passive_package(&package);
    let initial = s.doc.source.clone();
    let (job, output) = terminal_fixture(&mut s, 0);
    let (revision, _) = s.commit_consolidation(&job, Some(output)).unwrap();
    assert_eq!(revision, job.revision + 1);
    assert_eq!(s.undo.len(), 1);
    assert_eq!(resource(&s, "media:input")["references"][0]["frozen"], true);
    let frozen = s.doc.source.clone();
    assert!(frozen.contains("frozen_media_clip old 2:1 input 0 1 uid kept:take // original\r\n"));
    assert!(frozen.contains("Compressor\" - on // keep"));
    assert!(
        s.project().unwrap().tracks[1]
            .inserts
            .iter()
            .all(|slot| slot.device.as_ref().unwrap().bypassed)
    );
    for forged in [
        frozen.replace("on // keep", "bypass // keep"),
        frozen.replace("org.example.Compressor", "org.example.Other"),
        frozen.replace("DEADBEEF - on", "DEADBEEF - bypass"),
        frozen.replace(
            "finish",
            &format!(
                "plugin_state off vst2_1234ABCD 1 sha256:1:{}\nfinish",
                "a".repeat(64)
            ),
        ),
    ] {
        assert!(s.save(forged, crate::session::Change::Edit).is_err());
        assert_eq!(s.doc.source, frozen);
        assert_eq!(s.doc.revision, revision);
    }
    run(&mut s, json!({"op":"undo"})).unwrap();
    assert_eq!(s.doc.source, initial);
    assert!(
        s.save(frozen.clone(), crate::session::Change::Edit)
            .is_err()
    );
    run(&mut s, json!({"op":"redo"})).unwrap();
    assert_eq!(s.doc.source, frozen);
    drop(s);

    let mut s = passive_package(&package);
    assert_eq!(s.doc.source, frozen);
    assert_eq!(
        s.read_project_media(&job.path, None).unwrap().0,
        b"inert member"
    );
    run(&mut s, json!({"op":"thaw_track","track":"keys"})).unwrap();
    let restored = s.doc.source.clone();
    let track = &s.project().unwrap().tracks[1];
    assert_eq!(track.clips[0].uid, "kept:take");
    assert_eq!(
        track
            .inserts
            .iter()
            .map(|slot| slot.device.as_ref().unwrap().bypassed)
            .collect::<Vec<_>>(),
        [false, false, true]
    );
    assert_eq!(track.sends.len(), 2);
    assert_eq!(track.output.as_deref(), Some("bus"));
    run(&mut s, json!({"op":"undo"})).unwrap();
    assert_eq!(s.doc.source, frozen);
    run(&mut s, json!({"op":"redo"})).unwrap();
    assert_eq!(s.doc.source, restored);
}

#[test]
fn hosted_freeze_terminal_metadata_rejects_revocation_and_rolls_back_conflicts() {
    for revoked in [true, false] {
        let (_dir, package) = write_package(HOSTED, "copy");
        let mut s = passive_package(&package);
        let original = s.doc.source.clone();
        let stamp = s.resource_pool().unwrap().manifest_stamp();
        let original_bytes = fs::read(&package).unwrap();
        let (job, output) = terminal_fixture(&mut s, if revoked { 7 } else { 0 });
        let err = if revoked {
            s.commit_consolidation(&job, Some(output)).unwrap_err()
        } else {
            // Pass the admission checks, then replace the outer package so
            // publication fails after the text and resource index are staged.
            s.check_export_authority(&job).unwrap();
            s.preview_consolidation(&job).unwrap();
            fs::write(&package, b"competing writer").unwrap();
            let media_id = &job.consolidation.as_ref().unwrap().media_id;
            s.commit_export_edits(job.id, job.revision, vec![
                json!({"op":"edit_media","action":"add","id":media_id,"path":job.path,"frames":job.frames,"sample_rate":job.sample_rate}),
                json!({"op":"edit_clip","action":"add","track":"keys","start":0,"media_id":media_id,"duration_seconds":8}),
            ], Some(crate::session::transaction::Publication::Freeze {
                track: "keys", media_id, output: Some(&output)
            })).unwrap_err()
        };
        assert_eq!(
            err.0,
            if revoked { "denied" } else { "conflict" },
            "{err:?}"
        );
        assert_eq!(s.doc.source, original);
        assert_eq!(s.doc.revision, job.revision);
        assert_eq!(fs::read_to_string(&s.path).unwrap(), original);
        if revoked {
            assert_eq!(fs::read(&package).unwrap(), original_bytes);
        } else {
            assert_eq!(fs::read(&package).unwrap(), b"competing writer");
        }
        assert!(!s.path.with_file_name(&job.path).exists());
        assert_eq!(s.resource_pool().unwrap().manifest_stamp(), stamp);
        assert!(s.undo.is_empty() && s.redo.is_empty());
        assert!(
            !s.project().unwrap().tracks[1].inserts[0]
                .device
                .as_ref()
                .unwrap()
                .bypassed
        );
    }
}
