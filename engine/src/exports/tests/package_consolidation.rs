//! Temporary packages, marker bytes and metadata only. No audio processing.
use super::*;
use crate::audio::media::Loaded;
use std::io::Write;

const ORIGINAL: &str = r#"velto 1 id package_clips
title "Clips"
tempo 120
meter 4/4
bars 4
media take "Media/freeze_0123456789abcdef0123456789abcdef.wav" frames 192000 48000
track t "Selected"
    media_clip a 1:1 take 0 1
    media_clip b 1:3 take 1 1
    media_clip keep 2:1 take 2 1
end
finish"#;
const MARKER: &[u8] = b"joined marker";

fn marker(_: &str, job: &ExportJob, progress: &Progress, _: &Snapshot) -> wav::Output {
    assert!(!progress.package_freeze);
    let source = wav::freeze_source(job).unwrap();
    assert_ne!(source.path, job.path);
    let temp = tempfile::NamedTempFile::new_in(Path::new(&job.path).parent().unwrap())
        .map_err(|e| e.to_string())?;
    wav::publish(
        job,
        progress,
        Some(temp),
        MARKER.to_vec(),
        Some(Loaded::metadata(source, true)),
        || Ok(()),
    )
}

fn open(path: &Path) -> Session {
    let lease = crate::project_lock::ProjectLock::acquire(path).unwrap();
    let workspace = crate::package_workspace::Workspace::open(path).unwrap();
    let mut s = Session::open(
        workspace.project().to_owned(),
        path.with_extension("prefs.json"),
    );
    s.export.render = marker;
    s.media.mock_decode = Some(|source, bytes, hash| {
        assert_eq!(hash.len(), 64);
        if source.id != "take" {
            assert_eq!(bytes, MARKER);
        }
        Ok(Loaded::metadata(source, false))
    });
    s.attach_project(path.to_owned(), lease, Some(workspace), None, 0);
    assert_eq!(s.doc.error, None);
    assert_eq!(s.package_error, None);
    s
}

fn setup(mode: &str) -> (tempfile::TempDir, Session) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("source");
    fs::create_dir_all(root.join("Media")).unwrap();
    fs::write(root.join("project.velto"), ORIGINAL).unwrap();
    let source = format::parse(ORIGINAL).unwrap().media.remove(0);
    fs::write(root.join(&source.path), b"original marker").unwrap();
    if mode == "symlink" {
        fs::write(
            root.join(crate::package::LINKS),
            br#"{"version":1,"files":[]}"#,
        )
        .unwrap();
    }
    let path = dir.path().canonicalize().unwrap().join("clips.veltopack");
    crate::package::write(&root, &mut fs::File::create_new(&path).unwrap(), mode).unwrap();
    let mut s = open(&path);
    s.media.install_metadata(source);
    (dir, s)
}

fn queue(s: &mut Session) -> Outcome<Value> {
    let cmd = serde_json::from_value(json!({
        "op":"consolidate","revision":s.doc.revision,"clips":["t:a","t:b"],
        "start":0,"end":4,"path":"joined.wav"
    }))
    .unwrap();
    s.run_command(cmd, "mcp")
}

fn finish(s: &mut Session) {
    wait_for(s, |jobs| jobs.iter().all(|j| j.state.finished()));
    assert!(s.audio.is_none() && s.export.hosted.is_empty());
    assert!(s.export.media.is_empty() && s.export.snapshots.is_empty());
}

#[test]
fn package_consolidation_reopens_without_external_access_in_both_modes() {
    for mode in ["copy", "symlink"] {
        let (_dir, mut s) = setup(mode);
        let package = s.output_base().to_owned();
        let external = package.with_file_name("joined.wav");
        let revision = s.doc.revision;
        queue(&mut s).unwrap();
        assert_eq!(s.doc.source, ORIGINAL);
        finish(&mut s);
        let job = &s.state.exports[0];
        assert_eq!(job.state, Completed, "{:?}", job.error);
        assert_eq!(Path::new(&job.path), external);
        assert_eq!(fs::read(&external).unwrap(), MARKER);
        let result = job.consolidation.as_ref().unwrap();
        assert_eq!(result.error, None);
        assert_eq!(result.committed_revision, Some(revision + 1));
        let id = result.media_id.clone();
        let name = result.media_path.clone();
        assert!(id.starts_with("consolidated_") && crate::package::freeze_path(&name));
        assert_eq!(name, format!("Media/{id}.wav"));
        let track = &s.project().unwrap().tracks[0];
        assert!(track.frozen_clips.is_empty());
        assert_eq!(track.clips.len(), 2);
        assert!(track.clips.iter().any(|c| c.uid == "t:keep"));
        assert!(
            track
                .clips
                .iter()
                .any(|c| Some(&c.uid) == result.clip_uid.as_ref()
                    && c.media.as_ref().unwrap().source == id)
        );
        assert!(s.media.prepared(&id) && !s.package_dirty);
        assert_eq!(s.undo.len(), 1);
        assert!(s.read_project_media(&job.path, None).is_err());
        let joined = s.doc.source.clone();
        assert!(!joined.contains("joined.wav"));
        s.execute(Command::Undo {
            transaction_id: None,
            revision: revision + 1,
        })
        .unwrap();
        assert_eq!(s.doc.source, ORIGINAL);
        assert!(!s.media.prepared(&id));
        assert_eq!(fs::read(&external).unwrap(), MARKER);
        s.execute(Command::Redo {
            transaction_id: None,
            revision: revision + 2,
        })
        .unwrap();
        assert_eq!(s.doc.source, joined);
        assert!(s.media.prepared(&id));
        drop(s);
        fs::remove_file(&external).unwrap();
        let s = open(&package);
        assert_eq!(s.doc.source, joined);
        assert!(s.media.prepared(&id));
        assert_eq!(s.read_project_media(&name, None).unwrap().0, MARKER);
    }
}

