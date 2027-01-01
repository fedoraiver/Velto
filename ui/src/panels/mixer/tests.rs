use super::*;
use crate::theme::Theme;
use std::cell::RefCell;
use velto_protocol::routing::Insert;

mod arranged_cables;
mod level_readings;
mod pan_room;

struct Harness {
    ctx: Context,
    layouts: RefCell<Layouts>,
    doc: Document,
    status: Status,
    theme: Theme,
    size: Vec2,
    online: bool,
    parent: Option<Id>,
}

impl Harness {
    fn new(size: Vec2) -> Self {
        let (mut doc, status) = crate::arrangement::tests::document();
        let tracks = &mut doc.project.as_mut().unwrap().tracks;
        tracks[0].inserts.push(Insert {
            id: "reserve".into(),
            latency_frames: 0,
            device: None,
        });
        tracks[1].name = "Bus".into();
        Self {
            ctx: Context::default(),
            layouts: RefCell::default(),
            doc,
            status,
            theme: Theme {
                strip: 92.,
                ..Theme::default()
            },
            size,
            online: true,
            parent: None,
        }
    }

    fn frame(&self, events: Vec<Event>) -> (FullOutput, Option<Value>) {
        let mut command = None;
        let mut output = self.ctx.run_ui(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)),
                focused: true,
                events,
                ..Default::default()
            },
            |ui| {
                crate::zoom_bindings::prepare(ui.ctx(), &crate::Desktop::default());
                let mut parent = self
                    .parent
                    .map(|id| ui.new_child(UiBuilder::new().id_salt(id)));
                let ui = parent.as_mut().unwrap_or(ui);
                if !self.online {
                    ui.disable();
                }
                command = mixer(
                    ui,
                    &self.doc,
                    &self.status,
                    Controls {
                        theme: &self.theme,
                        options: Default::default(),
                        sensitivity: 1.,
                        zh: false,
                    },
                    &Manager::default(),
                    &mut self.layouts.borrow_mut(),
                    |_| {},
                );
            },
        );
        output.textures_delta.clear();
        (output, command)
    }

    fn click(&self, pos: Pos2) -> Option<Value> {
        let events = |pressed| {
            vec![
                Event::PointerMoved(pos),
                Event::PointerButton {
                    pos,
                    pressed,
                    button: PointerButton::Primary,
                    modifiers: Modifiers::NONE,
                },
            ]
        };
        assert_eq!(self.frame(events(true)).1, None);
        self.frame(events(false)).1
    }

    fn label(&self, label: &str) -> Pos2 {
        for _ in 0..3 {
            assert_eq!(self.frame(vec![]).1, None);
        }
        locate(&self.frame(vec![]).0, |text, _| text == label)
            .unwrap_or_else(|| panic!("Missing {label}"))
    }

    fn board(&self) -> Board {
        self.layouts.borrow()[&self.doc.project.as_ref().unwrap().id].clone()
    }

    fn canvas(&self) -> Canvas {
        let project = self.doc.project.as_ref().unwrap();
        let id = Id::new(("mixer-board", &self.doc.file, &project.id));
        self.ctx.data(|d| d.get_temp(id)).unwrap()
    }

    fn button(&self, pos: Pos2, button: PointerButton, pressed: bool) {
        let (_, command) = self.frame(vec![
            Event::PointerMoved(pos),
            Event::PointerButton {
                pos,
                button,
                pressed,
                modifiers: Modifiers::NONE,
            },
        ]);
        assert_eq!(command, None);
    }

    fn drag(&self, from: Pos2, to: Pos2, button: PointerButton) {
        self.button(from, button, true);
        assert_eq!(self.frame(vec![Event::PointerMoved(to)]).1, None);
        self.button(to, button, false);
    }

    fn scroll(&self, pos: Pos2, delta: Vec2) -> FullOutput {
        assert_eq!(
            self.frame(vec![
                Event::PointerMoved(pos),
                Event::MouseWheel {
                    unit: MouseWheelUnit::Point,
                    delta,
                    phase: TouchPhase::Move,
                    modifiers: Modifiers::NONE,
                },
            ])
            .1,
            None
        );
        for _ in 0..10 {
            assert_eq!(self.frame(vec![]).1, None);
        }
        self.frame(vec![]).0
    }
}

