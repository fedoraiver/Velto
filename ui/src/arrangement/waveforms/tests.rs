//! Synthetic peak pages and in-memory egui geometry. No files or transport.
use super::*;
use crate::arrangement::{Canvas, Theme};
use egui::{Context, Pos2, RawInput, vec2};

fn fixture() -> (Document, Clip) {
    let (mut doc, _) = crate::media::tests::document();
    let project = doc.project.as_mut().unwrap();
    project.media[0].path = "Media/import_1234567890abcdef1234567890abcdef.wav".into();
    let clip = project.tracks[0].clips[0].clone();
    (doc, clip)
}

fn rect(left: f32, right: f32) -> Rect {
    Rect::from_min_max(pos2(left, 0.), pos2(right, 40.))
}

fn preview<'a>(waves: &'a mut Waveforms, clip: &Clip) -> Preview<'a> {
    waves.preview(clip, rect(0., 2.), rect(0., 2.), 1., |_| unreachable!())
}

fn wide<'a>(waves: &'a mut Waveforms, clip: &Clip) -> Preview<'a> {
    let view = rect(0., 1100.);
    waves.preview(clip, view, view, 2., |_| unreachable!())
}

pub(in crate::arrangement) fn next(waves: &mut Waveforms) -> (Instant, PeakPage) {
    let (ticket, page) = next_page(waves, None);
    assert_eq!(page.clip_uid, "original:take");
    (ticket, page)
}

fn next_page(waves: &mut Waveforms, offset: Option<u32>) -> (Instant, PeakPage) {
    let mut packet = None;
    waves.enqueue(|ticket, q| {
        packet = Some((ticket, q.clone()));
        true
    });
    let (ticket, query) = packet.unwrap();
    assert_eq!(query.offset, offset);
    assert!(query.limit.is_none());
    let offset = offset.unwrap_or(0);
    let end = (offset + PeakQuery::PAGE_SIZE).min(query.columns);
    let page = PeakPage {
        revision: query.revision,
        media_generation: query.media_generation.unwrap(),
        clip_uid: query.clip_uid,
        id: "voice".into(),
        prepared: true,
        start: query.start,
        end: query.end,
        columns: query.columns,
        offset,
        next_offset: (end < query.columns).then_some(end),
        peaks: vec![[-0.25, 0.75]; (end - offset) as usize],
    };
    (ticket, page)
}

