use super::*;
use serde_json::json;
use velto_protocol::routing::{MAX_SENDS, SendRoute, Tap};

fn fixture() -> Document {
    let track = |id: &str| {
        json!({"id":id,"name":id,"color":[91,150,240],"line":1,"sound":"sine",
            "gain_db":0,"pan":0,"mute":false,"solo":false,"clips":[]})
    };
    let mut keys = track("keys");
    keys["output"] = json!("bus");
    keys["sends"] = json!([{"id":"wet","tap":"pre","target":"room","gain_db":-9}]);
    let mut room = track("room");
    room["inserts"] = json!([{"id":"duck","latency_frames":0}]);
    room["sends"] = json!([{"id":"echo","tap":"post","target":"hall","gain_db":-6}]);
    serde_json::from_value(json!({
        "file":"sends.velto","source":"","revision":7,
        "project":{"id":"p","id_persisted":true,"title":"Routes","tempo":120,
            "meter":[4,4],"bars":1,"sections":[],"tracks":[keys,track("bus"),room,track("hall")]}
    }))
    .unwrap()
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

struct Panel {
    ctx: Context,
    doc: Document,
    mode: Mode,
}

impl Panel {
    fn new(mode: Mode) -> Self {
        let ctx = Context::default();
        ctx.global_style_mut(|style| style.animation_time = 0.);
        let panel = Self {
            ctx,
            doc: fixture(),
            mode,
        };
        panel.idle(vec![]);
        panel
    }

    fn frame(&self, events: Vec<Event>) -> (FullOutput, Option<Value>) {
        let mut command = None;
        let mut output = self.ctx.run_ui(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(640., 520.))),
                focused: true,
                events,
                ..Default::default()
            },
            |ui| {
                let status = Status {
                    track: Some("room".into()),
                    ..Default::default()
                };
                let mut view = View::new(ui, &self.doc, &status, false, Surface::Arrangement);
                view.mode = Some(self.mode);
                for (i, track) in self.doc.project.as_ref().unwrap().tracks.iter().enumerate() {
                    let rect = Rect::from_min_size(pos2(40., 40. + i as f32 * 50.), vec2(42., 50.));
                    view.ports(ui, Some(track), rect);
                }
                if let Some(edit) = view.finish(ui) {
                    assert!(command.replace(edit).is_none());
                }
            },
        );
        output.textures_delta.clear();
        (output, command)
    }

    fn idle(&self, events: Vec<Event>) -> FullOutput {
        let (output, edit) = self.frame(events);
        assert_eq!(edit, None);
        output
    }

    fn click(&self, at: Pos2) -> Option<Value> {
        self.idle(pointer(at, true));
        self.frame(pointer(at, false)).1
    }

    fn label(&self, label: &str) -> Pos2 {
        self.idle(vec![]);
        self.idle(vec![])
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                Shape::Text(t) if t.galley.text() == label => {
                    Some(t.pos + t.galley.rect.center().to_vec2())
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("Missing {label}"))
    }

    fn drag(&self, to: Pos2) {
        self.idle(pointer(pos2(71.5, 65.), true));
        self.idle(vec![Event::PointerMoved(to)]);
        assert!(DragAndDrop::has_payload_of_type::<Drag>(&self.ctx));
    }
}

#[test]
fn parallel_menu_and_drop_append_one_send_without_replacing_output() {
    let panel = Panel::new(Mode::Send);
    let target = pos2(50.5, 115.);
    let add = json!({"op":"edit_routing","revision":7,"track":"keys","kind":"send",
        "action":"add","tap":"post","target":"bus","gain_db":0});
    panel.drag(target);
    assert_eq!(panel.frame(pointer(target, false)).1, Some(add.clone()));
    panel.idle(vec![]);
    assert_eq!(panel.click(pos2(71.5, 65.)), None);
    assert_eq!(panel.click(panel.label("bus · bus")), Some(add));
    panel.idle(vec![]);
    assert_eq!(panel.click(pos2(71.5, 65.)), None);
    assert_eq!(
        panel.click(panel.label("Pre-fader")),
        Some(json!({
            "op":"edit_routing","revision":7,"track":"keys","kind":"send",
            "action":"update","tap":"post","id":"wet"
        }))
    );
}

#[test]
fn send_gain_drag_commits_only_the_addressed_level_on_release() {
    let panel = Panel::new(Mode::Send);
    assert_eq!(panel.click(pos2(71.5, 65.)), None);
    panel.idle(vec![]);
    let at = panel
        .idle(vec![])
        .shapes
        .iter()
        .find_map(|s| match &s.shape {
            Shape::Text(t) if t.galley.text().ends_with(" dB") => {
                Some(t.pos + t.galley.rect.center().to_vec2())
            }
            _ => None,
        })
        .unwrap();
    panel.idle(pointer(at, true));
    panel.idle(vec![Event::PointerMoved(at + vec2(12., 0.))]);
    let end = at + vec2(28., 0.);
    panel.idle(vec![Event::PointerMoved(end)]);
    let edit = panel.frame(pointer(end, false)).1.unwrap();
    assert_eq!(edit["op"], "set_parameter");
    assert_eq!(edit["revision"], 7);
    assert_eq!(edit["address"], "send:keys:wet:gain");
    assert!(edit["value"].as_f64().unwrap() > -9.);
    panel.idle(vec![]);
}

#[test]
fn parallel_routes_match_both_directions_and_reject_cycles_capacity_and_stale_drops() {
    let mut panel = Panel::new(Mode::Send);
    let tracks = &panel.doc.project.as_ref().unwrap().tracks;
    let mut connections = Vec::new();
    for track in tracks {
        Mode::Send.each_target(track, |to| {
            connections.push((track.id.clone(), to.to_owned()))
        });
    }
    assert_eq!(
        connections,
        [
            ("keys".to_owned(), "room".to_owned()),
            ("room".to_owned(), "hall".to_owned())
        ]
    );
    for to in ["hall", "keys", "room", MASTER, "missing", "room:duck"] {
        assert!(Mode::Send.command(&panel.doc, &tracks[3], to).is_none());
    }
    let to = pos2(50.5, 165.);
    panel.drag(to);
    panel.doc.revision += 1;
    panel.idle(pointer(to, false));
    let keys = &mut panel.doc.project.as_mut().unwrap().tracks[0];
    keys.sends = (0..MAX_SENDS)
        .map(|n| SendRoute {
            id: format!("send{n}"),
            tap: Tap::Post,
            target: "room".into(),
            gain_db: 0.,
        })
        .collect();
    let project = panel.doc.project.as_ref().unwrap();
    assert!(project.routing().is_ok());
    assert!(Mode::Send.choices(project, &project.tracks[0]).is_empty());
}