fn locate(output: &FullOutput, matches: impl Fn(&str, Pos2) -> bool) -> Option<Pos2> {
    output.shapes.iter().rev().find_map(|clipped| {
        if let Shape::Text(text) = &clipped.shape {
            let center = text.pos + text.galley.rect.center().to_vec2();
            if clipped.clip_rect.contains(center) && matches(text.galley.text(), center) {
                return Some(center);
            }
        }
        None
    })
}

#[test]
fn mixer_switches_use_the_clicked_strip_even_when_a_different_track_is_selected() {
    let h = Harness::new(vec2(520., 440.));
    for (label, key) in [("M", "mute"), ("S", "solo")] {
        let pos = h.label(label);
        assert!(pos.x > h.theme.strip);
        assert_eq!(
            h.click(pos),
            Some(json!({
                "op":"set_parameter", "revision":3,
                "address":format!("track:other:{key}"), "value":true,
            }))
        );
    }
}

#[test]
fn mixer_routing_editor_targets_its_strip_across_selection_and_revision_changes() {
    let mut h = Harness::new(vec2(520., 490.));
    let open = h.label("Sends and inserts");
    assert!(open.x > h.theme.strip);
    assert_eq!(h.click(open), None);
    assert_eq!(h.click(h.label("Add send")), None);
    assert_eq!(
        h.click(h.label("Sidechain · keys:reserve")),
        Some(json!({
            "op":"edit_routing", "revision":3, "track":"other", "action":"add",
            "kind":"send", "tap":"post", "target":"keys:reserve",
        }))
    );
    h.doc.revision += 1;
    h.status.track = None;
    assert_eq!(
        h.click(h.label("Add insert")),
        Some(json!({
            "op":"edit_routing", "revision":4, "track":"other", "action":"add", "kind":"insert",
        }))
    );
    let layer = h.ctx.memory(|m| m.top_modal_layer()).unwrap();
    let close = h.ctx.read_response(layer.id.with("modal-close")).unwrap();
    assert_eq!(h.click(close.interact_rect.center()), None);
    let frame = h.frame(vec![]).0;
    assert!(locate(&frame, |text, _| text == "Add send").is_none());
}

#[test]
fn mixer_bus_and_strip_edits_require_a_writable_project() {
    for mode in ["online", "offline", "invalid"] {
        let mut h = Harness::new(vec2(720., 490.));
        h.online = mode != "offline";
        h.status.track = None;
        if mode == "invalid" {
            h.doc.error = Some("Invalid source".into());
        }
        assert_eq!(
            h.click(h.label("Add bus")),
            (mode == "online").then(|| json!({
                "op":"edit_track", "action":"add", "revision":3, "name":"Bus",
            }))
        );
        assert_eq!(h.click(h.label("Sends and inserts")), None);
        h.frame(vec![]);
        let frame = h.frame(vec![]).0;
        assert_eq!(
            locate(&frame, |text, _| text == "Add insert").is_some(),
            mode == "online"
        );
    }
}

#[test]
fn mixer_output_uses_the_shared_edit_and_obeys_read_only_state() {
    for mode in ["online", "offline", "invalid"] {
        let mut harness = Harness::new(vec2(520., 540.));
        harness.online = mode != "offline";
        if mode == "invalid" {
            harness.doc.error = Some("Invalid project source".into());
        }
        let (frame, command) = harness.frame(vec![]);
        assert_eq!(command, None);
        let selector = locate(&frame, |text, pos| text.ends_with("Master") && pos.x < 190.)
            .expect("Missing main output selector in the first node");
        assert_eq!(harness.click(selector), None);
        if mode == "online" {
            let frame = harness.frame(vec![]).0;
            let bus = locate(&frame, |text, pos| {
                text.starts_with("Bus · other") && pos.y > selector.y
            })
            .expect("Missing Bus destination in the output menu");
            assert_eq!(
                harness.click(bus),
                Some(json!({
                    "op":"edit_track", "action":"update", "track":"keys", "output":"other",
                    "revision":harness.doc.revision,
                }))
            );
            assert_eq!(harness.frame(vec![]).1, None);
        } else {
            assert!(!Popup::is_any_open(&harness.ctx));
        }
    }
}

