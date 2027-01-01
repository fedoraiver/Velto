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
  media_clip reuse 1:1 mix 0 1
end
track_group existing active mute voice track1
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
    let mut s = Session::empty(
        workspace.project().into(),
        crate::settings::SettingsStore::passive(dir.path().join("unused.json")),
        crate::reload::Watcher::passive(),
    );
    s.external(Ok(PROJECT.into()));
    assert!(!workspace.contains_freeze("Media/source.wav"));
    s.attach_project(path, lease, Some(workspace), None, 0);
    assert!(!s.media.prepared("mix"));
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
    assert_eq!(p.track_groups.len(), 2);
    let group = p.track_group("track2").unwrap();
    assert_eq!(group.tracks, ["track2", "track3"]);
    assert!(group.links.is_empty());
    assert_eq!(p.track_group("voice").unwrap().id, "existing");
    let other = &p.tracks[3];
    assert_eq!(other.id, "track1");
    assert!(!other.mute && !other.clips[0].media.as_ref().unwrap().edits.muted);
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
    assert_eq!(p.track_groups.len(), 1);
    assert!(p.track_group("track2").is_none());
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
    s.settings =
        crate::settings::SettingsStore::separation_fixture(_dir.path().join("synthetic.json"));
    s.separation.active = Some(Job {
        id: "one".into(),
        owner: 9,
        epoch: 0,
        executable: "UVR6".into(),
        start: 4.,
        region: s.project().unwrap().tracks[0].clips[0]
            .media
            .clone()
            .unwrap(),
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
    let mut job = s.separation.active.take().unwrap();
    job.epoch += 1;
    assert!(!job.current(&s));
    job.epoch -= 1;
    job.uid = "missing".into();
    assert!(!job.current(&s));
    job.uid = "voice:verse".into();
    job.fingerprint = "another".into();
    assert!(!job.current(&s));
    job.fingerprint = s.media.loaded(&source.id).unwrap().fingerprint.clone();
    assert!(job.current(&s));
    s.separation.active = Some(job);
    s.media.install_metadata(source);
    s.poll_separation();
    assert!(s.separation.active.is_none());
}

#[test]
fn separation_late_conflict_restores_members_project_index_and_history() {
    let (_dir, mut s) = fixture();
    let root = s.path.parent().unwrap().to_owned();
    let manifest = root.join(crate::resource_pool::PackagePool::path(Some("separation")));
    // Keep a real preexisting index and history in the rollback comparison.
    commit(&mut s, &[marker(3)], false).unwrap();
    let before = fs::read(s.output_base()).unwrap();
    let text = fs::read(&s.path).unwrap();
    let index = fs::read(&manifest).unwrap();
    let history = json!([s.doc, s.undo, s.redo, s.package_dirty, s.media.generation()]);
    let outputs = [marker(1), marker(2)];
    Workspace::after_stems_published(|media| {
        for n in [1, 2] {
            assert_eq!(
                fs::read(media.join(format!("import_{n:032x}.wav"))).unwrap(),
                [n; 16]
            );
        }
        fs::write(media.join("foreign.wav"), b"concurrent owner").unwrap();
    });
    let failure = commit(&mut s, &outputs, true).unwrap_err();
    assert_eq!(failure.0, "conflict", "{failure:?}");
    assert_eq!(
        fs::read(root.join("Media/foreign.wav")).unwrap(),
        b"concurrent owner"
    );
    assert_eq!(fs::read(s.output_base()).unwrap(), before);
    assert_eq!(fs::read(&s.path).unwrap(), text);
    assert_eq!(fs::read(&manifest).unwrap(), index);
    assert_eq!(
        json!([s.doc, s.undo, s.redo, s.package_dirty, s.media.generation()]),
        history
    );
    for output in &outputs {
        let source = &output.loaded.native;
        assert!(!root.join(&source.path).exists());
        assert!(!s.workspace.as_ref().unwrap().contains_media(&source.path));
        assert!(!s.media.prepared(&source.id));
    }
    assert_eq!(
        fs::read(root.join(format!("Media/import_{:032x}.wav", 3))).unwrap(),
        [3; 16]
    );
}

#[test]
fn separation_foreign_replacement_does_not_strand_other_members() {
    let (_dir, mut s) = fixture();
    let root = s.path.parent().unwrap().to_owned();
    let before = fs::read(s.output_base()).unwrap();
    let outputs = [marker(1), marker(2)];
    Workspace::after_stems_published(|media| {
        let path = media.join(format!("import_{:032x}.wav", 2));
        assert_eq!(fs::read(&path).unwrap(), [2; 16]);
        fs::remove_file(&path).unwrap();
        fs::write(&path, b"foreign").unwrap();
    });
    assert!(commit(&mut s, &outputs, true).is_err());
    assert!(!root.join(&outputs[0].loaded.native.path).exists());
    assert_eq!(
        fs::read(root.join(&outputs[1].loaded.native.path)).unwrap(),
        b"foreign"
    );
    assert_eq!(fs::read(s.output_base()).unwrap(), before);
    assert_eq!(fs::read_to_string(&s.path).unwrap(), PROJECT);
    assert!(
        !root
            .join(crate::resource_pool::PackagePool::path(Some("separation")))
            .exists()
    );
    assert!(s.undo.is_empty() && s.redo.is_empty());
}

#[test]
fn separation_catalog_and_nested_requests_keep_desktop_authority_private() {
    let description = crate::api::describe();
    let tool = description["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["name"] == "separation")
        .unwrap();
    assert!(
        tool["description"]
            .as_str()
            .unwrap()
            .contains("Verified desktop")
    );
    let request = json!({"op":"separation","action":"status","job":"one"});
    assert!(matches!(
        serde_json::from_value::<Command>(request.clone()).unwrap(),
        Command::Separation(Request::Status { .. })
    ));
    let dir = tempfile::tempdir().unwrap();
    let mut session = Session::empty(
        dir.path().join("unused.velto"),
        crate::settings::SettingsStore::passive(dir.path().join("unused.json")),
        crate::reload::Watcher::passive(),
    );
    let rev = session.doc.revision;
    assert!(
        session
            .transaction(rev, vec![request.clone()], false)
            .is_err()
    );
    for client in ["gui", "client", "mcp"] {
        let reply = session.socket_reply(1, client, None, request.clone());
        assert_eq!(reply["code"], "denied");
    }
    assert!(session.separation.active.is_none() && session.undo.is_empty());
}

#[test]
fn separation_uses_current_placements_and_reserves_retained_origins() {
    let source = PROJECT.replace(
        "  media_clip verse",
        r#"  track_version live active "Live"
  track_version alt inactive "Alt"
  frozen_media_clip dry 2:1 mix 1 4 uid track2:dry
  media_clip older 2:1 mix 1 4 uid track3:older version alt
  media_clip verse"#,
    );
    let project = crate::format::parse(&source).unwrap();
    let output = marker(1);
    let results = [(Stem::Vocals, &output.loaded.native)];
    let make_edits = |uid| {
        edits(
            &project,
            uid,
            BeatRange {
                start: 6.,
                end: 10.,
            },
            &results,
            false,
            false,
        )
    };
    assert_eq!(project.tracks[0].all_clips().count(), 3);
    for hidden in ["track2:dry", "track3:older"] {
        assert!(Placement::find(&project, hidden).is_err());
        assert_eq!(make_edits(hidden).unwrap_err(), "Unknown media clip.");
    }
    assert!(Placement::find(&project, "voice:verse").is_ok());
    let actions = make_edits("voice:verse").unwrap();
    let add = actions.iter().find(|a| a["op"] == "edit_clip").unwrap();
    assert_eq!(add["track"], "track4");
}
