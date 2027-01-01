//! Simulated desktop input, without an engine connection or a native window.
use super::*;
use crate::{actions::Binding, layout::Op, preferences::Desktop};

mod arrangement_automation;
mod handoff;
mod navigation;
mod track_automation;

fn instance(id: &str, source: &str, target: &str) -> CurveInstance {
    let domain = Target::parse(target).unwrap().domain();
    CurveInstance {
        chain: Vec::new(),
        note_id: None,
        link: None,
        id: id.into(),
        source: source.into(),
        start: 0.,
        length: 16.,
        target: target.into(),
        transform: CurveTransform {
            id: format!("map_{id}"),
            from: domain.min,
            to: domain.max,
        },
    }
}

fn setup() -> Studio {
    let (mut doc, state) = crate::arrangement::tests::document();
    let p = doc.project.as_mut().unwrap();
    for id in ["shared", "other"] {
        p.curves.sources.push(CurveSource {
            id: id.into(),
            length: 8.,
            points: vec![
                edit::point("a".into(), 0., 0.),
                edit::point("b".into(), 2., 0.5),
                edit::point("c".into(), 4., 0.75),
                edit::point("d".into(), 8., 1.),
            ],
        });
    }
    p.curves.instances = vec![
        instance("main", "shared", "track:keys:gain"),
        instance("linked", "shared", "track:keys:pan"),
        instance("independent", "other", "midi:keys:1:cc:11"),
    ];
    p.curves.validate(p).unwrap();
    let mut studio = Studio {
        doc: Some(Box::new(doc)),
        state,
        focus: Some(Panel::Curves),
        ..Default::default()
    };
    studio.desktop.workspace.apply(Op::Maximize(Panel::Curves));
    studio
}

fn press(pos: Pos2, pressed: bool) -> Event {
    Event::PointerButton {
        pos,
        pressed,
        button: PointerButton::Primary,
        modifiers: Modifiers::NONE,
    }
}

fn touch(id: u64, phase: TouchPhase, pos: Pos2, force: Option<f32>) -> Event {
    Event::Touch {
        device_id: TouchDeviceId(7),
        id: TouchId(id),
        phase,
        pos,
        force,
    }
}

#[test]
fn pen_pressure_tracks_one_contact_and_fades_across_missing_samples() {
    let mut r = Rig::new();
    r.studio.desktop.curves.pressure = 0.8;
    let settings = serde_json::to_value(&r.studio.desktop.curves).unwrap();
    assert_eq!(
        serde_json::from_value::<Settings>(settings)
            .unwrap()
            .pressure,
        0.8
    );
    let rect = r.bounds();
    let pos = |x| rect.lerp_inside(vec2(x, 0.75));
    assert!(
        r.frame(vec![
            touch(1, TouchPhase::Start, pos(0.125), Some(1.)),
            Event::PointerMoved(pos(0.125)),
            press(pos(0.125), true),
        ])
        .is_none()
    );
    assert!(
        r.frame(vec![
            touch(2, TouchPhase::Start, pos(0.25), Some(0.)),
            touch(2, TouchPhase::Cancel, pos(0.25), None),
            touch(1, TouchPhase::Move, pos(0.25), None),
            Event::PointerMoved(pos(0.25)),
            touch(1, TouchPhase::Move, pos(0.375), Some(f32::NAN)),
            Event::PointerMoved(pos(0.375)),
            touch(1, TouchPhase::Move, pos(0.5), Some(0.5)),
            Event::PointerMoved(pos(0.5)),
            touch(1, TouchPhase::Move, pos(0.5), Some(0.75)),
        ])
        .is_none()
    );
    let cmd = r
        .frame(vec![
            touch(1, TouchPhase::End, pos(0.5), Some(0.)),
            press(pos(0.5), false),
            Event::PointerGone,
        ])
        .unwrap();
    assert_eq!(cmd["changes"].as_array().unwrap().len(), 1);
    let curves = r.edited(&cmd);
    let source = curves.source("shared").unwrap();
    for (beat, expected) in [(1., 0.85), (2., 0.55), (3., 0.4), (4., 0.65)] {
        assert!(
            (source.at(beat, false).unwrap() - expected).abs() < 1e-5,
            "{beat}: {source:?}"
        );
    }
    assert!(r.frame(vec![]).is_none());
}

#[test]
fn pressure_is_opt_in_and_mouse_and_cancel_keep_their_semantics() {
    for (mix, force) in [(0., Some(1.)), (1., None)] {
        let mut r = Rig::new();
        r.studio.desktop.curves.pressure = mix;
        r.studio.desktop.curves.tool = Tool::Step;
        let rect = r.bounds();
        let pos = rect.lerp_inside(vec2(0.125, 0.75));
        let start = || {
            let mut events = vec![Event::PointerMoved(pos), press(pos, true)];
            if force.is_some() {
                events.insert(0, touch(1, TouchPhase::Start, pos, force));
            }
            events
        };
        assert!(r.frame(start()).is_none());
        let cmd = r.frame(vec![press(pos, false)]).unwrap();
        let curves = r.edited(&cmd);
        let source = curves.source("shared").unwrap();
        assert!((source.at(1., false).unwrap() - 0.25).abs() < 1e-5);
        assert_eq!(source.points[1].curve, Interpolation::Hold);
        assert!(r.frame(start()).is_none());
        let cancel = if force.is_some() {
            touch(1, TouchPhase::Cancel, pos, None)
        } else {
            Event::PointerGone
        };
        assert!(r.frame(vec![cancel, press(pos, false)]).is_none());
        assert!(r.studio.curves.drag.is_none() && r.studio.curves.preview.is_none());
    }
}

fn key(key: Key) -> Event {
    Event::Key {
        key,
        physical_key: Some(key),
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    }
}

#[derive(Default)]
struct Rig {
    ctx: Context,
    studio: Studio,
    knots: Vec<Pos2>,
    selected_knots: Vec<Pos2>,
    selected_point: Option<Pos2>,
    track_chart: Option<Rect>,
    labels: Vec<(String, Pos2)>,
    preview_bounds: Option<Rect>,
}

