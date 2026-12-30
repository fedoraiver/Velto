//! Simulate the standalone editor with the same selection and bindings as the desktop.
use super::*;
use velto_protocol::parameters::{Curve, Parameter, Point};

fn point(parameter: Parameter, value: f64) -> Point {
    Point {
        parameter,
        id: "existing".into(),
        beat: 2.,
        value,
        curve: Curve::Linear,
    }
}

fn legacy() -> Rig {
    let mut studio = setup();
    let (mut doc, mut status) = crate::arrangement::tests::document();
    let project = doc.project.as_mut().unwrap();
    project.tracks[0]
        .automation
        .push(point(Parameter::Pan, 0.25));
    project.tracks[1]
        .automation
        .push(point(Parameter::Pan, -0.5));
    status.beat = 3.;
    studio.doc = Some(Box::new(doc));
    studio.state = status;
    let mut rig = Rig {
        studio,
        ..Default::default()
    };
    rig.settle();
    rig
}

#[test]
fn curve_viewport_automation_uses_native_values_and_rejects_empty_margins() {
    let mut r = legacy();
    r.studio.desktop.mouse_bindings = vec![Binding {
        key: "right".into(),
        command: "automation.add_point".into(),
        when: "panel == curves && mouseTarget == automation".into(),
        ..Default::default()
    }];
    let full = r.track_chart.unwrap();
    let view = &mut r.studio.curves.viewport;
    view.time.offset = -8.;
    view.time.visible = 32.;
    view.values.offset = -0.5;
    view.values.visible = 2.;
    r.settle();
    let click = |r: &mut Rig, pos| {
        let event = |pressed| Event::PointerButton {
            pos,
            button: PointerButton::Secondary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        assert!(
            r.frame(vec![Event::PointerMoved(pos), event(true)])
                .is_none()
        );
        r.frame(vec![event(false)])
    };
    assert!(click(&mut r, full.lerp_inside(vec2(0.1, 0.5))).is_none());
    assert!(click(&mut r, full.lerp_inside(vec2(0.5, 0.1))).is_none());
    let view = &mut r.studio.curves.viewport;
    view.time.offset = 1.;
    view.time.visible = 8.;
    view.values.offset = 0.25;
    view.values.visible = 0.5;
    r.settle();
    let original = full.lerp_inside(vec2(0.125, 0.25));
    assert!(r.selected_point.unwrap().distance(original) < 0.1);
    assert!(click(&mut r, original).is_none());
    let added = click(&mut r, full.lerp_inside(vec2(0.75, 0.625))).unwrap();
    assert_eq!(added["op"], "edit_automation");
    assert_eq!(added["address"], "track:keys:pan");
    assert!((added["beat"].as_f64().unwrap() - 7.).abs() < 1e-5);
    assert!((added["value"].as_f64().unwrap() + 0.125).abs() < 1e-5);
}

#[test]
fn mixer_gain_link_focuses_the_existing_detached_curves_window() {
    let mut r = legacy();
    r.ctx.set_embed_viewports(false);
    r.studio.desktop.workspace.apply(Op::Detach(Panel::Curves));
    r.studio.desktop.workspace.windows[0].pinned = true;
    r.studio.focus = Some(Panel::Mixer);
    let mut frame = |events| {
        let mut out = r.ctx.run_ui(
            RawInput {
                focused: true,
                events,
                ..Default::default()
            },
            |ui| {
                let mut action = None;
                let doc = r.studio.doc.take().unwrap();
                assert!(
                    r.studio
                        .panel(ui, Panel::Mixer, &doc, &mut action)
                        .is_none()
                );
                if let Some(action) = action {
                    assert!(r.studio.execute(action, &doc, ui.ctx()).is_none());
                }
                r.studio.doc = Some(doc);
            },
        );
        out.textures_delta.clear();
        out
    };
    let out = frame(vec![]);
    let pos = out
        .shapes
        .iter()
        .find_map(|shape| match &shape.shape {
            Shape::Text(t) if t.galley.text() == "Gain curve" => {
                Some(t.pos + t.galley.rect.center().to_vec2())
            }
            _ => None,
        })
        .unwrap();
    frame(vec![Event::PointerMoved(pos), press(pos, true)]);
    let out = frame(vec![press(pos, false)]);
    assert_eq!(out.viewport_output.len(), 1);
    assert!(out.viewport_output.contains_key(&ViewportId::ROOT));
    assert_eq!(r.studio.focus, Some(Panel::Curves));
    assert_eq!(r.studio.desktop.workspace.windows.len(), 1);
    assert!(r.studio.desktop.workspace.windows[0].pinned);
    r.ctx.set_embed_viewports(true);
    r.studio.desktop.workspace.apply(Op::Return(Panel::Curves));
    r.studio
        .desktop
        .workspace
        .apply(Op::Maximize(Panel::Curves));
    r.settle();
    assert_eq!(
        r.click("Add point at playhead").unwrap()["address"],
        "track:keys:gain"
    );
}

#[test]
fn old_project_edits_original_ids_and_follows_track_changes_without_a_revision() {
    let mut r = legacy();
    assert!(
        r.labels
            .iter()
            .any(|(s, _)| s.contains("0.250 · Track points"))
    );
    assert_eq!(
        r.click("Hold value"),
        Some(
            json!({"op":"edit_automation","revision":3,"action":"update",
            "address":"track:keys:pan","point_id":"existing","curve":"hold"})
        )
    );
    r.studio.state.track = Some("other".into());
    r.studio.state.clip = None;
    r.settle();
    assert_eq!(
        r.click("Add point at playhead"),
        Some(json!({"op":"edit_automation","revision":3,"action":"add",
            "address":"track:other:pan","beat":3.,"value":-0.5}))
    );
    assert_eq!(
        r.click("Delete point"),
        Some(
            json!({"op":"edit_automation","revision":3,"action":"delete",
            "address":"track:other:pan","point_id":"existing"})
        )
    );
    r.click("Gain (dB)");
    r.settle();
    assert_eq!(
        r.click("Add point at playhead").unwrap()["address"],
        "track:other:gain"
    );
    assert!(r.studio.curves.lanes.is_empty());
    r.studio.state.track = None;
    r.settle();
    assert!(!r.labels.iter().any(|(s, _)| s == "Add point at playhead"));
}

#[test]
fn numeric_drags_commit_once_on_release_to_the_original_point() {
    for (label, field, original) in [("Beat", "beat", 2.), ("Value", "value", 0.25)] {
        let mut r = legacy();
        let before = r.selected_point.unwrap();
        let origin = r.labels.iter().rfind(|(s, _)| s == label).unwrap().1;
        let start = r
            .labels
            .iter()
            .filter(|(text, _)| text.parse::<f64>().ok() == Some(original))
            .map(|(_, pos)| *pos)
            .filter(|p| p.x > origin.x && (p.y - origin.y).abs() < 5.)
            .min_by(|a, b| a.x.total_cmp(&b.x))
            .unwrap_or_else(|| panic!("Missing {label} input: {:?}", r.labels));
        let end = start + vec2(30., 0.);
        assert!(
            r.frame(vec![Event::PointerMoved(start), press(start, true)])
                .is_none()
        );
        assert!(r.frame(vec![Event::PointerMoved(end)]).is_none());
        assert!(r.frame(vec![]).is_none());
        let displayed = |r: &Rig| {
            r.labels
                .iter()
                .find_map(|(s, pos)| {
                    (pos.distance(start) < 12.)
                        .then(|| s.parse::<f64>().ok())
                        .flatten()
                })
                .unwrap_or_else(|| panic!("Missing {label} input: {:?}", r.labels))
        };
        let dragged = displayed(&r);
        assert!(dragged > original);
        let edit = r.frame(vec![press(end, false)]).unwrap();
        assert_eq!(edit["op"], "edit_automation");
        assert_eq!(edit["address"], "track:keys:pan");
        assert_eq!(edit["action"], "update");
        assert_eq!(edit["point_id"], "existing");
        assert_eq!(edit[field], dragged);
        assert_eq!(displayed(&r), dragged);
        let ticket = crate::preview::dispatch(&r.ctx, Some(&edit)).unwrap();
        let mut destination = None;
        for _ in 0..12 {
            assert!(r.frame(vec![]).is_none());
            assert_eq!(displayed(&r), dragged);
            let pos = r.selected_point.unwrap();
            assert!(pos.distance(before) > 1.);
            assert_eq!(pos, *destination.get_or_insert(pos));
        }
        r.studio.state.track = Some("other".into());
        assert!(r.frame(vec![]).is_none());
        assert!(
            r.labels
                .iter()
                .any(|(label, _)| label.contains("-0.500 · Track points"))
        );
        assert_ne!(r.selected_point, destination);
        r.studio.state.track = Some("keys".into());
        assert!(r.frame(vec![]).is_none());
        assert_eq!(r.selected_point, destination);
        if field == "value" {
            crate::preview::reply(&r.ctx, ticket, &json!({"ok":false,"error":"Conflict"}));
        } else {
            let doc = r.studio.doc.as_mut().unwrap();
            doc.project.as_mut().unwrap().tracks[0].automation[0].beat = dragged;
            doc.revision += 1;
            crate::preview::document(&r.ctx, doc.revision);
        }
        assert!(r.frame(vec![]).is_none());
        assert_eq!(
            r.selected_point,
            if field == "beat" {
                destination
            } else {
                Some(before)
            }
        );
        assert_eq!(
            displayed(&r),
            if field == "beat" { dragged } else { original }
        );
    }
}

#[test]
fn shared_coverage_reports_the_winning_instance_but_edits_only_track_points() {
    let mut r = Rig::new();
    let doc = r.studio.doc.as_mut().unwrap();
    let project = doc.project.as_mut().unwrap();
    project.tracks[0]
        .automation
        .push(point(Parameter::Gain, -6.));
    let first = &mut project.curves.instances[0];
    first.start = 4.;
    first.length = 4.;
    let mut next = instance("next", "other", "track:keys:gain");
    next.start = 8.;
    next.length = 2.;
    project.curves.instances.push(next);
    project.curves.validate(project).unwrap();
    doc.revision += 1;
    r.settle();
    r.click("Track points");
    for (beat, expected) in [
        (1., "Base value"),
        (3., "Track points"),
        (4., "Shared curve shared · main"),
        (8., "Shared curve other · next"),
        (10., "Shared curve other · next"),
        (11., "Track points"),
    ] {
        r.studio.state.beat = beat;
        r.settle();
        assert!(
            r.labels
                .iter()
                .any(|(s, _)| s.starts_with("Effective at beat") && s.contains(expected)),
            "{beat} {:?}",
            r.labels
        );
    }
    r.studio.state.beat = 8.;
    r.settle();
    assert!(
        r.labels
            .iter()
            .any(|(s, _)| s.contains("override shaded beats"))
    );
    assert!(r.command(Action::CurveDetach).is_none());
    assert_eq!(
        r.click("Add point at playhead"),
        Some(
            json!({"op":"edit_automation","revision":4,"address":"track:keys:gain",
            "action":"add","beat":8.,"value":-90.})
        )
    );
    assert_eq!(r.click("Hold value").unwrap()["point_id"], "existing");
    r.click("Shared curves");
    r.settle();
    assert_eq!(r.studio.curves.focus, "next");
    assert!(
        r.labels
            .iter()
            .any(|(s, _)| s.contains("Editing source · other"))
    );
    assert_eq!(r.command(Action::CurveDetach).unwrap()["op"], "edit_curves");
}

#[test]
fn add_point_and_its_hint_follow_the_effective_mouse_binding() {
    let mut r = legacy();
    let click = |r: &mut Rig, button| {
        let pos = pos2(480., 320.);
        let event = |pressed| Event::PointerButton {
            pos,
            button,
            pressed,
            modifiers: Modifiers::NONE,
        };
        assert!(
            r.frame(vec![Event::PointerMoved(pos), event(true)])
                .is_none()
        );
        r.frame(vec![event(false)])
    };
    let hint = |r: &Rig| {
        crate::mouse::local_hint(
            &r.studio.desktop,
            &r.studio.extensions,
            &r.studio.views[0],
            crate::mouse::Target::Automation,
        )
    };
    assert!(click(&mut r, PointerButton::Primary).is_none());
    let add = click(&mut r, PointerButton::Primary).unwrap();
    assert_eq!(add["op"], "edit_automation");
    assert_eq!(add["address"], "track:keys:pan");
    r.studio.desktop.mouse_bindings = vec![Binding {
        key: "right".into(),
        command: "automation.add_point".into(),
        when: "panel == curves && mouseTarget == automation".into(),
        ..Default::default()
    }];
    r.settle();
    assert_eq!(hint(&r), "right");
    assert!(click(&mut r, PointerButton::Primary).is_none());
    assert_eq!(click(&mut r, PointerButton::Secondary), Some(add));
    r.studio.desktop.mouse_bindings.clear();
    assert_eq!(hint(&r), "");
    for button in [PointerButton::Primary, PointerButton::Secondary] {
        for _ in 0..2 {
            assert!(click(&mut r, button).is_none());
        }
    }
}
