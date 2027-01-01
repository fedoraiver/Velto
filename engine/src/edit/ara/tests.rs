//! In-memory project text and synthetic metadata only. No files, plug-ins or devices.
use super::*;
use crate::{edit, format::parse};
use serde_json::{Value, json};

const UID: &str = "origin:lead";
const TEXT: &str = r#"velto 1 id demo
title "ARA placements"
meter 4/4
tempo 120
bars 12
track a "Left"
  media_clip take 1:3 mic 1.000 2.000  x_tag ara   uid origin:lead gain_db -1   // untouched
end
track b "Right"
  clip take 1:1 riff
end
pattern riff 1
  note 1:1 C4 1 90
end
media mic "inert.mock" frames 480000 48000
tempo_point slow 2:1 60 step
finish"#;

fn info() -> Info {
    Info {
        media_id: "mic".into(),
        fingerprint: "a".repeat(64),
        generation: 7,
        source_rate: 48000.,
        source_frames: 480000,
        channels: 1,
    }
}

fn binding() -> AraBinding {
    new_binding(&"b".repeat(64), &"c".repeat(32), &"d".repeat(64), &info()).unwrap()
}

fn bound() -> String {
    let mut ara = binding();
    ara.archive_digest = Some("e".repeat(64));
    bind(&parse(TEXT).unwrap(), TEXT, UID, ara).unwrap().source
}

fn binding_of(clip: &Clip) -> &AraBinding {
    clip.media.as_ref().unwrap().edits.ara.as_ref().unwrap()
}

fn clip_edit(text: &str, mut fields: Value) -> Result<Edit, String> {
    fields["revision"] = json!(1);
    fields["track"] = json!("a");
    fields["clip"] = json!(UID);
    edit::clip(
        &parse(text)?,
        text,
        serde_json::from_value(fields).unwrap(),
        &Default::default(),
    )
}

#[test]
fn uid_only_bind_capture_bypass_remove_preserve_project_text_and_selection() {
    let text = TEXT.replace('\n', "\r\n");
    let project = parse(&text).unwrap();
    let original = project.tracks[0].clips[0].media.as_ref().unwrap();
    let json = serde_json::to_value(original).unwrap();
    assert!(json.get("ara").is_none());
    assert_eq!(&serde_json::from_value::<Region>(json).unwrap(), original);
    let ara = binding();
    assert_eq!(ara.class_id, "C".repeat(32));
    assert_ne!(ara.modification_id, UID);
    for uid in ["take", "a:take", "b:take", "unknown:lead"] {
        assert!(bind(&project, &text, uid, ara.clone()).is_err());
    }
    let edit = bind(&project, &text, UID, ara.clone()).unwrap();
    assert_eq!(edit.select, Some(("a".into(), Some("take".into()))));
    assert_eq!(
        edit.source,
        text.replace("gain_db -1", &format!("gain_db -1 ara {ara}"))
    );
    let (project, states) = crate::format::parse_with_states(&edit.source).unwrap();
    assert!(states.is_empty());
    assert_eq!(binding_of(&project.tracks[0].clips[0]), &ara);
    let region = project.tracks[0].clips[0].media.as_ref().unwrap();
    let payload = serde_json::to_value(region).unwrap();
    assert_eq!(payload["ara"]["source_id"], ara.source_id);
    assert_eq!(&serde_json::from_value::<Region>(payload).unwrap(), region);
    assert!(bind(&project, &edit.source, UID, binding()).is_err());
    let digest = "f".repeat(64);
    let saved = set_archive(&project, &edit.source, UID, &digest).unwrap();
    assert_eq!(saved.select, None);
    let project = parse(&saved.source).unwrap();
    let bypass = set_bypassed(&project, &saved.source, UID, true).unwrap();
    let project = parse(&bypass.source).unwrap();
    let current = binding_of(&project.tracks[0].clips[0]);
    assert!(current.bypassed);
    assert_eq!(current.archive_digest.as_ref(), Some(&digest));
    assert_eq!(current.modification_id, ara.modification_id);
    assert_eq!(
        set_bypassed(&project, &bypass.source, UID, true)
            .unwrap()
            .source,
        bypass.source
    );
    assert_eq!(remove(&project, &bypass.source, UID).unwrap().source, text);
}