impl Rig {
    fn new() -> Self {
        let mut r = Rig {
            studio: setup(),
            ..Default::default()
        };
        r.settle();
        r
    }
    fn settle(&mut self) {
        for _ in 0..2 {
            assert!(self.frame(vec![]).is_none());
        }
    }
    fn frame(&mut self, events: Vec<Event>) -> Option<Value> {
        let mut cmd = None;
        let mut output = self.ctx.run_ui(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1250., 760.))),
                events,
                focused: true,
                ..Default::default()
            },
            |ui| {
                if let Some(out) = self.studio.draw(ui, 0) {
                    assert!(cmd.replace(out).is_none());
                }
            },
        );
        self.knots.clear();
        self.selected_knots.clear();
        self.selected_point = None;
        self.track_chart = None;
        self.labels.clear();
        self.preview_bounds = None;
        for clipped in &output.shapes {
            match &clipped.shape {
                Shape::Rect(r)
                    if r.fill == self.studio.desktop.theme.feedback().gamma_multiply(0.10) =>
                {
                    self.preview_bounds = Some(r.rect);
                }
                Shape::Circle(c)
                    if c.radius == self.studio.desktop.curves.radius + 2.
                        && (c.fill == self.studio.desktop.theme.feedback()
                            || self
                                .studio
                                .doc
                                .as_ref()
                                .is_some_and(|doc| doc.error.is_some())) =>
                {
                    self.selected_knots.push(c.center);
                }
                Shape::Circle(c)
                    if c.radius == self.studio.desktop.curves.radius + 1.5
                        && c.fill == self.studio.desktop.theme.text =>
                {
                    self.selected_point = Some(c.center);
                    self.track_chart = Some(clipped.clip_rect);
                }
                Shape::Circle(c)
                    if c.radius == self.studio.desktop.curves.radius
                        && c.fill == self.studio.desktop.theme.accent =>
                {
                    self.knots.push(c.center)
                }
                Shape::Text(t) => self.labels.push((
                    t.galley.text().into(),
                    t.pos + t.galley.rect.center().to_vec2(),
                )),
                _ => {}
            }
        }
        output.textures_delta.clear();
        cmd
    }
    fn click(&mut self, label: &str) -> Option<Value> {
        let pos = self
            .labels
            .iter()
            .find(|(s, point)| s == label && (s != "Edit" || point.y > 32.))
            .unwrap_or_else(|| panic!("Missing {label}: {:?}", self.labels))
            .1;
        self.frame(vec![Event::PointerMoved(pos)]);
        assert!(self.frame(vec![press(pos, true)]).is_none());
        self.frame(vec![press(pos, false)])
    }
    fn bounds(&self) -> Rect {
        assert_eq!(self.knots.len(), 4, "{:?}", self.labels);
        Rect::from_two_pos(self.knots[0], self.knots[3])
    }
    fn start(&mut self, pos: Pos2) {
        assert!(
            self.frame(vec![Event::PointerMoved(pos), press(pos, true)])
                .is_none()
        );
        assert!(
            self.studio.curves.drag.is_some(),
            "{}",
            self.studio.curves.message
        );
    }
    fn marquee_middle_knots(&mut self, padding: f32) {
        // The lower-left corner can land on the rising segment into b and start a bend.
        let bounds = Rect::from_two_pos(self.knots[1], self.knots[2]).expand(padding);
        self.start(bounds.left_top());
        let end = bounds.right_bottom();
        assert!(
            self.frame(vec![Event::PointerMoved(end), press(end, false)])
                .is_none()
        );
        assert_eq!(
            self.studio.curves.selected["shared"],
            HashSet::from(["b".into(), "c".into()])
        );
    }
    fn command(&mut self, action: Action) -> Option<Value> {
        self.studio.curves.command(
            &self.ctx,
            action,
            self.studio.doc.as_ref().unwrap(),
            &mut self.studio.desktop.curves,
        )
    }
    fn edited(&self, cmd: &Value) -> Curves {
        let doc = self.studio.doc.as_ref().unwrap();
        assert_eq!(cmd["op"], "edit_curves");
        assert_eq!(cmd["revision"], doc.revision);
        let p = doc.project.as_ref().unwrap();
        p.curves
            .edited(p, serde_json::from_value(cmd["changes"].clone()).unwrap())
            .unwrap()
    }
}

#[test]
fn stroke_tint_tracks_the_brush_span_and_disappears_when_cancelled() {
    let mut r = Rig::new();
    r.studio.desktop.theme.base.canvas.feedback = Some(Color32::from_rgb(123, 84, 191));
    let rect = r.bounds();
    let a = rect.lerp_inside(vec2(0.3, 0.45));
    let b = rect.lerp_inside(vec2(0.7, 0.55));
    r.start(a);
    assert!(r.frame(vec![Event::PointerMoved(b)]).is_none());
    let band = r.preview_bounds.expect("Missing stroke range");
    assert!((band.left() - a.x).abs() < 0.1 && (band.right() - b.x).abs() < 0.1);
    assert!(
        r.labels
            .iter()
            .any(|(l, _)| l.contains("11.200") && l.contains("dB"))
    );
    assert!(r.command(Action::CurveCancel).is_none());
    assert!(r.frame(vec![press(b, false)]).is_none());
    assert!(r.preview_bounds.is_none());
}

#[test]
fn long_pencil_stroke_commits_all_samples_once_per_source() {
    let mut r = Rig::new();
    r.studio.curves.multi = true;
    r.studio
        .curves
        .lanes
        .extend(["linked".into(), "independent".into()]);
    r.studio.desktop.curves.overlay = true;
    r.settle();
    let rect = r.bounds();
    let pos = |i: usize| {
        rect.lerp_inside(vec2(
            0.1 + i as f32 / 2000.,
            if i % 2 == 0 { 0.1 } else { 0.9 },
        ))
    };
    r.start(pos(0));
    assert!(
        r.frame((1..1500).map(|n| Event::PointerMoved(pos(n))).collect())
            .is_none()
    );
    let cmd = r.frame(vec![press(pos(1500), false)]).unwrap();
    assert_eq!(cmd["changes"].as_array().unwrap().len(), 2);
    let curves = r.edited(&cmd);
    for source in &curves.sources {
        assert_eq!(source.points.len(), 1503);
        assert_eq!(source.points[0].id, "a");
        assert_eq!(source.points.last().unwrap().id, "d");
    }
    assert!(r.frame(vec![]).is_none());
}

