use super::*;
use serde_json::json;
use velto_protocol::{
    plugins::{PluginDevice, PluginFormat},
    routing::{Insert, MAX_SENDS, SendRoute, Tap},
};

mod curves;

fn document() -> Document {
    let track = |id: &str| {
        json!({
            "id":id,"line":1,"name":"Same name","color":[62,120,210],"sound":"sine",
            "gain_db":0,"pan":0,"mute":false,"solo":false,"clips":[]
        })
    };
    let mut a = track("a");
    a["output"] = json!("bus");
    a["sends"] = json!([{"id":"wet","tap":"pre","target":"fx","gain_db":-8}]);
    let mut fx = track("fx");
    fx["inserts"] = json!([{"id":"gate","latency_frames":0}]);
    serde_json::from_value(json!({
        "file":"nodes.velto","revision":17,"source":"",
        "project":{"id":"mix","id_persisted":true,"title":"Mixer","tempo":120,
            "meter":[4,4],"bars":1,"sections":[],"tracks":[a,track("bus"),fx]}
    }))
    .unwrap()
}

fn with_view(doc: &Document, check: impl Fn(&View<'_>, &Locks)) {
    let ctx = Context::default();
    ctx.run_ui(RawInput::default(), |ui| {
        let status = Status::default();
        let mut view = View::new(ui, doc, &status, false, Surface::Mixer);
        view.load_inputs(ui.ctx());
        check(&view, &Locks(mixer::managed(ui.ctx(), doc)));
    })
    .textures_delta
    .clear();
}

#[test]
fn rewire_at_capacity_preserves_identity_and_never_patches_an_auxiliary_return() {
    let mut doc = document();
    let a = &mut doc.project.as_mut().unwrap().tracks[0];
    a.inserts.push(Insert {
        id: "rack".into(),
        latency_frames: 0,
        device: Some(
            PluginDevice::new(
                PluginFormat::Vst3,
                "instrument".into(),
                "ABCDEF00112233445566778899ABCDEF",
                None,
                false,
            )
            .unwrap(),
        ),
    });
    for i in 1..MAX_SENDS {
        a.sends.push(SendRoute {
            id: format!("part{i}"),
            tap: Tap::Output {
                insert: "rack".into(),
                bus: i,
            },
            target: "bus".into(),
            gain_db: 0.,
        });
    }
    with_view(&doc, |view, locks| {
        assert!(locks.choices(view, &Line::new("a", Outlet::Add)).is_empty());
        let command = |id: &str, change| {
            locks.command(
                view,
                &Edit {
                    line: Line::new("a", Outlet::Send(id.into())),
                    change,
                },
            )
        };
        let connect = |s: &str| Change::Connect(s.into());
        for change in [
            connect("fx:gate"),
            Change::Level(-4.),
            Change::ToggleTap,
            Change::Delete,
        ] {
            assert_eq!(command("part1", change.clone()), None);
            assert_eq!(command("missing", change), None);
        }
        for invalid in ["a", "fx", "fx:gate:2", "fx:absent", "missing", MASTER] {
            assert_eq!(command("wet", connect(invalid)), None, "{invalid}");
        }
        assert_eq!(
            command("wet", connect("fx:gate")),
            Some(json!({
                "op":"edit_routing","kind":"send","track":"a","id":"wet","revision":17,
                "action":"update","target":"fx:gate"
            }))
        );
        assert_eq!(
            command("wet", Change::Level(-4.)),
            Some(json!({
                "op":"set_parameter","address":"send:a:wet:gain","revision":17,"value":-4.0
            }))
        );
        for value in [f64::NAN, 12.1, -91., -8.] {
            assert_eq!(command("wet", Change::Level(value)), None);
        }
        assert_eq!(command("wet", Change::ToggleTap).unwrap()["tap"], "post");
        assert_eq!(command("wet", Change::Delete).unwrap()["action"], "delete");
    });
}

#[test]
fn network_owns_physical_nodes_and_source_output_but_not_existing_sends() {
    let mut doc = document();
    let device = PluginDevice::new(
        PluginFormat::Vst3,
        "comp".into(),
        "ABCDEF00112233445566778899ABCDEF",
        Some(&"a".repeat(64)),
        false,
    )
    .unwrap();
    doc.source = format!(
        "# velto-network {}\n",
        json!({
            "id":"net","source":"a","target":null,"groups":[],
            "nodes":[{"id":"bus","name":"Compression","kind":"effect","device":device}],
            "edges":[{"id":"start","from":"input","to":"bus"},{"id":"end","from":"bus","to":"output"}]
        })
    );
    with_view(&doc, |view, locks| {
        assert!(!locks.0.invalid);
        assert!(
            locks
                .choices(view, &Line::new("a", Outlet::Main))
                .is_empty()
        );
        assert!(
            locks
                .choices(view, &Line::new("bus", Outlet::Add))
                .is_empty()
        );
        assert!(
            !locks
                .choices(view, &Line::new("fx", Outlet::Main))
                .contains("bus")
        );
        assert!(
            locks
                .choices(view, &Line::new("a", Outlet::Add))
                .contains("fx:gate")
        );
        assert!(
            locks
                .command(
                    view,
                    &Edit {
                        line: Line::new("a", Outlet::Send("wet".into())),
                        change: Change::ToggleTap,
                    }
                )
                .is_some()
        );
    });
    doc.source = "# velto-network {".into();
    with_view(&doc, |view, locks| {
        assert!(locks.0.invalid);
        assert!(locks.choices(view, &Line::new("a", Outlet::Add)).is_empty());
        assert_eq!(
            locks.command(
                view,
                &Edit {
                    line: Line::new("a", Outlet::Send("wet".into())),
                    change: Change::Delete
                }
            ),
            None
        );
    });
}

#[test]
fn negotiated_buses_limit_add_and_rewire_and_keep_missing_inlets_visible() {
    use crate::patchbay::sidechains::Inputs;
    use velto_protocol::plugins::PluginCatalog;
    let mut doc = document();
    let project = doc.project.as_mut().unwrap();
    project.tracks[2].inserts[0].device = Some(
        PluginDevice::new(
            PluginFormat::Vst3,
            "duck".into(),
            "ABCDEF00112233445566778899ABCDEF",
            None,
            false,
        )
        .unwrap(),
    );
    project.tracks[0].sends[0].target = "fx:gate:3".into();
    let project = doc.project.as_ref().unwrap();
    let ctx = Context::default();
    ctx.run_ui(RawInput::default(), |ui| {
        let status = Status::default();
        let mut view = View::new(ui, &doc, &status, false, Surface::Mixer);
        view.inputs = Inputs::collect(
            project,
            &PluginCatalog::default(),
            &HashMap::from([("duck".into(), 3)]),
        );
        let locks = Locks(mixer::managed(ui.ctx(), &doc));
        for outlet in [Outlet::Add, Outlet::Send("wet".into())] {
            let line = Line::new("a", outlet);
            let choices = locks.choices(&view, &line);
            assert!(choices.contains("fx:gate") && choices.contains("fx:gate:2"));
            assert!(!choices.contains("fx:gate:3"));
            let command = |target: &str| {
                locks.command(
                    &view,
                    &Edit {
                        line: line.clone(),
                        change: Change::Connect(target.into()),
                    },
                )
            };
            assert_eq!(command("fx:gate:2").unwrap()["target"], "fx:gate:2");
            assert_eq!(command("fx:gate:3"), None);
        }
        let cards = rects();
        let board = Board::new(
            ui,
            &view,
            &cards,
            &cables(project, None),
            TSTransform::IDENTITY,
            Vec::new(),
        );
        let missing = board
            .pins
            .iter()
            .find(|p| p.targets[0] == "fx:gate:3")
            .unwrap();
        assert_eq!(board.paths[1].points.last(), Some(&missing.at));
        assert!(!missing.accepts(&locks.choices(&view, &Line::new("a", Outlet::Add))));
    })
    .textures_delta
    .clear();
}

#[test]
fn sparse_node_choices_keep_wired_pins_and_validate_numbered_destinations() {
    use crate::patchbay::sidechains::Inputs;
    let mut doc = document();
    let project = doc.project.as_mut().unwrap();
    project.tracks[2].inserts[0].device = Some(
        PluginDevice::new(PluginFormat::Clap, "gate".into(), "org.gate", None, false).unwrap(),
    );
    project.tracks[0].sends[0].target = "fx:gate:31".into();
    let project = doc.project.as_ref().unwrap();
    let ctx = Context::default();
    ctx.run_ui(RawInput::default(), |ui| {
        let status = Status::default();
        let mut view = View::new(ui, &doc, &status, false, Surface::Mixer);
        view.inputs = Inputs::collect(
            project,
            &Default::default(),
            &HashMap::from([("gate".into(), 64)]),
        );
        let locks = Locks(mixer::managed(ui.ctx(), &doc));
        assert_eq!(view.inputs.on("fx").len(), 2);
        assert!(view.inputs.pin("fx:gate").unwrap().grouped());
        assert!(!view.inputs.pin("fx:gate:31").unwrap().grouped());
        let send = Line::new("a", Outlet::Send("wet".into()));
        let command = |target: &str| {
            locks.command(
                &view,
                &Edit {
                    line: send.clone(),
                    change: Change::Connect(target.into()),
                },
            )
        };
        for invalid in ["fx:gate:31", "fx:gate:64", "fx:gate:02", "a:gate:63"] {
            assert_eq!(command(invalid), None);
        }
        assert_eq!(
            command("fx:gate:63"),
            Some(json!({"op":"edit_routing","track":"a","revision":17,
                "kind":"send","id":"wet","action":"update","target":"fx:gate:63"}))
        );
        assert_eq!(command("fx:gate:17").unwrap()["target"], "fx:gate:17");
        assert_eq!(project.tracks[0].sends[0].target, "fx:gate:31");
    })
    .textures_delta
    .clear();
}

#[test]
fn sidechain_dependencies_block_cycles_and_trace_only_the_two_directions() {
    let mut doc = document();
    doc.project.as_mut().unwrap().tracks[0].sends[0].target = "fx:gate:1".into();
    with_view(&doc, |view, locks| {
        for outlet in [Outlet::Main, Outlet::Add] {
            let choices = locks.choices(view, &Line::new("fx", outlet));
            assert!(!choices.contains("a"));
            assert!(!choices.contains("fx:gate"));
        }
    });
    let project = doc.project.as_ref().unwrap();
    let graph = cables(project, None);
    assert_eq!(graph.len(), 4);
    assert_eq!(graph[1].target, "fx:gate");
    assert_eq!(paint::trace(&graph, "fx", "fx"), HashSet::from([1, 3]));
    let line = Line::new("a", Outlet::Send("wet".into()));
    let edit = |change| {
        cables(
            project,
            Some(&Edit {
                line: line.clone(),
                change,
            }),
        )
    };
    assert_eq!(edit(Change::Delete).len(), 3);
    assert_eq!(edit(Change::Level(-1.))[1].level, Some((Tap::Pre, -1.)));
    assert_eq!(edit(Change::ToggleTap)[1].level, Some((Tap::Post, -8.)));
    assert_eq!(edit(Change::Connect("bus".into()))[1].mode(), Mode::Send);
    assert_eq!(project.tracks[0].sends[0].target, "fx:gate:1");
}

fn rects() -> HashMap<String, Rect> {
    let card = |x, y| Rect::from_min_size(pos2(x, y), vec2(150., 110.));
    HashMap::from([
        ("a".into(), card(36., 54.)),
        ("bus".into(), card(360., 54.)),
        ("fx".into(), card(360., 250.)),
        (MASTER.into(), card(634., 140.)),
    ])
}

struct Canvas {
    ctx: Context,
    doc: Document,
    rects: HashMap<String, Rect>,
    animation: Option<HashMap<String, Rect>>,
    enabled: bool,
    modal: bool,
    transform: TSTransform,
}

fn pointer(pos: Pos2, pressed: bool) -> Vec<Event> {
    vec![
        Event::PointerMoved(pos),
        Event::PointerButton {
            pos,
            pressed,
            button: PointerButton::Primary,
            modifiers: Modifiers::NONE,
        },
    ]
}

impl Canvas {
    fn new() -> Self {
        let ctx = Context::default();
        ctx.global_style_mut(|s| s.animation_time = 0.);
        let canvas = Self {
            ctx,
            doc: document(),
            rects: rects(),
            animation: None,
            enabled: true,
            modal: false,
            transform: TSTransform::IDENTITY,
        };
        canvas.idle(vec![]);
        canvas
    }

    fn frame(&self, events: Vec<Event>) -> (FullOutput, Option<Value>) {
        let mut command = None;
        let mut frame = self.ctx.run_ui(
            RawInput {
                events,
                focused: true,
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(840., 480.))),
                ..Default::default()
            },
            |ui| {
                if !self.enabled {
                    ui.disable();
                }
                if self.modal {
                    Modal::new(Id::new("block-nodes")).show(ui.ctx(), |ui| ui.label("Confirm"));
                }
                let status = Status::default();
                let wiring = Wiring::new(ui, &self.doc, &status, false).unwrap();
                if let Some(request) = draw(
                    ui,
                    wiring,
                    &self.rects,
                    self.animation.as_ref(),
                    self.transform,
                    |_| None,
                ) {
                    assert!(command.replace(request).is_none());
                }
            },
        );
        frame.textures_delta.clear();
        (frame, command)
    }

    fn idle(&self, events: Vec<Event>) -> FullOutput {
        let (frame, edit) = self.frame(events);
        assert!(edit.is_none(), "{edit:?}");
        frame
    }

    fn drag(&self, from: Pos2, to: Pos2) -> FullOutput {
        self.idle(pointer(from, true));
        let frame = self.idle(vec![Event::PointerMoved(to)]);
        assert!(DragAndDrop::has_payload_of_type::<Drag>(&self.ctx));
        frame
    }

    fn label(&self, name: &str) -> Pos2 {
        self.idle(vec![]);
        self.idle(vec![])
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                Shape::Text(t) if t.galley.text() == name => {
                    Some(t.pos + t.galley.rect.center().to_vec2())
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("Missing {name}"))
    }
}

