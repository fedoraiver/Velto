//! Synthetic pages and pointer input. No engine connection or file access.
use super::*;
use egui::{Context, Event, Modifiers, PointerButton, Pos2, RawInput, Shape, vec2};

fn fixture() -> (Document, Clip, Transients) {
    let (doc, _) = crate::media::tests::document();
    let clip = doc.project.as_ref().unwrap().tracks[0].clips[0].clone();
    let mut state = Transients::default();
    state.sync(Some(&doc), Some(7));
    state.begin(&clip);
    (doc, clip, state)
}

fn next(state: &mut Transients, offset: u64) -> (u64, TransientPage) {
    let mut ticket = None;
    state.enqueue(|at, body| {
        assert_eq!(
            body,
            json!({
                "op": "read_media_transients", "revision": 3, "media_generation": 7,
                "clip_uid": "original:take", "threshold_dbfs": -72., "offset_frames": offset
            })
        );
        ticket = Some(at);
        true
    });
    state.enqueue(|_, _| panic!("A page is already in flight"));
    let marker = |frame: u64, peak_dbfs: f32| {
        let local = frame as f64 / 48_000.;
        TransientMarker {
            source_frame: 48_000 + frame,
            source_seconds: 1. + local,
            local_seconds: local,
            beat: 4. + 2. * local,
            peak_dbfs,
            slice_candidate: frame > 0,
        }
    };
    let (markers, continuation) = if offset == 0 {
        (
            vec![marker(0, -3.), marker(24_000, -6.), marker(48_000, -30.)],
            Some(65_536),
        )
    } else {
        (vec![marker(72_000, -12.)], None)
    };
    let page = TransientPage {
        revision: 3,
        media_generation: 7,
        clip_uid: "original:take".into(),
        id: "voice".into(),
        fingerprint: "a".repeat(64),
        sample_rate: 48_000,
        channels: 2,
        reverse: false,
        reverse_automation_ignored: false,
        source_start_frame: 48_000,
        source_end_frame: 144_000,
        start_beat: 4.,
        end_beat: 8.,
        duration_seconds: 2.,
        threshold_dbfs: -72.,
        offset_frames: offset,
        end_offset_frames: continuation.unwrap_or(96_000),
        next_offset_frames: continuation,
        markers,
    };
    (ticket.unwrap(), page)
}

fn finish(state: &mut Transients) {
    for offset in [0, 65_536] {
        let (ticket, page) = next(state, offset);
        state.receive(ticket, Some(page));
    }
    state.enqueue(|_, _| panic!("No requests after completion"));
}

fn click(state: &mut Transients, label: &str) -> Option<Value> {
    let ctx = Context::default();
    let frame = |state: &mut Transients, events| {
        let mut request = None;
        let mut output = ctx.run_ui(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(900., 240.))),
                events,
                ..Default::default()
            },
            |ui| request = state.controls(ui, false),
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
    assert!(frame(state, vec![]).0.is_none());
    let pos = frame(state, vec![])
        .1
        .unwrap_or_else(|| panic!("Missing {label}"));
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
    assert!(frame(state, events(true)).0.is_none());
    frame(state, events(false)).0
}

#[test]
fn transient_review_filters_excludes_and_accepts_without_splitting() {
    let (_, _, mut state) = fixture();
    state.enqueue(|_, _| false);
    finish(&mut state);
    let review = state.preview.as_mut().unwrap();
    assert_eq!(review.candidates(), 2);
    review.threshold = -36.;
    assert_eq!(review.candidates(), 3);
    assert!(click(&mut state, "0.000 s").is_none());
    assert!(click(&mut state, "1.000 s").is_none());
    assert_eq!(state.preview.as_ref().unwrap().candidates(), 2);
    assert!(click(&mut state, "Accept positions").is_none());
    assert!(state.preview.is_none());
    assert_eq!(state.accepted.as_ref().unwrap().markers().len(), 2);
    assert_eq!(
        click(&mut state, "1.500 s"),
        Some(json!({"op":"seek","beat":7.}))
    );
    assert!(click(&mut state, "Clear").is_none());
    assert!(state.accepted.is_none());
}

#[test]
fn transient_cancel_ignores_late_pages_and_restores_accepted_positions() {
    let (doc, clip, mut state) = fixture();
    finish(&mut state);
    state.accept();
    state.begin(&clip);
    let (ticket, page) = next(&mut state, 0);
    assert!(click(&mut state, "Cancel").is_none());
    state.receive(ticket, Some(page));
    state.enqueue(|_, _| panic!("Cancelled review must stay idle"));
    assert_eq!(state.accepted.as_ref().unwrap().candidates(), 2);
    state.sync(Some(&doc), Some(8));
    assert!(state.accepted.is_none());
    state.begin(&clip);
    state.sync(None, None);
    assert!(state.preview.is_none());
}

