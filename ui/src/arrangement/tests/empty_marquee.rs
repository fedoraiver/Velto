use super::*;

#[test]
fn empty_grid_marquee_reaches_clips_without_inventing_tracks() {
    let mut h = Harness::new(false);
    let from = h.point(3.75, 245.);
    let to = h.point(5.25, 53.);
    assert_eq!(h.button(from, true), None);
    assert_eq!(h.frame(vec![Event::PointerMoved(to)]), None);
    assert_eq!(h.button(to, false), None);
    let view = h.canvas.context(&h.doc, &h.status);
    assert_eq!(view["clip_uids"], json!(["test-clip"]));
    assert_eq!(view["tracks"], json!(["keys", "other"]));
    let empty = h.point(10., 196.);
    assert_eq!(h.button(from, true), None);
    assert_eq!(h.frame(vec![Event::PointerMoved(empty)]), None);
    assert_eq!(h.button(empty, false), None);
    assert!(h.canvas.marquee.is_none());
}

#[test]
fn empty_grid_marquee_with_zero_tracks_or_cancel_is_local() {
    for zero in [false, true] {
        let mut h = Harness::new(false);
        if zero {
            h.doc.project.as_mut().unwrap().tracks.clear();
            h.status.track = None;
            h.status.clip = None;
            h.doc.revision += 1;
            assert_eq!(h.frame(vec![]), None);
        }
        let from = h.point(3.75, 245.);
        let to = h.point(5.25, 53.);
        assert_eq!(h.button(from, true), None);
        assert_eq!(h.frame(vec![Event::PointerMoved(to)]), None);
        if !zero {
            assert_eq!(h.frame(vec![Event::WindowFocused(false)]), None);
        }
        assert_eq!(h.button(to, false), None);
        assert!(h.canvas.marquee.is_none());
    }
}
