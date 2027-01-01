//! Inert markers and disposable projects only. No preparation, decoding or playback.
use super::*;
use crate::{
    audio::media::Loaded, model::history::Operation, package::links::File, session::history::Step,
};
use sha2::{Digest, Sha256};
use std::fs;
use tempfile::TempDir;

fn fixture(media: &str) -> (TempDir, Session, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().canonicalize().unwrap().join("found");
    fs::create_dir(&folder).unwrap();
    let source = format!(
        "velto 1 id locate\ntitle \"Test\"\ntempo 120\nmeter 4/4\nbars 8\n{media}\ntrack t \"Track\"\n  media_clip one 1:1 a 0 1\nend\nfinish"
    );
    let path = dir.path().join("project.velto");
    fs::write(&path, source.replace('\n', "\r\n")).unwrap();
    let mut session = Session::empty(
        path.canonicalize().unwrap(),
        crate::settings::SettingsStore::passive(dir.path().join("unused.json")),
        crate::reload::Watcher::passive(),
    );
    session.external(Ok(fs::read_to_string(&path).unwrap()));
    assert_eq!(session.doc.error, None);
    session.allow_media_dirs(vec![folder.clone()]).unwrap();
    session.connection = Some(17);
    (dir, session, folder)
}

fn ready(session: &mut Session, folder: &Path) -> Value {
    let mut result = session
        .preview_media_relink(session.doc.revision, folder.to_str().unwrap())
        .unwrap();
    while result["state"] == "searching" {
        let worker = session
            .media_relink
            .preview
            .as_ref()
            .unwrap()
            .worker
            .as_ref()
            .unwrap();
        while !worker.is_finished() {
            thread::yield_now();
        }
        result = session
            .poll_media_relink(result["preview_id"].as_str().unwrap())
            .unwrap();
    }
    assert_eq!(result["state"], "ready");
    result
}

fn apply(session: &mut Session, result: &Value, choices: &[(&str, u32)]) -> Outcome<()> {
    session.apply_media_relink(
        result["revision"].as_u64().unwrap(),
        result["preview_id"].as_str().unwrap(),
        choices.iter().map(|(id, n)| (id.to_string(), *n)).collect(),
    )
}

#[test]
fn batch_relink_requires_grants_and_owned_live_preview() {
    let (dir, mut s, folder) = fixture("media a \"missing.wav\" 1");
    let rev = s.doc.revision;
    for path in [
        dir.path().to_owned(),
        folder.join(".."),
        PathBuf::from("found"),
    ] {
        assert_eq!(
            s.preview_media_relink(rev, path.to_str().unwrap())
                .unwrap_err()
                .0,
            "denied"
        );
    }
    let result = s
        .preview_media_relink(rev, folder.to_str().unwrap())
        .unwrap();
    let id = result["preview_id"].as_str().unwrap();
    s.connection = Some(19);
    assert!(s.poll_media_relink(id).is_err());
    assert!(s.cancel_media_relink(id).is_err());
    s.connection = Some(17);
    s.cancel_media_relink(id).unwrap();
    assert!(s.poll_media_relink(id).is_err());
    assert!(apply(&mut s, &result, &[("a", 1)]).is_err());
    assert_eq!(s.doc.revision, rev);
    assert!(s.undo.is_empty() && s.redo.is_empty());
}

#[test]
fn batch_relink_limits_depth_and_never_follows_external_file_aliases() {
    let (dir, mut s, folder) = fixture("media a \"missing.wav\" 1");
    let outside = dir.path().join("outside.wav");
    fs::write(&outside, b"marker").unwrap();
    fs::hard_link(&outside, folder.join("missing.wav")).unwrap();
    let mut child = folder.clone();
    for _ in 0..9 {
        child.push("x");
    }
    fs::create_dir_all(&child).unwrap();
    fs::write(child.join("missing.wav"), b"deep").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(dir.path(), folder.join("escape")).unwrap();
    let result = ready(&mut s, &folder);
    assert_eq!(result["limited"], true);
    assert_eq!(result["verified"], 0);
    assert_eq!(result["candidates"], json!({}));
    let id = result["preview_id"].as_str().unwrap();
    s.media_relink.disconnect(17);
    assert!(s.poll_media_relink(id).is_err());
    let result = ready(&mut s, &folder);
    s.media_relink.preview.as_mut().unwrap().expires = Instant::now();
    assert!(
        s.poll_media_relink(result["preview_id"].as_str().unwrap())
            .is_err()
    );
    assert!(s.undo.is_empty());
}