#[test]
fn transient_review_rejects_mixed_versions_gaps_and_out_of_range_markers() {
    for fault in 0..15 {
        let (_, _, mut state) = fixture();
        let (ticket, page) = next(&mut state, 0);
        state.receive(ticket, Some(page));
        state.accept();
        assert!(state.accepted.is_none());
        let (ticket, mut page) = next(&mut state, 65_536);
        match fault {
            0 => page.fingerprint = "b".repeat(64),
            1 => page.media_generation += 1,
            2 => page.offset_frames += 1,
            3 => page.markers[0].beat = 8.,
            4 => page.markers[0].source_frame = 48_001,
            5 => page.clip_uid = "keys:right".into(),
            6 => page.markers[0].source_seconds = 1.5,
            7 => page.revision += 1,
            8 => page.reverse_automation_ignored = true,
            9 => page.end_offset_frames -= 1,
            10 => page.next_offset_frames = Some(96_000),
            11 => page.id = "other".into(),
            12 => page.channels = 1,
            13 => page.reverse = true,
            _ => page.offset_frames -= 1,
        }
        state.receive(ticket, Some(page));
        let review = state.preview.as_ref().unwrap();
        assert!(matches!(review.state, State::Failed(_)));
        assert!(review.markers().is_empty());
        state.enqueue(|_, _| panic!("Invalid prefix must be discarded"));
    }
}

#[test]
fn transient_review_accepts_descending_source_frames_and_discards_a_stale_revision() {
    let (mut doc, mut clip, mut state) = fixture();
    clip.media.as_mut().unwrap().edits.reverse = true;
    state.begin(&clip);
    for offset in [0, 65_536] {
        let (ticket, mut page) = next(&mut state, offset);
        page.reverse = true;
        for m in &mut page.markers {
            m.source_frame = 192_000 - m.source_frame;
            m.source_seconds = 4. - m.source_seconds;
        }
        state.receive(ticket, Some(page));
    }
    state.accept();
    assert_eq!(state.accepted.as_ref().unwrap().candidates(), 2);
    doc.revision += 1;
    state.sync(Some(&doc), Some(7));
    assert!(state.accepted.is_none());
}

#[test]
fn transient_disconnect_revocation_and_reprepare_discard_every_old_ticket() {
    for reason in 0..4 {
        let (mut doc, clip, mut state) = fixture();
        finish(&mut state);
        state.accept();
        state.begin(&clip);
        let (old, stale) = next(&mut state, 0);
        match reason {
            0 => state.sync(None, None),
            1 => state.sync(Some(&doc), None),
            2 => state.sync(Some(&doc), Some(8)),
            _ => {
                doc.error = Some("Invalid source.".into());
                state.sync(Some(&doc), Some(7));
                doc.error = None;
            }
        }
        assert!(state.preview.is_none() && state.accepted.is_none());
        if reason != 2 {
            state.begin(&clip);
            assert!(state.preview.is_none());
        }
        state.receive(old, Some(stale.clone()));
        assert!(state.preview.is_none() && state.accepted.is_none());
        state.sync(Some(&doc), Some(7));
        state.begin(&clip);
        let (current, fresh) = next(&mut state, 0);
        assert_ne!(old, current);
        state.receive(old, Some(stale));
        assert!(state.preview.as_ref().unwrap().markers().is_empty());
        state.receive(current, Some(fresh));
        assert_eq!(state.preview.as_ref().unwrap().markers().len(), 3);
        state.sync(Some(&doc), None);
        assert!(state.preview.is_none());
    }
}

#[test]
fn transient_read_failure_cannot_reveal_an_earlier_acceptance_on_cancel() {
    let (_, clip, mut state) = fixture();
    finish(&mut state);
    state.accept();
    state.begin(&clip);
    let (ticket, page) = next(&mut state, 0);
    state.receive(ticket, Some(page));
    let (ticket, late) = next(&mut state, 65_536);
    state.receive(ticket, None);
    state.receive(ticket, Some(late));
    assert!(state.preview.as_ref().unwrap().markers().is_empty());
    assert!(click(&mut state, "Cancel").is_none());
    assert!(state.preview.is_none() && state.accepted.is_none());
}

