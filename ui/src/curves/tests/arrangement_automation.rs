//! In-memory documents and egui input only. No engine or device access.
use super::*;
use crate::arrangement::tests::document;

fn reveal(r: &mut Rig, track: &str, parameter: &str) -> Result<(), String> {
    let doc = r.studio.doc.take().unwrap();
    let result = r.studio.show_automation(&doc, track, parameter);
    r.studio.doc = Some(doc);
    result
}

fn arrangement() -> Rig {
    let mut r = Rig::new();
    r.studio.desktop.workspace.apply(Op::Hide(Panel::Curves));
    r.studio
        .desktop
        .workspace
        .apply(Op::Show(Panel::Arrangement));
    r.studio
        .desktop
        .workspace
        .apply(Op::Maximize(Panel::Arrangement));
    r.studio.desktop.theme.base.row = 62.;
    r.settle();
    r
}

fn plot(r: &Rig, source: usize, lane: usize) -> Plot {
    let row = r
        .studio
        .canvas
        .automation
        .rows
        .iter()
        .find(|row| row.source == source)
        .unwrap();
    let top = row.top + (1 + 2 * lane) as f32 * row.height;
    row.ruler.plot(top + 8., top + 2. * row.height - 8., None)
}

#[test]
fn reveal_automation_is_local_idempotent_and_checks_ownership() {
    let mut r = arrangement();
    let before = serde_json::to_value(r.studio.doc.as_deref().unwrap()).unwrap();
    let selection = r.studio.state.track.clone();
    for _ in 0..2 {
        reveal(&mut r, "other", "track:other:gain").unwrap();
        reveal(&mut r, "other", "track:other:pan").unwrap();
        r.settle();
    }
    assert_eq!(r.studio.canvas.automation.count("other"), 2);
    assert_eq!(r.studio.canvas.automation.count("keys"), 0);
    assert!(reveal(&mut r, "keys", "track:other:pan").is_err());
    assert!(reveal(&mut r, "keys", "track:keys:mute").is_err());
    assert!(reveal(&mut r, "missing", "track:missing:gain").is_err());
    assert_eq!(r.studio.state.track, selection);
    assert_eq!(
        serde_json::to_value(r.studio.doc.as_deref().unwrap()).unwrap(),
        before
    );
    assert!(r.labels.iter().any(|(s, _)| s == "Gain · dB"));
    assert!(r.labels.iter().any(|(s, _)| s == "Pan · normalized"));
    assert!(r.click("▾ A").is_none());
    r.settle();
    assert_eq!(r.studio.canvas.automation.count("other"), 0);
    assert_eq!(r.studio.doc.as_ref().unwrap().revision, 3);
}

#[test]
fn track_automation_double_click_creates_only_the_clicked_parameter_on_release() {
    let mut r = arrangement();
    reveal(&mut r, "keys", "track:keys:gain").unwrap();
    reveal(&mut r, "keys", "track:keys:pan").unwrap();
    reveal(&mut r, "other", "track:other:pan").unwrap();
    r.settle();
    let pos = plot(&r, 1, 0).pos(4., 0.3);
    assert!(
        r.frame(vec![Event::PointerMoved(pos), press(pos, true)])
            .is_none()
    );
    assert!(r.frame(vec![press(pos, false)]).is_none());
    assert!(r.frame(vec![press(pos, true)]).is_none());
    let edit = r.frame(vec![press(pos, false)]).unwrap();
    let edited = r.edited(&edit);
    assert_eq!(edited.instances.len(), 4);
    let (i, source) = edited.active("track:other:pan", 4.).unwrap();
    assert_eq!(i.transform.from, -1.);
    assert_eq!(source.points.len(), 2);
    assert!((source.points[1].beat - 4.).abs() < 0.001);
    assert!((source.points[1].value - 0.3).abs() < 1e-5);
    assert_eq!(
        edited.sources[0],
        r.studio
            .doc
            .as_ref()
            .unwrap()
            .project
            .as_ref()
            .unwrap()
            .curves
            .sources[0]
    );
    // The first edit materializes the draft. Further shortcuts must address
    // that exact instance, even though the standalone editor has other lanes.
    let id = i.id.clone();
    let source = source.id.clone();
    let doc = r.studio.doc.as_mut().unwrap();
    doc.project.as_mut().unwrap().curves = edited;
    doc.revision += 1;
    crate::preview::document(&r.ctx, doc.revision);
    r.settle();
    assert!(r.studio.curves.draft.is_none());
    assert_eq!(r.studio.curves.focus, id);
    assert!(r.command(Action::CurveAll).is_none());
    let delete = r.command(Action::CurveDelete).unwrap();
    assert_eq!(delete["changes"].as_array().unwrap().len(), 1);
    assert_eq!(delete["changes"][0]["source"], source);
}