#[test]
fn batch_relink_content_wins_over_name_and_manual_selection_is_one_step() {
    let (_dir, mut s, folder) = fixture(
        "media a \"old/a.wav\" frames 48000 48000 // preserve\nmedia b \"old/b.aif\" 2\nmedia c \"old/c.wav\" 1\nmedia d \"found/d.wav\" 1",
    );
    let original = s.doc.source.clone();
    let rev = s.doc.revision;
    fs::create_dir(folder.join("nested")).unwrap();
    fs::write(folder.join("a.wav"), b"wrong").unwrap();
    fs::write(folder.join("renamed.wav"), b"right").unwrap();
    fs::write(folder.join("b.aif"), b"one").unwrap();
    fs::write(folder.join("nested/b.aif"), b"two").unwrap();
    fs::write(folder.join("c.wav"), b"skip").unwrap();
    fs::write(folder.join("d.wav"), b"keep").unwrap();
    let mut loaded = Loaded::metadata(s.project().unwrap().media[0].clone(), false);
    Arc::get_mut(&mut loaded).unwrap().fingerprint = format!("{:x}", Sha256::digest(b"right"));
    s.media.install(loaded);
    let result = ready(&mut s, &folder);
    let rows = result["items"].as_array().unwrap();
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0]["state"], "verified");
    assert_eq!(rows[0]["uses"], 1);
    assert_eq!(rows[1]["state"], "ambiguous");
    assert_eq!(rows[2]["state"], "name_only");
    assert!(!result.to_string().contains("wrong"));
    let number = |i: usize, j: usize| rows[i]["candidates"][j].as_u64().unwrap() as u32;
    let first = number(0, 0);
    let second = number(1, 1);
    assert!(
        result["candidates"][first.to_string()]["path"]
            .as_str()
            .unwrap()
            .ends_with("renamed.wav")
    );
    assert_eq!(s.doc.source, original);
    assert!(s.undo.is_empty() && s.media.prepared("a"));
    apply(&mut s, &result, &[("a", first), ("b", second)]).unwrap();
    assert_eq!(s.doc.revision, rev + 1);
    assert_eq!(s.undo.len(), 1);
    assert!(s.doc.source.contains("frames 48000 48000 // preserve\r\n"));
    assert!(s.doc.source.contains("media c \"old/c.wav\" 1\r\n"));
    assert!(s.doc.source.contains("media d \"found/d.wav\" 1\r\n"));
    assert!(s.project().unwrap().media[0].path.ends_with("renamed.wav"));
    assert!(s.project().unwrap().media[1].path.contains("nested"));
    assert!(apply(&mut s, &result, &[("a", first)]).is_err());
    s.restore_step(false).unwrap();
    assert_eq!(s.doc.source, original);
    assert_eq!(fs::read(folder.join("a.wav")).unwrap(), b"wrong");
    assert!(s.audio.is_none());
}

#[test]
fn batch_relink_rejects_stale_or_substituted_candidates_without_partial_edits() {
    let (dir, mut s, folder) = fixture("media a \"a.wav\" 1\nmedia b \"b.wav\" 1");
    fs::write(folder.join("a.wav"), b"one").unwrap();
    fs::write(folder.join("b.wav"), b"two").unwrap();
    let before = s.doc.clone();
    let result = ready(&mut s, &folder);
    assert!(apply(&mut s, &result, &[("a", 2)]).is_err());
    let result = ready(&mut s, &folder);
    fs::write(folder.join("b.wav"), b"new").unwrap();
    assert_eq!(
        apply(&mut s, &result, &[("a", 1), ("b", 2)]).unwrap_err().0,
        "conflict"
    );
    let result = ready(&mut s, &folder);
    fs::write(dir.path().join("a.wav"), b"back").unwrap();
    assert_eq!(
        apply(&mut s, &result, &[("a", 1), ("b", 2)]).unwrap_err().0,
        "conflict"
    );
    let result = ready(&mut s, &folder);
    s.allow_media_dirs(vec![]).unwrap();
    assert!(apply(&mut s, &result, &[("b", 1)]).is_err());
    s.allow_media_dirs(vec![folder.clone()]).unwrap();
    let result = ready(&mut s, &folder);
    fs::write(&s.path, format!("{}\n// external", before.source)).unwrap();
    assert!(apply(&mut s, &result, &[("b", 1)]).is_err());
    assert_eq!(s.doc.revision, before.revision);
    assert_eq!(s.doc.source, before.source);
    assert!(s.undo.is_empty());
}