#[test]
fn drag_snaps_main_and_branch_to_distinct_inputs_and_paints_the_release_pass() {
    for (main, target, at) in [
        (true, MASTER, pos2(634., 195.)),
        (true, "fx", pos2(360., 283.)),
        (false, "fx", pos2(360., 283.)),
        (false, "fx:gate", pos2(360., 306.)),
    ] {
        let canvas = Canvas::new();
        let near = at - vec2(10., 0.);
        canvas.drag(ports::outlet(canvas.rects["a"], main), near);
        let (frame, command) = canvas.frame(pointer(near, false));
        let expected = if main {
            json!({"op":"edit_track","track":"a","revision":17,"action":"update","output":target})
        } else {
            json!({"op":"edit_routing","track":"a","revision":17,"action":"add",
                "kind":"send","target":target,"tap":"post","gain_db":0})
        };
        assert_eq!(command, Some(expected));
        assert!(frame.shapes.iter().any(|s| matches!(&s.shape,
            Shape::Circle(circle) if circle.center == at && circle.radius == 9.)));
        assert_eq!(
            canvas.doc.project.as_ref().unwrap().tracks[0]
                .output
                .as_deref(),
            Some("bus")
        );
        canvas.idle(vec![]);
    }
}

#[test]
fn uniform_view_projects_branch_sockets_and_keeps_the_preview_across_zoom() {
    let mut canvas = Canvas::new();
    canvas.transform = TSTransform {
        scaling: 0.75,
        translation: vec2(45., 37.),
    };
    canvas.idle(vec![]);
    let source = ports::outlet(canvas.rects["a"], false);
    let target = pos2(360., 306.);
    let near = canvas.transform * target - vec2(10., 0.);
    canvas.drag(canvas.transform * source, near);
    let (_, request) = canvas.frame(pointer(near, false));
    let request = request.unwrap();
    assert_eq!(request["target"], "fx:gate");
    assert_eq!(request["track"], "a");
    let ticket = preview::dispatch(&canvas.ctx, Some(&request)).unwrap();
    canvas.transform = TSTransform {
        scaling: 1.35,
        translation: vec2(27., 20.),
    };
    let receipt = |output: &FullOutput| {
        output.shapes.iter().any(|s| {
            matches!(&s.shape, Shape::Circle(c)
                if c.center.distance(canvas.transform * target) < 0.01
                    && (c.radius - 9. * canvas.transform.scaling).abs() < 0.01)
        })
    };
    let away = || vec![Event::PointerMoved(pos2(4., 4.))];
    assert!(receipt(&canvas.idle(away())));
    preview::reply(
        &canvas.ctx,
        ticket,
        &json!({"ok":true,"result":{"revision":18}}),
    );
    assert!(receipt(&canvas.idle(away())));
    preview::document(&canvas.ctx, 18);
    assert!(!receipt(&canvas.idle(away())));
}

