use super::*;
use crate::preview;
use serde_json::json;

fn document() -> Document {
    let track = |id: &str, name: &str, output: Option<&str>| {
        json!({"id":id,"name":name,"color":[91,150,240],"line":1,"sound":"sine",
            "gain_db":0,"pan":0,"mute":false,"solo":false,"clips":[],"output":output})
    };
    let mut room = track("room", "Room", None);
    room["sends"] = json!([{"id":"duck","tap":"post","target":"hats:slot","gain_db":0}]);
    let mut hats = track("hats", "Soft Hats", Some("bus"));
    hats["inserts"] = json!([{"id":"slot","latency_frames":0}]);
    let mut keys = track("keys", "Keys", None);
    keys["sends"] = json!([{"id":"wet","tap":"pre","target":"room","gain_db":-9}]);
    serde_json::from_value(json!({
        "file":"fixture.velto","source":"","revision":42,
        "project":{"id":"fixture","id_persisted":true,"title":"Routing","tempo":120,
            "meter":[4,4],"bars":1,"sections":[],"tracks":[
                track("kick", "Low Kick", Some("bus")), hats, track("bus", "Bus", None),
                room, keys, track("other", "Bus", None)
            ]}
    }))
    .unwrap()
}

#[test]
fn choices_exclude_current_output_self_and_all_upstream_tracks() {
    let doc = document();
    let project = doc.project.as_ref().unwrap();
    let bus = &project.tracks[2];
    assert_eq!(
        Mode::Output.choices(project, bus),
        HashSet::from(["other".to_owned()])
    );
    let kick = &project.tracks[0];
    let targets = Mode::Output.choices(project, kick);
    assert!(targets.contains(MASTER));
    assert!(!targets.contains("bus"));
    assert!(!targets.contains("missing"));
    assert_eq!(
        Mode::Output.command(&doc, kick, MASTER),
        Some(json!({
            "op":"edit_track","action":"update","track":"kick","revision":42,"output":"@master"
        }))
    );
    assert!(Mode::Output.command(&doc, kick, "bus").is_none());
}

struct Panel {
    ctx: Context,
    doc: Document,
    status: Status,
    surface: Surface,
    viewport: ViewportId,
    copy: u8,
    online: bool,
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

fn label(output: &FullOutput, name: &str) -> Pos2 {
    output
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

fn cables(output: &FullOutput) -> Vec<(Pos2, Pos2)> {
    output
        .shapes
        .iter()
        .filter_map(|s| match &s.shape {
            Shape::CubicBezier(c) => Some((c.points[0], c.points[3])),
            _ => None,
        })
        .collect()
}

impl Panel {
    fn new(surface: Surface) -> Self {
        let panel = Self {
            ctx: Context::default(),
            doc: document(),
            status: Status {
                track: Some("bus".into()),
                ..Default::default()
            },
            surface,
            viewport: ViewportId::ROOT,
            copy: 0,
            online: true,
        };
        let output = panel.idle(vec![]);
        panel.check_initial_routing(&output);
        panel.idle(vec![]);
        panel
    }

    fn check_initial_routing(&self, output: &FullOutput) {
        match self.surface {
            Surface::Arrangement => {
                assert!(cables(output).is_empty());
                assert!(self.click(label(output, "Routing")).is_none());
            }
            Surface::Mixer => {
                assert_eq!(cables(output).len(), 3);
                assert!(!output.shapes.iter().any(|s| {
                    matches!(&s.shape, Shape::Text(t) if t.galley.text() == "Routing")
                }));
            }
        }
    }

    fn rect(&self, row: usize) -> Rect {
        let index = row as f32;
        match self.surface {
            Surface::Arrangement => {
                Rect::from_min_size(pos2(50., 100. + 48. * index), vec2(42., 48.))
            }
            Surface::Mixer => Rect::from_min_size(pos2(20. + 90. * index, 150.), vec2(80., 42.)),
        }
    }

    fn input(&self, row: usize) -> Pos2 {
        let r = self.rect(row);
        if row == 6 {
            r.center()
        } else {
            r.center() - vec2(r.width() / 4., 0.)
        }
    }

    fn output(&self, row: usize) -> Pos2 {
        let r = self.rect(row);
        r.center() + vec2(r.width() / 4., 0.)
    }

    fn frame(&self, events: Vec<Event>) -> (FullOutput, Option<Value>) {
        let mut raw = RawInput {
            viewport_id: self.viewport,
            focused: true,
            events,
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(720., 540.))),
            ..Default::default()
        };
        raw.viewports.entry(self.viewport).or_default();
        let mut command = None;
        let mut output = self.ctx.run_ui(raw, |ui| {
            ui.push_id(self.copy, |ui| {
                if !self.online {
                    ui.disable();
                }
                let mut view = View::new(ui, &self.doc, &self.status, false, self.surface);
                ui.horizontal(|ui| view.toolbar(ui));
                let tracks = &self.doc.project.as_ref().unwrap().tracks;
                view.selector(ui, &tracks[0], 100.);
                if view.active() {
                    for (i, track) in tracks.iter().enumerate() {
                        view.ports(ui, Some(track), self.rect(i));
                    }
                    view.ports(ui, None, self.rect(6));
                }
                if let Some(edit) = view.finish(ui) {
                    assert!(command.replace(edit).is_none());
                }
            });
            crate::cursor::finish(ui.ctx(), &crate::cursor::Settings::default());
        });
        output.textures_delta.clear();
        (output, command)
    }