fn linked() -> (TempDir, Session, PathBuf, Vec<u8>) {
    let (dir, s, folder) =
        fixture("media a \"Media/0001-lead.wav\" 1\nmedia b \"Media/0001-lead.wav\" 1");
    fs::create_dir(dir.path().join("Media")).unwrap();
    let index = Manifest {
        version: 1,
        files: vec![File {
            source: links::absolute_name(&folder.join("lead.wav")).unwrap(),
            path: "Media/0001-lead.wav".into(),
            bytes: 5,
            fingerprint: format!("{:x}", Sha256::digest(b"right")),
        }],
    };
    index.validate().unwrap();
    let bytes = serde_json::to_vec_pretty(&index).unwrap();
    fs::write(dir.path().join(package::LINKS), &bytes).unwrap();
    (dir, s, folder, bytes)
}

#[test]
fn batch_relink_link_pins_and_present_original_cannot_be_overridden() {
    let (dir, mut s, folder, bytes) = linked();
    fs::write(folder.join("lead.wav"), b"wrong").unwrap();
    fs::write(folder.join("moved.wav"), b"right").unwrap();
    let result = ready(&mut s, &folder);
    assert_eq!(result["items"][0]["state"], "content_conflict");
    assert_eq!(result["candidates"], json!({}));
    assert!(apply(&mut s, &result, &[("a", 1), ("b", 1)]).is_err());
    fs::write(folder.join("lead.wav"), b"right").unwrap();
    let result = ready(&mut s, &folder);
    let files = result["candidates"].as_object().unwrap();
    assert_eq!(files.len(), 1);
    assert!(
        files.values().next().unwrap()["path"]
            .as_str()
            .unwrap()
            .ends_with("lead.wav")
    );
    assert_eq!(fs::read(dir.path().join(package::LINKS)).unwrap(), bytes);
    assert!(s.undo.is_empty());
}

#[test]
fn batch_relink_protects_all_aliases_of_an_ara_bound_link() {
    let (_dir, mut s, folder, _) = linked();
    let project = s.doc.project.as_mut().unwrap();
    let region = project.tracks[0].clips[0].media.as_mut().unwrap();
    region.edits.ara = Some(crate::model::media::AraBinding {
        module_id: "module".into(),
        class_id: "class".into(),
        fingerprint: "a".repeat(64),
        source_id: "original".into(),
        source_fingerprint: "b".repeat(64),
        sample_rate: 48000,
        source_frames: 48000,
        channels: 1,
        modification_id: "edit".into(),
        archive_digest: None,
        bypassed: true,
    });
    let paths = BTreeMap::from([("a".into(), "new.wav".into())]);
    assert!(edit::batch_relink(project, &s.doc.source, &paths).is_err());
    let result = ready(&mut s, &folder);
    assert_eq!(result["items"][0]["state"], "ara_bound");
    assert_eq!(result["items"][1]["state"], "ara_bound");
    assert_eq!(result["verified"], 0);
    assert!(s.undo.is_empty());
}

