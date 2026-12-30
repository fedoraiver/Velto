//! In-memory snapshots and egui events only. No commands leave the harness.
use super::*;

fn tracks() -> Harness {
    let mut h = Harness::new(false);
    let tracks = &mut h.doc.project.as_mut().unwrap().tracks;
    tracks[1].name = "Bass".into();
    let mut third = tracks[1].clone();
    third.id = "lead".into();
    third.name = "Lead".into();
    tracks.push(third);
    h.canvas.select_all(&h.doc, &h.status);
    assert_eq!(h.frame(vec![]), None);
    h
}

fn label_y(h: &Harness, name: &str) -> f32 {
    h.labels
        .iter()
        .find(|(text, _)| text == name)
        .unwrap_or_else(|| panic!("Missing {name} in {:?}", h.labels))
        .1
        .y
        .round()
}

fn notes(h: &Harness) -> Value {
    h.canvas.context(&h.doc, &h.status)["note_ids"].clone()
}

fn settle(h: &mut Harness) {
    for _ in 0..12 {
        assert_eq!(h.frame(vec![]), None);
    }
}

#[test]
fn track_reorder_previews_headers_clips_and_highlight_then_commits_once() {
    let mut h = tracks();
    let ink = Color32::from_rgb(33, 210, 104);
    h.theme.canvas.feedback = Some(ink);
    let header = h.viewport.min + vec2(65., 37.);
    let first = label_y(&h, "Keys");
    let clip = label_y(&h, "a");
    let selected = json!(["note-0", "note-1"]);
    let last = h.viewport.min + vec2(65., 190.);
    assert_eq!(h.button(header, true), None);
    assert_eq!(h.frame(vec![Event::PointerMoved(last)]), None);
    let shift = label_y(&h, "Keys") - first;
    assert!(shift > 0. && shift < 120.);
    assert!((label_y(&h, "a") - clip - shift).abs() <= 1.);
    for (name, offset) in [("Bass", 60.), ("Lead", 120.)] {
        let distance = first + offset - label_y(&h, name);
        assert!(distance > 0. && distance < 60.);
        assert!((distance - shift * 0.5).abs() <= 1.5);
    }
    assert!(h.rectangles.iter().any(|(r, c)| {
        *c == ink.gamma_multiply(0.14)
            && (r.top() - h.viewport.top() - 23. - shift).abs() <= 1.
            && !r.contains(last)
    }));
    settle(&mut h);
    for _ in 0..3 {
        assert_eq!(h.frame(vec![]), None);
        assert_eq!(label_y(&h, "Bass"), first);
        assert_eq!(label_y(&h, "Lead"), first + 60.);
        assert_eq!(label_y(&h, "Keys"), first + 120.);
        assert_eq!(label_y(&h, "a"), clip + 120.);
        assert!(h.labels.iter().any(|(s, _)| s == "Track  1 → 3"));
        assert!(
            h.rectangles
                .iter()
                .any(|(r, c)| *c == ink.gamma_multiply(0.14)
                    && r.contains(last)
                    && r.contains(h.point(6., 173.)))
        );
        assert_eq!(h.doc.project.as_ref().unwrap().tracks[0].id, "keys");
        assert_eq!(notes(&h), selected);
    }
    // The release position supersedes the last painted destination.
    let second = h.viewport.min + vec2(65., 126.);
    assert_eq!(
        h.button(second, false),
        Some(json!({
            "op":"transaction","revision":3,
            "edits":[{"op":"edit_track","action":"update","track":"keys","position":1}]
        }))
    );
    h.doc.project.as_mut().unwrap().tracks.swap(0, 1);
    h.doc.revision += 1;
    assert_eq!(h.frame(vec![]), None);
    assert_eq!(label_y(&h, "Keys"), first + 60.);
    assert_eq!(notes(&h), selected);
    assert!(!h.labels.iter().any(|(s, _)| s.contains('→')));
}

