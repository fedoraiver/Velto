use super::*;
use crate::{Canvas, actions::Hints, theme::Theme};
use egui::{Context, Pos2, RawInput, Rect, Shape, vec2};
use velto_protocol::{Clip, Status, media::Region, media::Source};

const NONCE: &str = "0123456789abcdef0123456789abcdef";

pub(crate) fn document() -> (Document, Status) {
    let (mut doc, mut status) = crate::arrangement::tests::document();
    doc.file = "Song.veltopack".into();
    let p = doc.project.as_mut().unwrap();
    let source = format!("frozen_{NONCE}");
    p.media.push(Source {
        id: source.clone(),
        path: format!("Media/freeze_{NONCE}.wav"),
        duration_seconds: Some(8.),
        sample_rate: Some(48000),
        frames: Some(384000),
        line: 1,
    });
    let track = &mut p.tracks[0];
    track.frozen_clips = std::mem::take(&mut track.clips);
    track.clips.push(Clip {
        id: "clip1".into(),
        uid: "keys:clip1".into(),
        media: Some(Region {
            source,
            offset_seconds: 0.,
            duration_seconds: 8.,
            edits: Default::default(),
        }),
        pattern: String::new(),
        line: 5,
        pattern_line: 0,
        start: 0.,
        length: 16.,
        notes: vec![],
    });
    status.clip = Some("clip1".into());
    (doc, status)
}

fn titles(doc: &Document, status: &Status, zh: bool) -> Vec<String> {
    let input = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(900., 330.))),
        ..Default::default()
    };
    let mut output = Context::default().run_ui(input, |ui| {
        let request = Canvas::default().arrangement(
            ui,
            doc,
            status,
            zh,
            &Theme::default(),
            0.25,
            60.,
            &mut None,
            None,
            &Hints::default(),
        );
        assert!(request.is_none());
    });
    output.textures_delta.clear();
    output
        .shapes
        .into_iter()
        .filter_map(|s| match s.shape {
            Shape::Text(t) if t.galley.text().contains(" s · ") => {
                Some(t.galley.text().to_owned())
            }
            _ => None,
        })
        .collect()
}

#[test]
fn freeze_names_follow_the_painted_track_across_rename_and_reopen() {
    let (mut doc, status) = document();
    let before = serde_json::to_value(&doc).unwrap();
    assert_eq!(
        titles(&doc, &status, false),
        ["Keys (Frozen) · 8 s · 0.0 dB"]
    );
    let translated = tr(true, "{track} (Frozen)").replace("{track}", "Keys");
    assert_ne!(translated, "Keys (Frozen)");
    assert_eq!(
        titles(&doc, &status, true),
        [format!("{translated} · 8 s · 0.0 dB")]
    );
    assert_eq!(serde_json::to_value(&doc).unwrap(), before);

    let track = &mut doc.project.as_mut().unwrap().tracks[0];
    track.name = "Night Keys".into();
    let region = track.clips[0].media.as_mut().unwrap();
    region.edits.reverse = true;
    region.edits.gain_db = -3.5;
    doc.revision += 1;
    let snapshot = serde_json::to_vec(&doc).unwrap();
    let reopened = serde_json::from_slice(&snapshot).unwrap();
    assert_eq!(
        titles(&reopened, &status, false),
        ["← Night Keys (Frozen) · 8 s · -3.5 dB"]
    );
}

#[test]
fn freeze_names_distinguish_tracks_even_when_a_copy_shares_the_member() {
    let (mut doc, status) = document();
    let p = doc.project.as_mut().unwrap();
    let mut copy = p.tracks[0].clone();
    copy.id = "copy".into();
    copy.clips[0].uid = "copy:clip1".into();
    copy.frozen_clips[0].uid = "copy:a".into();
    p.tracks[1] = copy;
    let names = FreezeNames::new(p, false);
    assert_eq!(names.source(&p.media[0].id), "Keys (Frozen)");
    assert_eq!(
        titles(&doc, &status, false),
        [
            "Keys (Frozen) · 8 s · 0.0 dB",
            "Keys (Frozen) 2 · 8 s · 0.0 dB"
        ]
    );

    let p = doc.project.as_mut().unwrap();
    let mut second = p.media[0].clone();
    second.id = format!("frozen_{:032x}", 2);
    second.path = format!("Media/freeze_{:032x}.wav", 2);
    p.tracks[1].clips[0].media.as_mut().unwrap().source = second.id.clone();
    p.media.push(second);
    let names = FreezeNames::new(p, false);
    assert_eq!(names.source(&p.media[1].id), "Keys (Frozen) 2");
    assert_eq!(names.source(&p.media[0].id), "Keys (Frozen)");
}

#[test]
fn freeze_names_require_a_matching_generated_member_and_retained_placements() {
    let (mut doc, status) = document();
    let id = format!("frozen_{NONCE}");
    for (source, path) in [
        (
            "LeadTake",
            "Media/freeze_0123456789abcdef0123456789abcdef.wav",
        ),
        ("frozen_demo", "Media/freeze_demo.wav"),
        (
            id.as_str(),
            "Media/freeze_0123456789abcdef0123456789abcdee.wav",
        ),
        (id.as_str(), "explicit.wav"),
    ] {
        let p = doc.project.as_mut().unwrap();
        p.media[0].id = source.into();
        p.media[0].path = path.into();
        p.tracks[0].clips[0].media.as_mut().unwrap().source = source.into();
        assert_eq!(
            titles(&doc, &status, false),
            [format!("{source} · 8 s · 0.0 dB")]
        );
    }
    let p = doc.project.as_mut().unwrap();
    p.media[0].path = format!("Media/freeze_{NONCE}.wav");
    p.tracks[0].frozen_clips.clear();
    assert_eq!(
        titles(&doc, &status, false),
        [format!("{id} · 8 s · 0.0 dB")]
    );
}