    fn idle(&self, events: Vec<Event>) -> FullOutput {
        let (output, command) = self.frame(events);
        assert_eq!(command, None);
        output
    }

    fn click(&self, at: Pos2) -> Option<Value> {
        self.idle(pointer(at, true));
        self.frame(pointer(at, false)).1
    }

    fn drag(&self, row: usize, to: Pos2) -> FullOutput {
        self.idle(pointer(self.output(row), true));
        let preview = self.idle(vec![Event::PointerMoved(to)]);
        assert!(DragAndDrop::has_payload_of_type::<Drag>(&self.ctx));
        preview
    }
}

#[test]
fn routing_drag_uses_themed_copy_forbidden_and_move_cursors() {
    let panel = Panel::new(Surface::Mixer);
    let valid = panel.drag(2, panel.input(5)).platform_output;
    assert_eq!(valid.cursor_icon, CursorIcon::Copy);
    let invalid = panel
        .idle(vec![Event::PointerMoved(panel.input(0))])
        .platform_output;
    assert_eq!(invalid.cursor_icon, CursorIcon::NotAllowed);
    let empty = pos2(420., 240.);
    let free = panel.idle(vec![Event::PointerMoved(empty)]).platform_output;
    assert_eq!(free.cursor_icon, CursorIcon::Grabbing);
    let images = [valid, invalid, free].map(|out| out.cursor_image.unwrap());
    assert_ne!(images[0], images[1]);
    assert_ne!(images[1], images[2]);
    let released = panel.idle(pointer(empty, false)).platform_output;
    assert_eq!(released.cursor_icon, CursorIcon::Default);
}

#[test]
fn mixer_modes_stay_active_without_enabling_arrangement_routing() {
    let mut panel = Panel::new(Surface::Mixer);
    for (current, next) in [
        ("Main output", "Parallel send"),
        ("Parallel send", "Sidechain"),
        ("Sidechain", "Main output"),
    ] {
        let open = label(&panel.idle(vec![]), &format!("{current}  ▼"));
        assert_eq!(panel.click(open), None);
        panel.idle(vec![]);
        let choice = label(&panel.idle(vec![]), next);
        assert_eq!(panel.click(choice), None);
        label(&panel.idle(vec![]), &format!("{next}  ▼"));
        panel.surface = Surface::Arrangement;
        let frame = panel.idle(vec![]);
        assert!(cables(&frame).is_empty());
        label(&frame, "Routing");
        panel.surface = Surface::Mixer;
    }
    assert_eq!(cables(&panel.idle(vec![])).len(), 3);
}