#[test]
fn package_consolidation_never_overwrites_a_competing_export() {
    let (_dir, mut s) = setup("copy");
    let external = s.output_base().with_file_name("joined.wav");
    s.export.render = |source, job, progress, media| {
        fs::File::create_new(&job.path)
            .unwrap()
            .write_all(b"other")
            .unwrap();
        marker(source, job, progress, media)
    };
    queue(&mut s).unwrap();
    finish(&mut s);
    assert_eq!(s.state.exports[0].state, Failed);
    assert!(queue(&mut s).is_err());
    assert_eq!(fs::read(external).unwrap(), b"other");
    assert_eq!(s.doc.source, ORIGINAL);
    assert!(s.undo.is_empty());
}

#[test]
fn occupied_package_member_leaves_the_standalone_export_intact() {
    let (_dir, mut s) = setup("copy");
    let before = fs::read(s.output_base()).unwrap();
    queue(&mut s).unwrap();
    let selection = s.state.exports[0].consolidation.as_ref().unwrap();
    let occupied = s.path.with_file_name(&selection.media_path);
    fs::File::create_new(&occupied)
        .unwrap()
        .write_all(b"other")
        .unwrap();
    finish(&mut s);
    let job = &s.state.exports[0];
    assert_eq!(job.state, Completed);
    assert_eq!(fs::read(&job.path).unwrap(), MARKER);
    let result = job.consolidation.as_ref().unwrap();
    assert!(result.error.as_deref().unwrap().contains("occupied"));
    assert!(result.committed_revision.is_none() && result.clip_uid.is_none());
    assert_eq!(fs::read(occupied).unwrap(), b"other");
    assert_eq!(fs::read(s.output_base()).unwrap(), before);
    assert_eq!(s.doc.source, ORIGINAL);
    assert!(s.undo.is_empty() && !s.media.prepared(&result.media_id));
}

#[test]
fn package_consolidation_checks_published_identity_and_keeps_exports_on_conflict() {
    for replace in [false, true] {
        let (_dir, mut s) = setup("copy");
        let before = fs::read(s.output_base()).unwrap();
        let external = s.output_base().with_file_name("joined.wav");
        if replace {
            s.export.render = |source, job, progress, media| {
                let result = marker(source, job, progress, media)?;
                fs::rename(&job.path, Path::new(&job.path).with_file_name("moved.wav")).unwrap();
                fs::write(&job.path, b"replacement").unwrap();
                Ok(result)
            };
        }
        queue(&mut s).unwrap();
        if !replace {
            let revision = s.doc.revision;
            s.execute(
                serde_json::from_value(json!({
                    "op":"set_tempo","revision":revision,"tempo":110
                }))
                .unwrap(),
            )
            .unwrap();
        }
        let current = (s.doc.revision, s.doc.source.clone(), s.undo.len());
        finish(&mut s);
        let job = &s.state.exports[0];
        assert_eq!(job.state, Completed, "{:?}", job.error);
        let result = job.consolidation.as_ref().unwrap();
        assert!(result.error.is_some());
        assert!(result.committed_revision.is_none() && result.clip_uid.is_none());
        assert!(!s.media.prepared(&result.media_id));
        assert!(!s.path.with_file_name(&result.media_path).exists());
        assert_eq!(
            (s.doc.revision, s.doc.source.clone(), s.undo.len()),
            current
        );
        assert_eq!(fs::read(s.output_base()).unwrap(), before);
        if replace {
            assert_eq!(fs::read(&external).unwrap(), b"replacement");
            assert_eq!(
                fs::read(external.with_file_name("moved.wav")).unwrap(),
                MARKER
            );
        } else {
            assert_eq!(fs::read(external).unwrap(), MARKER);
        }
    }
}
