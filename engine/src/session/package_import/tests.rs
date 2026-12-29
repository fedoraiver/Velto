//! Opaque markers and a metadata-only decoder. No samples or audio devices.
use super::*;
use crate::{
    audio::media::Loaded, package, package_workspace::Workspace, project_lock::ProjectLock,
};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{fs, sync::Arc};
use tempfile::TempDir;

const WAV: &[u8] = b"mock----WAVE-one";
const AIFF: &[u8] = b"mock----AIFF-two";
const PROJECT: &str = concat!(
    "velto 1 id imports\ntitle \"Imports\"\ntempo 120\nmeter 4/4\nbars 8\n",
    "track t \"Track\"\nend\nfinish\n"
);

fn metadata(source: Source, bytes: &[u8], hash: String) -> Result<Arc<Loaded>, String> {
    assert_eq!(hash, format!("{:x}", Sha256::digest(bytes)));
    let frames = if bytes == WAV {
        48000
    } else if bytes == AIFF {
        24000
    } else {
        return Err("Invalid marker.".into());
    };
    if source.frames.is_some_and(|n| n != frames)
        || source.sample_rate.is_some_and(|r| r != 48000)
        || source
            .duration_seconds
            .is_some_and(|s| s * 48000. > frames as f64)
    {
        return Err("Unexpected marker bounds.".into());
    }
    let mut loaded = Loaded::metadata(source, true);
    let data = Arc::get_mut(&mut loaded).unwrap();
    data.fingerprint = hash;
    data.native.frames = Some(frames);
    data.native.sample_rate = Some(48000);
    data.native.duration_seconds = Some(frames as f64 / 48000.);
    Ok(loaded)
}

fn open(path: &Path) -> Session {
    let lease = ProjectLock::acquire(path).unwrap();
    let workspace = Workspace::open(path).unwrap();
    let mut s = Session::open(
        workspace.project().to_owned(),
        path.with_extension("prefs.json"),
    );
    s.media.mock_decode = Some(metadata);
    s.attach_project(path.to_owned(), lease, Some(workspace), None, 0);
    assert_eq!(s.doc.error, None);
    assert!(s.audio.is_none());
    s
}

fn fixture(mode: &str) -> (TempDir, Session) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::write(root.join("project.velto"), PROJECT).unwrap();
    if mode == "symlink" {
        fs::write(root.join(package::LINKS), br#"{"version":1,"files":[]}"#).unwrap();
    }
    let path = root.join("test.veltopack");
    package::write(root, &mut fs::File::create_new(&path).unwrap(), mode).unwrap();
    fs::create_dir(root.join("takes")).unwrap();
    fs::write(root.join("takes/one.WAV"), WAV).unwrap();
    fs::write(root.join("takes/two.aiff"), AIFF).unwrap();
    let s = open(&path.canonicalize().unwrap());
    (dir, s)
}

fn run(s: &mut Session, mut request: Value) -> Outcome<Value> {
    request["revision"] = json!(s.doc.revision);
    s.execute(serde_json::from_value(request).unwrap())
}

fn add(path: &str) -> Value {
    json!({"op":"edit_media","action":"add","id":"vox","path":path})
}

