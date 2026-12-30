use super::*;

fn frame(
    ctx: &Context,
    doc: &Document,
    theme: &Theme,
    events: Vec<Event>,
) -> (FullOutput, Option<Value>) {
    let track = &doc.project.as_ref().unwrap().tracks[0];
    let mut request = None;
    let mut output = ctx.run_ui(
        RawInput {
            events,
            ..Default::default()
        },
        |ui| {
            request = ui
                .horizontal(|ui| switches(ui, doc, track, false, theme))
                .inner;
        },
    );
    output.textures_delta.clear();
    (output, request)
}

fn button(pos: Pos2, pressed: bool) -> Vec<Event> {
    vec![
        Event::PointerMoved(pos),
        Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        },
    ]
}

#[test]
fn mute_solo_mixer_switches_keep_color_on_press_and_reject_stale_or_invalid_edits() {
    for (mute, label, color, field) in [
        (true, "M", Color32::from_rgb(255, 114, 124), "mute"),
        (false, "S", Color32::from_rgb(255, 218, 84), "solo"),
    ] {
        let (mut doc, _) = crate::arrangement::tests::document();
        let track = &mut doc.project.as_mut().unwrap().tracks[0];
        track.mute = mute;
        track.solo = !mute;
        let theme = Theme::default();
        let ctx = Context::default();
        let (out, _) = frame(&ctx, &doc, &theme, vec![]);
        let rect = out
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                Shape::Rect(r) if r.fill == color => Some(r.rect),
                _ => None,
            })
            .expect("Missing active switch");
        assert!(out.shapes.iter().any(|s| matches!(&s.shape, Shape::Text(t)
            if t.galley.text() == label && rect.contains(t.pos))));
        assert!(
            !out.shapes
                .iter()
                .any(|s| matches!(&s.shape, Shape::LineSegment {points, ..}
            if points.iter().all(|p| rect.contains(*p))))
        );
        let press = |doc: &Document| {
            let (out, request) = frame(&ctx, doc, &theme, button(rect.center(), true));
            assert_eq!(request, None);
            assert!(out.shapes.iter().any(|s| matches!(&s.shape, Shape::Rect(r)
                if r.rect == rect && r.fill == color)));
        };
        let release = |doc: &Document| frame(&ctx, doc, &theme, button(rect.center(), false)).1;
        press(&doc);
        doc.revision += 1;
        assert_eq!(release(&doc), None);
        press(&doc);
        assert_eq!(
            release(&doc),
            Some(json!({
                "op":"set_parameter","address":format!("track:keys:{field}"),
                "value":false,"revision":doc.revision
            }))
        );
        press(&doc);
        doc.error = Some("Invalid source".into());
        assert_eq!(release(&doc), None);
        frame(&ctx, &doc, &theme, vec![]);
        assert_eq!(
            frame(&ctx, &doc, &theme, button(rect.center(), true)).1,
            None
        );
        assert_eq!(release(&doc), None);
    }
}

#[test]
fn mute_solo_mixer_switches_use_readable_ink_even_for_conflicting_input() {
    let (mut doc, _) = crate::arrangement::tests::document();
    let track = &mut doc.project.as_mut().unwrap().tracks[0];
    track.mute = true;
    track.solo = true;
    let mut theme = Theme::default();
    let dark = Color32::from_rgb(9, 4, 19);
    theme.semantic.mute = Some(dark);
    theme.semantic.solo = Some(Color32::YELLOW);
    let (out, _) = frame(&Context::default(), &doc, &theme, vec![]);
    assert!(
        out.shapes
            .iter()
            .any(|s| matches!(&s.shape, Shape::Rect(r) if r.fill == dark))
    );
    assert!(
        !out.shapes
            .iter()
            .any(|s| matches!(&s.shape, Shape::Rect(r) if r.fill == Color32::YELLOW))
    );
    assert!(out.shapes.iter().any(|s| matches!(&s.shape, Shape::Text(t)
        if t.galley.text() == "M" && t.fallback_color == Color32::WHITE)));
}