#[test]
fn chord_cancels_before_release_and_removed_keys_stay_removed() {
    let mut r = Rig::new();
    let rect = r.bounds();
    r.studio.desktop.keys = vec![Binding {
        key: "j k".into(),
        command: Action::CurveCancel.id().into(),
        when: "panel == curves".into(),
        ..Default::default()
    }];
    r.start(rect.center());
    assert_eq!(r.studio.extensions.hints.action(Action::CurveCancel), "j k");
    assert!(r.frame(vec![key(Key::J)]).is_none());
    assert!(
        r.frame(vec![key(Key::K), press(rect.center(), false)])
            .is_none()
    );
    assert!(r.studio.curves.drag.is_none() && r.studio.curves.preview.is_none());
    r.studio.desktop.keys.clear();
    r.studio.desktop = Desktop::load(serde_json::to_value(&r.studio.desktop).unwrap()).unwrap();
    r.settle();
    assert_eq!(r.studio.extensions.hints.action(Action::CurveCancel), "");
    assert!(r.studio.desktop.keys.is_empty());
    r.start(rect.center());
    assert!(r.frame(vec![Event::WindowFocused(false)]).is_none());
    assert!(r.frame(vec![press(rect.center(), false)]).is_none());
    r.start(rect.center());
    r.studio.doc.as_mut().unwrap().revision += 1;
    assert!(r.frame(vec![press(rect.center(), false)]).is_none());
}

#[test]
fn select_marquee_moves_multiple_knots_without_changing_ids() {
    let mut r = Rig::new();
    r.command(Action::CurveSelect);
    let b = r.knots[1];
    r.marquee_middle_knots(18.);
    r.start(b);
    let cmd = r.frame(vec![press(b + vec2(50., 20.), false)]).unwrap();
    let curves = r.edited(&cmd);
    let knots = &curves.sources[0].points;
    assert_eq!(knots[1].id, "b");
    assert_eq!(knots[2].id, "c");
    assert!(knots[1].beat > 2. && knots[1].value < 0.5);
    assert!((knots[2].beat - knots[1].beat - 2.).abs() < 1e-6);
}

#[test]
fn select_drag_on_a_segment_bends_it_without_moving_the_knots() {
    let mut r = Rig::new();
    r.command(Action::CurveSelect);
    let start = r.knots[1].lerp(r.knots[2], 0.5);
    let end = start - vec2(0., 18.);
    r.start(start);
    assert!(r.frame(vec![Event::PointerMoved(end)]).is_none());
    let cmd = r.frame(vec![press(end, false)]).unwrap();
    let curves = r.edited(&cmd);
    let points = &curves.source("shared").unwrap().points;
    assert_eq!(points[1].curve, Interpolation::Bezier);
    assert!(points[1].handles.is_some());
    assert_eq!(
        (points[1].id.as_str(), points[1].beat, points[1].value),
        ("b", 2., 0.5)
    );
    assert_eq!(
        (points[2].id.as_str(), points[2].beat, points[2].value),
        ("c", 4., 0.75)
    );
    assert!(r.studio.curves.selected.is_empty());
}

#[test]
fn mpe_menu_creates_one_private_lane_and_reopens_it_without_an_edit() {
    // Drive the real menu without starting a desktop or polling its services.
    for (label, control, neutral) in [
        ("Pitch bend", "pitch_bend", 0.),
        ("Note pressure", "channel_pressure", 0.),
        ("Slide (CC 74)", "cc:74", 64.),
    ] {
        let ctx = Context::default();
        let mut editor = Editor::default();
        let (mut doc, status) = crate::arrangement::tests::document();
        let track = &mut doc.project.as_mut().unwrap().tracks[0];
        track.midi_channel = Some(6);
        track.clips[0].notes[1].start = 0.;
        let click = |editor: &mut Editor, doc: &Document, label: &str| {
            let mut frame = |events: Vec<Event>| {
                let mut command = None;
                let mut out = ctx.run_ui(
                    RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1250., 760.))),
                        focused: true,
                        events,
                        ..Default::default()
                    },
                    |ui| {
                        ui.horizontal(|ui| {
                            command = editor.binding_menu(ui, doc, &status, false, false);
                        });
                    },
                );
                out.textures_delta.clear();
                let pos = out.shapes.iter().find_map(|shape| match &shape.shape {
                    Shape::Text(t) if t.galley.text() == label => {
                        Some(t.pos + t.galley.rect.center().to_vec2())
                    }
                    _ => None,
                });
                (command, pos)
            };
            assert!(frame(vec![]).0.is_none());
            let pos = frame(vec![]).1.unwrap_or_else(|| panic!("Missing {label}"));
            assert!(frame(vec![Event::PointerMoved(pos)]).0.is_none());
            assert!(frame(vec![press(pos, true)]).0.is_none());
            frame(vec![press(pos, false)]).0
        };
        let open = |editor: &mut Editor, doc: &Document| {
            assert!(click(editor, doc, "+ Target").is_none());
            assert!(click(editor, doc, "Note expression (MPE)").is_none());
        };
        editor.refresh(&doc, &status);
        open(&mut editor, &doc);
        let cmd = click(&mut editor, &doc, &format!("+ {label}")).unwrap();
        assert_eq!(cmd["op"], "edit_curves");
        assert_eq!(cmd["revision"], doc.revision);
        assert_eq!(cmd["changes"].as_array().unwrap().len(), 2);
        let p = doc.project.as_ref().unwrap();
        let curves = p
            .curves
            .edited(p, serde_json::from_value(cmd["changes"].clone()).unwrap())
            .unwrap();
        let lane = curves.instances.last().unwrap();
        let id = lane.id.clone();
        let address = format!("midi:keys:6:{control}");
        assert_eq!(lane.target, address);
        assert_eq!(lane.note_id.as_deref(), Some("note-0"));
        assert_eq!((lane.start, lane.length), (4., 0.5));
        assert_eq!(
            curves.at_for_note(&address, 4., Some("note-0")),
            Some(neutral)
        );
        assert_eq!(curves.at_for_note(&address, 4., Some("note-1")), None);
        assert_eq!(curves.at(&address, 4.), None);
        doc.project.as_mut().unwrap().curves = curves;
        doc.revision += 1;
        editor.refresh(&doc, &status);
        assert_eq!(editor.focus, id);
        editor.focus_lane("");
        editor.multi = true;
        open(&mut editor, &doc);
        assert!(click(&mut editor, &doc, label).is_none());
        assert_eq!(editor.focus, id);
        assert!(!editor.multi);
    }
}

