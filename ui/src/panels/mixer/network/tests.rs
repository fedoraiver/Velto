use super::*;
use crate::arrangement::tests::document;
use std::collections::HashSet;
use velto_protocol::{
    network::PREFIX,
    plugins::{PluginDevice, PluginFormat},
};

fn fixture() -> (Document, Snapshot, Draft) {
    let (doc, _) = document();
    let project = doc.project.as_ref().unwrap();
    let snap = Snapshot::read(&doc, project).unwrap();
    let draft = snap.open(&project.tracks[0]);
    (doc, snap, draft)
}

fn effect(id: &str) -> Node {
    Node {
        id: id.into(),
        name: id.into(),
        kind: Kind::Effect,
        device: Some(
            PluginDevice::new(
                PluginFormat::Clap,
                format!("{id}_device"),
                "org.example.room",
                Some(&"a".repeat(64)),
                false,
            )
            .unwrap(),
        ),
    }
}

fn saved(doc: &Document, graph: &Network) -> Snapshot {
    let mut doc = doc.clone();
    doc.revision += 1;
    doc.source = format!("{PREFIX}{}\n", serde_json::to_string(graph).unwrap());
    Snapshot::read(&doc, doc.project.as_ref().unwrap()).unwrap()
}

#[test]
fn serial_insert_preserves_upstream_cable_and_places_instrument_first() {
    let (_, snap, mut draft) = fixture();
    draft
        .add(&snap, effect("room"), Insert::Serial(None))
        .unwrap();
    let cable = draft.graph.edges[1].id.clone();
    draft
        .add(&snap, effect("echo"), Insert::Serial(Some(cable.clone())))
        .unwrap();
    assert_eq!(draft.graph.edges[1].to, "echo");
    draft.delete("echo");
    assert!(
        draft
            .graph
            .edges
            .iter()
            .any(|e| e.id == cable && e.from == "room" && e.to == OUTPUT)
    );
    let keyboard = Node {
        kind: Kind::Instrument,
        ..effect("keyboard")
    };
    draft.add(&snap, keyboard, Insert::Serial(None)).unwrap();
    let rows = draft.graph.plan().unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].inserts[0].id, "keyboard");
    assert_eq!(rows[0].output.as_deref(), Some("room"));
    assert_eq!(rows[1].id, "room");
}

#[test]
fn parallel_branch_and_group_copy_to_another_track_with_independent_ids() {
    let (doc, snap, mut draft) = fixture();
    draft
        .add(&snap, effect("room"), Insert::Serial(None))
        .unwrap();
    let before = draft.graph.clone();
    assert!(
        draft
            .add(&snap, effect("echo"), Insert::Parallel("absent".into()))
            .is_err()
    );
    assert_eq!(draft.graph, before);
    draft
        .add(&snap, effect("echo"), Insert::Parallel("room".into()))
        .unwrap();
    let selected = HashSet::from(["echo".to_owned(), "room".to_owned()]);
    let group = draft.group(&snap, &selected).unwrap();
    assert!(draft.group(&snap, &selected).is_err());
    let plan = draft.graph.plan().unwrap();
    let split = plan.iter().find(|r| !r.sends.is_empty()).unwrap();
    assert_eq!(split.output.as_deref(), Some("room"));
    assert_eq!(split.sends[0].target, "echo");
    let snap = saved(&doc, &draft.graph);
    let project = doc.project.as_ref().unwrap();
    let mut copy = snap.open(&project.tracks[1]);
    copy.template(&snap, &draft.graph).unwrap();
    assert_eq!(copy.graph.source, "other");
    assert_ne!(copy.graph.id, draft.graph.id);
    assert_ne!(copy.graph.groups[0].id, group);
    assert_eq!(copy.graph.groups[0].nodes.len(), 2);
    for (a, b) in draft.graph.nodes.iter().zip(&copy.graph.nodes) {
        assert_ne!(a.id, b.id);
        if let Some(device) = &a.device {
            let new = b.device.as_ref().unwrap();
            assert_ne!(new.instance_id, device.instance_id);
            assert_eq!(new.fingerprint, device.fingerprint);
        }
    }
    copy.graph.validate().unwrap();
    assert!(copy.template(&snap, &draft.graph).is_err());
    assert!(
        snap.open(&project.tracks[0])
            .template(&snap, &draft.graph)
            .is_err()
    );
    draft.delete(&group);
    assert!(draft.graph.groups.is_empty());
    assert_eq!(draft.graph.plan().unwrap(), plan);
}