#[test]
fn track_reorder_retargets_from_the_visible_rows_and_releases_mid_transition() {
    let mut h = tracks();
    let header = h.viewport.min + vec2(65., 37.);
    let last = h.viewport.min + vec2(65., 190.);
    let middle = h.viewport.min + vec2(65., 126.);
    let first = label_y(&h, "Keys");
    let bottom = label_y(&h, "Lead");
    assert_eq!(h.button(header, true), None);
    assert_eq!(h.frame(vec![Event::PointerMoved(last)]), None);
    let outbound = label_y(&h, "Keys");
    let lead = label_y(&h, "Lead");
    assert_eq!(h.frame(vec![Event::PointerMoved(header)]), None);
    let returning = label_y(&h, "Keys");
    assert!(first < returning && returning < outbound);
    assert!(lead < label_y(&h, "Lead") && label_y(&h, "Lead") < bottom);
    assert_eq!(h.frame(vec![Event::PointerMoved(middle)]), None);
    assert!(returning < label_y(&h, "Keys") && label_y(&h, "Keys") < first + 60.);
    assert!(label_y(&h, "Lead") < bottom);
    assert_eq!(notes(&h), json!(["note-0", "note-1"]));
    assert_eq!(
        h.button(last, false),
        Some(json!({
            "op":"transaction","revision":3,
            "edits":[{"op":"edit_track","action":"update","track":"keys","position":2}]
        }))
    );
    assert!(h.canvas.track_drag.is_none());
    assert_eq!(label_y(&h, "Keys"), bottom);
    settle(&mut h);
    assert_eq!(label_y(&h, "Keys"), bottom);
}

#[test]
fn track_reorder_keeps_the_drop_on_screen_until_the_snapshot_arrives() {
    use crate::remote::{CommandTicket, Event as RemoteEvent};
    for animate in [true, false] {
        let mut h = tracks();
        h.theme.interface_animations = animate;
        let tracks = &mut h.doc.project.as_mut().unwrap().tracks;
        for id in ["pad", "glass"] {
            let mut track = tracks.last().unwrap().clone();
            track.id = id.into();
            track.name = id.into();
            tracks.insert(0, track);
        }
        assert_eq!(h.frame(vec![]), None);
        let first = label_y(&h, "Keys");
        let clip = label_y(&h, "a");
        let start = h.viewport.min + vec2(65., 157.);
        let end = h.viewport.min + vec2(65., 246.);
        assert_eq!(h.button(start, true), None);
        assert_eq!(h.frame(vec![Event::PointerMoved(end)]), None);
        settle(&mut h);
        assert_eq!(label_y(&h, "Keys"), first + 60.);
        let command = h.button(end, false).unwrap();
        assert_eq!(command["edits"][0]["position"], 3);
        let ticket = h.canvas.track_drop_ticket(Some(&command)).unwrap();
        let mut studio = crate::Studio::default();
        for frame in 0..=12 {
            if frame == 3 || frame == 8 {
                // An unrelated failure, then our success and a status-only sync.
                let accepted = frame == 8;
                let id = if accepted { ticket } else { ticket + 1 };
                studio.canvas = h.canvas;
                studio.receive_events([
                    RemoteEvent::Response(
                        "transaction".into(),
                        json!({"ok":accepted, "result":{"changed":accepted}}),
                        None,
                        Some(CommandTicket::TrackDrop(id)),
                    ),
                    RemoteEvent::Snapshot(
                        std::time::Instant::now(),
                        None,
                        Box::new(h.status.clone()),
                        None,
                    ),
                ]);
                h.canvas = std::mem::take(&mut studio.canvas);
            }
            assert_eq!(
                label_y(&h, "Keys"),
                first + 60.,
                "after release, frame {frame}"
            );
            assert_eq!(label_y(&h, "a"), clip + 60.);
            assert_eq!(label_y(&h, "Bass"), first);
            assert!(!h.labels.iter().any(|(s, _)| s.contains('→')));
            assert_eq!(h.doc.project.as_ref().unwrap().tracks[2].id, "keys");
            assert_eq!(h.frame(vec![]), None);
        }
        h.doc.project.as_mut().unwrap().tracks.swap(2, 3);
        h.doc.revision += 1;
        assert_eq!(h.frame(vec![]), None);
        assert!(h.canvas.track_drop.is_none());
        assert_eq!(label_y(&h, "Keys"), first + 60.);
        assert_eq!(label_y(&h, "a"), clip + 60.);
        assert_eq!(label_y(&h, "Bass"), first);
        assert_eq!(notes(&h), json!(["note-0", "note-1"]));
    }
}