#[test]
fn first_track_automation_click_uses_the_lane_tool_for_the_whole_gesture() {
    let mut r = arrangement();
    reveal(&mut r, "other", "track:other:pan").unwrap();
    r.studio.canvas.tool = crate::arrangement::Tool::Draw;
    r.studio.desktop.mouse_bindings = vec![Binding {
        key: "left".into(),
        command: "automation.add_point".into(),
        when: "panel == curves && tool == select && mouseTarget == automation".into(),
        ..Default::default()
    }];
    r.settle();
    assert_eq!(r.studio.views[0]["tool"], "draw");
    let pos = plot(&r, 1, 0).pos(4., 0.3);
    r.start(pos);
    assert_eq!(r.studio.views[0]["panel"], "curves");
    assert_eq!(r.studio.views[0]["tool"], "select");
    let request = r.frame(vec![press(pos, false)]).unwrap();
    assert_eq!(r.studio.views[0]["tool"], "select");
    let edited = r.edited(&request);
    assert!(edited.active("track:other:pan", 4.).is_some());
    assert_eq!(r.studio.desktop.curves.tool, Tool::Pencil);
    assert_eq!(r.studio.canvas.tool, crate::arrangement::Tool::Draw);
}

#[test]
fn shared_target_requires_acknowledgement_and_never_adds_an_overlapping_layer() {
    let mut r = arrangement();
    reveal(&mut r, "keys", "track:keys:gain").unwrap();
    r.settle();
    assert_eq!(r.studio.curves.focus, "main");
    let pos = plot(&r, 0, 0).pos(4., 0.5);
    let next = pos + vec2(26., 6.);
    assert!(
        r.frame(vec![Event::PointerMoved(pos), press(pos, true)])
            .is_none()
    );
    assert!(
        r.frame(vec![Event::PointerMoved(next), press(next, false)])
            .is_none()
    );
    assert!(r.studio.curves.drag.is_none());
    assert!(r.click("Points").is_none());
    r.settle();
    assert!(r.click("Edit shared source").is_none());
    r.settle();
    r.start(pos);
    let request = r
        .frame(vec![Event::PointerMoved(next), press(next, false)])
        .unwrap();
    assert_eq!(request["changes"].as_array().unwrap().len(), 1);
    assert_eq!(request["changes"][0]["source"], "shared");
    let updated = r.edited(&request);
    assert_eq!(updated.instances.len(), 3);
    assert!(updated.sources[0].points[1].beat > 2.);
}