#[test]
fn partial_graph_rejects_feedback_occupied_ports_and_dangling_submission() {
    let (doc, snap, mut draft) = fixture();
    for id in ["a", "b"] {
        draft.add(&snap, effect(id), Insert::Loose).unwrap();
    }
    for (a, b) in [
        (INPUT, OUTPUT),
        ("a", "a"),
        ("missing", "a"),
        (OUTPUT, "a"),
        ("a", INPUT),
    ] {
        assert!(!draft.connect(&snap, a, b));
    }
    assert!(draft.connect(&snap, "a", "b"));
    for (a, b) in [("b", "a"), ("a", "b"), (INPUT, "b"), ("a", OUTPUT)] {
        assert!(!draft.connect(&snap, a, b));
    }
    assert!(draft.preview(false).is_err());
    assert!(
        draft
            .submit(&snap, &doc.project.as_ref().unwrap().tracks[0])
            .is_err()
    );
    assert!(draft.connect(&snap, INPUT, "a"));
    assert!(draft.connect(&snap, "b", OUTPUT));
    draft.preview(false).unwrap();
    let edge = draft.graph.edges[0].id.clone();
    draft.delete(&edge);
    assert!(
        draft
            .submit(&snap, &doc.project.as_ref().unwrap().tracks[0])
            .is_err()
    );
    assert_eq!(draft.graph.nodes.len(), 2);
    let split = draft.junction(&snap, Kind::Split);
    let merge = draft.junction(&snap, Kind::Merge);
    assert!(!draft.connect(&snap, &split, &merge));
}

#[test]
fn only_a_confirmed_snapshot_clears_the_preview_and_deletion_is_explicit() {
    let (doc, snap, mut draft) = fixture();
    let track = &doc.project.as_ref().unwrap().tracks[0];
    assert!(draft.preview(true).is_err());
    draft
        .add(&snap, effect("room"), Insert::Serial(None))
        .unwrap();
    let graph = draft.graph.clone();
    assert!(draft.submit(&snap, track).is_err());
    draft.preview(false).unwrap();
    let command = draft.submit(&snap, track).unwrap();
    assert_eq!(
        command,
        json!({"op":"edit_network","revision":doc.revision,"network":graph})
    );
    draft.observe(&snap, track);
    assert_eq!(draft.review.as_ref(), Some(&graph));
    assert!(draft.dirty());
    let next = saved(&doc, &graph);
    draft.observe(&next, track);
    assert!(!draft.dirty());
    assert!(draft.review.is_none());
    draft.delete("room");
    assert!(draft.preview(false).is_err());
    draft.preview(true).unwrap();
    assert!(draft.review.as_ref().unwrap().nodes.is_empty());
    let mut remove = next.open(track);
    remove.preview(true).unwrap();
    let request = remove.submit(&next, track).unwrap();
    assert_eq!(
        request["network"],
        json!({"id":graph.id,"source":graph.source,"target":graph.target,"nodes":[],"edges":[],"groups":[]})
    );
    assert_eq!(remove.graph, graph);
}

#[test]
fn changed_revision_identity_conflicts_and_retained_checkpoints_never_get_overwritten() {
    let (mut doc, snap, mut draft) = fixture();
    draft
        .add(&snap, effect("room"), Insert::Serial(None))
        .unwrap();
    draft.preview(false).unwrap();
    let project = doc.project.as_ref().unwrap();
    let track = &project.tracks[0];
    let mut other = draft.graph.clone();
    other.nodes[0].name = "Edited elsewhere".into();
    let changed = saved(&doc, &other);
    let local = draft.graph.clone();
    draft.observe(&changed, track);
    assert!(draft.check_base(&changed, track).is_err());
    assert!(draft.submit(&changed, track).is_err());
    assert_eq!(draft.graph, local);
    doc.source = "plugin_state room_device held\nplugin_state instance_0001 held".into();
    let occupied = Snapshot::read(&doc, project).unwrap();
    assert!(draft.submit(&occupied, track).is_err());
    assert_ne!(draft.fresh(&occupied, "instance"), "instance_0001");
    doc.error = Some("Broken source".into());
    assert!(Snapshot::read(&doc, project).is_err());
}

#[test]
fn catalog_is_rechecked_after_preview_without_starting_any_plugin() {
    let (_, snap, mut draft) = fixture();
    draft
        .add(&snap, effect("room"), Insert::Serial(None))
        .unwrap();
    draft.preview(false).unwrap();
    let ctx = Context::default();
    let mut manager = crate::plugins::Manager::default();
    let check = |ok: bool| {
        ctx.run_ui(RawInput::default(), |ui| {
            assert_eq!(catalog::check(ui, &draft.base, &draft.graph).is_ok(), ok);
        })
        .textures_delta
        .clear();
    };
    check(false);
    for (pin, role, ok) in [
        ("a", "effect", true),
        ("b", "effect", false),
        ("a", "instrument", false),
    ] {
        let row = json!({"format":"clap","id":"room","path":"","source":"cache","scan":{"outcome":"success"},"fingerprint":pin.repeat(64),
            "classes":[{"cid":"org.example.room","name":"Room","vendor":"Test","role":role}],"duplicates":[]});
        manager.receive(
            "list_plugins",
            &json!({"ok":true,"result":{"busy":false,"discovered":true,"modules":[row]}}),
        );
        manager.receive("list_plugin_hosts",&json!({"ok":true,"result":{"revision":3,"hosts":[],"failed":[],"available":true,"formats":{"clap":true}}}));
        manager.publish_catalog(&ctx, true);
        check(ok);
    }
}

