//! Simulated egui input. Only the ignored integration test connects to a private engine.
use super::edit::{Change, Editor, Preview, Target};
use super::{Bound, Browser};
use egui::{Context, Event, Modifiers, PointerButton, Pos2, RawInput, Rect, Shape, vec2};
use serde_json::{Value, json};
use velto_protocol::{
    BeatRange, Document, Project, Status,
    media::{EnvelopePoint, FadeShape, Region, Source},
    parameters::Curve,
};

mod preparation;

pub(crate) fn document() -> (Document, Status) {
    let (mut doc, status) = crate::arrangement::tests::document();
    let p = doc.project.as_mut().unwrap();
    p.media.push(Source {
        id: "voice".into(),
        path: "unavailable.mock".into(),
        duration_seconds: Some(10.),
        frames: Some(480000),
        sample_rate: Some(48000),
        line: 1,
    });
    let clips = &mut p.tracks[0].clips;
    let left = &mut clips[0];
    left.uid = "original:take".into();
    left.pattern.clear();
    left.pattern_line = 0;
    left.notes.clear();
    left.media = Some(Region {
        source: "voice".into(),
        offset_seconds: 1.,
        duration_seconds: 2.,
        edits: Default::default(),
    });
    let mut right = left.clone();
    right.start = 7.;
    right.uid = "keys:right".into();
    right.id = "right".into();
    clips.push(right);
    (doc, status)
}

fn targets(p: &Project) -> Vec<Target<'_>> {
    let track = &p.tracks[0];
    track
        .clips
        .iter()
        .filter_map(|c| Target::new(track, c))
        .collect()
}

#[test]
fn placement_commands_keep_the_source_and_stable_uid() {
    let (doc, _) = document();
    let p = doc.project.as_ref().unwrap();
    let items = targets(p);
    let mut editor = Editor::default();
    let mut request = |change| {
        editor.focus(doc.revision, &items[..1]);
        editor.change = Some(change);
        editor.prepare(p, &items[..1]).unwrap()
    };
    assert_eq!(
        request(Change::Slip(1.25)),
        json!({"op":"edit_clip","revision":3,
        "track":"keys","clip":"original:take","action":"slip","offset_seconds":1.25})
    );
    assert_eq!(
        request(Change::Move {
            copy: true,
            start: 2.,
            track: Some("other".into())
        }),
        json!({"op":"edit_clip","revision":3,"track":"keys","clip":"original:take",
            "action":"duplicate","target_track":"other","start":2.})
    );
    assert_eq!(
        request(Change::Trim(BeatRange { start: 2., end: 9. })),
        json!({"op":"edit_clip",
        "revision":3,"track":"keys","clip":"original:take","action":"trim","start":2.,"end":9.})
    );
    assert_eq!(request(Change::Split(6.))["at"], 6.);
    assert_eq!(request(Change::Reverse(true))["reverse"], true);
    assert_eq!(request(Change::Duration(3.))["duration_seconds"], 3.);
    for (shape, name) in [
        (FadeShape::Linear, "linear"),
        (FadeShape::EqualPower, "equal_power"),
        (FadeShape::SCurve, "s_curve"),
    ] {
        let fade = request(Change::Fade {
            incoming: false,
            seconds: 0.25,
            shape,
        });
        assert_eq!(fade["fade_out_shape"], name);
        assert_eq!(fade["fade_out_seconds"], 0.25);
        assert!(fade.get("fade_in_shape").is_none());
        assert!(fade.get("media_id").is_none());
    }
    let slip = request(Change::SlipFrames(60000));
    assert_eq!(slip["offset_frames"], 60000);
    assert!(slip.get("offset_seconds").is_none());
    let duration = request(Change::DurationFrames(12345));
    assert_eq!(duration["duration_frames"], 12345);
    assert!(duration.get("duration_seconds").is_none());
    let one = &items[..1];
    assert!(Change::DurationFrames(0).edits(p, one).is_err());
    assert!(Change::Slip(9.).edits(p, one).is_err());
    assert!(Change::Split(4.).edits(p, one).is_err());
    assert!(
        Change::Trim(BeatRange { start: 1., end: 9. })
            .edits(p, one)
            .is_err()
    );
    assert!(
        Change::Move {
            copy: false,
            start: 10.,
            track: None
        }
        .edits(p, &items)
        .is_err()
    );
    assert_eq!(items[0].region.source, "voice");
    assert_eq!(items[0].region.offset_seconds, 1.);
}