#[test]
fn track_automation_spans_follow_public_precedence_and_fill_only_gaps() {
    let (mut doc, _) = document();
    let p = doc.project.as_mut().unwrap();
    let address = "track:keys:gain";
    for (id, start) in [("right", 8.), ("left", 4.)] {
        let mut i = instance(id, id, address);
        i.start = start;
        i.length = 4.;
        p.curves.instances.push(i);
        p.curves.sources.push(CurveSource {
            id: id.into(),
            length: 4.,
            points: vec![edit::point("first".into(), 0., 0.5)],
        });
    }
    p.curves.validate(p).unwrap();
    let spans = tracks::target::segments(p, &p.tracks[0], address, None);
    let ranges: Vec<_> = spans
        .iter()
        .map(|s| (s.lane().i.start, s.lane().end()))
        .collect();
    assert_eq!(ranges, [(0., 4.), (4., 8.), (8., 12.), (12., 16.)]);
    assert_eq!(p.curves.active(address, 8.).unwrap().0.id, spans[2].id);
    assert_eq!(tracks::target::at(p, address, &spans, 8.), Some("right"));
    assert_eq!(tracks::target::at(p, address, &spans, 12.), Some("right"));
    assert_eq!(p.curves.instances.len(), 2);
}

#[test]
fn curve_point_tools_preserve_project_time_handles_ids_and_native_units() {
    let mut r = Rig::new();
    let doc = r.studio.doc.as_ref().unwrap();
    let project = doc.project.as_ref().unwrap();
    let lane = Lane::get(&project.curves, "main").unwrap();
    let settings = Settings::default();
    let editor = &mut r.studio.curves;
    editor.stage(&r.ctx, doc, Edit::Bend("b", 0.1), &settings);
    let preview = editor.preview.as_ref().unwrap();
    let bent = Lane::get(&preview.display.curves, "main").unwrap();
    assert_eq!(bent.s.points[1].curve, Interpolation::Bezier);
    let selected = Selection::from([("shared".into(), HashSet::from(["b".into(), "c".into()]))]);
    let copied = point_tools::copy(bent, &selected);
    assert_eq!(copied[1].beat, 4.);
    assert!(copied[0].handles.is_some());
    editor.stage(&r.ctx, doc, Edit::Paste(&copied, 10.), &settings);
    let next = editor.preview.as_ref().unwrap();
    let pasted = Lane::get(&next.display.curves, "main").unwrap();
    assert_eq!(pasted.s.points.len(), 6);
    assert_eq!(pasted.x(pasted.s.points[3].beat), 10.);
    assert_ne!(pasted.s.points[3].id, "b");
    assert!(pasted.s.points[3].handles.is_some());
    editor.stage(&r.ctx, doc, Edit::Exact("b", 5., -12.5), &settings);
    let next = editor.preview.as_ref().unwrap();
    let precise = Lane::get(&next.display.curves, "main").unwrap();
    assert_eq!(precise.s.points[1].id, "b");
    assert!((precise.native(precise.s.points[1].value) + 12.5).abs() < 1e-6);
    assert_eq!(lane.x(lane.s.points[1].beat), 4.);
}

#[test]
fn native_track_point_move_preserves_its_id_without_an_overlay() {
    let (mut doc, _) = document();
    let p = doc.project.as_mut().unwrap();
    p.tracks[0]
        .automation
        .push(velto_protocol::parameters::Point {
            id: "existing".into(),
            beat: 2.,
            parameter: velto_protocol::parameters::Parameter::Gain,
            value: -6.,
            curve: Default::default(),
        });
    let segments = tracks::target::segments(p, &p.tracks[0], "track:keys:gain", None);
    let mut editor = Editor::default();
    segments[0].focus(&mut editor);
    let ctx = Context::default();
    editor.stage(
        &ctx,
        &doc,
        Edit::Exact("existing", 3., -12.),
        &Settings::default(),
    );
    let request = editor.apply(&ctx, &doc).unwrap();
    assert_eq!(request["op"], "transaction");
    assert_eq!(request["edits"].as_array().unwrap().len(), 1);
    let edit = &request["edits"][0];
    assert_eq!(edit["op"], "edit_automation");
    assert_eq!(edit["action"], "update");
    assert_eq!(edit["point_id"], "existing");
    assert_eq!(edit["address"], "track:keys:gain");
    assert_eq!(edit["beat"], 3.);
    assert!((edit["value"].as_f64().unwrap() + 12.).abs() < 1e-6);
}

