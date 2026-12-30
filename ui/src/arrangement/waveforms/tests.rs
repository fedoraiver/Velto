//! Fake peak pages and geometry only. No UI context, files or transport.
use super::*;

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

pub(in crate::arrangement) fn next(waves: &mut Waveforms) -> (Instant, PeakPage) {
    let mut packet = None;
    waves.enqueue(|ticket, q| {
        packet = Some((ticket, q.clone()));
        true
    });
    let (ticket, query) = packet.unwrap();
    assert_eq!(query.clip_uid, "original:take");
    assert!(query.offset.is_none() && query.limit.is_none());
    let page = PeakPage {
        revision: query.revision,
        media_generation: query.media_generation.unwrap(),
        clip_uid: query.clip_uid,
        id: "voice".into(),
        prepared: true,
        start: query.start,
        end: query.end,
        columns: query.columns,
        offset: 0,
        next_offset: None,
        peaks: vec![[-0.25, 0.75]; query.columns as usize],
    };
    (ticket, page)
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
    assert_eq!(bars[0].min, pos2(0., 4.5));
    assert_eq!(bars[0].max, pos2(1., 25.5));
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
        (inner, 4., (4., 8., PeakQuery::PAGE_SIZE)),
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