#[test]
fn mpe_addresses_follow_the_part_channel_over_the_track_default() {
    use velto_protocol::plugins::InstrumentPart;
    let (doc, _) = crate::arrangement::tests::document();
    let mut p = doc.project.unwrap();
    p.tracks[0].midi_channel = Some(13);
    p.instrument_parts.push(InstrumentPart {
        id: "part".into(),
        track: "keys".into(),
        instance: "rack".into(),
        name: "Keys".into(),
        midi_channel: 6,
        output: 1,
        mixer_insert: None,
    });
    assert_eq!(
        NoteAxis::ALL.map(|axis| axis.address(&p, &p.tracks[0])),
        [
            "midi:keys:6:pitch_bend",
            "midi:keys:6:channel_pressure",
            "midi:keys:6:cc:74",
        ]
    );
}

#[test]
fn binding_flow_creates_a_lane_then_detaches_without_changing_instance_identity() {
    let mut r = Rig::new();
    let doc = r.studio.doc.as_mut().unwrap();
    doc.project.as_mut().unwrap().curves = Curves::default();
    doc.revision += 1;
    r.settle();
    r.click("+ Target");
    r.settle();
    let cmd = r.click("Create lane").unwrap();
    let curves = r.edited(&cmd);
    assert_eq!(curves.instances.len(), 1);
    assert_eq!(curves.sources.len(), 1);
    let lane = &curves.instances[0];
    assert_eq!(lane.target, "track:keys:gain");
    assert_eq!(lane.start, 4.);
    let doc = r.studio.doc.as_mut().unwrap();
    doc.project.as_mut().unwrap().curves = curves.clone();
    doc.revision += 1;
    r.settle();
    let cmd = r.command(Action::CurveDetach).unwrap();
    let detached = r.edited(&cmd);
    assert_eq!(detached.instances[0].id, lane.id);
    assert_eq!(detached.instances[0].transform.id, lane.transform.id);
    assert_ne!(detached.instances[0].source, lane.source);
}

#[test]
fn chain_menu_bakes_draft_and_preserves_shared_input() {
    let mut r = Rig::new();
    let doc = r.studio.doc.as_mut().unwrap();
    doc.project.as_mut().unwrap().curves.instances[0].chain = vec![CurveStage {
        id: "flip".into(),
        enabled: true,
        effect: CurveEffect::Invert,
    }];
    doc.revision += 1;
    r.settle();
    r.click("Chain");
    r.settle();
    r.click("Invert");
    r.settle();
    let cmd = r.click("Bake").unwrap();
    assert_eq!(cmd["changes"][0]["action"], "set_chain");
    assert_eq!(cmd["changes"][1]["action"], "bake");
    let c = r.edited(&cmd);
    assert!(c.instances[0].chain.is_empty());
    assert_ne!(c.instances[0].source, "shared");
    assert_eq!(c.instances[1].source, "shared");
    assert_eq!(c.at("track:keys:gain", 0.), Some(-90.));

    // Simulate undo. The old source is no longer visible in the document.
    r.studio.doc.as_mut().unwrap().revision += 2;
    r.settle();
    r.click("Chain");
    r.settle();
    let again = r.click("Bake").unwrap();
    let next = r.edited(&again);
    assert_ne!(next.instances[0].source, c.instances[0].source);
    assert_eq!(next.instances[1].source, "shared");
}

#[test]
fn stroke_keeps_midi_order_and_instance_stages_at_reused_knots() {
    let mut r = Rig::new();
    let doc = r.studio.doc.as_mut().unwrap();
    let p = doc.project.as_mut().unwrap();
    p.curves.sources[1].points[1].midi = Some(MidiSequence {
        order: 7,
        before: vec![(2, 0.1), (4, 0.9)],
    });
    p.curves.instances[2].chain.push(CurveStage {
        id: "flip".into(),
        enabled: true,
        effect: CurveEffect::Invert,
    });
    let stroke = [Sample {
        beat: 4.,
        value: 0.25,
    }];
    for mode in [BrushMode::Replace, BrushMode::Multiply] {
        let batch = Batch::build(
            p,
            [Lane::get(&p.curves, "independent")],
            &Selection::default(),
            Edit::Draw(Tool::Pencil, &stroke),
            &Settings {
                mode,
                ..Default::default()
            },
            None,
        )
        .unwrap();
        let after = p.curves.edited(p, batch.changes).unwrap();
        let knot = &after.sources[1].points[1];
        assert_ne!(knot.value, 0.5);
        assert_eq!(knot.midi, p.curves.sources[1].points[1].midi);
        assert_eq!(after.instances[2].chain, p.curves.instances[2].chain);
    }
}