#[test]
fn both_surfaces_draw_only_selected_inputs_and_output_then_commit_once() {
    for surface in [Surface::Arrangement, Surface::Mixer] {
        let panel = Panel::new(surface);
        let wires = cables(&panel.idle(vec![]));
        assert_eq!(wires.len(), 3);
        for (from, to) in [(0, 2), (1, 2), (2, 6)] {
            assert!(wires.contains(&(panel.output(from), panel.input(to))));
        }
        let to = panel.input(5);
        let preview = panel.drag(2, to);
        let highlighted: Vec<_> = preview
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                Shape::Circle(c) if c.radius == 8. => Some(c.center),
                _ => None,
            })
            .collect();
        assert_eq!(highlighted, vec![to]);
        assert_eq!(
            panel.frame(pointer(to, false)).1,
            Some(json!({
                "op":"edit_track","action":"update","revision":42,"track":"bus","output":"other"
            }))
        );
        panel.idle(vec![]);
        let master = panel.input(6);
        panel.drag(0, master);
        assert_eq!(
            panel.frame(pointer(master, false)).1,
            Some(json!({
                "op":"edit_track","action":"update","revision":42,"track":"kick","output":"@master"
            }))
        );
        panel.idle(vec![]);
    }
}

#[test]
fn output_preview_replaces_the_old_wire_on_release_and_follows_the_track_across_panels() {
    let mut panel = Panel::new(Surface::Arrangement);
    panel.status.track = Some("kick".into());
    let to = panel.input(3);
    let last = panel.drag(0, to);
    assert!(cables(&last).contains(&(panel.output(0), to)));
    let (released, command) = panel.frame(pointer(to, false));
    assert_eq!(
        command,
        Some(json!({
            "op":"edit_track","action":"update","track":"kick","revision":42,"output":"room"
        }))
    );
    let check = |p: &Panel, out: &FullOutput| {
        assert_eq!(cables(out), [(p.output(0), p.input(3))]);
        assert!(
            !out.shapes
                .iter()
                .any(|s| matches!(&s.shape, Shape::Circle(c) if c.radius == 8.))
        );
        assert!(!DragAndDrop::has_payload_of_type::<Drag>(&p.ctx));
    };
    check(&panel, &released);
    let ticket = preview::dispatch(&panel.ctx, command.as_ref()).unwrap();
    for i in 0..12 {
        if i == 4 {
            panel.surface = Surface::Mixer;
            panel.viewport = ViewportId::from_hash_of("detached");
        }
        if i == 8 {
            preview::reply(
                &panel.ctx,
                ticket,
                &json!({"ok":true,"result":{"revision":43}}),
            );
        }
        let frame = panel.idle(vec![]);
        check(&panel, &frame);
        label(&frame, "Room");
    }
    let to = panel.input(3);
    panel.drag(0, to);
    check(&panel, &panel.idle(pointer(to, false)));
    let kick = &mut panel.doc.project.as_mut().unwrap().tracks[0];
    assert_eq!(output(kick), "bus");
    kick.output = Some("room".into());
    panel.doc.revision += 1;
    preview::document(&panel.ctx, panel.doc.revision);
    check(&panel, &panel.idle(vec![]));
}