#[test]
fn batch_relink_protects_inactive_ara_aliases_and_expires_on_version_switch() {
    use crate::model::media::AraBinding;

    let (_dir, mut s, folder, manifest) = linked();
    let pin = format!("{:x}", Sha256::digest(b"right"));
    let binding = AraBinding {
        module_id: "a".repeat(64),
        class_id: "B".repeat(32),
        fingerprint: "c".repeat(64),
        source_id: AraBinding::source_id("a", &pin),
        source_fingerprint: pin,
        sample_rate: 48000,
        source_frames: 48000,
        channels: 1,
        modification_id: "original".into(),
        archive_digest: None,
        bypassed: true,
    };
    let source = s.doc.source.replace(
        "media_clip one 1:1 a 0 1",
        &format!("media_clip one 1:1 a 0 1 ara {binding}"),
    );
    fs::write(&s.path, &source).unwrap();
    s.external(Ok(source));
    assert_eq!(s.doc.error, None);
    let change = |s: &mut Session, mut command: Value| {
        command["op"] = json!("edit_track_version");
        command["track"] = json!("t");
        command["revision"] = json!(s.doc.revision);
        s.execute(serde_json::from_value(command).unwrap()).unwrap();
    };
    change(&mut s, json!({"action":"create","name":"Empty"}));
    let project = s.project().unwrap();
    let track = &project.tracks[0];
    assert!(track.clips.is_empty() && track.frozen_clips.is_empty());
    assert_eq!(track.inactive_clips().count(), 1);
    let paths = BTreeMap::from([("a".into(), "replacement.wav".into())]);
    assert!(
        edit::batch_relink(project, &s.doc.source, &paths).is_err_and(|err| err.contains("ARA"))
    );

    // The archived placement is the only use. Neither alias may start a search.
    let revision = s.doc.revision;
    let inputs = s.relink_inputs(revision).unwrap();
    assert_eq!(inputs.rows.len(), 2);
    assert!(
        inputs
            .rows
            .iter()
            .all(|row| row.blocked == Some("ara_bound"))
    );
    let preview = s
        .preview_media_relink(revision, folder.to_str().unwrap())
        .unwrap();
    let id = preview["preview_id"].as_str().unwrap();
    assert_eq!(s.relink_preview_id(), Some(id));
    assert_eq!(preview["state"], "ready");
    assert_eq!(preview["items"][0]["uses"], 1);
    assert_eq!(preview["items"][1]["uses"], 0);
    assert_eq!(preview["candidates"], json!({}));
    assert!(s.media_relink.preview.as_ref().unwrap().worker.is_none());

    change(&mut s, json!({"action":"activate","version":"main"}));
    assert_eq!(s.doc.revision, revision + 1);
    assert_eq!(s.project().unwrap().tracks[0].clips.len(), 1);
    assert_eq!(s.relink_preview_id(), None);
    let after = s.doc.source.clone();
    let undo = s.undo.len();
    assert_eq!(
        apply(&mut s, &preview, &[("b", 1)]).unwrap_err().0,
        "conflict"
    );
    assert_eq!(s.poll_media_relink(id).unwrap_err().0, "conflict");
    assert_eq!(s.doc.source, after);
    assert_eq!(s.undo.len(), undo);
    assert_eq!(s.read().unwrap(), after);
    assert_eq!(
        fs::read(s.path.with_file_name(package::LINKS)).unwrap(),
        manifest
    );
    assert!(s.audio.is_none());
}

#[test]
fn batch_relink_shared_link_conflicts_and_unrelated_same_source_history_are_safe() {
    let (dir, mut s, folder, before) = linked();
    fs::write(folder.join("moved.wav"), b"right").unwrap();
    let result = ready(&mut s, &folder);
    assert_eq!(result["items"][0]["state"], "verified");
    assert!(apply(&mut s, &result, &[("a", 1)]).is_err());
    let result = ready(&mut s, &folder);
    let index = dir.path().join(package::LINKS);
    let target = dir.path().join("Media/0001-lead.wav");
    fs::write(&target, b"competing").unwrap();
    assert!(apply(&mut s, &result, &[("a", 1), ("b", 1)]).is_err());
    assert_eq!(fs::read(&target).unwrap(), b"competing");
    assert_eq!(fs::read(&index).unwrap(), before);
    fs::remove_file(&target).unwrap();
    let result = ready(&mut s, &folder);
    let source = s.doc.source.clone();
    apply(&mut s, &result, &[("a", 1), ("b", 1)]).unwrap();
    let after = fs::read(&index).unwrap();
    assert_ne!(after, before);
    assert_eq!(s.doc.source, source);
    assert_eq!(s.undo.len(), 1);
    assert!(s.undo[0].version_focus.is_none());
    let mut unrelated = Step {
        id: s.doc.revision + 1,
        ..s.undo[0].clone()
    };
    unrelated.edit.operation = Operation::SetTempo;
    s.undo.push(unrelated.clone());
    assert!(s.restore_step(false).is_err());
    let mut stored = s.undo.clone();
    s.media_relink.omit_repairs(&mut stored, &source);
    assert_eq!(stored, vec![unrelated]);
    s.undo.pop();
    assert_eq!(fs::read(&index).unwrap(), after);
    s.restore_step(false).unwrap();
    assert!(s.redo.last().unwrap().version_focus.is_none());
    assert_eq!(fs::read(&index).unwrap(), before);
    assert!(target.symlink_metadata().is_err());
    s.restore_step(true).unwrap();
    assert!(s.undo.last().unwrap().version_focus.is_none());
    assert_eq!(fs::read(&index).unwrap(), after);
    fs::write(folder.join("moved.wav"), b"other").unwrap();
    assert!(s.restore_step(false).is_err());
    assert_eq!(s.undo.len(), 1);
    assert_eq!(fs::read(&index).unwrap(), after);
    assert_eq!(s.doc.source, source);
}