#[test]
fn brush_modes_commit_one_batch_per_distinct_input() {
    let mut r = Rig::new();
    r.studio.curves.multi = true;
    r.studio
        .curves
        .lanes
        .extend(["linked".into(), "independent".into()]);
    let settings = &mut r.studio.desktop.curves;
    settings.mode = BrushMode::Multiply;
    settings.mix = 0.25;
    settings.tool = Tool::Line;
    let restored = Desktop::load(serde_json::to_value(&r.studio.desktop).unwrap()).unwrap();
    assert!(restored.curves.mode == BrushMode::Multiply);
    assert_eq!(restored.curves.mix, 0.25);
    let doc = r.studio.doc.as_ref().unwrap();
    let p = doc.project.as_ref().unwrap();
    let stroke = [
        Sample {
            beat: 0.,
            value: 0.5,
        },
        Sample {
            beat: 16.,
            value: 0.5,
        },
    ];
    let b = Batch::build(
        p,
        r.studio
            .curves
            .targets()
            .iter()
            .map(|id| Lane::get(&p.curves, id)),
        &Selection::default(),
        Edit::Draw(Tool::Line, &stroke),
        &r.studio.desktop.curves,
        None,
    )
    .unwrap();
    assert_eq!(b.changes.len(), 2);
    let c = r.edited(&edit_request(doc, doc.revision, b.changes).unwrap());
    assert_eq!(c.sources[0].points[1].id, "b");
    assert!((c.sources[0].points[1].value - 0.25).abs() < 1e-8);
    assert!((c.sources[1].points[1].value - 0.25).abs() < 0.01);
}

#[test]
fn cc_dividers_follow_instances_across_reload_reordering_and_overlay() {
    let mut r = Rig::new();
    let p = r.studio.doc.as_mut().unwrap().project.as_mut().unwrap();
    p.id_persisted = true;
    p.curves.instances = vec![
        instance("main", "shared", "midi:keys:1:cc:1"),
        instance("linked", "shared", "midi:keys:1:cc:11"),
    ];
    p.curves.validate(p).unwrap();
    r.studio.curves.lanes.push("linked".into());
    r.settle();

    // Both CCs share their shape, but each separator owns one instance.
    let resize = |r: &mut Rig, amount: f32| {
        let rect = r.bounds();
        let grip = rect.center_bottom() + vec2(0., 10.);
        let moved = grip - vec2(0., amount);
        assert!(
            r.frame(vec![Event::PointerMoved(grip), press(grip, true)])
                .is_none()
        );
        assert!(r.frame(vec![Event::PointerMoved(moved)]).is_none());
        assert!(r.studio.curves.drag.is_none());
        assert!((r.bounds().height() - rect.height() + amount).abs() < 0.1);
        assert!(r.frame(vec![press(moved, false)]).is_none());
        r.settle();
        r.bounds().height()
    };
    let first = resize(&mut r, 45.);
    r.studio.curves.focus_lane("linked");
    r.settle();
    let second = resize(&mut r, 90.);
    assert!((first - second - 45.).abs() < 0.1);
    let desktop = Desktop::load(serde_json::to_value(&r.studio.desktop).unwrap()).unwrap();
    assert_eq!(desktop.curves.lane_heights["example"].len(), 2);
    r.studio.desktop = desktop;
    r.studio.curves.lanes.reverse();
    r.settle();
    assert_eq!(r.bounds().height(), second);
    r.studio.desktop.curves.overlay = true;
    r.studio.curves.focus_lane("main");
    r.settle();
    assert_eq!(r.bounds().height(), first);
    let grip = r.bounds().center_bottom() + vec2(0., 10.);
    for _ in 0..2 {
        assert!(
            r.frame(vec![Event::PointerMoved(grip), press(grip, true)])
                .is_none()
        );
        assert!(r.frame(vec![press(grip, false)]).is_none());
    }
    let saved = &r.studio.desktop.curves.lane_heights["example"];
    assert!(saved.contains_key("linked") && !saved.contains_key("main"));
}

#[test]
fn restart_retains_detached_pinned_curves_style_and_embedded_choices() {
    let mut r = Rig::new();
    r.studio.desktop.workspace.apply(Op::Detach(Panel::Curves));
    let w = &mut r.studio.desktop.workspace.windows[0];
    w.pos = Some(pos2(50., 100.));
    w.size = vec2(740., 330.);
    w.pinned = true;
    r.studio.desktop.curves.piano = true;
    let mut saved = serde_json::to_value(&r.studio.desktop).unwrap();
    saved["curves"]["arrangement"] = json!(true);
    let cleaned = Desktop::load(saved).unwrap();
    let settings = serde_json::to_value(&cleaned).unwrap();
    assert!(settings["curves"].get("arrangement").is_none());
    assert_eq!(settings["curves"]["piano"], true);
    r.studio.desktop.curves.spacing = 2.;
    r.studio.desktop.curves.grid.live = [true, false];
    let restored = Desktop::load(serde_json::to_value(&r.studio.desktop).unwrap()).unwrap();
    assert!(restored == r.studio.desktop);
    r.studio = setup();
    r.studio.desktop = restored;
    r.studio.desktop.workspace.apply(Op::Return(Panel::Curves));
    assert!(r.studio.desktop.workspace.active(Panel::Curves));
    r.settle();
    assert!(r.labels.iter().any(|(label, _)| label == "+ Target"));
}

fn open_arrangement_ruler(r: &mut Rig) {
    let y = r.labels.iter().find(|(s, _)| s == "Clear M/S").unwrap().1.y;
    let ruler = r.studio.canvas.curve_ruler.unwrap();
    assert!(!r.labels.iter().any(|(s, p)| {
        (s == "Curves" || s == "Routing") && p.x < ruler.left && (p.y - y).abs() < 12.
    }));
    let pos = pos2(ruler.left + 80., y);
    for pressed in [true, false] {
        assert!(
            r.frame(vec![
                Event::PointerMoved(pos),
                Event::PointerButton {
                    pos,
                    button: PointerButton::Secondary,
                    pressed,
                    modifiers: Modifiers::NONE,
                },
            ])
            .is_none()
        );
    }
    r.settle();
    assert!(!r.labels.iter().any(|(s, _)| s == "Routing"));
}

#[test]
fn arrangement_menu_omits_curve_and_routing_controls_when_curves_are_disabled() {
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
    r.studio.desktop.workspace.disabled.push(Panel::Curves);
    r.studio.focus = Some(Panel::Arrangement);
    r.settle();
    open_arrangement_ruler(&mut r);
    assert!(
        !r.labels
            .iter()
            .any(|(s, _)| s == "Curves" || s == "+ Target")
    );
}

