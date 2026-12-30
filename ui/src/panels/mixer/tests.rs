use super::*;
use crate::theme::Theme;
use std::cell::RefCell;
use velto_protocol::routing::Insert;

struct Harness {
    ctx: Context,
    layouts: RefCell<Layouts>,
    doc: Document,
    status: Status,
    theme: Theme,
    size: Vec2,
    online: bool,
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
    assert_eq!(h.click(h.label("Close")), None);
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
    h.drag(pos2(219., 127.), pos2(179., 139.), PointerButton::Middle);
    assert!(h.label("Bus").distance(bus + vec2(-40., 12.)) < 1.);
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
    assert!(board.arrange(project));
    assert!(board.0["other"].at.x < board.0["keys"].at.x);
    assert!(board.0["keys"].at.x < board.0[MASTER].at.x);
    let stable = board.clone();
    project.tracks[0].output = Some("other".into());
    assert!(!board.arrange(project));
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
    let stacked = h.board();
    assert!(stacked.0["keys"].at.y < stacked.0["other"].at.y);
    assert!(h.label("Bus").y > h.label("Keys").y);
    assert_eq!(h.click(h.label("Focus selection")), None);
    h.label("Sends and inserts");
    assert_eq!(h.click(h.label("Fit all")), None);
    assert_eq!(h.board(), stacked);
    assert_eq!(h.click(h.label("Single row")), None);
    assert_eq!(h.board(), row);
    assert_eq!(h.label("Keys"), keys);
    assert_eq!(h.click(h.label("−")), None);
    let output = h.frame(vec![]).0;
    assert!(locate(&output, |s, _| s == "Sends and inserts").is_none());
    assert!(locate(&output, |s, _| s == "M").is_some());
    assert_eq!(h.board(), row);
}

#[test]
fn fit_and_pointer_zoom_cover_negative_positions_and_tiny_viewports() {
    let world = Rect::from_min_max(pos2(-2000., -625.), pos2(900., 1290.));
    let view = Rect::from_min_size(pos2(71., 53.), vec2(210., 127.));
    let mut camera = board::Camera::default();
    camera.fit(view, world, false);
    let projected = camera.project(view, world);
    assert!(view.contains_rect(projected));
    let anchor = projected.min - view.min;
    camera.zoom_at(anchor, 1.6);
    assert!(camera.project(view, world).min.distance(projected.min) < 0.001);
    let stable = camera;
    camera.fit(Rect::NOTHING, world, false);
    assert_eq!(stable, camera);
    camera.fit(view, world, true);
    assert!(camera.zoom >= 1.);
    assert!(camera.project(view, world).top() >= view.top());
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