#[test]
fn batch_relink_shared_member_counts_once_and_updates_only_link_diagnostics() {
    let (dir, mut s, folder, before) = linked();
    let mut source = s.doc.source.clone();
    let extra = (0..128)
        .map(|n| format!("media duplicate{n} \"Media/0001-lead.wav\" 1\r\n"))
        .collect::<String>();
    source = source.replace("track t ", &format!("{extra}track t "));
    fs::write(&s.path, &source).unwrap();
    s.external(Ok(source));
    s.package_error = Some("Unrelated package warning.".into());
    s.refresh_relink_diagnostics();
    assert!(s.media_relink.link_error.is_some());
    let candidate = folder.join("moved.wav");
    fs::write(&candidate, b"right").unwrap();
    let result = ready(&mut s, &folder);
    let rows = result["items"].as_array().unwrap();
    assert_eq!(rows.len(), 130);
    assert_eq!(result["verified"], 1);
    assert_eq!(fs::read(dir.path().join(package::LINKS)).unwrap(), before);
    assert!(!dir.path().join("Media/0001-lead.wav").is_symlink());
    let choices = rows
        .iter()
        .map(|row| (row["id"].as_str().unwrap(), 1))
        .collect::<Vec<_>>();
    apply(&mut s, &result, &choices).unwrap();
    assert_eq!(s.relink_package_error(), s.package_error);
    s.restore_step(false).unwrap();
    assert!(s.media_relink.link_error.is_some());
    assert!(
        s.relink_package_error()
            .unwrap()
            .contains("Unrelated package warning.")
    );
    assert_eq!(fs::read(dir.path().join(package::LINKS)).unwrap(), before);
    assert_eq!(fs::read(candidate).unwrap(), b"right");
}

#[test]
fn batch_relink_second_link_collision_rolls_back_the_entire_batch() {
    let (dir, mut s, folder) =
        fixture("media a \"Media/0001-lead.wav\" 1\nmedia b \"Media/0002-bass.wav\" 1");
    let media = dir.path().join("Media");
    fs::create_dir(&media).unwrap();
    let mut index = Manifest {
        version: 1,
        files: Vec::new(),
    };
    for (path, name, data) in [
        ("0001-lead.wav", "lead.wav", b"first"),
        ("0002-bass.wav", "bass.wav", b"other"),
    ] {
        index.files.push(File {
            path: format!("Media/{path}"),
            source: links::absolute_name(&folder.join(name)).unwrap(),
            bytes: 5,
            fingerprint: format!("{:x}", Sha256::digest(data)),
        });
        fs::write(folder.join(path), data).unwrap();
    }
    let bytes = index.encode().unwrap();
    let descriptor = dir.path().join(package::LINKS);
    fs::write(&descriptor, &bytes).unwrap();
    let before = s.doc.clone();
    let result = ready(&mut s, &folder);
    let occupied = media.join("0002-bass.wav");
    publication::COMPETING_FILE.set(Some(occupied.clone()));
    assert!(apply(&mut s, &result, &[("a", 1), ("b", 2)]).is_err());
    assert!(media.join("0001-lead.wav").symlink_metadata().is_err());
    assert_eq!(fs::read(occupied).unwrap(), b"competing");
    assert_eq!(fs::read(descriptor).unwrap(), bytes);
    assert_eq!(fs::read(folder.join("0001-lead.wav")).unwrap(), b"first");
    assert_eq!(fs::read(folder.join("0002-bass.wav")).unwrap(), b"other");
    assert_eq!(s.doc.source, before.source);
    assert_eq!(s.doc.revision, before.revision);
    assert!(s.undo.is_empty() && s.redo.is_empty());
}