#[test]
fn transient_review_owns_each_boundary_once_and_follows_empty_pages() {
    for reverse in [false, true] {
        for empty in [false, true] {
            let (_, mut clip, mut state) = fixture();
            clip.media.as_mut().unwrap().edits.reverse = reverse;
            state.begin(&clip);
            for (offset, frames) in [(0, [0, 65_535]), (65_536, [65_536, 95_999])] {
                let (ticket, mut page) = next(&mut state, offset);
                page.reverse = reverse;
                page.markers.clear();
                for frame in frames {
                    if empty && offset == 0 {
                        continue;
                    }
                    let source_frame = if reverse {
                        144_000 - frame
                    } else {
                        48_000 + frame
                    };
                    let local_seconds = frame as f64 / 48_000.;
                    page.markers.push(TransientMarker {
                        source_frame,
                        source_seconds: source_frame as f64 / 48_000.,
                        local_seconds,
                        beat: 4. + 2. * local_seconds,
                        peak_dbfs: -10.,
                        slice_candidate: frame != 0,
                    });
                }
                state.receive(ticket, Some(page));
            }
            state.accept();
            let review = state.accepted.unwrap();
            assert_eq!(review.markers().len(), if empty { 2 } else { 3 });
            assert_eq!(review.query.offset_frames, 96_000);
        }
    }
}

#[test]
fn transient_reverse_warning_stays_visible_through_acceptance_and_seek() {
    let (_, _, mut state) = fixture();
    for offset in [0, 65_536] {
        let (ticket, mut page) = next(&mut state, offset);
        page.reverse_automation_ignored = true;
        state.receive(ticket, Some(page));
    }
    let warning = "Markers and seeks use the static clip direction. Reverse automation is ignored.";
    let visible = |state: &mut Transients| {
        let ctx = Context::default();
        let mut output = ctx.run_ui(RawInput::default(), |ui| {
            assert!(state.controls(ui, false).is_none());
        });
        output.textures_delta.clear();
        assert!(
            output
                .shapes
                .iter()
                .any(|s| matches!(&s.shape, Shape::Text(t) if t.galley.text() == warning))
        );
    };
    visible(&mut state);
    assert!(click(&mut state, "Accept positions").is_none());
    visible(&mut state);
    assert_eq!(
        click(&mut state, "1.500 s"),
        Some(json!({"op":"seek","beat":7.}))
    );
    visible(&mut state);
    assert_ne!(tr(true, warning), warning);
}

#[test]
fn transient_snapshot_events_invalidate_reviews_without_a_revision_change() {
    use crate::remote::Event as RemoteEvent;
    use std::time::Instant;

    let (mut doc, clip, _) = fixture();
    let mut studio = crate::Studio::default();
    let snapshot = |doc: Option<Document>, generation| {
        RemoteEvent::Snapshot(
            Instant::now(),
            doc.map(Box::new),
            Box::default(),
            generation,
        )
    };
    studio.receive_events([snapshot(Some(doc.clone()), Some(7))]);
    studio.canvas.transients.begin(&clip);
    for offset in [0, 65_536] {
        let (ticket, page) = next(&mut studio.canvas.transients, offset);
        studio.receive_events([RemoteEvent::MediaTransients(ticket, Some(page))]);
    }
    studio.canvas.transients.accept();
    studio.receive_events([snapshot(None, Some(7))]);
    assert!(studio.canvas.transients.accepted.is_some());
    studio.receive_events([snapshot(None, None)]);
    assert!(studio.canvas.transients.accepted.is_none());
    studio.receive_events([snapshot(None, Some(7))]);
    studio.canvas.transients.begin(&clip);
    let (ticket, late) = next(&mut studio.canvas.transients, 0);
    studio.receive_events([RemoteEvent::Offline("Disconnected".into())]);
    assert!(studio.canvas.transients.preview.is_none());
    studio.receive_events([snapshot(Some(doc.clone()), Some(7))]);
    studio.canvas.transients.begin(&clip);
    let (current, fresh) = next(&mut studio.canvas.transients, 0);
    studio.receive_events([RemoteEvent::MediaTransients(ticket, Some(late))]);
    assert!(
        studio
            .canvas
            .transients
            .preview
            .as_ref()
            .unwrap()
            .markers()
            .is_empty()
    );
    studio.receive_events([RemoteEvent::MediaTransients(current, Some(fresh))]);
    assert_eq!(
        studio
            .canvas
            .transients
            .preview
            .as_ref()
            .unwrap()
            .markers()
            .len(),
        3
    );
    doc.project.as_mut().unwrap().media[0].path = "replacement.mock".into();
    studio.receive_events([snapshot(Some(doc), Some(7))]);
    assert!(studio.canvas.transients.preview.is_none());
    studio.canvas.transients.begin(&clip);
    finish(&mut studio.canvas.transients);
    studio.canvas.transients.accept();
    studio.receive_events([RemoteEvent::Response(
        "prepare_media".into(),
        json!({"ok":true, "result":{}}),
        None,
        None,
    )]);
    assert!(studio.canvas.transients.accepted.is_none());
    assert!(studio.canvas.transients.session.is_none());
}