fn press(pos: Pos2, pressed: bool) -> Vec<Event> {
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

#[test]
fn network_picker_shows_one_product_and_pins_the_first_scanned_format() {
    let (_, snap, mut draft) = fixture();
    let ctx = Context::default();
    let mut manager = crate::plugins::Manager::default();
    let module = |format: PluginFormat, cid: &str, pin: &str, scan: Value| {
        json!({"format":format,"id":format.key(),"path":format!("Room.{}",format.extension()),
            "source":"cache","scan":scan,"fingerprint":pin.repeat(64),"duplicates":[],
            "classes":[{"cid":cid,"name":"Room","vendor":"Test","role":"effect"}]})
    };
    let scanned = json!({"outcome":"success"});
    manager.receive(
        "list_plugins",
        &json!({"ok":true,"result":{"busy":false,"discovered":true,
        "modules":[module(PluginFormat::Vst2, "41424344", "b", scanned.clone()),
            module(PluginFormat::Clap, "org.example.room", "a", scanned),
            module(PluginFormat::Vst3, &"1".repeat(32), "c", Value::Null)]}}),
    );
    manager.receive(
        "list_plugin_hosts",
        &json!({"ok":true,"result":{"revision":3,"hosts":[],"failed":[],
        "available":true,"formats":{"clap":true,"vst3":true,"vst2":true}}}),
    );
    manager.publish_catalog(&ctx, true);
    let mut query = "vst3".to_owned();
    let mut draw = |events| {
        let mut selected = None;
        let mut output = ctx.run_ui(
            RawInput {
                events,
                focused: true,
                ..Default::default()
            },
            |ui| {
                selected =
                    catalog::picker(ui, false, &mut query, &mut draft, &snap, &Insert::Loose);
            },
        );
        output.textures_delta.clear();
        (output, selected)
    };
    let (view, _) = draw(vec![]);
    let rows: Vec<_> = view
        .shapes
        .iter()
        .filter_map(|s| match &s.shape {
            Shape::Text(t) if t.galley.text().contains("Room") => Some(t),
            _ => None,
        })
        .collect();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].galley.text(), "Effect · Room · Test");
    let pos = rows[0].pos + rows[0].galley.rect.center().to_vec2();
    assert!(draw(press(pos, true)).1.is_none());
    let device = draw(press(pos, false)).1.unwrap().device.unwrap();
    assert_eq!(device.format, PluginFormat::Clap);
    assert_eq!(device.class_id, "org.example.room");
    assert_eq!(device.fingerprint, Some("a".repeat(64)));
}

#[test]
fn review_requires_an_explicit_apply_and_keeps_the_draft_after_dispatch() {
    let (mut doc, snap, mut draft) = fixture();
    draft
        .add(&snap, effect("room"), Insert::Serial(None))
        .unwrap();
    doc.source = format!("{PREFIX}{}", serde_json::to_string(&draft.graph).unwrap());
    let project = doc.project.as_ref().unwrap();
    let track = &project.tracks[0];
    let mut session = Session::new(Snapshot::read(&doc, project).unwrap().open(track));
    session.draft.graph.nodes[0].name = "Large room".into();
    session.draft.preview(false).unwrap();
    let ctx = Context::default();
    let mut frame = |events| {
        let mut command = None;
        let mut output = ctx.run_ui(
            RawInput {
                events,
                focused: true,
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(820., 440.))),
                ..Default::default()
            },
            |ui| {
                if let Some(request) = session.review(ui, &doc, track, false).unwrap() {
                    command = Some(request);
                }
            },
        );
        output.textures_delta.clear();
        (output, command)
    };
    let (output, command) = frame(vec![]);
    assert!(command.is_none());
    let apply = output
        .shapes
        .iter()
        .find_map(|clipped| match &clipped.shape {
            Shape::Text(text) if text.galley.text() == "Apply" => {
                Some(text.pos + text.galley.rect.center().to_vec2())
            }
            _ => None,
        })
        .unwrap();
    assert!(frame(press(apply, true)).1.is_none());
    let sent = frame(press(apply, false)).1.unwrap();
    assert_eq!(sent["op"], "edit_network");
    assert_eq!(sent["network"]["nodes"][0]["name"], "Large room");
    assert!(frame(vec![]).1.is_none());
    assert!(session.draft.review.is_some() && session.draft.dirty());
}