#[test]
fn batch_relink_replaced_checkout_drops_only_unprovable_steps_in_both_stacks() {
    for redo in [false, true] {
        let (_dir, mut s, folder, _) = linked();
        let original = s.doc.source.clone();
        let edited = original.replace("tempo 120", "tempo 121");
        s.save(edited.clone(), crate::session::Change::Edit)
            .unwrap();
        fs::write(folder.join("moved.wav"), b"right").unwrap();
        let result = ready(&mut s, &folder);
        apply(&mut s, &result, &[("a", 1), ("b", 1)]).unwrap();
        if redo {
            s.restore_step(false).unwrap();
        }
        let replacement = tempfile::tempdir().unwrap();
        let new_path = replacement
            .path()
            .canonicalize()
            .unwrap()
            .join("project.velto");
        fs::write(&new_path, &edited).unwrap();
        fs::create_dir(new_path.with_file_name("Media")).unwrap();
        let manifest = fs::read(s.path.with_file_name(package::LINKS)).unwrap();
        fs::write(new_path.with_file_name(package::LINKS), &manifest).unwrap();
        s.path = new_path;
        s.rebind_relink_history();
        s.sync_history();
        assert_eq!(s.undo.len(), 1);
        assert!(s.redo.is_empty() && s.media_relink.history.is_empty());
        assert_eq!(s.state.undo_id, Some(s.undo[0].id));
        assert_eq!(s.state.redo_id, None);
        s.restore_step(false).unwrap();
        assert_eq!(s.doc.source, original);
        assert_eq!(
            fs::read(s.path.with_file_name(package::LINKS)).unwrap(),
            manifest
        );
    }
}

#[test]
fn batch_relink_expired_publication_and_cancelled_worker_are_read_only() {
    let (dir, mut s, folder, before) = linked();
    fs::write(folder.join("moved.wav"), b"right").unwrap();
    let result = ready(&mut s, &folder);
    let mut preview = s
        .take_relink_preview(result["preview_id"].as_str().unwrap())
        .unwrap();
    preview.expires = Instant::now();
    let path = result["candidates"]["1"]["path"].as_str().unwrap();
    let paths = BTreeMap::from([("a".into(), path.into()), ("b".into(), path.into())]);
    assert_eq!(
        s.publish_relink(&preview, &paths).unwrap_err().0,
        "conflict"
    );
    let progress = preview.progress.clone();
    drop(preview);
    assert!(progress.cancel.load(Ordering::Relaxed));
    let (scope, root) = s.media_dirs.relink_scope(&folder).unwrap();
    assert!(
        scope
            .search_missing(root, &[], &progress, Instant::now() + LIFETIME, |_| false)
            .is_err()
    );
    assert_eq!(fs::read(dir.path().join(package::LINKS)).unwrap(), before);
    assert_eq!(fs::read_dir(dir.path().join("Media")).unwrap().count(), 0);
    assert!(s.undo.is_empty() && s.redo.is_empty());
}

#[test]
fn batch_relink_command_permissions_and_preview_id_are_connection_scoped() {
    let (_dir, mut s, folder) = fixture("media a \"absent.wav\" 1");
    let before = fs::read(&s.path).unwrap();
    let rev = s.doc.revision;
    let request = json!({"op":"preview_media_relink","revision":rev,"directory":folder});
    let result = s.execute(serde_json::from_value(request).unwrap()).unwrap();
    let id = result["preview_id"].as_str().unwrap();
    assert_eq!(s.relink_preview_id(), Some(id));
    s.connection = Some(19);
    assert!(s.relink_preview_id().is_none());
    s.connection = Some(17);
    for op in [
        "preview_media_relink",
        "poll_media_relink",
        "cancel_media_relink",
        "apply_media_relink",
    ] {
        let edit = json!({"op":op,"preview_id":id});
        assert!(s.transaction(rev, vec![edit], false).is_err());
    }
    let progress = s.media_relink.preview.as_ref().unwrap().progress.clone();
    s.drop_participant(17);
    assert!(progress.cancel.load(Ordering::Relaxed));
    assert_eq!(s.relink_preview_id(), None);
    assert_eq!(fs::read(&s.path).unwrap(), before);
    assert_eq!(s.doc.revision, rev);
    assert!(s.undo.is_empty() && s.redo.is_empty());
}