#[test]
fn starting_a_cable_drag_leaves_an_existing_canvas_capture_intact() {
    struct CanvasCapture;
    let canvas = Canvas::new();
    let from = ports::outlet(canvas.rects["a"], false);
    let to = pos2(360., 306.);
    canvas.idle(pointer(from, true));
    DragAndDrop::set_payload(&canvas.ctx, CanvasCapture);
    canvas.idle(vec![Event::PointerMoved(to)]);
    assert!(DragAndDrop::has_payload_of_type::<CanvasCapture>(
        &canvas.ctx
    ));
    canvas.idle(pointer(to, false));
}

#[test]
fn stale_invalid_interrupted_and_overview_drops_never_commit() {
    for reason in [
        "revision", "file", "project", "inlet", "disabled", "error", "gone", "escape", "focus",
        "tiny", "missing",
    ] {
        let mut canvas = Canvas::new();
        let to = pos2(360., 306.);
        canvas.drag(ports::outlet(canvas.rects["a"], false), to);
        match reason {
            "revision" => canvas.doc.revision += 1,
            "file" => canvas.doc.file = "other.velto".into(),
            "project" => canvas.doc.project.as_mut().unwrap().id = "other".into(),
            "inlet" => {
                canvas.doc.project.as_mut().unwrap().tracks[2].inserts[0].id = "other".into()
            }
            "disabled" => canvas.enabled = false,
            "error" => canvas.doc.error = Some("Invalid document".into()),
            "gone" => {
                canvas.idle(vec![Event::PointerGone]);
            }
            "escape" => {
                canvas.idle(vec![Event::Key {
                    key: Key::Escape,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: Modifiers::NONE,
                }]);
            }
            "focus" => {
                canvas.idle(vec![Event::WindowFocused(false)]);
            }
            "tiny" => {
                canvas
                    .rects
                    .insert("fx".into(), Rect::from_center_size(to, vec2(40., 20.)));
            }
            "missing" => {
                canvas.rects.remove("a");
            }
            _ => unreachable!(),
        }
        canvas.idle(pointer(to, false));
        assert!(
            !DragAndDrop::has_payload_of_type::<Drag>(&canvas.ctx),
            "{reason}"
        );
    }
    for (main, to) in [
        (true, pos2(360., 306.)),
        (false, pos2(634., 195.)),
        (false, pos2(36., 87.)),
        (true, pos2(220., 440.)),
    ] {
        let canvas = Canvas::new();
        canvas.drag(ports::outlet(canvas.rects["a"], main), to);
        canvas.idle(pointer(to, false));
    }
}