#[test]
fn title_click_selects_but_a_header_drag_only_moves_desktop_nodes() {
    for animate in [true, false] {
        let mut h = Harness::new(vec2(820., 530.));
        h.theme.interface_animations = animate;
        let bus = h.label("Bus");
        assert_eq!(h.click(bus), Some(json!({"op":"select", "track":"other"})));
        for (name, id) in [("Bus", "other"), ("Master", MASTER), ("Keys", "keys")] {
            let origin = h.label(name);
            let before = h.board();
            let delta = vec2(30., 80.);
            h.button(origin, PointerButton::Primary, true);
            let (frame, command) = h.frame(vec![Event::PointerMoved(origin + delta)]);
            assert_eq!(command, None);
            assert_eq!(h.board(), before);
            let moving = locate(&frame, |s, p| s == name && (p.x - origin.x).abs() <= 32.).unwrap();
            if animate {
                assert!(moving.y > origin.y && moving.y < origin.y + delta.y);
            } else {
                assert!((moving.y - origin.y - delta.y).abs() < 1.);
            }
            h.button(origin + delta, PointerButton::Primary, false);
            let committed = h.board();
            for key in ["keys", "other", MASTER] {
                assert_eq!(committed.0[key] != before.0[key], id == key);
            }
            for _ in 0..12 {
                assert_eq!(h.frame(vec![]).1, None);
                assert_eq!(h.board(), committed);
            }
            assert!(h.label(name).distance(origin + delta) < 1.);
        }
    }
}

#[test]
fn marquee_moves_only_the_intersecting_group_and_never_changes_the_project() {
    let h = Harness::new(vec2(820., 520.));
    let keys = h.label("Keys");
    let bus = h.label("Bus");
    let before = h.board();
    h.drag(
        pos2(6., keys.y - 10.),
        bus + vec2(60., 54.),
        PointerButton::Primary,
    );
    assert_eq!(h.board(), before);
    h.drag(keys, keys + vec2(50., 56.), PointerButton::Primary);
    let after = h.board();
    let offset = |id: &str| after.0[id].at - before.0[id].at;
    assert!(offset("keys").length() > 0.);
    assert!((offset("keys") - offset("other")).length() < 0.0001);
    assert_eq!(offset(MASTER), Vec2::ZERO);
}

#[test]
fn lost_capture_changed_revision_and_outside_release_discard_the_preview() {
    for mode in ["gone", "focus", "revision", "outside", "offline", "cancel"] {
        let mut h = Harness::new(vec2(720., 500.));
        let from = h.label("Keys");
        let before = h.board();
        let mut to = from + vec2(46., 64.);
        h.button(from, PointerButton::Primary, true);
        assert_eq!(h.frame(vec![Event::PointerMoved(to)]).1, None);
        match mode {
            "gone" => assert_eq!(h.frame(vec![Event::PointerGone]).1, None),
            "focus" => assert_eq!(h.frame(vec![Event::WindowFocused(false)]).1, None),
            "revision" => h.doc.revision += 1,
            "offline" => h.online = false,
            "cancel" => DragAndDrop::clear_payload(&h.ctx),
            _ => to.y = 0.,
        }
        h.button(to, PointerButton::Primary, false);
        assert_eq!(h.board(), before, "{mode}");
        assert!(h.label("Keys").distance(from) < 1.);
    }
}

