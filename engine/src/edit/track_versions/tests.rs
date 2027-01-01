//! Synthetic source and inert references only. No files, playback or processor.
use super::*;
use crate::{edit as edits, format::parse, model::media::AraBinding};
use TrackVersionAction::*;
use serde_json::json;

const SONG: &str = r#"velto 1 id demo
title "Versions"
meter 4/4
tempo 120
bars 8
track a "Keys"
  gain -8
  clip lead 1:1 riff repeat 2 uid home:line   // original
  media_clip take 4:1 mic 0 1 uid home:take x_tag version // keep
end
track b "Bass"
  clip bass 2:1 riff
end
pattern riff 1
  note 1:1 C4 1 90 id hit
end
media mic "inert.mock" frames 96000 48000
curve_source rise 1
curve_point rise p 0 0 linear
curve_point rise q 1 1 linear
curve_instance touch rise note home:line:hit_r1 track:a:velocity touch_map 1 127 link value level
curve_instance level rise 12 1 clip:home:take:gain_db level_map -12 0
curve_instance gain rise 0 2 track:a:gain gain_map -8 -4
finish"#;

fn change(
    source: &str,
    action: TrackVersionAction,
    version: Option<&str>,
    name: Option<&str>,
) -> Result<Edit, String> {
    let project = parse(source)?;
    let request = TrackVersionEdit {
        action,
        name: name.map(str::to_owned),
        version: version.map(str::to_owned),
        revision: 1,
        track: "a".into(),
    };
    edit(&project, source, request, Some("take"), true)
}

fn whole_track(source: &str) -> Project {
    let project = parse(source).unwrap();
    let request = json!({"action":"duplicate","revision":1,"track":"a"});
    let result = edits::track(&project, source, serde_json::from_value(request).unwrap()).unwrap();
    parse(&result.source).unwrap()
}

#[test]
fn track_versions_switch_preserves_tokens_comments_crlf_and_hidden_dependencies() {
    let input = SONG.replace('\n', "\r\n");
    let empty = change(&input, Create, None, Some("Space")).unwrap();
    assert_eq!(empty.select, Some(("a".into(), None)));
    let project = parse(&empty.source).unwrap();
    let a = &project.tracks[0];
    assert!(a.clips.is_empty());
    assert_eq!(a.all_clips().count(), 2);
    assert_eq!(a.versions[0].selected.as_deref(), Some("take"));
    assert_eq!(a.versions[0].clips[0].notes[1].id, "home:line:hit_r1");
    assert_eq!(project.curves.instances[0].start, 4.);
    assert_eq!(project.tracks[1].clips[0].uid, "b:bass");
    assert_eq!(project.tracks[0].gain_db, -8.);
    let renamed = change(&empty.source, Rename, Some(MAIN), Some("A // \"B\"")).unwrap();
    let restored = change(&renamed.source, Activate, Some(MAIN), None).unwrap();
    assert_eq!(restored.select, Some(("a".into(), Some("take".into()))));
    let track = &parse(&restored.source).unwrap().tracks[0];
    assert_eq!(track.active_version().unwrap().name, "A // \"B\"");
    assert_eq!(track.clips[1].uid, "home:take");
    assert!(restored.source.contains("x_tag version // keep\r\n"));
    assert!(restored.source.contains("home:line   // original\r\n"));
    assert!(!restored.source.replace("\r\n", "").contains('\n'));
    assert_eq!(restored.source.matches("// original").count(), 1);
    let again = change(&restored.source, Activate, Some(MAIN), None).unwrap();
    assert_eq!(again.source, restored.source);
    assert_eq!(again.select, None);
}

