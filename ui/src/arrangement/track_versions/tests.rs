//! Synthetic pointer frames, with no native windows or client connections.
use super::*;
use crate::arrangement::tests::document;
use velto_protocol::track_versions::TrackVersion;

fn switch(track: &mut Track, to_empty: bool) {
    if track.versions.is_empty() {
        for id in [MAIN, "empty"] {
            track.versions.push(TrackVersion {
                id: id.into(),
                active: id == MAIN,
                name: id.into(),
                selected: None,
                clips: vec![],
                line: 0,
            });
        }
    }
    std::mem::swap(&mut track.versions[0].clips, &mut track.clips);
    track.versions[0].active = !to_empty;
    track.versions[1].active = to_empty;
}

#[test]
fn track_versions_restore_notes_by_occurrence_after_reorder_and_forget_another_document() {
    let (mut doc, mut status) = document();
    let mut canvas = Canvas::default();
    canvas.sync_version_notes(&doc, &status);
    canvas.select_all(&doc, &status);
    let ids = canvas.selection.indices(&doc, &status).to_vec();
    assert_eq!(ids.len(), 2);
    doc.revision += 1;
    switch(&mut doc.project.as_mut().unwrap().tracks[0], true);
    status.clip = None;
    canvas.sync_version_notes(&doc, &status);
    assert!(canvas.selected_note(&doc, &status).is_none());
    doc.revision += 1;
    let track = &mut doc.project.as_mut().unwrap().tracks[0];
    switch(track, false);
    track.clips[0].notes.swap(0, 1);
    status.clip = Some("a".into());
    canvas.sync_version_notes(&doc, &status);
    assert_eq!(canvas.selection.indices(&doc, &status), &[ids[1], ids[0]]);
    doc.revision += 1;
    switch(&mut doc.project.as_mut().unwrap().tracks[0], true);
    status.clip = None;
    canvas.sync_version_notes(&doc, &status);
    doc.revision += 1;
    let track = &mut doc.project.as_mut().unwrap().tracks[0];
    switch(track, false);
    // A new occurrence at the same index cannot inherit the missing note's selection.
    track.clips[0].notes[0].id = "replacement".into();
    status.clip = Some("a".into());
    canvas.sync_version_notes(&doc, &status);
    assert_eq!(canvas.selection.indices(&doc, &status), &[1]);
    doc.revision += 1;
    switch(&mut doc.project.as_mut().unwrap().tracks[0], true);
    status.clip = None;
    canvas.sync_version_notes(&doc, &status);
    doc.revision += 1;
    doc.file = "other.velto".into();
    switch(&mut doc.project.as_mut().unwrap().tracks[0], false);
    status.clip = Some("a".into());
    canvas.sync_version_notes(&doc, &status);
    assert_eq!(canvas.selected_note(&doc, &status), None);
}

fn frame(
    ctx: &Context,
    doc: &Document,
    click: Option<(Pos2, bool)>,
) -> (Option<Value>, Vec<(String, Pos2)>) {
    let events = click.map_or_else(Vec::new, |(pos, pressed)| {
        vec![
            Event::PointerMoved(pos),
            Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            },
        ]
    });
    let mut request = None;
    let input = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(500., 420.))),
        events,
        ..Default::default()
    };
    let mut output = ctx.run_ui(input, |ui| {
        let title = Rect::from_min_size(pos2(20., 20.), vec2(160., 22.));
        let (name, button) = split_title(title);
        let rect = button.unwrap();
        assert!(!name.intersects(rect));
        let track = &doc.project.as_ref().unwrap().tracks[0];
        request = header(ui, doc, track, rect, &Theme::default(), false);
    });
    output.textures_delta.clear();
    let labels = output
        .shapes
        .iter()
        .filter_map(|s| match &s.shape {
            Shape::Text(t) => Some((t.galley.text().to_owned(), t.pos + t.galley.size() * 0.5)),
            _ => None,
        })
        .collect();
    (request, labels)
}

#[test]
fn track_versions_header_activates_by_id_and_drops_a_stale_release() {
    let (mut doc, _) = document();
    switch(&mut doc.project.as_mut().unwrap().tracks[0], true);
    for stale in [false, true] {
        let ctx = Context::default();
        let button = pos2(145., 31.);
        frame(&ctx, &doc, None);
        frame(&ctx, &doc, None);
        assert!(frame(&ctx, &doc, Some((button, true))).0.is_none());
        assert!(frame(&ctx, &doc, Some((button, false))).0.is_none());
        frame(&ctx, &doc, None);
        let labels = frame(&ctx, &doc, None).1;
        let point = labels
            .iter()
            .find(|(s, _)| s.starts_with("main "))
            .unwrap()
            .1;
        assert!(frame(&ctx, &doc, Some((point, true))).0.is_none());
        if stale {
            doc.revision += 1;
        }
        let request = frame(&ctx, &doc, Some((point, false))).0;
        let expected = json!({
            "op":"edit_track_version","action":"activate","track":"keys",
            "version":"main","revision":doc.revision
        });
        assert_eq!(request, (!stale).then_some(expected));
    }
}
