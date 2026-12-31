use super::*;
use velto_protocol::levels::Level;

#[test]
fn mixer_levels_show_separate_units_and_reset_the_clicked_id_after_reorder() {
    let mut h = Harness::new(vec2(900., 680.));
    let project = h.doc.project.as_mut().unwrap();
    project.tracks.reverse();
    let id = project.id.clone();
    h.status.track = Some("keys".into());
    h.status.levels.project = id.clone();
    h.status.levels.tracks.insert(
        "other".into(),
        Level {
            rms: [0.125, 0.25],
            sample_peak: 0.5,
            true_peak: 1.25,
            true_peak_incomplete: true,
            clipped_frames: 0,
        },
    );
    h.status.levels.master.clipped_frames = 9;
    h.status
        .levels
        .tracks
        .entry("keys".into())
        .or_default()
        .clipped_frames = 7;
    h.label("-12.0 dBFS");
    h.label("-6.0 dBFS");
    h.label("+1.9 dBTP*");
    assert_eq!(
        h.click(h.label("Clips 0   ↺ Reset")),
        Some(json!({"op":"reset_levels", "project":id, "track":"other"}))
    );
    assert_eq!(
        h.click(h.label("Clips 9   ↺ Reset")),
        Some(json!({"op":"reset_levels", "project":id}))
    );
    h.online = false;
    assert_eq!(h.click(h.label("Clips 7   ↺ Reset")), None);
}

#[test]
fn mixer_levels_ignore_other_projects_and_keep_folded_overload_actionable() {
    let mut h = Harness::new(vec2(880., 620.));
    let id = h.doc.project.as_ref().unwrap().id.clone();
    h.status.levels.project = format!("{id}-other");
    h.status.levels.tracks.insert(
        "keys".into(),
        Level {
            clipped_frames: 17,
            ..Default::default()
        },
    );
    let frame = h.frame(vec![]).0;
    assert!(locate(&frame, |s, _| s.starts_with("Clips 17")).is_none());
    h.status.levels.project = id.clone();
    h.theme.interface_animations = false;
    h.layouts
        .borrow_mut()
        .get_mut(&id)
        .unwrap()
        .0
        .get_mut("keys")
        .unwrap()
        .folded = true;
    assert_eq!(
        h.click(h.label("! 17")),
        Some(json!({"op":"reset_levels", "project":id, "track":"keys"}))
    );
}