#[test]
fn piano_uses_its_own_project_beat_window() {
    let host = Panel::Piano;
    let mut r = Rig::new();
    let view = &mut r.studio.curves.viewport;
    view.time.visible = 2.;
    view.time.offset = 12.;
    view.values.visible = 0.1;
    view.values.offset = 0.7;
    let standalone = *view;
    r.studio.desktop.workspace.apply(Op::Hide(Panel::Curves));
    r.studio.desktop.workspace.apply(Op::Show(host));
    r.studio.desktop.workspace.apply(Op::Maximize(host));
    r.studio.focus = Some(host);
    r.settle();
    assert!(r.click("Curves").is_none());
    r.settle();
    assert!(r.studio.desktop.curves.piano);
    assert!(r.labels.iter().any(|(s, _)| s == "+ Target"));
    let top = r.labels.iter().find(|(s, _)| s == "+ Target").unwrap().1.y;
    let first = *r.knots.iter().find(|p| p.y > top).unwrap();
    let p = first + vec2(42., -30.);
    r.start(p);
    assert_eq!(r.studio.curves.embedded_host(&r.ctx), Some(host));
    assert_eq!(r.studio.views[0]["panel"], "curves");
    assert_eq!(r.studio.views[0]["tool"], "pencil");
    let cmd = r.frame(vec![press(p, false)]).unwrap();
    assert_eq!(r.studio.views[0]["tool"], "pencil");
    assert_eq!(r.studio.curves.viewport, standalone);
    let curves = r.edited(&cmd);
    let new = curves.sources[0]
        .points
        .iter()
        .find(|p| p.id.starts_with("knot"))
        .unwrap();
    assert!(new.beat > 2. && new.beat < 4.);
    assert_eq!(r.studio.views[0]["panel"], "curves");
}

#[test]
fn time_snap_live_curves_share_the_ruler_and_keep_y_and_post_independent() {
    let (mut doc, _) = crate::arrangement::tests::document();
    let project = doc.project.as_mut().unwrap();
    project.curves.sources.push(CurveSource {
        id: "shape".into(),
        length: 8.,
        points: vec![edit::point("a".into(), 0., 0.)],
    });
    project
        .curves
        .instances
        .push(instance("main", "shape", "track:keys:gain"));
    let lane = Lane::get(&project.curves, "main").unwrap();
    let mut grid = GridOptions::default();
    grid.live = [true, true];
    let project = &*project;
    let preview = |grid: &GridOptions, mode, x, reference| {
        let p = q::Point {
            id: "x".into(),
            x,
            y: -6.4,
        };
        let time = TimeSnap {
            mode,
            step: 0.5,
            origin: 0.08,
            points_per_beat: 100.,
        };
        let result = grid
            .snap(project, lane, vec![p], true, Some(time), reference)
            .unwrap();
        (result.points[0].x, result.points[0].y)
    };
    assert_eq!(preview(&grid, SnapMode::Grid, 1.28, None), (1.08, -6.));
    assert_eq!(
        preview(&grid, SnapMode::Relative, 1.69, Some(1.21)),
        (1.71, -6.)
    );
    assert_eq!(preview(&grid, SnapMode::Magnetic, 1.09, None), (1.08, -6.));
    assert_eq!(preview(&grid, SnapMode::Magnetic, 1.2, None), (1.2, -6.));
    assert_eq!(
        preview(&grid, SnapMode::Continuous, 1.09, None),
        (1.09, -6.)
    );
    grid.follow_timeline = false;
    assert_eq!(preview(&grid, SnapMode::Magnetic, 1.04, None), (1., -6.));
    assert_eq!(preview(&grid, SnapMode::Magnetic, 1.09, None), (1.09, -6.));
    grid.live[0] = false;
    assert_eq!(preview(&grid, SnapMode::Grid, 1.04, None), (1.04, -6.));
    let p = q::Point {
        id: "x".into(),
        x: 1.04,
        y: -6.4,
    };
    let result = grid
        .snap(project, lane, vec![p], false, None, None)
        .unwrap();
    assert_eq!((result.points[0].x, result.points[0].y), (1., -6.4));
}

#[test]
fn live_and_post_axes_are_independent_in_native_units() {
    let r = Rig::new();
    let project = r.studio.doc.as_ref().unwrap().project.as_ref().unwrap();
    let lane = Lane::get(&project.curves, "main").unwrap();
    for live in [false, true] {
        for axes in [[false, false], [true, false], [false, true], [true, true]] {
            let mut grid = GridOptions::default();
            if live {
                grid.live = axes;
            } else {
                grid.post = axes;
            }
            let p = q::Point {
                id: "x".into(),
                x: 1.08,
                y: -6.4,
            };
            let result = grid.snap(project, lane, vec![p], live, None, None).unwrap();
            assert_eq!(result.points[0].x, if axes[0] { 1. } else { 1.08 });
            assert_eq!(result.points[0].y, if axes[1] { -6. } else { -6.4 });
        }
    }
}

#[test]
fn staircase_resampling_and_quantization_have_separate_previews() {
    let mut r = Rig::new();
    assert!(r.command(Action::CurveStaircase).is_none());
    assert!(r.studio.curves.preview.is_some());
    r.command(Action::CurveCancel);
    assert!(r.command(Action::CurveApply).is_none());
    r.command(Action::CurveStaircase);
    let cmd = r.command(Action::CurveApply).unwrap();
    let c = r.edited(&cmd);
    assert_eq!(c.sources[0].points.len(), 4);
    assert!(
        c.sources[0]
            .points
            .iter()
            .all(|p| p.curve == Interpolation::Hold)
    );
    // These independent operations preview the same unchanged document.
    assert!(crate::preview::dispatch(&r.ctx, None).is_none());
    r.command(Action::CurveResample);
    let cmd = r.command(Action::CurveApply).unwrap();
    let c = r.edited(&cmd);
    assert_eq!(c.sources[0].points.len(), 65);
    assert_eq!(c.sources[0].points[16].id, "b");
    assert!(crate::preview::dispatch(&r.ctx, None).is_none());
    r.studio.desktop.curves.grid.interval = q::Interval::Beats { step: 8. };
    r.studio.desktop.curves.grid.merge = q::Merge::Average;
    r.command(Action::CurveQuantize);
    assert_eq!(r.studio.curves.preview.as_ref().unwrap().batch.conflicts, 1);
    let cmd = r.command(Action::CurveApply).unwrap();
    let c = r.edited(&cmd);
    assert_eq!(c.sources[0].points.len(), 3);
    assert_eq!(c.sources[0].points[0].id, "b");
    assert_eq!(c.sources[0].points[0].value, 0.25);
    assert!(crate::preview::dispatch(&r.ctx, None).is_none());
    r.command(Action::CurveResample);
    r.studio.doc.as_mut().unwrap().revision += 1;
    assert!(r.command(Action::CurveApply).is_none());
    assert!(!r.studio.curves.message.is_empty());
}

