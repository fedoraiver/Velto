use super::*;
use crate::preview;

fn moved(r: &mut Rig) -> (Pos2, Pos2, Value) {
    r.command(Action::CurveSelect);
    r.studio.desktop.curves.grid.live[0] = true;
    r.studio.desktop.grid = 1.;
    let rect = r.bounds();
    let origin = r.knots[1];
    let pointer = rect.lerp_inside(vec2(5.3 / 16., 0.625));
    let target = rect.lerp_inside(vec2(5. / 16., 0.625));
    r.start(origin);
    assert!(r.frame(vec![Event::PointerMoved(pointer)]).is_none());
    assert_selected(r, target);
    let request = r.frame(vec![press(pointer, false)]).unwrap();
    assert!(r.studio.curves.drag.is_none() && r.studio.curves.preview.is_none());
    assert_selected(r, target);
    assert_eq!(r.edited(&request).sources[0].points[1].beat, 2.5);
    (origin, target, request)
}

fn assert_selected(r: &Rig, expected: Pos2) {
    assert_eq!(
        r.studio.curves.selected["shared"],
        HashSet::from(["b".into()])
    );
    assert_eq!(r.selected_knots.len(), 1);
    assert!(
        r.selected_knots[0].distance(expected) < 0.1,
        "{:?} vs {expected:?}",
        r.selected_knots
    );
}

#[test]
fn snapped_knot_keeps_its_hit_and_selection_until_sync() {
    let mut r = Rig::new();
    let (origin, target, request) = moved(&mut r);
    let ticket = preview::dispatch(&r.ctx, Some(&request)).unwrap();
    let curves = r.edited(&request);
    for n in 0..12 {
        if n == 3 {
            preview::reply(
                &r.ctx,
                ticket,
                &json!({"ok":true,"result":{"changed":true,"revision":4}}),
            );
        }
        assert!(r.frame(vec![]).is_none());
        assert_selected(&r, target);
    }
    assert_eq!(
        r.studio
            .doc
            .as_ref()
            .unwrap()
            .project
            .as_ref()
            .unwrap()
            .curves
            .sources[0]
            .points[1]
            .beat,
        2.
    );
    r.start(origin);
    assert!(r.frame(vec![press(origin, false)]).is_none());
    assert!(r.studio.curves.selected.is_empty());
    r.start(target);
    assert!(r.frame(vec![press(target, false)]).is_none());
    assert_selected(&r, target);
    let doc = r.studio.doc.as_mut().unwrap();
    doc.project.as_mut().unwrap().curves = curves;
    doc.revision += 1;
    preview::document(&r.ctx, doc.revision);
    assert!(r.frame(vec![]).is_none());
    assert_selected(&r, target);
}

#[test]
fn dropped_rejected_or_conflicting_edits_show_the_actual_source() {
    for failure in [
        "unsent",
        "reject",
        "no change",
        "offline",
        "error",
        "revision",
        "file",
        "project",
    ] {
        let mut r = Rig::new();
        let (origin, _, request) = moved(&mut r);
        let ticket = preview::dispatch(&r.ctx, (failure != "unsent").then_some(&request));
        let doc = r.studio.doc.as_mut().unwrap();
        match failure {
            "unsent" => assert!(ticket.is_none()),
            "reject" => {
                preview::reply(
                    &r.ctx,
                    ticket.unwrap(),
                    &json!({"ok":false,"error":"Conflict"}),
                );
            }
            "no change" => {
                preview::reply(
                    &r.ctx,
                    ticket.unwrap(),
                    &json!({"ok":true,"result":{"changed":false}}),
                );
            }
            "offline" => {
                preview::offline(&r.ctx);
            }
            "error" => doc.error = Some("Invalid source".into()),
            "revision" => doc.revision += 1,
            "file" => doc.file.push_str(".other"),
            "project" => doc.project.as_mut().unwrap().id.push_str("_other"),
            _ => unreachable!(),
        }
        assert!(r.frame(vec![]).is_none());
        assert_selected(&r, origin);
    }
}

#[test]
fn confirmed_transform_uses_the_preview_once_and_cancel_sends_nothing() {
    let mut r = Rig::new();
    r.command(Action::CurveSelect);
    let origin = r.knots[1];
    let target = origin + vec2(r.bounds().width() / 16., 0.);
    r.start(origin);
    assert!(r.frame(vec![press(origin, false)]).is_none());
    r.settle();
    r.studio.curves.transform.shift = 1.;
    for apply in [false, true] {
        assert!(r.click("Edit").is_none());
        r.settle();
        assert!(r.click("Preview transform").is_none());
        r.settle();
        assert_selected(&r, target);
        if !apply {
            assert!(r.click("Cancel").is_none());
            assert_selected(&r, origin);
            r.settle();
            continue;
        }
        let request = r.click("Apply").unwrap();
        assert_selected(&r, target);
        let ticket = preview::dispatch(&r.ctx, Some(&request)).unwrap();
        assert!(r.command(Action::CurveApply).is_none());
        for _ in 0..12 {
            assert!(r.frame(vec![]).is_none());
            assert_selected(&r, target);
        }
        preview::reply(
            &r.ctx,
            ticket,
            &json!({"ok":false,"error":"Revision changed"}),
        );
        assert!(r.frame(vec![]).is_none());
        assert_selected(&r, origin);
    }
}