#[test]
fn batch_relink_verified_checkout_requires_manifest_content_and_transient_link() {
    use crate::package_workspace::Workspace;
    for scenario in ["verified", "missing", "different_manifest", "substituted"] {
        let (dir, mut s, folder, before) = linked();
        let outer = dir
            .path()
            .canonicalize()
            .unwrap()
            .join("synthetic.veltopack");
        package::write(
            dir.path(),
            &mut fs::File::create_new(&outer).unwrap(),
            "symlink",
        )
        .unwrap();
        let original = fs::read(&outer).unwrap();
        let shared = Workspace::open(&outer).unwrap();
        let checkout = shared.fork_draft(true).unwrap();
        s.package_path = Some(outer.clone());
        s.path = checkout.project().to_owned();
        s.workspace = Some(checkout);
        s.package_links = s.link_targets().unwrap();
        let candidate = folder.join("moved.wav");
        fs::write(&candidate, b"right").unwrap();
        let result = ready(&mut s, &folder);
        assert_eq!(
            fs::read(s.path.with_file_name(package::LINKS)).unwrap(),
            before
        );
        assert!(
            s.workspace
                .as_ref()
                .unwrap()
                .draft_entries()
                .unwrap()
                .is_empty()
        );
        apply(&mut s, &result, &[("a", 1), ("b", 1)]).unwrap();
        let entries = s.workspace.as_ref().unwrap().draft_entries().unwrap();
        assert_eq!(entries.len(), 1);
        let mut fresh = shared.fork_draft(true).unwrap();
        if scenario != "different_manifest" {
            fresh.restore_draft(&s.doc.source, &entries).unwrap();
        }
        let member = fresh.project().with_file_name("Media/0001-lead.wav");
        if scenario != "missing" {
            links::symlink(&links::absolute_name(&candidate).unwrap(), &member).unwrap();
        }
        if scenario == "substituted" {
            fs::write(&candidate, b"wrong").unwrap();
        }
        let snapshot = fs::read(fresh.project().with_file_name(package::LINKS)).unwrap();
        s.path = fresh.project().to_owned();
        s.workspace = Some(fresh);
        s.rebind_relink_history();
        s.sync_history();
        assert_eq!(
            fs::read(s.path.with_file_name(package::LINKS)).unwrap(),
            snapshot
        );
        if scenario == "verified" {
            assert!(s.state.can_undo);
            s.restore_step(false).unwrap();
            assert_eq!(
                fs::read(s.path.with_file_name(package::LINKS)).unwrap(),
                before
            );
            assert!(!member.is_symlink());
            s.restore_step(true).unwrap();
            assert!(member.is_symlink());
        } else {
            assert!(!s.state.can_undo);
            assert!(s.media_relink.history.is_empty());
        }
        assert_eq!(fs::read(&outer).unwrap(), original);
        assert_eq!(
            fs::read(&candidate).unwrap(),
            if scenario == "substituted" {
                b"wrong"
            } else {
                b"right"
            }
        );
        drop(s);
        drop(shared);
    }
}

#[test]
fn batch_relink_snapshots_never_share_or_reuse_a_ticket() {
    use crate::api::Command;
    let (_dir, mut s, folder) = fixture("media a \"missing.wav\" 1");
    fs::write(folder.join("missing.wav"), b"marker").unwrap();
    let ready = ready(&mut s, &folder);
    let id = &ready["preview_id"];
    let revision = s.doc.revision;
    let snapshot = |s: &mut Session| {
        s.execute(Command::Sync {
            since: Some(revision),
            view: None,
            cursor: None,
            catalog: None,
        })
        .unwrap()
    };
    let get = s.execute(Command::Get {}).unwrap();
    assert_eq!(get["media_relink_preview_id"], *id);
    assert_eq!(snapshot(&mut s)["media_relink_preview_id"], *id);
    s.connection = Some(40);
    assert!(snapshot(&mut s)["media_relink_preview_id"].is_null());
    s.connection = Some(17);
    s.media_relink.preview.as_mut().unwrap().expires = Instant::now();
    let expired = snapshot(&mut s);
    assert!(expired["media_relink_preview_id"].is_null());
    assert!(expired["document"].is_null());
    assert_eq!(expired["media_generation"], get["media_generation"]);
    assert!(s.poll_media_relink(id.as_str().unwrap()).is_err());
    assert_eq!(s.doc.revision, revision);
    assert!(s.undo.is_empty() && s.redo.is_empty());
}