#[test]
fn brushes_and_picker_use_the_same_graph_and_release_boundary() {
    let mut r = Rig::new();
    let rect = r.bounds();
    let a = rect.lerp_inside(vec2(0.125, 0.25));
    let b = rect.lerp_inside(vec2(0.875, 0.75));
    for (action, shape) in [
        (Action::CurveLine, Interpolation::Linear),
        (Action::CurveStep, Interpolation::Hold),
        (Action::CurveBezier, Interpolation::Bezier),
    ] {
        r.command(action);
        r.start(a);
        assert!(r.frame(vec![Event::PointerMoved(rect.center())]).is_none());
        let cmd = r.frame(vec![press(b, false)]).unwrap();
        let c = r.edited(&cmd);
        let points = &c.sources[0].points;
        assert_eq!(points[1].curve, shape);
        assert_eq!(points[1].handles.is_some(), shape == Interpolation::Bezier);
        assert_eq!(
            points.len(),
            if shape == Interpolation::Hold { 5 } else { 4 }
        );
        r.settle();
    }
    r.command(Action::CurvePick);
    let at = rect.lerp_inside(vec2(0.25, 0.12));
    assert!(
        r.frame(vec![Event::PointerMoved(at), press(at, true)])
            .is_none()
    );
    assert!(r.frame(vec![press(at, false)]).is_none());
    assert!((r.studio.curves.picked.unwrap().value - 0.5).abs() < 1e-5);
    for action in [Action::CurveSmooth, Action::CurveErase] {
        r.command(action);
        r.start(at);
        let cmd = r.frame(vec![press(at, false)]).unwrap();
        let c = r.edited(&cmd);
        if action == Action::CurveErase {
            assert_eq!(c.sources[0].points.len(), 3);
        } else {
            assert!(c.sources[0].points[1].value < 0.5);
        }
        r.settle();
    }
}

#[test]
fn invalid_or_oversized_edits_never_submit_a_partial_batch() {
    let mut r = Rig::new();
    let rect = r.bounds();
    r.start(rect.center());
    let events = (0..MAX_POINTS)
        .map(|n| Event::PointerMoved(rect.lerp_inside(vec2(n as f32 / MAX_POINTS as f32, 0.4))))
        .collect();
    assert!(r.frame(events).is_none());
    assert!(r.studio.curves.message.contains("20,000"));
    assert!(r.frame(vec![press(rect.center(), false)]).is_none());
    let doc = r.studio.doc.as_ref().unwrap();
    let changes = vec![
        CurveChange::DeleteInstance { id: "main".into() },
        CurveChange::DeleteSource {
            id: "shared".into(),
        },
    ];
    assert!(edit_request(doc, doc.revision, changes).is_err());
    assert_eq!(doc.project.as_ref().unwrap().curves.instances.len(), 3);
}

#[test]
fn off_grid_instance_origin_and_edge_conflicts_precede_native_snapping() {
    let mut r = Rig::new();
    let p = r.studio.doc.as_mut().unwrap().project.as_mut().unwrap();
    let i = &mut p.curves.instances[0];
    i.start = 0.2;
    i.length = 3.7;
    let lane = Lane::get(&p.curves, "main").unwrap();
    let mut grid = GridOptions::default();
    grid.post = [true, true];
    grid.merge = q::Merge::Average;
    let samples = [(0.2, 1.1), (3.88, -4.49), (3.89, -5.49)]
        .into_iter()
        .enumerate()
        .map(|(id, (x, y))| q::Point {
            id: id.to_string(),
            x,
            y,
        })
        .collect();
    let preview = grid.snap(p, lane, samples, false, None, None).unwrap();
    assert_eq!(preview.points[0].x, 0.2);
    assert_eq!(preview.points[1].x, lane.end());
    assert_eq!(preview.points[1].y, -5.);
    assert_eq!(preview.conflicts.len(), 1);
    assert_eq!(preview.conflicts[0].candidates[0].x, lane.end());
}

#[test]
fn a_crossing_line_clips_at_the_instance_edge_and_preserves_the_left_segment() {
    let mut r = Rig::new();
    let p = r.studio.doc.as_mut().unwrap().project.as_mut().unwrap();
    p.curves.instances[0].length = 8.;
    let draws = [
        Sample {
            beat: 1.,
            value: 1.,
        },
        Sample {
            beat: 15.,
            value: 0.,
        },
    ];
    let batch = Batch::build(
        p,
        [Lane::get(&p.curves, "main")],
        &Selection::new(),
        Edit::Draw(Tool::Line, &draws),
        &Settings::default(),
        None,
    )
    .unwrap();
    let next = p.curves.edited(p, batch.changes).unwrap();
    assert_eq!(
        next.at("track:keys:gain", 0.5),
        p.curves.at("track:keys:gain", 0.5)
    );
    let source = next.source("shared").unwrap();
    assert_eq!(source.at(1., false), Some(1.));
    assert_eq!(source.at(8., false), Some(0.5));
}