#[test]
fn reverse_trim_uses_the_opposite_source_edge_and_slip_keeps_the_window() {
    let (mut doc, _) = document();
    let project = doc.project.as_mut().unwrap();
    let region = project.tracks[0].clips[0].media.as_mut().unwrap();
    region.edits.reverse = true;
    let items = targets(project);
    let one = &items[..1];
    let left = Change::Trim(BeatRange { start: 0., end: 8. });
    let right = Change::Trim(BeatRange {
        start: 4.,
        end: 11.,
    });
    assert!(left.edits(project, one).is_ok());
    assert!(right.edits(project, one).is_err());
    let slip = Change::Slip(2.).edits(project, one).unwrap();
    assert_eq!(slip[0]["offset_seconds"], 2.);
    for key in ["reverse", "start", "end", "duration_seconds", "length"] {
        assert!(slip[0].get(key).is_none());
    }
}

#[test]
fn crossfade_orders_the_selected_pair_and_rejects_touching_edges() {
    let (mut doc, _) = document();
    let p = doc.project.as_mut().unwrap();
    let mut items = targets(p);
    items.reverse();
    let cross = Change::Crossfade {
        other: "original:take".into(),
        shape: FadeShape::EqualPower,
    };
    assert_eq!(
        cross.edits(p, &items).unwrap(),
        vec![json!({"op":"edit_clip","action":"crossfade",
        "clip":"original:take","other_clip":"keys:right","track":"keys","shape":"equal_power"})]
    );
    p.tracks[0].clips[1].start = 8.;
    let mut items = targets(p);
    items.reverse();
    assert!(cross.edits(p, &items).is_err());
}

#[test]
fn envelope_updates_sort_by_local_seconds_keep_ids_and_allow_explicit_clear() {
    let (doc, _) = document();
    let p = doc.project.as_ref().unwrap();
    let items = targets(p);
    let edits = |points| Change::Envelope(points).edits(p, &items[..1]);
    let point = |id: &str, seconds| EnvelopePoint {
        id: id.into(),
        seconds,
        gain_db: -6.,
        curve: Curve::Hold,
    };
    let result = edits(vec![point("end", 1.5), point("start", 0.)]).unwrap();
    assert_eq!(
        result[0]["envelope"],
        json!([
            {"id":"start","seconds":0.,"gain_db":-6.,"curve":"hold"},
            {"id":"end","seconds":1.5,"gain_db":-6.,"curve":"hold"}
        ])
    );
    assert!(edits(vec![point("a", 1.), point("b", 1.)]).is_err());
    assert_eq!(edits(vec![]).unwrap()[0]["envelope"], json!([]));
}

fn approved() -> Value {
    json!({"ok":true,"result":{"preview":true,"changed":true,"count":2,"revision":3}})
}

#[test]
fn batch_requires_a_matching_preview_then_commits_only_once() {
    let (doc, _) = document();
    let p = doc.project.as_ref().unwrap();
    let items = targets(p);
    let mut editor = Editor::default();
    editor.focus(doc.revision, &items);
    editor.change = Some(Change::Move {
        copy: false,
        start: 5.,
        track: None,
    });
    assert!(editor.prepare(p, &items).is_none());
    let (ticket, mut preview) = editor.take_preview().unwrap();
    assert!(editor.take_preview().is_none());
    assert_eq!(
        preview,
        json!({"op":"preview_transaction","revision":3,"edits":[
            {"op":"edit_clip","action":"update","track":"keys","clip":"original:take","start":5.},
            {"op":"edit_clip","action":"update","track":"keys","clip":"keys:right","start":8.}
        ]})
    );
    editor.receive(ticket + 1, approved());
    assert!(matches!(editor.preview, Some(Preview::Pending(_))));
    editor.receive(ticket, approved());
    preview["op"] = json!("transaction");
    assert_eq!(editor.apply(), Some(preview));
    assert!(editor.apply().is_none());
}