#[test]
fn ordinary_and_frozen_clips_show_quiet_passages_gaps_and_transients() {
    let mut quiet_height = None;
    for frozen in [false, true] {
        let (mut doc, mut status) = crate::media::tests::document();
        let project = doc.project.as_mut().unwrap();
        let track = &mut project.tracks[0];
        track.clips.truncate(1);
        if frozen {
            let (original, _) = crate::arrangement::tests::document();
            track.frozen_clips = original.project.unwrap().tracks[0].clips.clone();
            let source = &mut project.media[0];
            source.id = "frozen_1234567890abcdef1234567890abcdef".into();
            source.path = "Media/freeze_1234567890abcdef1234567890abcdef.wav".into();
            let clip = &mut track.clips[0];
            clip.id = "clip2".into();
            clip.uid = "keys:clip2".into();
            clip.media.as_mut().unwrap().source.clone_from(&source.id);
            status.clip = Some(clip.id.clone());
        }
        // Both directions receive extrema in project order, before clip gain.
        let edits = &mut track.clips[0].media.as_mut().unwrap().edits;
        edits.reverse = frozen;
        edits.gain_db = if frozen { -24. } else { 6. };
        let ctx = Context::default();
        let mut canvas = Canvas::default();
        let mut theme = Theme::default();
        let color = Color32::from_rgb(29, 131, 241);
        theme.canvas.waveform_color = Some(color);
        let frame = |canvas: &mut Canvas| {
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(960., 320.))),
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| {
                crate::zoom_bindings::prepare(ui.ctx(), &Default::default());
                assert_eq!(
                    canvas.arrangement(
                        ui,
                        &doc,
                        &status,
                        false,
                        &theme,
                        0.25,
                        58.,
                        &mut None,
                        None,
                        &Default::default(),
                    ),
                    None
                );
            });
            output.textures_delta.clear();
            let mut bars = Vec::new();
            for shape in output.shapes {
                if let Shape::Mesh(mesh) = shape.shape
                    && mesh.vertices.first().is_some_and(|v| v.color == color)
                {
                    for quad in mesh.vertices.chunks_exact(4) {
                        let bar = Rect::from_two_pos(quad[0].pos, quad[3].pos);
                        assert!(shape.clip_rect.contains_rect(bar));
                        bars.push(bar);
                    }
                }
            }
            bars
        };
        canvas.waveforms.sync(Some(&doc), Some(7));
        assert!(frame(&mut canvas).is_empty());
        let (ticket, mut page) = next_page(&mut canvas.waveforms, None);
        let project = doc.project.as_ref().unwrap();
        assert_eq!(page.clip_uid, project.tracks[0].clips[0].uid);
        page.id.clone_from(&project.media[0].id);
        let n = page.peaks.len();
        assert!(n > 100);
        page.peaks.fill([0., 0.]);
        page.peaks[..n / 4].fill([-0.01, 0.01]);
        page.peaks[n / 2..3 * n / 4].fill([-0.04, 0.04]);
        page.peaks[n / 2] = [-0.7, 0.9];
        page.peaks[n - 1] = [-0.08, -0.02];
        canvas.waveforms.receive(ticket, Some(page));
        let bars = frame(&mut canvas);
        assert_eq!(bars.len(), n);
        let silence = bars[n / 4];
        assert!(bars[n / 4..n / 2].iter().all(|bar| bar.height() <= 1.01));
        assert!(bars[0].height() > silence.height() + 4.);
        if let Some(height) = quiet_height.replace(bars[0].height()) {
            assert_eq!(height, bars[0].height());
        }
        assert!(bars[n / 2 + 1].height() > bars[0].height() + 3.);
        assert!(bars[n / 2].height() > bars[n / 2 + 1].height() + 8.);
        assert!(bars[n - 1].top() > silence.bottom());
        assert!(
            bars.windows(2)
                .all(|pair| pair[0].right() == pair[1].left())
        );
    }
}

#[test]
fn embedded_peaks_keep_signed_extrema_at_compact_width() {
    let (doc, clip) = fixture();
    let mut waves = Waveforms::default();
    waves.sync(Some(&doc), Some(7));
    for width in [2., 4., 8., 11., 12., 100.] {
        let inner = content(rect(0., width));
        assert!(inner.is_positive() && inner.left() >= 0. && inner.right() <= width);
    }
    assert_eq!(preview(&mut waves, &clip), Preview::Pending);
    let (ticket, mut page) = next(&mut waves);
    assert_eq!((page.revision, page.media_generation), (doc.revision, 7));
    assert_eq!((page.start, page.end, page.columns), (4., 8., 2));
    page.peaks[1] = [-0.8, -0.4];
    waves.receive(ticket, Some(page));
    let Preview::Ready(peaks) = preview(&mut waves, &clip) else {
        panic!("Expected the prepared page");
    };
    assert_eq!(peaks, &[[-0.25, 0.75], [-0.8, -0.4]]);
    let bars: Vec<_> = mapped_columns(rect(0., 2.), peaks, 1., |i| i as f32).collect();
    assert_eq!((bars[0].left(), bars[0].right()), (0., 1.));
    assert!((0.9..1.1).contains(&bars[0].top()));
    assert!((35.0..35.3).contains(&bars[0].bottom()));
    assert!(bars[1].min.y > 20.);
    assert_eq!(bars[1].right(), 2.);
    waves.enqueue(|_, _| panic!("Unexpected second read"));
    assert!(matches!(preview(&mut waves, &clip), Preview::Ready(_)));
}