#[test]
fn narrow_board_can_pan_to_another_node_without_moving_the_layout() {
    let mut h = Harness::new(vec2(260., 164.));
    let start = h.label("Keys");
    let before = h.board();
    let scroll = h.scroll(start, vec2(-225., 0.));
    assert!(locate(&scroll, |s, _| s == "Bus").is_some());
    assert!(locate(&scroll, |s, _| s == "Keys").is_none());
    let bus = h.label("Bus");
    h.drag(bus, bus + vec2(-40., -12.), PointerButton::Middle);
    assert!(h.label("Bus").distance(bus + vec2(-40., -12.)) < 1.);
    assert_eq!(h.board(), before);
    h.size.y = 520.;
    assert_eq!(h.click(h.label("…")), None);
    h.label("Single row");
    h.label("Add bus");
}

#[test]
fn collapse_reopen_and_desktop_round_trip_follow_ids_across_reordering() {
    let mut h = Harness::new(vec2(820., 500.));
    let key = h.label("Keys");
    let fold = locate(&h.frame(vec![]).0, |s, p| {
        s == "▾" && p.x < 195. && (p.y - key.y).abs() < 2.
    })
    .unwrap();
    assert_eq!(h.click(fold), None);
    assert!(h.board().0["keys"].folded);
    assert!(
        locate(&h.frame(vec![]).0, |s, p| s == "Sends and inserts"
            && p.x < 195.)
        .is_none()
    );
    let old = h.board();
    h.doc.project.as_mut().unwrap().tracks.reverse();
    h.doc.revision += 1;
    assert_eq!(h.label("Keys"), key);
    let desktop = crate::Desktop {
        mixer_layouts: h.layouts.borrow().clone(),
        ..Default::default()
    };
    let loaded = crate::Desktop::load(serde_json::to_value(desktop).unwrap()).unwrap();
    assert_eq!(loaded.mixer_layouts["example"], old);
    assert_eq!(h.click(fold), None);
    assert!(!h.board().0["keys"].folded);
    h.doc.project.as_mut().unwrap().id = "different".into();
    h.frame(vec![]);
    assert_eq!(h.layouts.borrow().len(), 2);
    assert_ne!(h.board().0["keys"].at, old.0["keys"].at);
}

#[test]
fn auto_layout_respects_routes_and_single_row_preserves_folds() {
    let (mut doc, _) = crate::arrangement::tests::document();
    let project = doc.project.as_mut().unwrap();
    let mut board = Board::default();
    board.sync(project);
    board.0.get_mut("other").unwrap().folded = true;
    let row = board.clone();
    project.tracks[1].output = Some("keys".into());
    let metrics = Metrics {
        size: vec2(168., 360.),
        folded: 84.,
        pitch: vec2(226., 398.),
    };
    let arrange = |board: &mut Board, project: &Project| {
        board.arrange(project, &Default::default(), metrics, |_| 0.)
    };
    assert!(arrange(&mut board, project));
    assert!(board.0["other"].at.x < board.0["keys"].at.x);
    assert!(board.0["keys"].at.x < board.0[MASTER].at.x);
    let stable = board.clone();
    project.tracks[0].output = Some("other".into());
    assert!(!arrange(&mut board, project));
    assert_eq!(stable, board);
    board.row(project);
    assert_eq!(board, row);
}

#[test]
fn toolbar_layout_changes_commit_immediately_and_zoom_only_changes_detail() {
    let mut h = Harness::new(vec2(1320., 560.));
    h.theme.interface_animations = false;
    let keys = h.label("Keys");
    let row = h.board();
    assert_eq!(h.click(h.label("Auto arrange")), None);
    let arranged = h.board();
    assert!(arranged.0["keys"].at.x < arranged.0["other"].at.x);
    assert_eq!(h.label("Bus").y, h.label("Keys").y);
    h.label("Sends and inserts");
    assert_eq!(h.click(h.label("Focus selection")), None);
    h.label("Sends and inserts");
    assert_eq!(h.click(h.label("Fit all")), None);
    assert_eq!(h.board(), arranged);
    assert_eq!(h.click(h.label("Single row")), None);
    assert_eq!(h.board(), row);
    assert_eq!(h.label("Keys"), keys);
    let minus = locate(&h.frame(vec![]).0, |s, p| s == "−" && p.y < keys.y).unwrap();
    assert_eq!(h.click(minus), None);
    let output = h.frame(vec![]).0;
    assert!(locate(&output, |s, _| s == "Sends and inserts").is_none());
    assert!(locate(&output, |s, _| s == "M").is_some());
    assert_eq!(h.board(), row);
}