#[test]
fn track_versions_duplicate_remaps_repeated_notes_media_and_forward_links() {
    let result = change(SONG, Duplicate, None, Some("Bridge")).unwrap();
    let project = parse(&result.source).unwrap();
    let track = &project.tracks[0];
    let (lead, take) = (&track.clips[0], &track.clips[1]);
    assert_eq!(result.select.unwrap().1.as_ref(), Some(&take.id));
    assert_ne!(lead.uid, "home:line");
    assert_ne!(take.uid, "home:take");
    assert_eq!(lead.notes[1].source_id, "riff:hit");
    assert_eq!(lead.notes[1].id, format!("{}:hit_r1", lead.uid));
    assert_eq!(take.media.as_ref().unwrap().source, "mic");
    let lanes = &project.curves.instances;
    assert_eq!(lanes.len(), 5);
    assert_eq!(lanes[3].note_id.as_ref(), Some(&lead.notes[1].id));
    assert_eq!(lanes[4].target, format!("clip:{}:gain_db", take.uid));
    assert_eq!(lanes[3].link.as_ref().unwrap().driver, lanes[4].id);
    assert_ne!(lanes[3].id, lanes[0].id);
    assert_ne!(lanes[3].transform.id, lanes[0].transform.id);
    assert_eq!(lanes[3].source, lanes[0].source);
    let id = &track.active_version().unwrap().id;
    let deleted = change(&result.source, Delete, Some(id), None).unwrap();
    assert_eq!(deleted.select.unwrap().1.as_deref(), Some("take"));
    let after = parse(&deleted.source).unwrap();
    assert_eq!(after.curves.instances, lanes[..3]);
    assert_eq!(after.tracks[0].all_clips().count(), 2);
    assert!(change(&deleted.source, Delete, Some(MAIN), None).is_err());
}

#[test]
fn track_versions_whole_track_copy_rebinds_both_versions_and_track_curves() {
    let result = change(SONG, Duplicate, None, Some("Bridge")).unwrap();
    let project = whole_track(&result.source);
    let copy = &project.tracks[1];
    assert_eq!(copy.versions.len(), 2);
    assert_eq!(copy.all_clips().count(), 4);
    let lanes = &project.curves.instances;
    assert_eq!(lanes.len(), 10);
    for (old, new) in project.tracks[0].all_clips().zip(copy.all_clips()) {
        assert_ne!(new.uid, old.uid);
        assert_eq!(new.uid, format!("{}:{}", copy.id, old.id));
        if new.media.is_some() {
            assert!(
                lanes[5..]
                    .iter()
                    .any(|i| i.target == format!("clip:{}:gain_db", new.uid))
            );
        } else {
            let note = &new.notes[1];
            let curve = lanes[5..]
                .iter()
                .find(|i| i.note_id.as_ref() == Some(&note.id))
                .unwrap();
            assert_eq!(curve.target, format!("track:{}:velocity", copy.id));
            let driver = &curve.link.as_ref().unwrap().driver;
            assert!(lanes[5..].iter().any(|i| &i.id == driver));
        }
    }
    assert_eq!(lanes[7].target, format!("track:{}:gain", copy.id));
    assert_eq!(lanes[0].note_id.as_deref(), Some("home:line:hit_r1"));
}

#[test]
fn track_versions_copy_respects_explicit_destination_uids_and_detaches_note_edits() {
    let original = parse(SONG).unwrap();
    let candidate = SONG.replace(
        "track b",
        "track dup \"New\"\n  clip lead 1:1 riff uid other:one repeat 2\n  \
         media_clip take 4:1 mic 0 1 x_tag uid uid other:two\nend\ntrack b",
    );
    let text = duplicate_bindings(&original, &original.tracks[0], "dup", &candidate).unwrap();
    let project = parse(&text).unwrap();
    let lanes = &project.curves.instances;
    assert_eq!(lanes[3].note_id.as_deref(), Some("other:one:hit_r1"));
    assert_eq!(lanes[4].target, "clip:other:two:gain_db");

    // No other active occurrence of this pattern can mask a missing archived
    // reference in the normal copy-on-write check.
    let input = SONG
        .replace("  clip bass 2:1 riff\n", "")
        .replace(" repeat 2", "")
        .replace("hit_r1", "hit");
    let copy = change(&input, Duplicate, None, Some("Variation")).unwrap();
    let project = parse(&copy.source).unwrap();
    let clip = &project.tracks[0].clips[0];
    let note = json!({"action":"update","revision":1,"track":"a","clip":clip.uid,
        "note_id":clip.notes[0].id,"midi":67});
    let edited = edits::note_batch(
        &project,
        &copy.source,
        &[serde_json::from_value(note).unwrap()],
        &Default::default(),
    )
    .unwrap();
    let track = &parse(&edited.source).unwrap().tracks[0];
    assert_eq!(track.clips[0].notes[0].midi, 67);
    assert_eq!(track.versions[0].clips[0].notes[0].midi, 60);
    assert_ne!(track.clips[0].pattern, track.versions[0].clips[0].pattern);
}