#[test]
fn track_reorder_rolls_back_only_an_unsent_rejected_or_disconnected_drop() {
    use crate::remote::{CommandTicket, Event as RemoteEvent};
    for case in ["superseded", "rejected", "unchanged", "offline"] {
        let mut h = tracks();
        let first = label_y(&h, "Keys");
        let start = h.viewport.min + vec2(65., 37.);
        let end = h.viewport.min + vec2(65., 126.);
        let command = h.drag(start, end);
        assert_eq!(label_y(&h, "Keys"), first + 60.);
        if case == "superseded" {
            assert_eq!(
                h.canvas.track_drop_ticket(Some(&json!({"op":"select"}))),
                None
            );
        } else {
            let id = h.canvas.track_drop_ticket(Some(&command)).unwrap();
            let mut studio = crate::Studio {
                canvas: h.canvas,
                ..Default::default()
            };
            let event = if case == "offline" {
                RemoteEvent::Offline("Disconnected".into())
            } else {
                RemoteEvent::Response(
                    "transaction".into(),
                    if case == "unchanged" {
                        json!({"ok":true, "result":{"changed":false}})
                    } else {
                        json!({"ok":false, "error":"Revision changed"})
                    },
                    None,
                    Some(CommandTicket::TrackDrop(id)),
                )
            };
            studio.receive_events([event]);
            h.canvas = studio.canvas;
        }
        assert!(h.canvas.track_drop.is_none(), "{case}");
        assert_eq!(h.frame(vec![]), None);
        assert_eq!(label_y(&h, "Keys"), first);
        assert_eq!(notes(&h), json!(["note-0", "note-1"]));
    }
}

#[test]
fn track_reorder_hits_the_visible_clip_while_waiting_for_sync() {
    let mut h = tracks();
    let start = h.viewport.min + vec2(65., 97.);
    let end = h.viewport.min + vec2(65., 37.);
    let command = h.drag(start, end);
    assert_eq!(command["edits"][0]["track"], "other");
    assert_eq!(command["edits"][0]["position"], 0);
    let clip = h.point(5., 105.);
    assert_eq!(h.frame(vec![Event::PointerMoved(clip)]), None);
    assert_eq!(h.canvas.mouse["track"], "keys");
    assert_eq!(h.canvas.mouse["clip"], "a");
    assert_eq!(h.button(clip, true), None);
    assert_eq!(
        h.button(clip, false),
        Some(json!({"op":"select","track":"keys","clip":"a"}))
    );
}

#[test]
fn track_reorder_disabling_motion_finishes_immediately_without_replaying() {
    for by_theme in [true, false] {
        let mut h = tracks();
        let start = h.viewport.min + vec2(65., 37.);
        let end = h.viewport.min + vec2(65., 190.);
        let first = label_y(&h, "Keys");
        let clip = label_y(&h, "a");
        assert_eq!(h.button(start, true), None);
        assert_eq!(h.frame(vec![Event::PointerMoved(end)]), None);
        assert!(label_y(&h, "Keys") < first + 120.);
        if by_theme {
            h.theme.interface_animations = false;
        } else {
            h.ctx.global_style_mut(|style| style.animation_time = 0.);
        }
        assert_eq!(h.frame(vec![]), None);
        assert_eq!(label_y(&h, "Keys"), first + 120.);
        assert_eq!(label_y(&h, "a"), clip + 120.);
        assert_eq!(label_y(&h, "Bass"), first);
        h.theme.interface_animations = true;
        h.ctx.global_style_mut(|style| style.animation_time = 0.12);
        assert_eq!(h.frame(vec![]), None);
        assert_eq!(label_y(&h, "Keys"), first + 120.);
        assert_eq!(h.frame(vec![Event::PointerGone]), None);
        assert_eq!(label_y(&h, "Keys"), first);
        assert_eq!(h.button(end, false), None);
    }
}

#[test]
fn track_reorder_holds_the_original_midpoint_and_skips_a_return_to_source() {
    let mut h = tracks();
    h.theme.interface_animations = false;
    let start = h.viewport.min + vec2(65., 97.);
    let first = label_y(&h, "Keys");
    assert_eq!(h.button(start, true), None);
    for (y, offset) in [
        (40., 0.),
        (55., 0.),
        (64., 60.),
        (190., 120.),
        (171., 120.),
        (160., 60.),
    ] {
        assert_eq!(
            h.frame(vec![Event::PointerMoved(h.viewport.min + vec2(65., y))]),
            None
        );
        assert_eq!(label_y(&h, "Bass"), first + offset);
    }
    assert_eq!(h.button(start, false), None);
    assert_eq!(notes(&h), json!(["note-0", "note-1"]));
}

#[test]
fn track_reorder_keeps_the_pressed_id_and_geometry_after_scrolling() {
    let mut h = tracks();
    let tracks = &mut h.doc.project.as_mut().unwrap().tracks;
    for i in 3..10 {
        let mut track = tracks[1].clone();
        track.id = format!("track{i}");
        tracks.push(track);
    }
    h.canvas.tracks.center(5.);
    assert_eq!(h.frame(vec![]), None);
    let center = (h.viewport.top() + 23. + h.viewport.bottom() - 8.) * 0.5;
    let start = pos2(h.viewport.left() + 65., center - 15.);
    let end = pos2(start.x, center + 75.);
    assert_eq!(h.button(start, true), None);
    h.canvas.tracks.center(6.);
    assert_eq!(h.frame(vec![Event::PointerMoved(end)]), None);
    assert!(h.labels.iter().any(|(s, _)| s == "Track  6 → 7"));
    assert_eq!(
        h.button(end, false),
        Some(json!({
            "op":"transaction","revision":3,
            "edits":[{"op":"edit_track","action":"update","track":"track5","position":6}]
        }))
    );
}