#[test]
fn selection_revision_errors_and_cancel_discard_pending_previews() {
    let (doc, _) = document();
    let p = doc.project.as_ref().unwrap();
    let items = targets(p);
    let mut editor = Editor::default();
    for case in [
        "selection",
        "revision",
        "cancel",
        "error",
        "stale",
        "unchanged",
    ] {
        editor.focus(3, &items);
        editor.change = Some(Change::Gain(-2.));
        assert!(editor.prepare(p, &items).is_none());
        let (ticket, _) = editor.take_preview().unwrap();
        let mut response = approved();
        match case {
            "selection" => editor.focus(3, &items[..1]),
            "revision" => editor.focus(4, &items),
            "cancel" => editor.cancel(),
            "error" => response = json!({"ok":false,"error":"Invalid edit."}),
            "stale" => response["result"]["revision"] = json!(2),
            _ => response["result"]["changed"] = json!(false),
        }
        editor.receive(ticket, response);
        assert!(editor.apply().is_none(), "{case}");
    }
}

#[test]
fn trimmed_warp_keeps_internal_edge_ids_and_hides_outside_points_on_both_clocks() {
    let points = json!([
        {"id":"w1","seconds":-1.,"source_seconds":-0.5},
        {"id":"left","seconds":0.,"source_seconds":0.},
        {"id":"warp_edge3","seconds":3.,"source_seconds":1.5},
        {"id":"past_source","seconds":3.5,"source_seconds":2.1},
        {"id":"right","seconds":4.,"source_seconds":2.},
        {"id":"after","seconds":5.,"source_seconds":2.5}
    ]);
    let region: Region = serde_json::from_value(json!({"source":"voice","offset_seconds":1.,
        "duration_seconds":2.,"stretch_ratio":2.,"warp":points}))
    .unwrap();
    assert_eq!(region.output_seconds(), 4.);
    let visible = super::inspector::visible_anchors(&region).collect::<Vec<_>>();
    assert_eq!(visible, [&region.edits.warp[2]]);
}

#[test]
fn optional_parameters_use_flat_properties_and_single_anchor_edits() {
    let (doc, _) = document();
    let p = doc.project.as_ref().unwrap();
    let items = targets(p);
    let edit = |change: Change| change.edits(p, &items[..1]).unwrap().remove(0);
    assert_eq!(edit(Change::Pitch(-12.))["pitch_semitones"], -12.);
    assert_eq!(edit(Change::Stretch(1.25))["stretch_ratio"], 1.25);
    for action in ["add", "update", "delete"] {
        let request = edit(Change::Warp {
            action,
            id: "w1".into(),
            seconds: 1.,
            source_seconds: 0.6,
            beat: None,
            source_frame: None,
        });
        assert!(request.get("warp").is_none());
        assert_eq!(request["warp_edit"]["action"], action);
        assert_eq!(request["warp_edit"]["id"], "w1");
        assert_eq!(
            request["warp_edit"].get("seconds").is_some(),
            action != "delete"
        );
    }
    let request = edit(Change::Warp {
        action: "update",
        id: "w1".into(),
        seconds: 1.,
        source_seconds: 0.6,
        beat: Some(6.),
        source_frame: Some(76800),
    });
    assert_eq!(
        request["warp_edit"],
        json!({"action":"update","id":"w1","beat":6.,"source_frame":76800})
    );
}

fn inspector_clicker<'a>(
    doc: &'a Document,
    items: &'a [Target<'a>],
) -> impl Fn(&mut Editor, &str) -> Option<Value> + 'a {
    let ctx = Context::default();
    let frame = move |editor: &mut Editor, events, label: &str| {
        let mut request = None;
        let mut output = ctx.run_ui(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(290., 540.))),
                events,
                ..Default::default()
            },
            |ui| {
                request = editor.draw(
                    ui,
                    doc,
                    items,
                    false,
                    &crate::theme::Theme::default(),
                    1.,
                    &mut Default::default(),
                );
            },
        );
        output.textures_delta.clear();
        let position = output.shapes.into_iter().find_map(|s| match s.shape {
            Shape::Text(t) if t.galley.text() == label => {
                Some(t.pos + t.galley.rect.center().to_vec2())
            }
            _ => None,
        });
        (request, position)
    };
    move |editor: &mut Editor, label: &str| {
        assert!(frame(editor, vec![], label).0.is_none());
        let pos = frame(editor, vec![], label)
            .1
            .unwrap_or_else(|| panic!("Missing button {label}"));
        let events = |pressed| {
            vec![
                Event::PointerMoved(pos),
                Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                },
            ]
        };
        assert!(frame(editor, events(true), label).0.is_none());
        frame(editor, events(false), label).0
    }
}

