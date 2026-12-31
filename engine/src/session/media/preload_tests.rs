//! Temporary package members contain opaque markers. Only the metadata stub runs.
use super::*;
use crate::{audio::media::Loaded, package, package_workspace::Workspace};
use std::fs;

#[test]
fn preload_checks_active_members_in_order_and_keeps_manual_loads_explicit() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::create_dir(root.join("Media")).unwrap();
    let first = "Media/import_11111111111111111111111111111111.aif";
    let last = "Media/take_22222222222222222222222222222222.wav";
    let inactive = "Media/import_33333333333333333333333333333333.wav";
    let mismatched = "Media/freeze_44444444444444444444444444444444.wav";
    let manual = "Media/manual.wav";
    for path in [first, last, inactive, mismatched, manual] {
        fs::write(root.join(path), b"marker").unwrap();
    }
    let take = "take_22222222222222222222222222222222";
    let text = format!(
        r#"velto 1 id preload
title "Members"
tempo 120
meter 4/4
bars 8
media first "{first}" 1
media {take} "{last}" 1
media unused "{inactive}" 1
media other "{mismatched}" 1
media manual "{manual}" 1
track t "Track"
  media_clip one 1:1 first 0 1
  media_clip two 2:1 {take} 0 1
  media_clip three 3:1 {take} 0 1
  media_clip four 4:1 other 0 1
  media_clip five 5:1 manual 0 1
end
finish"#
    );
    fs::write(root.join("project.velto"), text).unwrap();
    let packed = root.join("members.veltopack");
    package::write(root, &mut fs::File::create_new(&packed).unwrap(), "copy").unwrap();
    let workspace = Workspace::open(&packed).unwrap();
    let mut s = Session::open(workspace.project().to_owned(), root.join("prefs.json"));
    assert_eq!(s.doc.error, None);
    let revision = s.doc.revision;
    fs::write(workspace.project().with_file_name(first), b"edited").unwrap();
    s.workspace = Some(workspace);
    s.media.mock_decode = Some(|source, bytes, _| {
        assert_eq!(bytes, b"marker");
        Ok(Loaded::metadata(source, true))
    });
    s.restore_package_freezes();
    assert!(s.package_error.as_deref().unwrap().contains(first));
    assert_eq!(s.media.generation(), 1);
    assert!(s.media.prepared(take));
    for id in ["first", "other", "unused", "manual"] {
        assert!(!s.media.prepared(id));
    }
    s.prepare_media(revision, "manual", PrepareAction::Load, Some(manual), None)
        .unwrap();
    assert!(s.media.prepared("manual"));
    s.prepare_media(revision, "manual", PrepareAction::Unload, None, None)
        .unwrap();
    assert!(!s.media.prepared("manual"));
    assert_eq!(s.doc.revision, revision);
    assert!(s.undo.is_empty() && s.audio.is_none());
}
