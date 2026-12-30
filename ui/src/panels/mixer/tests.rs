use super::*;
use crate::theme::Theme;
use velto_protocol::routing::Insert;

struct Harness {
    ctx: Context,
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
    let h = Harness::new(vec2(375., 420.));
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
    let mut h = Harness::new(vec2(356., 490.));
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
        let mut harness = Harness::new(vec2(375., 540.));
        harness.online = mode != "offline";
        if mode == "invalid" {
            harness.doc.error = Some("Invalid project source".into());
        }
        let (frame, command) = harness.frame(vec![]);
        assert_eq!(command, None);
        let selector = locate(&frame, |text, pos| {
            text.ends_with("Master") && pos.x < harness.theme.strip && pos.y > 450.
        })
        .expect("Missing track output selector at the bottom of the mixer");
        assert_eq!(harness.click(selector), None);
        if mode == "online" {
            let frame = harness.frame(vec![]).0;
            let bus = locate(&frame, |text, pos| text.starts_with("Bus") && pos.y > 350.)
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
fn short_mixer_pins_ports_without_hiding_the_scrollable_channel_or_output() {
    let h = Harness::new(vec2(375., 122.));
    let cable = |frame: &FullOutput| {
        frame
            .shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                Shape::CubicBezier(curve) => Some(curve.points[0]),
                _ => None,
            })
            .expect("Missing the selected track's cable")
    };
    let top = h.frame(vec![]).0;
    let name = locate(&top, |text, _| text == "Keys").expect("Missing the first channel");
    assert!(locate(&top, |text, _| text == "Stereo out").is_none());
    let bottom = h.scroll(name, vec2(0., -600.));
    assert!(locate(&bottom, |text, _| text == "Stereo out").is_some());
    assert!((cable(&top).y - cable(&bottom).y).abs() < 2.);
}

#[test]
fn mixer_routing_footer_stays_pinned_and_scrolls_with_its_channel() {
    let mut harness = Harness::new(vec2(375., 246.));
    let frame = harness.frame(vec![]).0;
    assert!(locate(&frame, |text, _| text == "Routing").is_none());
    assert!(
        frame
            .shapes
            .iter()
            .any(|s| matches!(&s.shape, Shape::CubicBezier(_)))
    );
    let master = |frame: &FullOutput| locate(frame, |text, _| text == "Stereo out");
    let track_name = |frame: &FullOutput| locate(frame, |text, _| text == "Keys");
    let initial = master(&frame).expect("Missing master output in the routing footer");
    assert!(track_name(&frame).is_some());

    let frame = harness.scroll(initial, vec2(0., -600.));
    assert!(track_name(&frame).is_none());
    assert!((master(&frame).unwrap().y - initial.y).abs() < 2.);

    harness.size = vec2(204., 286.);
    let frame = harness.frame(vec![]).0;
    assert!(master(&frame).is_none());
    let frame = harness.scroll(pos2(140., 260.), vec2(-600., 0.));
    let resized = master(&frame).expect("Missing master output after horizontal scroll");
    assert!(resized.x < harness.size.x);
    let scroll = harness.ctx.global_style().spacing.scroll;
    let scrollbar_height = scroll.bar_width + scroll.bar_inner_margin + scroll.bar_outer_margin;
    assert!((resized.y - initial.y - (40. - scrollbar_height)).abs() < 6.);
}