#[test]
fn native_frames_and_project_seconds_follow_trims_slips_moves_and_tempo() {
    let original = bound();
    let project = parse(&original).unwrap();
    let initial = binding_of(&project.tracks[0].clips[0]);
    assert_eq!(
        playback(&project, UID, &info()).unwrap(),
        AraPlayback {
            source_rate: 48000.,
            source_frames: 480000,
            channels: 1,
            start_frame: 48000,
            frame_count: 96000,
            playback_start: 1.,
            playback_duration: 2.,
        }
    );
    let trim = clip_edit(&original, json!({"action":"trim","start":3,"end":4.5})).unwrap();
    let p = parse(&trim.source).unwrap();
    let range = playback(&p, UID, &info()).unwrap();
    assert_eq!((range.start_frame, range.frame_count), (72000, 48000));
    assert_eq!((range.playback_start, range.playback_duration), (1.5, 1.));
    let slip = clip_edit(&trim.source, json!({"action":"slip","offset_frames":96001})).unwrap();
    let moved = clip_edit(
        &slip.source,
        json!({"action":"update","target_track":"b","start":7}),
    )
    .unwrap();
    let p = parse(&moved.source).unwrap();
    let clip = &p.tracks[1].clips[1];
    assert_eq!(clip.uid, UID);
    assert_ne!(clip.id, "take");
    assert_eq!(moved.select, Some(("b".into(), Some(clip.id.clone()))));
    assert_eq!(binding_of(clip), initial);
    let range = playback(&p, UID, &info()).unwrap();
    assert_eq!((range.start_frame, range.frame_count), (96001, 48000));
    assert_eq!((range.playback_start, range.playback_duration), (5., 1.));
    let changed = parse(&moved.source.replace("60 step", "120 step")).unwrap();
    let remapped = playback(&changed, UID, &info()).unwrap();
    assert_eq!(
        remapped,
        AraPlayback {
            playback_start: 3.5,
            ..range
        }
    );
}

#[test]
fn hosted_freeze_retains_ara_sources_and_forks_only_the_copied_modification() {
    let text = bound();
    let bypassed = set_bypassed(&parse(&text).unwrap(), &text, UID, true)
        .unwrap()
        .source;
    let text = bypassed
        .replace(
            "track a ",
            "media printed \"print.mock\" frames 48000 48000\ntrack a ",
        )
        .replace(
            "  media_clip take",
            "  media_clip output 1:1 printed 0 1\n  frozen_media_clip take",
        );
    let project = parse(&text).unwrap();
    let original = binding_of(&project.tracks[0].frozen_clips[0]);
    assert!(original.bypassed);
    assert!(playback(&project, UID, &info()).is_err());
    for (request, reason) in [
        (
            json!({"revision":1,"action":"delete","id":"mic"}),
            "Remove all placements",
        ),
        (
            json!({"revision":1,"action":"relink","id":"mic","path":"new.mock"}),
            "Remove ARA bindings",
        ),
    ] {
        let error = edit::media(&project, &text, serde_json::from_value(request).unwrap())
            .err()
            .unwrap();
        assert!(error.contains(reason), "{error}");
    }
    let copy = edit::track(
        &project,
        &text,
        serde_json::from_value(json!({
            "revision":1,"action":"duplicate","track":"a"
        }))
        .unwrap(),
    )
    .unwrap();
    let copies = parse(&copy.source).unwrap();
    assert_eq!(binding_of(&copies.tracks[0].frozen_clips[0]), original);
    let copied = binding_of(&copies.tracks[1].frozen_clips[0]);
    assert_ne!(copied.modification_id, original.modification_id);
    let mut expected = original.clone();
    expected.modification_id.clone_from(&copied.modification_id);
    assert_eq!(copied, &expected);
}

#[test]
fn copy_split_track_duplicate_and_delete_keep_independent_modifications() {
    let text = bound();
    let p = parse(&text).unwrap();
    let initial = binding_of(&p.tracks[0].clips[0]);
    let copy = clip_edit(&text, json!({"action":"duplicate","start":8})).unwrap();
    let split = clip_edit(&text, json!({"action":"split","at":4})).unwrap();
    let track = edit::track(
        &p,
        &text,
        serde_json::from_value(json!({
            "revision":1,"action":"duplicate","track":"a"
        }))
        .unwrap(),
    )
    .unwrap();
    for candidate in [&copy, &split, &track] {
        let project = parse(&candidate.source).unwrap();
        let mut clips = project
            .tracks
            .iter()
            .flat_map(|t| &t.clips)
            .filter(|c| c.media.is_some());
        let left = clips.next().unwrap();
        let right = clips.next().unwrap();
        assert_eq!(left.uid, UID);
        assert_ne!(right.uid, UID);
        assert_eq!(binding_of(left), initial);
        let fork = binding_of(right);
        assert_ne!(fork.modification_id, initial.modification_id);
        assert_eq!(fork.source_id, initial.source_id);
        assert_eq!(fork.archive_digest, initial.archive_digest);
        let next = set_archive(&project, &candidate.source, &right.uid, &"f".repeat(64)).unwrap();
        let saved = parse(&next.source).unwrap();
        assert_eq!(binding_of(&saved.tracks[0].clips[0]), initial);
        let other = placement(&saved, &right.uid).unwrap().1;
        assert_ne!(binding_of(other).archive_digest, initial.archive_digest);
    }
    let p = parse(&split.source).unwrap();
    let right = &p.tracks[0].clips[1];
    assert_eq!(split.select, Some(("a".into(), Some(right.id.clone()))));
    let left_range = playback(&p, UID, &info()).unwrap();
    let right_range = playback(&p, &right.uid, &info()).unwrap();
    assert_eq!(
        left_range.start_frame + left_range.frame_count,
        right_range.start_frame
    );
    assert_eq!(
        (right_range.start_frame, right_range.frame_count),
        (96000, 48000)
    );
    assert_eq!(
        (right_range.playback_start, right_range.playback_duration),
        (2., 1.)
    );
    let deleted = clip_edit(&split.source, json!({"action":"delete"})).unwrap();
    let remaining = parse(&deleted.source).unwrap();
    assert!(playback(&remaining, UID, &info()).is_err());
    assert_eq!(binding_of(&remaining.tracks[0].clips[0]), binding_of(right));
}

