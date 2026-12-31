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
    let folder = dir.path().join("found");
    fs::create_dir(&folder).unwrap();
    let source = format!(
        "velto 1 id locate\ntitle \"Test\"\ntempo 120\nmeter 4/4\nbars 8\n{media}\ntrack t \"Track\"\n  media_clip one 1:1 a 0 1\nend\nfinish"
    );
    let path = dir.path().join("project.velto");
    fs::write(&path, source.replace('\n', "\r\n")).unwrap();
    let mut session = Session::open(
        path.canonicalize().unwrap(),
        dir.path().join("settings.json"),
    );
    assert_eq!(session.doc.error, None);
    session.allow_media_dirs(vec![folder.clone()]).unwrap();
    session.connection = Some(17);
    (dir, session, folder)
}

fn ready(session: &mut Session, folder: &Path) -> Value {
    let mut result = session
        .preview_media_relink(session.doc.revision, folder.to_str().unwrap())
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    while result["state"] == "searching" {
        assert!(Instant::now() < deadline);
        thread::yield_now();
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
            source: folder.join("lead.wav").to_str().unwrap().into(),
            path: "Media/0001-lead.wav".into(),
            bytes: 5,
            fingerprint: format!("{:x}", Sha256::digest(b"right")),
        }],
    };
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
    if let Err((_, error)) = apply(&mut s, &result, &[("a", 1), ("b", 1)]) {
        assert!(
            cfg!(windows) && error.contains("Allow file symlinks"),
            "{error}"
        );
        assert!(s.undo.is_empty());
        assert_eq!(fs::read(&index).unwrap(), before);
        return;
    }
    let after = fs::read(&index).unwrap();
    assert_ne!(after, before);
    assert_eq!(s.doc.source, source);
    assert_eq!(s.undo.len(), 1);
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
    assert_eq!(fs::read(&index).unwrap(), before);
    assert!(target.symlink_metadata().is_err());
    s.restore_step(true).unwrap();
    assert_eq!(fs::read(&index).unwrap(), after);
    fs::write(folder.join("moved.wav"), b"other").unwrap();
    assert!(s.restore_step(false).is_err());
    assert_eq!(s.undo.len(), 1);
    assert_eq!(fs::read(&index).unwrap(), after);
    assert_eq!(s.doc.source, source);
}