#[test]
fn auto_arrange_animates_only_paint_and_saves_the_final_layout_by_project() {
    let mut result = None;
    for animate in [false, true] {
        let mut h = Harness::new(vec2(1320., 560.));
        h.theme.interface_animations = animate;
        let before = h.label("Keys");
        let selected = h.canvas().selected;
        let doc = serde_json::to_value(&h.doc).unwrap();
        assert_eq!(h.click(h.label("Auto arrange")), None);
        let saved = h.board();
        let camera = h.canvas().camera;
        let (early, command) = h.frame(vec![]);
        assert_eq!(command, None);
        let moving = locate(&early, |s, _| s == "Keys").unwrap();
        for _ in 0..12 {
            assert_eq!(h.frame(vec![]).1, None);
            assert_eq!(h.board(), saved);
            assert_eq!(h.canvas().selected, selected);
        }
        let finish = h.label("Keys");
        assert!(finish.x > before.x);
        if animate {
            assert!(before.x < moving.x && moving.x < finish.x);
        } else {
            assert_eq!(moving, finish);
        }
        assert_eq!(h.canvas().camera, camera);
        if let Some(expected) = &result {
            assert_eq!(&saved, expected);
        }
        let desktop = crate::Desktop {
            mixer_layouts: h.layouts.borrow().clone(),
            ..Default::default()
        };
        let loaded = crate::Desktop::load(serde_json::to_value(desktop).unwrap()).unwrap();
        assert_eq!(loaded.mixer_layouts["example"], saved);
        assert_eq!(serde_json::to_value(&h.doc).unwrap(), doc);
        result = Some(saved);
    }
}

#[test]
fn auto_arrange_keeps_large_boards_readable_until_an_explicit_uniform_fit() {
    let (mut doc, _) = crate::arrangement::tests::document();
    let project = doc.project.as_mut().unwrap();
    let empty = project.tracks.pop().unwrap();
    project.tracks = (0..128)
        .map(|i| Track {
            id: format!("track_{i}"),
            ..empty.clone()
        })
        .collect();
    let project = doc.project.as_ref().unwrap();
    let mut board = Board::default();
    board.sync(project);
    let theme = Theme {
        interface_animations: false,
        ..Theme::default()
    };
    let ctx = Context::default();
    let mut canvas = Canvas::default();
    canvas.selected.insert("track_127".into());
    let view = Rect::from_min_size(pos2(40., 30.), vec2(940., 530.));
    let scene = Scene {
        modulation: false,
        project,
        internal: &Default::default(),
        view,
        metrics: Metrics {
            size: vec2(168., 360.),
            folded: 84.,
            pitch: vec2(226., 398.),
        },
        snapshot: Id::new("readable"),
        animate: false,
    };
    let mut step = |mut tool: Option<Tool>, mut command: Option<zoom::Command>| {
        ctx.run_ui(RawInput::default(), |ui| {
            if let Some(command) = command.take() {
                zoom::queue(ui.ctx(), "mixer", command);
            }
            let status = Status::default();
            let mut wiring = nodes::Wiring::new(ui, &doc, &status, false).unwrap();
            canvas.navigate(
                ui,
                &scene,
                &mut board,
                tool.take(),
                scene.snapshot,
                &theme,
                &mut wiring,
            );
        })
        .textures_delta
        .clear();
        (canvas.camera, board.clone())
    };
    let (readable, saved) = step(Some(Tool::Arrange), None);
    let rect = |id: &str| scene.metrics.bounds(saved.0[id]);
    let world = board::ids(project)
        .map(rect)
        .fold(Rect::NOTHING, |all, r| all.union(r));
    assert!(readable.zoom >= 0.88);
    assert!(view.contains_rect(readable.transform(view) * rect("track_127")));
    assert!(!view.contains_rect(readable.transform(view) * world));
    let (fit, after) = step(None, Some(zoom::Command::Fit));
    assert!(fit.zoom < 0.65);
    assert!(view.contains_rect(fit.transform(view) * world));
    assert_eq!(saved, after);
    let (again, after) = step(Some(Tool::Arrange), None);
    assert!((again.zoom - readable.zoom).abs() < 0.001);
    assert!(again.origin.distance(readable.origin) < 0.01);
    assert_eq!(after, saved);
}