#[test]
fn package_import_and_relink_retain_both_copies_and_declared_bounds() {
    for mode in ["copy", "symlink"] {
        let (dir, mut s) = fixture(mode);
        let root = dir.path().join("takes");
        s.allow_media_dirs(vec![root.clone()]).unwrap();
        let mut request = add("takes/one.WAV");
        request["duration_seconds"] = json!(0.5);
        run(&mut s, request).unwrap();
        let first = s.project().unwrap().media[0].path.clone();
        assert!(first.starts_with("Media/import_") && first.ends_with(".wav"));
        assert!(s.media.prepared("vox") && !s.package_dirty);
        let absolute = root.join("two.aiff");
        let absolute = absolute.to_str().unwrap();
        let absolute = absolute.strip_prefix(r"\\?\").unwrap_or(absolute);
        run(
            &mut s,
            json!({"op":"edit_media","action":"relink","id":"vox","path":absolute}),
        )
        .unwrap();
        let second = s.project().unwrap().media[0].path.clone();
        assert!(second.starts_with("Media/import_") && second.ends_with(".aiff"));
        assert_eq!(s.project().unwrap().media[0].duration_seconds, Some(0.5));
        assert_eq!(s.undo.len(), 2);
        assert!(s.package_links.is_empty() && !s.package_dirty);
        assert!(s.media_dirs.read(&s.path, &second, None).is_err());
        let package = s.output_base().to_owned();
        drop(s);
        fs::remove_file(root.join("one.WAV")).unwrap();
        fs::remove_file(root.join("two.aiff")).unwrap();
        let mut s = open(&package);
        assert_eq!(s.read_project_media(&first, None).unwrap().0, WAV);
        assert_eq!(s.read_project_media(&second, None).unwrap().0, AIFF);
        let row = s
            .resource_pool()
            .unwrap()
            .rows()
            .find(|r| r["id"] == "media:vox")
            .unwrap();
        assert_eq!(row["versions"].as_array().unwrap().len(), 2);
        assert_eq!(row["recording"], false);
        assert_eq!(s.project().unwrap().media[0].path, second);
        // An existing member needs neither an external grant nor a second copy.
        s.media.mock_decode = Some(|_, _, _| panic!("Unexpected import"));
        run(
            &mut s,
            json!({"op":"edit_media","action":"relink","id":"vox","path":first}),
        )
        .unwrap();
        assert_eq!(s.project().unwrap().media[0].path, first);
        assert_eq!(s.workspace.as_ref().unwrap().freeze_paths().count(), 2);
        s.media.mock_decode = Some(metadata);
        run(&mut s, json!({"op":"undo"})).unwrap();
        assert_eq!(s.project().unwrap().media[0].path, second);
    }
}

#[test]
fn package_import_at_playhead_commits_one_undo_and_trims_to_the_end() {
    let (dir, mut s) = fixture("copy");
    s.allow_media_dirs(vec![dir.path().join("takes")]).unwrap();
    let mut edit = add("takes/one.WAV");
    edit["placement"] = json!({"track":"t","start":31.5});
    let before = s.doc.source.clone();
    let revision = s.doc.revision;
    assert!(s.transaction(revision, vec![edit.clone()], false).is_err());
    assert_eq!(s.doc.source, before);
    let mut invalid = edit.clone();
    invalid["placement"]["track"] = json!("missing");
    assert!(run(&mut s, invalid).is_err());
    assert!(s.undo.is_empty());
    assert_eq!(s.workspace.as_ref().unwrap().freeze_paths().count(), 0);
    run(&mut s, edit).unwrap();
    assert_eq!(s.doc.revision, revision + 1);
    assert_eq!(s.undo.len(), 1);
    assert!(s.media.prepared("vox") && !s.package_dirty);
    let region = s.project().unwrap().tracks[0].clips[0]
        .media
        .as_ref()
        .unwrap();
    assert_eq!(region.source, "vox");
    assert_eq!(region.duration_seconds, 0.25);
    let package = s.output_base().to_owned();
    run(&mut s, json!({"op":"undo"})).unwrap();
    assert_eq!(s.doc.source, before);
    assert!(!s.media.prepared("vox"));
    run(&mut s, json!({"op":"redo"})).unwrap();
    assert!(s.media.prepared("vox"));
    run(&mut s, json!({"op":"save_package"})).unwrap();
    drop(s);
    fs::remove_file(dir.path().join("takes/one.WAV")).unwrap();
    let s = open(&package);
    assert!(s.media.prepared("vox"));
}

#[test]
fn package_import_requires_startup_access_and_a_standalone_edit() {
    let (dir, mut s) = fixture("copy");
    let before = fs::read(s.output_base()).unwrap();
    s.media.mock_decode = Some(|_, _, _| panic!("Unexpected import"));
    assert_eq!(run(&mut s, add("takes/one.WAV")).unwrap_err().0, "denied");
    s.allow_media_dirs(vec![dir.path().to_owned()]).unwrap();
    let mut stale = add("takes/one.WAV");
    stale["revision"] = json!(s.doc.revision - 1);
    assert_eq!(
        s.execute(serde_json::from_value(stale).unwrap())
            .unwrap_err()
            .0,
        "conflict"
    );
    let fake = "Media/import_00000000000000000000000000000000.wav";
    fs::create_dir(dir.path().join("Media")).unwrap();
    fs::write(dir.path().join(fake), WAV).unwrap();
    let sidecar = s.path.with_file_name(fake);
    fs::write(&sidecar, WAV).unwrap();
    let private = sidecar.to_str().unwrap();
    for name in [
        fake,
        private.strip_prefix(r"\\?\").unwrap_or(private),
        "takes/../takes/one.WAV",
        "takes/one.WAV:stream",
        "takes/one.mp3",
    ] {
        assert!(run(&mut s, add(name)).is_err(), "{name}");
    }
    for preview in [true, false] {
        assert!(
            s.transaction(s.doc.revision, vec![add("takes/one.WAV")], preview)
                .is_err()
        );
    }
    assert!(s.undo.is_empty() && s.project().unwrap().media.is_empty());
    assert_eq!(fs::read(s.output_base()).unwrap(), before);
    fs::remove_file(sidecar).unwrap();
}

#[test]
fn package_import_checks_format_frames_and_existing_clip_endpoints() {
    let (dir, mut s) = fixture("symlink");
    let root = dir.path().join("takes");
    fs::write(root.join("wrong.aif"), WAV).unwrap();
    s.allow_media_dirs(vec![root]).unwrap();
    assert!(run(&mut s, add("takes/wrong.aif")).is_err());
    for (frames, rate) in [(48001, 48000), (48000, 44100)] {
        let mut request = add("takes/one.WAV");
        request["frames"] = json!(frames);
        request["sample_rate"] = json!(rate);
        assert!(run(&mut s, request).is_err());
    }
    assert!(s.undo.is_empty());
    run(&mut s, add("takes/one.WAV")).unwrap();
    run(
        &mut s,
        json!({"op":"edit_clip","action":"add","track":"t","start":0.,
        "media_id":"vox","duration_seconds":1.}),
    )
    .unwrap();
    let before = s.doc.source.clone();
    let revision = s.doc.revision;
    let generation = s.media.generation();
    assert!(
        run(
            &mut s,
            json!({"op":"edit_media","action":"relink","id":"vox",
        "path":"takes/two.aiff"})
        )
        .is_err()
    );
    assert_eq!(s.doc.revision, revision);
    assert_eq!(s.doc.source, before);
    assert_eq!(s.media.generation(), generation);
    assert_eq!(s.workspace.as_ref().unwrap().freeze_paths().count(), 1);
}

#[test]
fn package_import_rechecks_the_external_fingerprint_before_commit() {
    thread_local! {
        static REPLACE: std::cell::Cell<Option<std::path::PathBuf>> = const { std::cell::Cell::new(None) };
    }
    let (dir, mut s) = fixture("copy");
    let root = dir.path().join("takes");
    REPLACE.set(Some(root.join("one.WAV")));
    s.allow_media_dirs(vec![root]).unwrap();
    s.media.mock_decode = Some(|source, bytes, hash| {
        fs::write(REPLACE.take().unwrap(), b"mock----WAVE-new").unwrap();
        metadata(source, bytes, hash)
    });
    let before = fs::read(s.output_base()).unwrap();
    assert_eq!(run(&mut s, add("takes/one.WAV")).unwrap_err().0, "conflict");
    assert_eq!(fs::read(s.output_base()).unwrap(), before);
    assert_eq!(s.media.generation(), 0);
    assert!(s.undo.is_empty() && s.project().unwrap().media.is_empty());
    assert_eq!(s.workspace.as_ref().unwrap().freeze_paths().count(), 0);
}