#[test]
fn track_automation_marquee_delete_bend_and_cancel_stay_on_the_pressed_instance() {
    let mut r = arrangement();
    let doc = r.studio.doc.as_mut().unwrap();
    let project = doc.project.as_mut().unwrap();
    project.curves.instances.remove(1);
    doc.revision += 1;
    reveal(&mut r, "keys", "track:keys:gain").unwrap();
    reveal(&mut r, "keys", "midi:keys:1:cc:11").unwrap();
    r.settle();
    let graph = plot(&r, 0, 0);
    let a = graph.pos(3.5, 0.3);
    let b = graph.pos(8.5, 0.9);
    r.start(a);
    assert!(
        r.frame(vec![Event::PointerMoved(b), press(b, false)])
            .is_none()
    );
    assert_eq!(r.studio.curves.selected["shared"].len(), 2);
    let command = r.command(Action::CurveDelete).unwrap();
    let edited = r.edited(&command);
    assert_eq!(edited.sources[0].points.len(), 2);
    assert_eq!(edited.sources[1].points.len(), 4);
    r.settle();
    let mid = graph.pos(6., 0.625);
    let end = mid - vec2(0., 9.);
    r.start(mid);
    let bend = r
        .frame(vec![Event::PointerMoved(end), press(end, false)])
        .unwrap();
    assert_eq!(
        r.edited(&bend).sources[0].points[1].curve,
        Interpolation::Bezier
    );
    r.settle();
    let knot = graph.pos(4., 0.5);
    r.start(knot);
    r.studio.doc.as_mut().unwrap().revision += 1;
    let other = plot(&r, 0, 1).pos(7., 0.3);
    assert!(
        r.frame(vec![Event::PointerMoved(other), press(other, false)])
            .is_none()
    );
    assert!(r.studio.curves.drag.is_none());
}

#[test]
fn automation_plugin_address_resolves_the_real_owner_and_reuses_project_data() {
    let mut rig = Rig::new();
    let doc = rig.studio.doc.as_mut().unwrap();
    let p = doc.project.as_mut().unwrap();
    p.tracks[1].inserts.push(velto_protocol::routing::Insert {
        id: "slot".into(),
        latency_frames: 0,
        device: Some(
            velto_protocol::plugins::PluginDevice::vst3(
                "rack".into(),
                &"1".repeat(32),
                None,
                false,
            )
            .unwrap(),
        ),
    });
    let address = "plugin:rack:vst3_42";
    p.curves
        .instances
        .push(instance("automated", "other", address));
    doc.revision += 1;
    assert!(reveal(&mut rig, "keys", address).is_err());
    assert!(reveal(&mut rig, "other", "plugin:rack:vst2_42").is_err());
    let error = reveal(&mut rig, "other", "plugin:rack:vst3_43").unwrap_err();
    assert!(error.contains("retry"));
    assert_eq!(rig.studio.canvas.automation.count("other"), 0);
    reveal(&mut rig, "other", address).unwrap();
    assert_eq!(rig.studio.curves.focus, "automated");
    assert_eq!(rig.studio.canvas.automation.count("other"), 1);
    assert_eq!(rig.studio.canvas.automation.count("keys"), 0);
    let doc = rig.studio.doc.as_ref().unwrap();
    assert_eq!(doc.revision, 4);
    assert_eq!(doc.project.as_ref().unwrap().curves.instances.len(), 4);
}