#[test]
fn click_a_parallel_line_edits_only_its_tap() {
    let canvas = Canvas::new();
    let on_wire = ports::outlet(canvas.rects["a"], false).lerp(pos2(360., 283.), 0.5);
    canvas.idle(pointer(on_wire, true));
    canvas.idle(pointer(on_wire, false));
    let button = canvas.label("Pre-fader");
    canvas.idle(pointer(button, true));
    let (_, command) = canvas.frame(pointer(button, false));
    assert_eq!(
        command,
        Some(json!({
            "op":"edit_routing","revision":17,"track":"a","kind":"send","id":"wet",
            "action":"update","tap":"post"
        }))
    );
}

#[test]
fn sparse_node_drop_opens_the_picker_for_a_single_grouped_pin() {
    let mut canvas = Canvas::new();
    canvas.doc.project.as_mut().unwrap().tracks[2].inserts[0].device = Some(
        PluginDevice::new(PluginFormat::Clap, "gate".into(), "org.gate", None, false).unwrap(),
    );
    let mut plugins = crate::plugins::Manager::default();
    plugins.receive(
        "list_plugin_devices",
        &json!({"ok":true,"result":{"revision":17}}),
    );
    plugins.receive("list_plugin_hosts", &json!({"ok":true,"result":{"revision":17,"available":true,
        "hosts":[{"generation":3,"instances":[{"instance":"gate","audio_inputs":32,"audio_outputs":1}]}]
    }}));
    crate::patchbay::publish_inputs(&canvas.ctx, &canvas.doc, &plugins);
    canvas.idle(vec![]);
    let target = pos2(360., 306.);
    canvas.drag(ports::outlet(canvas.rects["a"], false), target);
    canvas.idle(pointer(target, false));
    let last = canvas.label("fx:gate:31 · gate · Input 31");
    canvas.idle(pointer(last, true));
    let (_, request) = canvas.frame(pointer(last, false));
    assert_eq!(
        request,
        Some(
            json!({"op":"edit_routing","track":"a","revision":17,"action":"add",
            "kind":"send","target":"fx:gate:31","tap":"post","gain_db":0})
        )
    );
}

#[test]
fn packed_sidechain_sockets_wait_for_an_explicit_choice_and_invalidate_it_on_revision() {
    for stale in [true, false] {
        let mut canvas = Canvas::new();
        canvas.doc.project.as_mut().unwrap().tracks[2]
            .inserts
            .push(Insert {
                id: "key".into(),
                latency_frames: 0,
                device: None,
            });
        canvas.rects.insert(
            "fx".into(),
            Rect::from_min_size(pos2(360., 250.), vec2(120., 42.)),
        );
        canvas.idle(vec![]);
        let target = pos2(360., 284.);
        canvas.drag(ports::outlet(canvas.rects["a"], false), target);
        canvas.idle(pointer(target, false));
        let key = canvas.label("fx:key · Empty insert · Offline input 1");
        if stale {
            canvas.doc.revision += 1;
        }
        canvas.idle(pointer(key, true));
        let (_, request) = canvas.frame(pointer(key, false));
        if stale {
            assert_eq!(request, None);
        } else {
            assert_eq!(request.unwrap()["target"], "fx:key");
        }
    }
}