#[test]
fn track_reorder_outlines_only_the_original_marquee_tracks() {
    let mut h = tracks();
    h.theme.canvas.feedback = Some(Color32::from_rgb(229, 153, 23));
    let from = h.point(3.75, 50.);
    let to = h.point(5., 113.);
    assert_eq!(h.button(from, true), None);
    assert_eq!(h.frame(vec![Event::PointerMoved(to)]), None);
    assert_eq!(h.button(to, false), None);
    let selection = h.canvas.context(&h.doc, &h.status);
    assert_eq!(selection["tracks"], json!(["keys", "other"]));
    let header = h.viewport.min + vec2(65., 37.);
    let last = header + vec2(0., 150.);
    let first = label_y(&h, "Keys");
    assert_eq!(h.button(header, true), None);
    assert_eq!(h.frame(vec![Event::PointerMoved(last)]), None);
    for name in ["Keys", "Bass"] {
        let top = h.viewport.top() + 23. + label_y(&h, name) - first;
        assert!(h.rectangles.iter().any(|(r, c)| {
            *c == h.theme.feedback().gamma_multiply(0.14)
                && r.left() > header.x
                && (r.top() - top).abs() <= 1.
        }));
    }
    settle(&mut h);
    let outlines: Vec<_> = h
        .rectangles
        .iter()
        .filter_map(|(r, c)| {
            (*c == h.theme.feedback().gamma_multiply(0.14) && r.left() > header.x).then_some(r)
        })
        .collect();
    assert_eq!(outlines.len(), 2);
    assert!(outlines[0].contains(h.point(4., 53.)));
    assert!(outlines[1].contains(h.point(4., 173.)));
    assert_eq!(h.frame(vec![Event::PointerGone]), None);
    assert_eq!(h.button(last, false), None);
    let restored = h.canvas.context(&h.doc, &h.status);
    for key in ["tracks", "clip_uids", "range", "note_ids"] {
        assert_eq!(restored[key], selection[key]);
    }
}

#[test]
fn track_reorder_cancellation_never_restarts_on_a_held_button() {
    for event in [
        Event::PointerGone,
        Event::WindowFocused(false),
        Event::Key {
            key: Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        },
    ] {
        let mut h = tracks();
        let start = h.viewport.min + vec2(65., 97.);
        let end = h.viewport.min + vec2(65., 36.);
        let before = label_y(&h, "Bass");
        assert_eq!(h.button(start, true), None);
        assert_eq!(h.frame(vec![Event::PointerMoved(end)]), None);
        assert!(before - 60. < label_y(&h, "Bass") && label_y(&h, "Bass") < before);
        assert_eq!(h.frame(vec![event]), None);
        assert!(h.canvas.track_drag.is_none());
        assert_eq!(label_y(&h, "Bass"), before);
        assert_eq!(h.frame(vec![Event::PointerMoved(end)]), None);
        assert_eq!(h.button(end, false), None);
        assert_eq!(notes(&h), json!(["note-0", "note-1"]));
    }
}

#[test]
fn track_reorder_rejects_outside_invalid_and_replaced_snapshots() {
    for change in ["outside", "revision", "file", "project", "order", "error"] {
        let mut h = tracks();
        let start = h.viewport.min + vec2(65., 37.);
        let mut end = h.viewport.min + vec2(65., 190.);
        assert_eq!(h.button(start, true), None);
        assert_eq!(h.frame(vec![Event::PointerMoved(end)]), None);
        match change {
            "outside" => end.x = h.viewport.right() + 10.,
            "revision" => h.doc.revision += 1,
            "file" => h.doc.file = "another.velto".into(),
            "project" => h.doc.project.as_mut().unwrap().id = "another".into(),
            "order" => h.doc.project.as_mut().unwrap().tracks.swap(1, 2),
            "error" => h.doc.error = Some("Invalid source".into()),
            _ => unreachable!(),
        }
        assert_eq!(h.frame(vec![Event::PointerMoved(end)]), None);
        assert!(!h.labels.iter().any(|(s, _)| s.contains('→')), "{change}");
        h.doc.error = None;
        assert_eq!(h.button(end, false), None, "{change}");
        assert_eq!(h.frame(vec![]), None);
    }
}