#[test]
fn track_versions_move_reserves_hidden_local_ids_and_keeps_the_moved_uid() {
    let input = SONG
        .replace("clip lead", "clip clip1")
        .replace("clip bass", "clip clip1");
    let empty = change(&input, Create, None, Some("Empty")).unwrap();
    let project = parse(&empty.source).unwrap();
    let request = json!({"revision":1,"action":"update","track":"b",
        "clip":"b:clip1","target_track":"a"});
    let moved = edits::clip(
        &project,
        &empty.source,
        serde_json::from_value(request).unwrap(),
        &Default::default(),
    )
    .unwrap();
    let project = parse(&moved.source).unwrap();
    let track = &project.tracks[0];
    assert_ne!(track.clips[0].id, "clip1");
    assert_eq!(track.clips[0].uid, "b:clip1");
    assert_eq!(track.versions[0].clips[0].uid, "home:line");
    assert!(project.tracks[1].clips.is_empty());
}

#[test]
fn track_versions_delete_keeps_shared_sources_and_rejects_surviving_dependents() {
    let empty = change(SONG, Create, None, Some("Empty")).unwrap();
    let linked = empty.source.replace(
        "finish",
        "curve_instance other rise 0 1 track:b:gain other_map -10 0 link time level\nfinish",
    );
    let error = change(&linked, Delete, Some(MAIN), None).err().unwrap();
    assert!(error.contains("Unlink"));
    let removed = change(&empty.source, Delete, Some(MAIN), None).unwrap();
    assert_eq!(removed.select, None);
    let p = parse(&removed.source).unwrap();
    assert_eq!(p.media[0].id, "mic");
    assert_eq!(p.curves.sources.len(), 1);
    assert_eq!(p.curves.instances.len(), 1);
    assert_eq!(p.tracks[1].clips[0].pattern, "riff");
    assert!(removed.source.contains("// original"));
    assert!(removed.source.contains("// keep"));
}