#[test]
fn png_draft_previews_target_units_and_applies_the_returned_batch() {
    let mut r = Rig::new();
    assert!(r.click("Import / export").is_none());
    r.settle();
    assert!(r.click("PNG").is_none());
    r.studio.curves.transfer.set_path("boxes.png");
    r.settle();
    assert!(!r.labels.iter().any(|(s, _)| s == "Paste text"));
    for label in [
        "Match color",
        "Largest contour",
        "Upper",
        "Add target",
        "Preview import",
    ] {
        assert!(r.click(label).is_none());
        r.settle();
    }
    let (ticket, cmd) = r.studio.curves.take_transfer_request().unwrap();
    assert_eq!(cmd["input"], json!({"format":"png","path":"boxes.png"}));
    assert_eq!(
        cmd["options"]["png"],
        json!({"min_alpha":128,"color":[0,0,0],"tolerance":32,"largest_only":true})
    );
    assert_eq!(cmd["options"]["fold"], "upper");
    assert_eq!(cmd["targets"][0]["path"], 0);
    let doc = r.studio.doc.as_ref().unwrap();
    let mut source = doc.project.as_ref().unwrap().curves.sources[0].clone();
    source.id = "outline".into();
    let mut wet = instance("wet", "outline", "mock:keys:wet");
    wet.length = source.length;
    wet.transform.from = 80.;
    wet.transform.to = 10.;
    let mut pedal = instance("pedal", "outline", "midi:keys:1:cc:64");
    pedal.length = source.length;
    let changes = json!([{"action":"add_source","source":source},
        {"action":"add_instance","instance":wet},{"action":"add_instance","instance":pedal}]);
    let reply = json!({"ok":true,"result":{"revision":doc.revision,
        "paths":[{"index":0,"start":0.,"source":source,"conflicts":[],"input_count":4,
            "max_error":0.,"max_shift":0.,"sampled_preset":false}],"changes":changes}});
    r.studio.curves.transfer_response(ticket, reply);
    r.settle();
    assert!(r.labels.iter().any(|(s, _)| s.contains("80 → 10 %")));
    assert!(r.labels.iter().any(|(s, _)| s.contains("0 → 127 midi7")));
    let commit = r.click("Apply").unwrap();
    assert_eq!(commit["changes"], changes);
    assert!(r.labels.iter().any(|(s, _)| s.contains("80 → 10 %")));
    let ticket = crate::preview::dispatch(&r.ctx, Some(&commit)).unwrap();
    let applied = r.edited(&commit);
    assert_eq!(applied.at("mock:keys:wet", 2.), Some(45.));
    assert_eq!(applied.at("midi:keys:1:cc:64", 1.), Some(0.));
    assert!(r.command(Action::CurveApply).is_none());
    for n in 0..12 {
        if n == 4 {
            crate::preview::reply(
                &r.ctx,
                ticket,
                &json!({"ok":true,"result":{"changed":true,"revision":4}}),
            );
        }
        assert!(r.frame(vec![]).is_none());
        assert!(r.labels.iter().any(|(s, _)| s.contains("80 → 10 %")));
        assert!(r.labels.iter().any(|(s, _)| s.contains("0 → 127 midi7")));
        assert!(!r.labels.iter().any(|(s, _)| s == "Apply"));
    }
    let doc = r.studio.doc.as_mut().unwrap();
    doc.project.as_mut().unwrap().curves = applied;
    doc.revision += 1;
    crate::preview::document(&r.ctx, doc.revision);
    assert!(r.frame(vec![]).is_none());
    assert!(!r.labels.iter().any(|(s, _)| s.contains("80 → 10 %")));
    assert!(r.labels.iter().any(|(s, _)| s == "Import / export"));
}

#[test]
fn transfer_preview_keeps_revision_and_cannot_be_replayed_after_cancellation() {
    let mut rig = Rig::new();
    assert!(rig.click("Import / export").is_none());
    rig.settle();
    let preview = |rig: &mut Rig| {
        rig.studio.curves.transfer.paste_svg("M0 1 L1 0");
        rig.settle();
        assert!(rig.click("Preview import").is_none());
        let (ticket, cmd) = rig.studio.curves.take_transfer_request().unwrap();
        assert_eq!(cmd["op"], "preview_curve_import");
        assert_eq!(cmd["input"]["text"], "M0 1 L1 0");
        ticket
    };
    let first = preview(&mut rig);
    assert!(rig.command(Action::CurveCancel).is_none());
    assert!(rig.command(Action::CurveTransfer).is_none());
    let doc = rig.studio.doc.as_ref().unwrap();
    let mut source = doc.project.as_ref().unwrap().curves.sources[0].clone();
    source.id = "imported".into();
    let reply = json!({"ok":true,"result":{"revision":doc.revision,
        "paths":[{"index":0,"start":3.,"source":source,"conflicts":[],"input_count":4,
                  "max_error":0.,"max_shift":0.,"sampled_preset":false}],
        "changes":[{"action":"add_source","source":source}]}});
    let second = preview(&mut rig);
    rig.studio.curves.transfer_response(first, reply.clone());
    assert!(rig.command(Action::CurveApply).is_none());
    rig.studio.curves.transfer_response(second, reply.clone());
    rig.settle();
    let request = rig.click("Apply").unwrap();
    assert_eq!(request["op"], "edit_curves");
    assert_eq!(request["changes"], reply["result"]["changes"]);
    assert_eq!(request["revision"], reply["result"]["revision"]);
    let ticket = crate::preview::dispatch(&rig.ctx, Some(&request)).unwrap();
    assert!(rig.command(Action::CurveApply).is_none());
    assert!(rig.frame(vec![]).is_none());
    assert!(rig.labels.iter().any(|(s, _)| s.contains("#0 · imported")));
    crate::preview::reply(&rig.ctx, ticket, &json!({"ok":false,"error":"Conflict"}));
    assert!(rig.frame(vec![]).is_none());
    assert!(rig.labels.iter().any(|(s, _)| s == "Import / export"));

    rig.command(Action::CurveTransfer);
    let ticket = preview(&mut rig);
    rig.studio.curves.transfer_response(ticket, reply);
    rig.studio.doc.as_mut().unwrap().revision += 1;
    rig.settle();
    assert!(rig.command(Action::CurveApply).is_none());
    assert!(rig.studio.curves.transfer.open);
}