#[test]
fn uniform_fit_covers_negative_positions_and_leaves_room_to_zoom_out_in_tiny_views() {
    let world = Rect::from_min_max(pos2(-2000., -625.), pos2(900., 1290.));
    let view = Rect::from_min_size(pos2(71., 53.), vec2(210., 127.));
    let theme = Theme {
        interface_animations: false,
        ..Theme::default()
    };
    let ctx = Context::default();
    let mut camera = viewport::Camera::default();
    let mut step = |view: Rect, mut command: Option<zoom::Command>| {
        let mut output = ctx.run_ui(RawInput::default(), |ui| {
            if let Some(action) = command.take() {
                zoom::queue(ui.ctx(), "mixer", action);
            }
            camera.navigate(ui, Id::new("test"), "mixer", view, world, None, &theme);
        });
        output.textures_delta.clear();
        camera
    };
    let fit = step(view, Some(zoom::Command::Fit));
    let projected = fit.transform(view) * world;
    assert!(view.contains_rect(projected));
    let mut last = fit;
    for _ in 0..3 {
        let next = step(view, Some(zoom::Command::Out));
        assert!(next.zoom < last.zoom);
        let transform = next.transform(view);
        let ratio = (transform * world).size() / world.size();
        assert!((ratio.x - ratio.y).abs() < 0.00001);
        let point = pos2(-821., 707.);
        assert!((transform.inverse() * (transform * point)).distance(point) < 0.01);
        last = next;
    }
    for size in [view.size(), vec2(333., 170.), view.size()] {
        let after = step(Rect::from_min_size(view.min, size), None);
        assert!((after.zoom - last.zoom).abs() < 0.00001);
        assert!(after.origin.distance(last.origin) < 0.01);
    }
    let again = step(view, Some(zoom::Command::Fit));
    assert!((again.zoom - fit.zoom).abs() < 0.00001);
    assert!(again.origin.distance(fit.origin) < 0.01);
}

#[test]
fn macos_editor_mixer_pinch_keeps_the_node_and_switch_target() {
    let mut h = Harness::new(vec2(840., 560.));
    h.theme.interface_animations = false;
    let anchor = h.label("Bus");
    let saved = h.board();
    let before = h.canvas().camera.zoom;
    let (_, request) = h.frame(vec![Event::PointerMoved(anchor), Event::Zoom(1.1)]);
    assert_eq!(request, None);
    assert!(h.canvas().camera.zoom > before);
    assert!(h.label("Bus").distance(anchor) < 1.5);
    assert_eq!(h.board(), saved);
    assert_eq!(
        h.click(h.label("M")),
        Some(json!({
            "op":"set_parameter","revision":3,"address":"track:other:mute","value":true
        }))
    );
}