#[test]
fn track_versions_ara_copy_forks_modification_and_hidden_media_cannot_be_relinked() {
    let binding = AraBinding {
        module_id: "b".repeat(64),
        class_id: "C".repeat(32),
        fingerprint: "d".repeat(64),
        source_id: AraBinding::source_id("mic", &"a".repeat(64)),
        source_fingerprint: "a".repeat(64),
        sample_rate: 48000,
        source_frames: 96000,
        channels: 1,
        modification_id: "modification".into(),
        archive_digest: Some("e".repeat(64)),
        bypassed: false,
    };
    let source = SONG.replace("x_tag version", &format!("x_tag version ara {binding}"));
    let copy = change(&source, Duplicate, None, Some("Copy")).unwrap();
    let project = whole_track(&copy.source);
    let modifications: Vec<_> = project
        .tracks
        .iter()
        .flat_map(|t| t.all_clips())
        .filter_map(|c| c.media.as_ref()?.edits.ara.as_ref())
        .collect();
    assert_eq!(modifications.len(), 4);
    assert!(modifications.iter().all(|m| m.archive_digest == binding.archive_digest
        && m.source_id == binding.source_id));
    assert_eq!(
        modifications
            .iter()
            .map(|m| &m.modification_id)
            .collect::<std::collections::HashSet<_>>()
            .len(),
        4
    );
    let empty = change(&source, Create, None, Some("Empty")).unwrap();
    let project = parse(&empty.source).unwrap();
    let request = json!({"revision":1,"action":"relink","id":"mic","path":"replacement.mock"});
    let result = edits::media(
        &project,
        &empty.source,
        serde_json::from_value(request).unwrap(),
    );
    assert!(result.err().unwrap().contains("ARA"));

    let frozen = source
        .replace("clip lead", "frozen_clip lead")
        .replace("x_tag version", "version b x_tag version")
        .replace(
            "  gain -8",
            "  gain -8\n  media_clip print 1:1 mic 0 1\n  \
                 track_version main active \"Main\"\n  track_version b inactive \"B\"",
        );
    let p = whole_track(&frozen);
    let copied = &p.tracks[1];
    assert_eq!(copied.clips.len(), 1);
    assert_eq!(copied.frozen_clips.len(), 1);
    assert_eq!(copied.inactive_clips().count(), 1);
    let fork = copied
        .inactive_clips()
        .next()
        .unwrap()
        .media
        .as_ref()
        .unwrap()
        .edits
        .ara
        .as_ref()
        .unwrap();
    assert_ne!(fork.modification_id, binding.modification_id);
    assert_eq!(fork.archive_digest, binding.archive_digest);
    let error = change(&frozen, Activate, Some("b"), None).err().unwrap();
    assert!(error.contains("Thaw"));
}

#[test]
fn track_versions_reject_invalid_owners_selections_and_frozen_changes() {
    let source = change(SONG, Create, None, Some("Empty")).unwrap().source;
    for (from, to) in [
        ("inactive", "active"),
        (" active ", " inactive "),
        ("selected take", "selected bass"),
        ("version main   //", "version absent   //"),
        ("uid home:take", "uid home:line"),
        ("version main //", "version main version main //"),
    ] {
        let invalid = source.replace(from, to);
        assert_ne!(source, invalid);
        assert!(parse(&invalid).is_err(), "{invalid}");
    }
    let frozen = SONG.replace("clip lead", "frozen_clip lead");
    assert!(change(&frozen, Duplicate, None, Some("Copy")).is_err());
    assert!(change(SONG, Activate, Some("absent"), None).is_err());
    assert!(change(SONG, Rename, Some(MAIN), Some(" ")).is_err());
    assert!(change(SONG, Create, Some(MAIN), Some("A")).is_err());
    assert!(change(SONG, Delete, Some(MAIN), Some("A")).is_err());
    let hand = source.replace("x_tag version version main", "version main x_tag version");
    let restored = change(&hand, Activate, Some(MAIN), None).unwrap();
    assert!(restored.source.contains("x_tag version // keep"));
}

#[test]
fn track_versions_copy_rebinds_frozen_media_alongside_an_inactive_version() {
    let source = SONG
        .replace("clip lead", "frozen_clip lead")
        .replace("media_clip take", "frozen_media_clip take")
        .replace(
            "  gain -8",
            "  gain -8\n  track_version main active \"Main\"\n  track_version alt inactive \"Alt\"\n  \
             media_clip print 1:1 mic 0 1\n  media_clip saved 1:1 mic 0 1 version alt",
        );
    let project = whole_track(&source);
    let copy = &project.tracks[1];
    assert_eq!(copy.clips.len(), 1);
    assert_eq!(copy.clips[0].id, "print");
    assert_eq!(copy.frozen_clips.len(), 2);
    assert_eq!(copy.inactive_clips().next().unwrap().id, "saved");
    let take = &copy.frozen_clips[1];
    assert_eq!(take.uid, format!("{}:take", copy.id));
    assert_eq!(take.media.as_ref().unwrap().source, "mic");
    assert!(
        project
            .curves
            .instances
            .iter()
            .any(|lane| lane.target == format!("clip:{}:gain_db", take.uid))
    );
    let invalid = source.replace("uid home:take", "uid home:take version alt");
    assert!(parse(&invalid).is_err());
}