#[test]
fn native_track_shortcuts_keep_their_target_after_sync() {
    use velto_protocol::parameters::{Parameter, Point};
    let mut r = arrangement();
    let doc = r.studio.doc.as_mut().unwrap();
    let p = doc.project.as_mut().unwrap();
    // Leave a different track's independent curve first in the full editor.
    p.curves.instances.retain(|i| i.id == "independent");
    p.tracks[1].automation.push(Point {
        id: "native".into(),
        beat: 2.,
        parameter: Parameter::Pan,
        value: 0.,
        curve: Default::default(),
    });
    doc.revision += 1;
    r.studio.desktop.keys = [("j", Action::CurveAll), ("k", Action::CurveDelete)]
        .into_iter()
        .map(|(key, action)| Binding {
            key: key.into(),
            command: action.id().into(),
            when: "panel == curves".into(),
            ..Default::default()
        })
        .collect();
    reveal(&mut r, "other", "track:other:pan").unwrap();
    r.settle();
    let graph = plot(&r, 1, 0);
    r.start(graph.pos(2., 0.5));
    let end = graph.pos(3., 0.25);
    let update = r
        .frame(vec![Event::PointerMoved(end), press(end, false)])
        .unwrap();
    assert_eq!(update["edits"][0]["point_id"], "native");
    let doc = r.studio.doc.as_mut().unwrap();
    let point = &mut doc.project.as_mut().unwrap().tracks[1].automation[0];
    point.beat = update["edits"][0]["beat"].as_f64().unwrap();
    point.value = update["edits"][0]["value"].as_f64().unwrap();
    doc.revision += 1;
    crate::preview::document(&r.ctx, doc.revision);
    r.settle();
    assert!(r.frame(vec![key(Key::J)]).is_none());
    let delete = r.frame(vec![key(Key::K)]).unwrap();
    assert_eq!(
        delete,
        json!({"op":"transaction","revision":5,"edits":[{
            "op":"edit_automation","address":"track:other:pan","action":"delete","point_id":"native"
        }]})
    );
}

#[test]
fn track_shortcuts_stop_when_the_focused_instance_disappears_or_changes_target() {
    for rebind in [false, true] {
        let mut r = arrangement();
        let doc = r.studio.doc.as_mut().unwrap();
        doc.project.as_mut().unwrap().curves.instances.remove(1);
        doc.revision += 1;
        reveal(&mut r, "keys", "midi:keys:1:cc:11").unwrap();
        r.settle();
        let knot = plot(&r, 0, 0).pos(4., 0.5);
        r.start(knot);
        assert!(r.frame(vec![press(knot, false)]).is_none());
        assert_eq!(r.studio.curves.focus, "independent");
        let doc = r.studio.doc.as_mut().unwrap();
        let p = doc.project.as_mut().unwrap();
        if rebind {
            p.curves.instances[1].target = "midi:other:1:cc:11".into();
        } else {
            p.curves.instances.pop();
        }
        p.curves.validate(p).unwrap();
        doc.revision += 1;
        r.settle();
        assert!(r.command(Action::CurveAll).is_none());
        assert!(r.studio.curves.selected.is_empty());
        assert!(r.command(Action::CurveDelete).is_none());
        r.studio.desktop.workspace.apply(Op::Show(Panel::Curves));
        r.studio
            .desktop
            .workspace
            .apply(Op::Maximize(Panel::Curves));
        r.studio.focus = Some(Panel::Curves);
        r.settle();
        assert_eq!(r.studio.curves.focus, "main");
    }
}

#[test]
fn track_draft_does_not_follow_a_gap_shortened_by_a_new_instance() {
    let mut r = arrangement();
    reveal(&mut r, "other", "track:other:pan").unwrap();
    r.settle();
    let pos = plot(&r, 1, 0).pos(2., 0.25);
    r.start(pos);
    assert!(r.frame(vec![press(pos, false)]).is_none());
    assert!(r.studio.curves.draft.is_some());
    let doc = r.studio.doc.as_mut().unwrap();
    let p = doc.project.as_mut().unwrap();
    let mut bound = instance("late", "shared", "track:other:pan");
    bound.start = 8.;
    bound.length = 8.;
    p.curves.instances.push(bound);
    p.curves.validate(p).unwrap();
    doc.revision += 1;
    r.settle();
    assert!(r.studio.curves.draft.is_none());
    assert!(r.studio.curves.focus.is_empty());
    assert!(r.command(Action::CurveAll).is_none());
    assert!(r.studio.curves.selected.is_empty());
}