#[test]
fn scroll_zoom_and_trim_request_only_the_visible_project_beats() {
    let (mut doc, mut clip) = fixture();
    let mut waves = Waveforms::default();
    waves.sync(Some(&doc), Some(7));
    let inner = rect(4., 396.);
    for (view, scale, expected) in [
        (rect(4., 200.), 1., (4., 6., 196)),
        (rect(100., 300.), 2., (5., 7., 400)),
        (rect(200., 396.), 1., (6., 8., 196)),
        (inner, 4., (4., 8., 1568)),
    ] {
        let beat = |x| 4. + f64::from(x) / 100.;
        assert_eq!(
            waves.preview(&clip, inner, view, scale, beat),
            Preview::Pending
        );
        let (ticket, page) = next(&mut waves);
        assert_eq!((page.start, page.end, page.columns), expected);
        waves.receive(ticket, Some(page));
    }
    doc.revision += 1;
    clip.start = 5.;
    clip.length = 1.;
    waves.sync(Some(&doc), Some(7));
    assert_eq!(preview(&mut waves, &clip), Preview::Pending);
    let (_, page) = next(&mut waves);
    assert_eq!(
        (page.revision, page.start, page.end),
        (doc.revision, 5., 6.)
    );
}

#[test]
fn scrolling_past_a_loud_transient_keeps_the_same_quiet_peak_height() {
    let (doc, clip) = fixture();
    let mut waves = Waveforms::default();
    waves.sync(Some(&doc), Some(7));
    let inner = rect(0., 400.);
    let beat = |x| 4. + f64::from(x) / 100.;
    let mut at_beat_six = |left: f32| {
        let view = rect(left, left + 250.);
        assert_eq!(
            waves.preview(&clip, inner, view, 1., beat),
            Preview::Pending
        );
        let (ticket, mut page) = next(&mut waves);
        page.peaks.fill([-0.01, 0.02]);
        if left == 0. {
            page.peaks[0] = [-1., 1.];
        }
        waves.receive(ticket, Some(page));
        let Preview::Ready(peaks) = waves.preview(&clip, inner, view, 1., beat) else {
            panic!("Expected visible peaks");
        };
        let bar = mapped_columns(inner, peaks, 1., |i| left + i as f32)
            .find(|bar| bar.left() == 200.)
            .unwrap();
        waves.enqueue(|_, _| panic!("Unexpected second read"));
        bar
    };
    assert_eq!(at_beat_six(0.), at_beat_six(150.));
}

#[test]
fn wide_views_preserve_single_pixel_transients_across_pages() {
    let (doc, clip) = fixture();
    let mut waves = Waveforms::default();
    waves.sync(Some(&doc), Some(7));
    for offset in [None, Some(1024), Some(2048)] {
        assert_eq!(wide(&mut waves, &clip), Preview::Pending);
        let (ticket, mut page) = next_page(&mut waves, offset);
        assert_eq!((page.start, page.end, page.columns), (4., 8., 2200));
        page.peaks.fill([0., 0.]);
        page.peaks[0] = [-0.02, 0.01];
        waves.receive(ticket, Some(page));
    }
    let Preview::Ready(peaks) = wide(&mut waves, &clip) else {
        panic!("Expected a complete window");
    };
    let bars: Vec<_> = mapped_columns(rect(0., 1100.), peaks, 2., |i| i as f32 / 2.).collect();
    assert_eq!(bars.len(), 2200);
    for edge in [1024, 2048] {
        assert_eq!(bars[edge].width(), 0.5);
        assert_eq!(bars[edge - 1].height(), 0.5);
        assert!(bars[edge].height() > 5.);
        assert_eq!(bars[edge + 1].height(), 0.5);
    }
    waves.enqueue(|_, _| panic!("Unexpected second read"));
}