#[test]
fn inspector_queues_only_the_explicit_range_and_selected_uids() {
    let (doc, _) = document();
    let items = targets(doc.project.as_ref().unwrap());
    let click = inspector_clicker(&doc, &items);
    let mut editor = Editor::default();
    editor.focus(doc.revision, &items);
    editor.change = Some(Change::consolidate(&items));
    assert!(click(&mut editor, "Queue consolidation").is_none());
    let Change::Consolidate { range, path } = editor.change.as_mut().unwrap() else {
        panic!("Expected the consolidation draft");
    };
    let end = range.end;
    *path = "joined.wav".into();
    range.end = items[1].clip.start;
    assert!(click(&mut editor, "Queue consolidation").is_none());
    let Change::Consolidate { range, .. } = editor.change.as_mut().unwrap() else {
        panic!("Expected the consolidation draft");
    };
    range.end = end;
    let start = range.start;
    let request = click(&mut editor, "Queue consolidation").unwrap();
    assert_eq!(
        request,
        json!({"op":"consolidate","revision":doc.revision,
        "clips":["original:take","keys:right"], "start":start,"end":end,"path":"joined.wav"})
    );
    assert!(editor.change.is_none() && editor.take_preview().is_none());
}

#[test]
fn inspector_pointer_actions_stage_cancel_and_apply_a_checked_batch() {
    let (doc, _) = document();
    let items = targets(doc.project.as_ref().unwrap());
    let click = inspector_clicker(&doc, &items);
    let mut editor = Editor::default();
    editor.focus(doc.revision, &items);
    editor.change = Some(Change::Gain(-4.));
    assert!(click(&mut editor, "Preview").is_none());
    let (ticket, _) = editor.take_preview().unwrap();
    assert!(click(&mut editor, "Cancel").is_none());
    editor.receive(ticket, approved());
    assert!(editor.apply().is_none());
    editor.focus(doc.revision, &items);
    editor.change = Some(Change::Gain(-3.));
    assert!(click(&mut editor, "Preview").is_none());
    let (ticket, preview) = editor.take_preview().unwrap();
    assert_eq!(preview["edits"][0]["gain_db"], -3.);
    editor.receive(ticket, approved());
    let request = click(&mut editor, "Apply").unwrap();
    assert_eq!(request["op"], "transaction");
    assert_eq!(request["edits"], preview["edits"]);
    assert!(editor.apply().is_none());
}

#[test]
#[ignore = "python tools/media_tests.py --gui supplies a private engine"]
fn live_inspector_fade_preview_and_commit() {
    use crate::{Remote, Studio, editor::live_tests::wait_for};

    let port = std::env::var("VELTO_MEDIA_PORT").unwrap().parse().unwrap();
    let remote = Remote::start(port);
    let mut studio = Studio::default();
    wait_for(&mut studio, &remote, |s| s.doc.is_some());
    let doc = studio.doc.clone().unwrap();
    assert_eq!(doc.file, std::env::var("VELTO_MEDIA_PROJECT").unwrap());
    let project = doc.project.as_ref().unwrap();
    let items: Vec<_> = project
        .tracks
        .iter()
        .flat_map(|track| {
            track
                .clips
                .iter()
                .filter_map(move |clip| Target::new(track, clip))
        })
        .collect();
    assert_eq!(items.len(), 2);
    let click = inspector_clicker(&doc, &items);
    let editor = &mut studio.clip_editor;
    editor.focus(doc.revision, &items);
    editor.change = Some(Change::Fade {
        incoming: true,
        seconds: 0.125,
        shape: FadeShape::EqualPower,
    });
    assert!(click(editor, "Preview").is_none());
    let (ticket, request) = editor.take_preview().unwrap();
    assert_eq!(request["op"], "preview_transaction");
    remote.media_preview(ticket, request.clone()).unwrap();
    wait_for(&mut studio, &remote, |s| {
        !matches!(s.clip_editor.preview, Some(Preview::Pending(_)))
    });
    assert_eq!(studio.doc.as_ref().unwrap().revision, doc.revision);
    assert!(matches!(
        studio.clip_editor.preview,
        Some(Preview::Ready(_))
    ));
    let commit = click(&mut studio.clip_editor, "Apply").unwrap();
    assert_eq!(commit["op"], "transaction");
    assert_eq!(commit["revision"], doc.revision);
    assert_eq!(commit["edits"], request["edits"]);
    assert!(studio.clip_editor.apply().is_none());
    remote.send(commit).unwrap();
    wait_for(&mut studio, &remote, |s| {
        s.doc.as_ref().unwrap().revision == doc.revision + 1
    });
    assert!(studio.state.can_undo);
}