#[test]
fn canvas_connects_real_ports_and_cancels_on_pointer_loss() {
    let (doc, snap, mut draft) = fixture();
    draft.add(&snap, effect("room"), Insert::Loose).unwrap();
    let ctx = Context::default();
    ctx.global_style_mut(|style| style.animation_time = 0.);
    let mut canvas = Canvas::default();
    let mut frame = |events: Vec<Event>| {
        let mut output = ctx.run_ui(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(850., 400.))),
                events,
                focused: true,
                ..Default::default()
            },
            |ui| {
                canvas.show(
                    ui,
                    &mut draft,
                    &snap,
                    doc.project.as_ref().unwrap(),
                    View {
                        id: Id::new("test-network"),
                        theme: &Theme::default(),
                        zh: false,
                    },
                );
            },
        );
        output.textures_delta.clear();
        (output, draft.graph.edges.clone())
    };
    frame(vec![]);
    let (output, _) = frame(vec![]);
    let first = |radius: f32| {
        output
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                Shape::Circle(c) if c.radius == radius => Some(c.center),
                _ => None,
            })
            .min_by(|a, b| a.x.total_cmp(&b.x))
            .unwrap()
    };
    let from = first(6.);
    let to = first(5.);
    frame(press(from, true));
    frame(vec![Event::PointerMoved(to)]);
    frame(vec![Event::PointerGone]);
    assert!(frame(press(to, false)).1.is_empty());
    frame(press(from, true));
    frame(vec![Event::PointerMoved(to)]);
    let edges = frame(press(to, false)).1;
    assert_eq!(edges.len(), 1);
    assert_eq!((&*edges[0].from, &*edges[0].to), (INPUT, "room"));
}

#[test]
fn uniform_network_can_shrink_past_fit_and_connect_the_projected_ports() {
    use super::super::viewport::Camera;
    use crate::zoom::{Command, queue};

    let (doc, snap, mut draft) = fixture();
    draft.add(&snap, effect("room"), Insert::Loose).unwrap();
    let original = draft.graph.clone();
    let ctx = Context::default();
    let mut canvas = Canvas::default();
    canvas.select("room".into());
    let theme = Theme {
        interface_animations: false,
        ..Theme::default()
    };
    let view = View {
        id: Id::new("network-zoom"),
        theme: &theme,
        zh: false,
    };
    let id = view.id.with(("canvas", &draft.graph.source));
    let mut frame = |events: Vec<Event>, mut action: Option<Command>| {
        let mut output = ctx.run_ui(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(820., 400.))),
                events,
                focused: true,
                ..Default::default()
            },
            |ui| {
                if let Some(action) = action.take() {
                    queue(ui.ctx(), "network", action);
                }
                canvas.show(ui, &mut draft, &snap, doc.project.as_ref().unwrap(), view);
            },
        );
        output.textures_delta.clear();
        let camera = ctx.data(|d| d.get_temp::<Camera>(id)).unwrap();
        (camera, output, draft.graph.clone())
    };
    let fit = frame(vec![], Some(Command::Fit)).0;
    let first = frame(vec![], Some(Command::Out)).0;
    let second = frame(vec![], Some(Command::Out)).0;
    assert!(second.zoom < first.zoom && first.zoom < fit.zoom);
    let (stable, output, graph) = frame(vec![], None);
    assert_eq!(graph, original);
    assert!((second.zoom - stable.zoom).abs() < 0.00001);
    let pin = |radius: f32| {
        output
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                Shape::Circle(c) if (c.radius - radius * stable.zoom).abs() < 0.001 => {
                    Some(c.center)
                }
                _ => None,
            })
            .min_by(|a, b| a.x.total_cmp(&b.x))
            .unwrap()
    };
    let from = pin(6.);
    let to = pin(5.);
    assert!((to.x - from.x - 56. * stable.zoom).abs() < 0.01);
    frame(press(from, true), None);
    frame(vec![Event::PointerMoved(to)], None);
    let joined = frame(press(to, false), None).2;
    assert_eq!(joined.edges.len(), 1);
    assert_eq!(joined.edges[0].from, INPUT);
    assert_eq!(joined.edges[0].to, "room");
    frame(vec![], None);
    let midpoint = from.lerp(to, 0.5);
    frame(press(midpoint, true), None);
    assert_eq!(frame(press(midpoint, false), None).2, joined);
    assert_eq!(canvas.selected.as_ref(), Some(&joined.edges[0].id));
    assert_eq!(draft.revision, doc.revision);
    assert!(draft.review.is_none());
}