#[test]
fn continuation_requires_a_matching_page_visible_window_and_grant() {
    let (doc, clip) = fixture();
    for case in ["offset", "next", "size", "unprepared", "scroll", "revoke"] {
        let mut waves = Waveforms::default();
        waves.sync(Some(&doc), Some(7));
        assert_eq!(wide(&mut waves, &clip), Preview::Pending);
        let (ticket, first) = next(&mut waves);
        waves.receive(ticket, Some(first));
        assert_eq!(wide(&mut waves, &clip), Preview::Pending);
        waves.enqueue(|_, _| false);
        assert_eq!(wide(&mut waves, &clip), Preview::Pending);
        let (ticket, mut second) = next_page(&mut waves, Some(1024));
        match case {
            "offset" => second.offset = 0,
            "next" => second.next_offset = None,
            "size" => second.peaks.truncate(1),
            "unprepared" => {
                second.prepared = false;
                second.next_offset = None;
                second.peaks.clear();
            }
            "scroll" => {
                assert_eq!(preview(&mut waves, &clip), Preview::Pending);
                waves.enqueue(|_, _| panic!("A read is already pending"));
            }
            "revoke" => waves.sync(Some(&doc), None),
            _ => unreachable!(),
        }
        waves.receive(ticket, Some(second));
        if matches!(case, "scroll" | "revoke") {
            assert!(waves.visible.is_empty());
            waves.sync(Some(&doc), Some(7));
            assert_eq!(wide(&mut waves, &clip), Preview::Pending);
            let _ = next_page(&mut waves, None);
        } else {
            assert_eq!(wide(&mut waves, &clip), Preview::Unavailable);
        }
    }
}

#[test]
fn unavailable_unprepared_and_pending_are_distinct_and_recover() {
    let (mut doc, clip) = fixture();
    let mut waves = Waveforms::default();
    for (generation, error, expected) in [
        (None, None, Preview::Unavailable),
        (
            Some(7),
            Some("Invalid document".into()),
            Preview::Unavailable,
        ),
        (Some(0), None, Preview::Unloaded),
    ] {
        doc.error = error;
        waves.sync(Some(&doc), generation);
        assert_eq!(preview(&mut waves, &clip), expected);
        waves.enqueue(|_, _| panic!("Unavailable views must not read media"));
    }
    waves.sync(Some(&doc), Some(7));
    assert_eq!(preview(&mut waves, &clip), Preview::Pending);
    waves.enqueue(|_, _| false);
    assert_eq!(preview(&mut waves, &clip), Preview::Pending);
    let (ticket, mut page) = next(&mut waves);
    page.prepared = false;
    page.peaks.clear();
    waves.receive(ticket, Some(page));
    let second = &doc.project.as_ref().unwrap().tracks[0].clips[1];
    assert_eq!(preview(&mut waves, second), Preview::Unloaded);
    waves.sync(Some(&doc), Some(8));
    assert_eq!(preview(&mut waves, &clip), Preview::Pending);
    let (ticket, _) = next(&mut waves);
    waves.receive(ticket, None);
    assert_eq!(preview(&mut waves, &clip), Preview::Unavailable);
    waves.sync(Some(&doc), None);
    waves.sync(Some(&doc), Some(8));
    assert_eq!(preview(&mut waves, &clip), Preview::Pending);
    let (ticket, page) = next(&mut waves);
    waves.receive(ticket, Some(page));
    assert!(matches!(preview(&mut waves, &clip), Preview::Ready(_)));
    waves.sync(Some(&doc), None);
    assert_eq!(preview(&mut waves, &clip), Preview::Unavailable);
}

#[test]
fn stale_mismatched_and_malformed_pages_never_supply_peaks() {
    let (doc, clip) = fixture();
    let mut waves = Waveforms::default();
    waves.sync(Some(&doc), Some(4));
    preview(&mut waves, &clip);
    let (ticket, page) = next(&mut waves);
    waves.sync(Some(&doc), Some(5));
    waves.receive(ticket, Some(page));
    assert_eq!(preview(&mut waves, &clip), Preview::Pending);
    for i in 0..7 {
        waves.sync(Some(&doc), Some(6 + i));
        preview(&mut waves, &clip);
        let (ticket, mut page) = next(&mut waves);
        match i {
            0 => page.start += 0.25,
            1 => page.end -= 0.25,
            2 => page.id = "other".into(),
            3 => page.peaks.clear(),
            4 => page.peaks[0] = [1., -1.],
            5 => page.peaks[0] = [f32::NAN, 0.],
            _ => page.media_generation -= 1,
        }
        waves.receive(ticket, Some(page));
        assert_eq!(preview(&mut waves, &clip), Preview::Unavailable);
    }
}