#[test]
fn browser_links_and_places_once_and_rejects_stale_checks() {
    let doc: Document = serde_json::from_value(json!({
        "revision":8,"file":"demo.velto","source":"",
        "project":{"id":"demo","id_persisted":true,"title":"Demo","tempo":120.,
        "meter":[4,4],"bars":8,"sections":[],"tracks":[],
        "media":[{"id":"media1","line":6,"path":"old.mock"}]}
    }))
    .unwrap();
    let p = doc.project.as_ref().unwrap();
    let status = Status {
        track: Some("keys".into()),
        beat: 3.,
        ..Default::default()
    };
    let mut browser = Browser::default();
    let ctx = Context::default();
    let mut output = ctx.run_ui(RawInput::default(), |ui| {
        assert!(
            browser
                .draw(ui, &doc, &status, false, &mut Default::default())
                .is_none()
        );
    });
    output.textures_delta.clear();
    assert!(browser.request(p, &status).is_none());
    browser.path = "new.wav".into();
    assert_eq!(
        browser.request(p, &status).unwrap(),
        json!({"op":"edit_media","action":"add","id":"media8","path":"new.wav",
            "revision":8,"placement":{"track":"keys","start":3.}})
    );
    browser.receive(&json!({"revision":8,"items":[{"id":"media1","state":"missing"}]}));
    browser.receive(&json!({"revision":7,"items":[{"id":"media1","state":"available"}]}));
    assert_eq!(
        browser.label(false, "media1", &Default::default()),
        "media1 · Missing"
    );
    browser.source = Some("media1".into());
    assert_eq!(browser.request(p, &status).unwrap()["media_id"], "media1");
    browser.source = None;
    browser.revision = Some(10);
    assert_eq!(browser.request(p, &status).unwrap()["id"], "media10");
    browser.bound = Bound::Frames(480000, 48000);
    let request = browser.request(p, &status).unwrap();
    assert_eq!(
        request,
        json!({"op":"edit_media","action":"add","revision":10,"placement":{"track":"keys","start":3.},
        "id":"media10","path":"new.wav","frames":480000,"sample_rate":48000})
    );
    browser.bound = Bound::Seconds(100.);
    let request = browser.request(p, &status).unwrap();
    assert_eq!(request["duration_seconds"], 100.);
    assert_eq!(request["placement"], json!({"track":"keys","start":3.}));
}

#[test]
fn ui_path_media_reference_is_unchanged_by_inspection_and_add_requests() {
    let (mut doc, mut status) = document();
    let raw = r"\\?\C:\Takes\source.wav";
    let project = doc.project.as_mut().unwrap();
    project.media[0].path = raw.into();
    status.track = Some(project.tracks[0].id.clone());
    status.clip = Some(project.tracks[0].clips[0].id.clone());
    let mut browser = Browser::default();
    let ctx = Context::default();
    let visible = if cfg!(windows) {
        r"C:\Takes\source.wav"
    } else {
        raw
    };
    let mut out = ctx.run_ui(Default::default(), |ui| {
        assert!(
            browser
                .draw(ui, &doc, &status, false, &mut Default::default())
                .is_none()
        );
    });
    out.textures_delta.clear();
    assert!(
        out.shapes
            .iter()
            .any(|s| matches!(&s.shape, Shape::Text(t) if t.galley.text() == visible))
    );
    assert_eq!(browser.path, raw);
    browser.source = None;
    let request = browser
        .request(doc.project.as_ref().unwrap(), &status)
        .unwrap();
    assert_eq!(request["path"], raw);
}