#[test]
fn uniform_mixer_wheel_preserves_the_anchor_and_view_across_parent_changes() {
    let mut h = Harness::new(vec2(840., 560.));
    h.theme.interface_animations = false;
    let anchor = h.label("Bus");
    let saved = h.board();
    let (_, edit) = h.frame(vec![
        Event::PointerMoved(anchor),
        Event::MouseWheel {
            unit: MouseWheelUnit::Point,
            delta: vec2(0., -48.),
            phase: TouchPhase::Move,
            modifiers: Modifiers::CTRL,
        },
    ]);
    assert_eq!(edit, None);
    assert!(h.label("Bus").distance(anchor) < 1.5);
    let zoomed = h.canvas().camera;
    assert!(zoomed.zoom < 1.);
    for parent in [Some(Id::new("floating-mixer")), None] {
        h.parent = parent;
        assert!(h.label("Bus").distance(anchor) < 1.5);
        assert!((h.canvas().camera.zoom - zoomed.zoom).abs() < 0.0001);
        assert_eq!(h.board(), saved);
    }
}

#[test]
fn uniform_mixer_scrollable_inserts_take_the_wheel_before_the_canvas() {
    let mut h = Harness::new(vec2(620., 490.));
    let track = &mut h.doc.project.as_mut().unwrap().tracks[0];
    for i in 2..=6 {
        track.inserts.push(Insert {
            id: format!("reserve_{i}"),
            latency_frames: 0,
            device: None,
        });
    }
    h.label("Keys");
    let before = h.canvas();
    h.scroll(before.effect_lists[0].center(), vec2(0., -60.));
    assert_eq!(h.canvas().camera, before.camera);
}

#[test]
fn uniform_mixer_zoom_keeps_layout_and_maps_title_drags_back_to_world_points() {
    let mut h = Harness::new(vec2(840., 560.));
    h.theme.interface_animations = false;
    let keys = h.label("Keys");
    let pitch = h.label("Bus").x - keys.x;
    let saved = h.board();
    let selection = h.canvas().selected;
    zoom::queue(&h.ctx, "mixer", zoom::Command::Out);
    let at = h.label("Keys");
    let scale = h.canvas().camera.zoom;
    assert!(scale < 1.);
    assert!((h.label("Bus").x - at.x - pitch * scale).abs() < 1.);
    assert_eq!(h.canvas().selected, selection);
    assert_eq!(h.board(), saved);
    h.drag(at, at + vec2(42., 37.), PointerButton::Primary);
    let moved = h.board();
    let delta = moved.0["keys"].at - saved.0["keys"].at;
    assert!((delta.x * pitch * scale - 42.).abs() < 0.5);
    assert_eq!(moved.0["other"], saved.0["other"]);
    assert_eq!(moved.0[MASTER], saved.0[MASTER]);
}

#[test]
fn uniform_network_focus_expires_when_the_editor_is_no_longer_drawn() {
    let mut h = Harness::new(vec2(1220., 790.));
    h.theme.interface_animations = false;
    assert!(!network_focused(&h.ctx));
    assert_eq!(h.click(h.label("Chains")), None);
    h.label("Group modules");
    assert!(network_focused(&h.ctx));
    let mixer = h.canvas().camera;
    zoom::queue(&h.ctx, "network", zoom::Command::Out);
    assert_eq!(h.frame(vec![]).1, None);
    assert_eq!(h.canvas().camera, mixer);
    for _ in 0..2 {
        h.ctx
            .run_ui(RawInput::default(), |_| {})
            .textures_delta
            .clear();
    }
    assert!(!network_focused(&h.ctx));
}

#[test]
fn network_ownership_fails_closed_and_refreshes_on_a_new_snapshot() {
    let ctx = Context::default();
    let (mut doc, _) = crate::arrangement::tests::document();
    doc.source = "# velto-network {bad json}\n".into();
    let locks = managed(&ctx, &doc);
    assert!(locks.invalid);
    assert!(network_output(&ctx, &doc, "keys"));
    assert!(locks.instrument("keys", "slot"));
    doc.revision += 1;
    doc.source.clear();
    assert!(!network_output(&ctx, &doc, "keys"));
    assert!(!managed(&ctx, &doc).instrument("keys", "slot"));
}
