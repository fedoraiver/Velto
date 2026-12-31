//! Marker files and project edits only. No GUI process, model, device or renderer.
use super::*;
use crate::{
    audio::media::Loaded, model::media::Source, package, package_workspace::Workspace,
    project_lock::ProjectLock,
};
use sha2::{Digest, Sha256};
use std::fs;

const PROJECT: &str = r#"velto 1 id separation
title "Review"
tempo 120
meter 4/4
bars 8
media mix "Media/source.wav" frames 480000 48000
track voice "Original"
  media_clip verse 2:1 mix 1 4 gain_db -6 // keep
end
track track1 "Other"
end
finish
"#;

fn fixture() -> (tempfile::TempDir, Session) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("source");
    fs::create_dir_all(root.join("Media")).unwrap();
    fs::write(root.join("Media/source.wav"), b"original").unwrap();
    fs::write(root.join("project.velto"), PROJECT).unwrap();
    let path = dir
        .path()
        .canonicalize()
        .unwrap()
        .join("separation.veltopack");
    package::write(&root, &mut fs::File::create_new(&path).unwrap(), "copy").unwrap();
    let lease = ProjectLock::acquire(&path).unwrap();
    let workspace = Workspace::open(&path).unwrap();
    let mut s = Session::open(workspace.project().into(), dir.path().join("prefs.json"));
    s.attach_project(path, lease, Some(workspace), None, 0);
    assert!(s.doc.error.is_none() && s.audio.is_none());
    (dir, s)
}

fn marker(index: u8) -> FreezeOutput {
    let bytes = vec![index; 16];
    let id = format!("import_{index:032x}");
    let source = Source {
        path: format!("Media/{id}.wav"),
        id,
        duration_seconds: Some(2.),
        sample_rate: Some(48000),
        frames: Some(96000),
        line: 0,
    };
    let mut loaded = Loaded::metadata(source, true);
    Arc::get_mut(&mut loaded).unwrap().fingerprint = format!("{:x}", Sha256::digest(&bytes));
    FreezeOutput {
        target: FreezeTarget::Package(bytes),
        loaded,
    }
}

fn commit(s: &mut Session, outputs: &[FreezeOutput], mute: bool) -> Outcome<Value> {
    let results = [Stem::Vocals, Stem::Bass]
        .into_iter()
        .zip(outputs.iter().map(|o| &o.loaded.native))
        .collect::<Vec<_>>();
    let changes = edits(
        s.project()?,
        "voice:verse",
        BeatRange {
            start: 6.,
            end: 10.,
        },
        &results,
        true,
        mute,
    )
    .map_err(invalid)?;
    s.transaction_with_publication(
        s.doc.revision,
        changes,
        false,
        Some(Publication::Stems(outputs)),
    )
}

#[test]
fn separation_selected_tracks_and_partial_mute_share_one_undo() {
    let (_dir, mut s) = fixture();
    let before = s.doc.source.clone();
    let outputs = [marker(1), marker(2)];
    commit(&mut s, &outputs, true).unwrap();
    assert_eq!(s.undo.len(), 1);
    assert!(s.doc.source.contains("// keep"));
    let p = s.project().unwrap();
    assert_eq!(p.tracks.len(), 4);
    assert_eq!(p.media.len(), 3);
    assert_eq!(p.track_groups.len(), 1);
    assert_eq!(p.track_groups[0].tracks, ["track2", "track3"]);
    let original = &p.tracks[0];
    assert!(!original.mute);
    assert_eq!(original.clips.len(), 3);
    for (clip, (start, end, muted)) in
        original
            .clips
            .iter()
            .zip([(4., 6., false), (6., 10., true), (10., 12., false)])
    {
        assert_eq!((clip.start, clip.start + clip.length), (start, end));
        let region = clip.media.as_ref().unwrap();
        assert_eq!(region.source, "mix");
        assert_eq!(region.edits.gain_db, -6.);
        assert_eq!(region.edits.muted, muted);
    }
    for (track, output) in p.tracks[1..3].iter().zip(&outputs) {
        let clip = &track.clips[0];
        assert_eq!((clip.start, clip.length), (6., 4.));
        assert_eq!(clip.media.as_ref().unwrap().source, output.loaded.native.id);
        assert!(s.media.prepared(&output.loaded.native.id));
    }
    let saved = s.doc.source.clone();
    s.execute(Command::Undo {
        revision: s.doc.revision,
        transaction_id: None,
    })
    .unwrap();
    assert_eq!(s.doc.source, before);
    assert!(!s.media.prepared(&outputs[0].loaded.native.id));
    s.execute(Command::Redo {
        revision: s.doc.revision,
        transaction_id: None,
    })
    .unwrap();
    assert_eq!(s.doc.source, saved);
    assert!(s.media.prepared(&outputs[1].loaded.native.id));
}

#[test]
fn separation_single_stem_preserves_original_and_failure_is_atomic() {
    let (_dir, mut s) = fixture();
    let before = fs::read(s.output_base()).unwrap();
    let revision = s.doc.revision;
    let outputs = [marker(1), marker(2)];
    let occupied = s
        .path
        .parent()
        .unwrap()
        .join(&outputs[1].loaded.native.path);
    fs::write(&occupied, b"occupied").unwrap();
    assert!(commit(&mut s, &outputs, false).is_err());
    assert_eq!(s.doc.revision, revision);
    assert!(s.undo.is_empty());
    assert_eq!(fs::read(s.output_base()).unwrap(), before);
    assert_eq!(fs::read(&occupied).unwrap(), b"occupied");
    assert!(
        !s.path
            .parent()
            .unwrap()
            .join(&outputs[0].loaded.native.path)
            .exists()
    );
    fs::remove_file(occupied).unwrap();
    commit(&mut s, &outputs[..1], false).unwrap();
    let p = s.project().unwrap();
    assert!(p.track_groups.is_empty());
    assert_eq!(p.tracks.len(), 3);
    assert_eq!(p.tracks[0].clips.len(), 1);
    assert!(!p.tracks[0].clips[0].media.as_ref().unwrap().edits.muted);
    assert!(!s.media.prepared(&outputs[1].loaded.native.id));
}

#[test]
fn separation_unverified_desktop_and_replaced_source_cannot_resume() {
    let (_dir, mut s) = fixture();
    s.connection = Some(9);
    s.desktop_connection = Some(9);
    let req = Request::Configure {
        executable: "UVR6".into(),
    };
    assert_eq!(s.separation_request(req).unwrap_err().0, "denied");
    let source = s.project().unwrap().media[0].clone();
    s.media.install_metadata(source.clone());
    s.separation.active = Some(Job {
        id: "one".into(),
        owner: 9,
        path: s.path.clone(),
        project: s.project().unwrap().id.clone(),
        revision: s.doc.revision,
        generation: s.media.generation(),
        source: source.id.clone(),
        fingerprint: s.media.loaded(&source.id).unwrap().fingerprint.clone(),
        uid: "voice:verse".into(),
        range: BeatRange {
            start: 6.,
            end: 10.,
        },
        duration: 2.,
        can_mute: true,
        state: State::Failed,
        window: None,
        cursor: Arc::default(),
        error: None,
    });
    s.poll_separation();
    assert!(s.separation.get("one", 9).is_ok());
    assert!(s.separation.get("one", 10).is_err());
    s.media.install_metadata(source);
    s.poll_separation();
    assert!(s.separation.active.is_none());
}