#[test]
fn macos_editor_media_picker_keeps_external_files_distinct_from_package_members() {
    use std::path::Path;

    let (mut doc, status) = document();
    let (project, root) = if cfg!(windows) {
        (r"\\?\C:\Demo\Song.veltopack", "C:/Demo")
    } else {
        ("/Demo/Song.veltopack", "/Demo")
    };
    doc.file = project.into();
    let picked = |path: &str| super::picked_media_path(project, Path::new(path));
    for external in [
        format!("{root}/Media/voice.wav"),
        format!("{root}/media/voice.wav"),
        format!("{root} 2/voice.wav"),
    ] {
        assert_eq!(picked(&external).as_deref(), Some(external.as_str()));
    }
    #[cfg(not(windows))]
    assert_eq!(picked(r"/Demo/Takes/one\two.wav"), None);

    let relative = "Takes/Cafe\u{301} 02.wav";
    let file = Path::new(root).join("Takes").join("Cafe\u{301} 02.wav");
    let mut browser = Browser {
        revision: Some(doc.revision),
        path: super::picked_media_path(project, &file).unwrap(),
        ..Default::default()
    };
    let ctx = Context::default();
    let mut request = None;
    let mut draw = |ui: &mut egui::Ui| {
        if let Some(cmd) = browser.draw(ui, &doc, &status, false, &mut Default::default()) {
            assert!(request.replace(cmd).is_none());
        }
    };
    let mut output = ctx.run_ui(RawInput::default(), &mut draw);
    output.textures_delta.clear();
    let visible = |label: &str| {
        output
            .shapes
            .iter()
            .any(|s| matches!(&s.shape, Shape::Text(t) if t.galley.text() == label))
    };
    assert!(visible(relative));
    assert_eq!(visible("Browse…"), cfg!(any(windows, target_os = "macos")));
    crate::preferences::click_input(&ctx, "Add at playhead", draw);
    assert_eq!(
        request.unwrap(),
        json!({
            "op":"edit_media","action":"add","id":"media3","path":relative,
            "revision":doc.revision,"placement":{"track":"keys","start":status.beat}
        })
    );
}

#[test]
fn relink_requires_an_explicit_click_and_keeps_the_source_id() {
    let (doc, status) = document();
    let ctx = Context::default();
    let mut browser = Browser::default();
    let frame = |browser: &mut Browser, events, label: &str| {
        let mut command = None;
        let mut output = ctx.run_ui(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(310., 420.))),
                events,
                ..Default::default()
            },
            |ui| command = browser.draw(ui, &doc, &status, false, &mut Default::default()),
        );
        output.textures_delta.clear();
        let pos = output.shapes.into_iter().find_map(|s| match s.shape {
            Shape::Text(t) if t.galley.text() == label => {
                Some(t.pos + t.galley.rect.center().to_vec2())
            }
            _ => None,
        });
        (command, pos)
    };
    assert!(frame(&mut browser, vec![], "").0.is_none());
    browser.receive(&json!({"revision":3,"items":[{"id":"voice","state":"missing"}]}));
    for label in ["Cancel", "Relink all uses"] {
        browser.path = "found.mock".into();
        assert!(frame(&mut browser, vec![], label).0.is_none());
        let pos = frame(&mut browser, vec![], label).1.unwrap();
        let events = |pressed| {
            vec![
                Event::PointerMoved(pos),
                Event::PointerButton {
                    pos,
                    pressed,
                    button: PointerButton::Primary,
                    modifiers: Modifiers::NONE,
                },
            ]
        };
        assert!(frame(&mut browser, events(true), label).0.is_none());
        let request = frame(&mut browser, events(false), label).0;
        if label == "Cancel" {
            assert!(request.is_none());
            assert_eq!(browser.path, "unavailable.mock");
        } else {
            assert_eq!(
                request.unwrap(),
                json!({"op":"edit_media","action":"relink",
                "revision":3,"id":"voice","path":"found.mock"})
            );
        }
    }
    assert_eq!(doc.project.unwrap().media[0].path, "unavailable.mock");
}

#[cfg(windows)]
#[test]
fn picked_verbatim_disk_files_keep_identity_and_reject_non_disk_prefixes() {
    use std::path::Path;
    let project = r"\\?\C:\Demo\Song.veltopack";
    let raw = r"\\?\C:\Demo\Takes\voice.wav";
    let file = Path::new(raw);
    assert_eq!(
        super::picked_media_path(project, file).as_deref(),
        Some("Takes/voice.wav")
    );
    assert_eq!(file.as_os_str(), raw);
    for invalid in [
        r"\\?\UNC\server\share\a.wav",
        r"\\.\C:\a.wav",
        r"\\?\Volume{abc}\a.wav",
        r"C:\Demo\a.wav:stream",
    ] {
        assert_eq!(super::picked_media_path(project, Path::new(invalid)), None);
    }
}