#[test]
fn undeclared_bounds_still_use_absolute_native_endpoints_and_reject_empty_cuts() {
    let text = bound().replace(" frames 480000 48000", "");
    let tiny = text.replace("1.000 2.000", "1.000010 0.000025");
    let p = parse(&tiny).unwrap();
    let range = playback(&p, UID, &info()).unwrap();
    // Endpoints are 48000.48 and 48001.68. Rounding duration alone would lose a frame.
    assert_eq!((range.start_frame, range.frame_count), (48000, 2));
    for interval in ["1 0.000001", "9.99 1", "10 0.01"] {
        assert!(parse(&text.replace("1.000 2.000", interval)).is_err());
    }
    assert!(clip_edit(&text, json!({"action":"split","at":2.000001})).is_err());
    assert!(clip_edit(&text, json!({"action":"slip","offset_seconds":9})).is_err());
}

#[test]
fn refuse_other_sources_unpinned_processors_and_nonrepresentable_edits() {
    let text = bound();
    let p = parse(&text).unwrap();
    for wrong in [
        Info {
            media_id: "other".into(),
            ..info()
        },
        Info {
            fingerprint: "b".repeat(64),
            ..info()
        },
        Info {
            source_rate: 44100.,
            ..info()
        },
        Info {
            source_frames: 480001,
            ..info()
        },
        Info {
            channels: 2,
            ..info()
        },
    ] {
        assert!(playback(&p, UID, &wrong).is_err());
    }
    for invalid in [
        Info {
            channels: 3,
            ..info()
        },
        Info {
            source_rate: f64::NAN,
            ..info()
        },
        Info {
            source_rate: 44100.5,
            ..info()
        },
        Info {
            source_frames: -1,
            ..info()
        },
    ] {
        assert!(new_binding(&"a".repeat(64), &"b".repeat(32), &"c".repeat(64), &invalid).is_err());
    }
    for fields in [
        json!({"action":"update","reverse":true}),
        json!({"action":"update","stretch_ratio":2}),
        json!({"action":"duplicate","pitch_semitones":1}),
        json!({"action":"update","warp":[{"id":"p","seconds":1,"source_seconds":0.5}]}),
    ] {
        assert!(clip_edit(&text, fields).is_err());
    }
    let relink = serde_json::from_value(json!({
        "revision":1,"action":"relink","id":"mic","path":"other.mock"
    }))
    .unwrap();
    assert!(edit::media(&p, &text, relink).is_err());
    assert!(set_archive(&p, &text, UID, "raw-archive").is_err());
    assert!(parse(&text.replace("480000 48000", "480001 48000")).is_err());
    assert!(parse(&text.replace("frames 480000 48000", "11")).is_err());
    assert!(
        parse(
            &text
                .replace("1:3 mic", "1:3 other")
                .replace("finish", "media other \"other.mock\"\nfinish")
        )
        .is_err()
    );
    let original = binding_of(&p.tracks[0].clips[0]);
    let token = original.to_string();
    for bad in [
        token.replace(&original.module_id, "C:/processor.vst3"),
        token.replace(&original.class_id, &"0".repeat(32)),
        token.replace(&original.fingerprint, "-"),
        token.replace(&original.modification_id, "origin:lead"),
        token.replace(&original.modification_id, &original.source_id),
        token.replace(&"e".repeat(64), "state"),
        format!("{token}:permission"),
        format!("{token} ara {token}"),
    ] {
        assert!(parse(&text.replace(&token, &bad)).is_err());
    }
}

#[test]
fn text_edits_cannot_alias_modifications_retarget_archives_or_automate_direction() {
    let text = bound();
    let p = parse(&text).unwrap();
    let ara = binding_of(&p.tracks[0].clips[0]);
    let with_second = |second: &AraBinding| {
        text.replace(
            "track b \"Right\"",
            &format!("track b \"Right\"\n  media_clip copy 3:1 mic 1 1 ara {second}"),
        )
    };
    assert!(parse(&with_second(ara)).is_err());
    let mut other = ara.clone();
    fork(&mut other);
    assert!(parse(&with_second(&other)).is_ok());
    other.class_id = "F".repeat(32);
    assert!(parse(&with_second(&other)).is_err());
    other.archive_digest = None;
    other.channels = 2;
    assert!(parse(&with_second(&other)).is_err());
    for parameter in ["reverse", "pitch_semitones", "gain_db"] {
        let curves = format!(
            "curve_source shape 1\ncurve_point shape p 0 1 hold\ncurve_instance move shape 2 1 clip:{UID}:{parameter} scale 0 1\nfinish"
        );
        let plain = TEXT.replace("finish", &curves);
        assert!(parse(&plain).is_ok());
        let result = parse(&text.replace("finish", &curves));
        assert_eq!(result.is_ok(), parameter == "gain_db");
    }
}