#[test]
fn output_preview_yields_to_rejection_conflict_and_invalid_endpoints() {
    for reason in [
        "unsent",
        "rejected",
        "unchanged",
        "offline",
        "conflict",
        "missing",
        "error",
        "project",
    ] {
        let mut panel = Panel::new(Surface::Mixer);
        panel.status.track = Some("kick".into());
        let to = panel.input(5);
        panel.drag(0, to);
        let (release, request) = panel.frame(pointer(to, false));
        assert_eq!(cables(&release), [(panel.output(0), to)]);
        let command = request.unwrap();
        if reason == "unsent" {
            assert!(preview::dispatch(&panel.ctx, None).is_none());
        } else {
            let ticket = preview::dispatch(&panel.ctx, Some(&command)).unwrap();
            assert_eq!(cables(&panel.idle(vec![])), [(panel.output(0), to)]);
            match reason {
                "rejected" => {
                    preview::reply(&panel.ctx, ticket, &json!({"ok":false,"code":"conflict"}));
                }
                "unchanged" => {
                    preview::reply(
                        &panel.ctx,
                        ticket,
                        &json!({"ok":true,"result":{"revision":42}}),
                    );
                }
                "offline" => preview::offline(&panel.ctx),
                "conflict" => panel.doc.revision += 1,
                "missing" => {
                    panel.doc.project.as_mut().unwrap().tracks.pop();
                }
                "error" => panel.doc.error = Some("Invalid project".into()),
                "project" => panel.doc.project.as_mut().unwrap().id = "another".into(),
                _ => unreachable!(),
            }
        }
        assert_eq!(
            cables(&panel.idle(vec![])),
            [(panel.output(0), panel.input(2))],
            "{reason}"
        );
    }
}

#[test]
fn menu_and_drag_identify_equal_names_by_id_and_use_the_same_edit() {
    let panel = Panel::new(Surface::Mixer);
    let to = panel.input(5);
    panel.drag(0, to);
    let drag = panel.frame(pointer(to, false)).1.unwrap();
    assert_eq!(drag["track"], "kick");
    assert_eq!(drag["output"], "other");
    assert!(panel.click(label(&panel.idle(vec![]), "Bus")).is_none());
    let menu = panel.idle(vec![]);
    assert_eq!(panel.click(label(&menu, "Bus · other")), Some(drag));
    panel.idle(vec![]);
}

#[test]
fn invalid_targets_and_interrupted_drags_do_not_write() {
    for to in [Some(0), Some(2), Some(3), Some(4), None] {
        let panel = Panel::new(Surface::Arrangement);
        let at = to.map_or(pos2(420., 160.), |row| panel.input(row));
        panel.drag(2, at);
        panel.idle(pointer(at, false));
        assert!(!DragAndDrop::has_payload_of_type::<Drag>(&panel.ctx));
    }
    for reason in [
        "revision", "file", "project", "offline", "error", "gone", "focus", "escape", "missing",
    ] {
        let mut panel = Panel::new(Surface::Mixer);
        let to = panel.input(5);
        panel.drag(0, to);
        match reason {
            "revision" => panel.doc.revision += 1,
            "file" => panel.doc.file = "another.velto".into(),
            "project" => panel.doc.project.as_mut().unwrap().id = "other".into(),
            "offline" => panel.online = false,
            "error" => panel.doc.error = Some("Invalid project".into()),
            "missing" => {
                panel.doc.project.as_mut().unwrap().tracks.pop();
            }
            "gone" => {
                panel.idle(vec![Event::PointerGone]);
            }
            "focus" => {
                panel.idle(vec![Event::WindowFocused(false)]);
            }
            "escape" => {
                panel.idle(vec![Event::Key {
                    key: Key::Escape,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: Modifiers::NONE,
                }]);
            }
            _ => unreachable!(),
        }
        panel.idle(pointer(to, false));
        assert!(
            !DragAndDrop::has_payload_of_type::<Drag>(&panel.ctx),
            "{reason}"
        );
    }
}

#[test]
fn other_viewports_panels_and_copies_do_not_receive_a_drag() {
    for scope in ["viewport", "surface", "copy"] {
        let mut panel = Panel::new(Surface::Arrangement);
        let other = |panel: &mut Panel| match scope {
            "viewport" => panel.viewport = ViewportId::from_hash_of("detached"),
            "surface" => panel.surface = Surface::Mixer,
            _ => panel.copy = 1,
        };
        other(&mut panel);
        let output = panel.idle(vec![]);
        panel.check_initial_routing(&output);
        panel.viewport = ViewportId::ROOT;
        panel.surface = Surface::Arrangement;
        panel.copy = 0;
        panel.idle(vec![]);
        panel.drag(0, panel.input(5));
        other(&mut panel);
        panel.idle(pointer(panel.input(5), false));
    }
}
