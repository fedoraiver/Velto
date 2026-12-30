use super::*;
use crate::{music_controls::Controls, plugins::Manager};
use velto_protocol::{plugins::PluginFormat, routing::SendRoute};

fn fixture() -> Document {
    let (mut doc, _) = crate::arrangement::tests::document();
    doc.project.as_mut().unwrap().tracks[0].inserts = vec![
        Insert {
            id: "reserved".into(),
            latency_frames: 8,
            device: None,
        },
        Insert {
            id: "slot".into(),
            latency_frames: 0,
            device: Some(
                PluginDevice::new(
                    PluginFormat::Clap,
                    "instance".into(),
                    "fixture.effect",
                    None,
                    false,
                )
                .unwrap(),
            ),
        },
    ];
    doc
}

fn frame(ctx: &Context, doc: &Document, events: Vec<Event>) -> (FullOutput, Option<Value>) {
    let mut command = None;
    let mut output = ctx.run_ui(
        RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(650., 580.))),
            focused: true,
            events,
            ..Default::default()
        },
        |ui| {
            command = mixer(
                ui,
                doc,
                &Status::default(),
                Controls {
                    theme: &Theme::default(),
                    options: Default::default(),
                    sensitivity: 1.,
                    zh: false,
                },
                &Manager::default(),
                &mut Default::default(),
                |_| {},
            );
        },
    );
    output.textures_delta.clear();
    (output, command)
}

fn locate(ctx: &Context, doc: &Document, label: &str) -> Option<Pos2> {
    let (output, request) = frame(ctx, doc, vec![]);
    assert_eq!(request, None);
    output.shapes.iter().find_map(|shape| match &shape.shape {
        Shape::Text(t) if t.galley.text() == label => {
            Some(t.pos + t.galley.rect.center().to_vec2())
        }
        _ => None,
    })
}

fn click(ctx: &Context, doc: &Document, label: &str) -> Option<Value> {
    let pos = locate(ctx, doc, label).unwrap_or_else(|| panic!("Missing {label}"));
    let pointer = |pressed| {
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
    assert_eq!(frame(ctx, doc, pointer(true)).1, None);
    frame(ctx, doc, pointer(false)).1
}

#[test]
fn reserved_insert_keeps_its_position_and_bypass_targets_the_instance_once() {
    let ctx = Context::default();
    let mut doc = fixture();
    for bypassed in [true, false] {
        assert_eq!(click(&ctx, &doc, "2…"), None);
        assert_eq!(
            click(&ctx, &doc, "Bypass"),
            Some(json!({
                "op":"edit_plugin_device","action":"bypass","instance":"instance",
                "revision":doc.revision,"bypassed":bypassed,
            }))
        );
        assert_eq!(frame(&ctx, &doc, vec![]).1, None);
        doc.revision += 1;
        doc.project.as_mut().unwrap().tracks[0].inserts[1]
            .device
            .as_mut()
            .unwrap()
            .bypassed = bypassed;
    }
}

#[test]
fn remove_requires_confirmation_for_the_current_revision() {
    let ctx = Context::default();
    let mut doc = fixture();
    let begin = |doc: &Document| {
        assert_eq!(click(&ctx, doc, "2…"), None);
        assert_eq!(click(&ctx, doc, "Remove effect…"), None);
    };
    begin(&doc);
    assert_eq!(click(&ctx, &doc, "Cancel"), None);
    begin(&doc);
    doc.revision += 1;
    assert!(locate(&ctx, &doc, "Remove effect").is_none());
    begin(&doc);
    assert_eq!(
        click(&ctx, &doc, "Remove effect"),
        Some(json!({
            "op":"edit_plugin_device","action":"delete","instance":"instance","revision":doc.revision,
        }))
    );
    assert_eq!(frame(&ctx, &doc, vec![]).1, None);
}

#[test]
fn instrument_shared_and_unclassified_labels_open_only_the_displayed_instance() {
    for (label, shared, known) in [
        ("1 · Instrument", false, true),
        ("1 · Shared instrument", true, false),
        ("instance", false, false),
    ] {
        let ctx = Context::default();
        let mut doc = fixture();
        let project = doc.project.as_mut().unwrap();
        project.tracks[0].inserts.remove(0);
        if shared {
            project.instrument_parts.push(serde_json::from_value(json!({
                "id":"part","track":"keys","instance":"instance","name":"Keys","midi_channel":1,"output":1
            })).unwrap());
        }
        let mut catalog = PluginCatalog::default();
        if known {
            project.tracks[0].inserts[0]
                .device
                .as_mut()
                .unwrap()
                .fingerprint = Some("a".repeat(64));
            catalog.modules.push(serde_json::from_value(json!({
                "format":"clap","id":"test","path":"test.clap","source":"cache",
                "fingerprint":"a".repeat(64),"duplicates":[],
                "classes":[{"cid":"fixture.effect","name":"Keys","vendor":"Test","role":"instrument"}]
            })).unwrap());
        }
        let project = doc.project.as_ref().unwrap();
        let track = &project.tracks[0];
        let channel = Channel {
            doc: &doc,
            project,
            track,
            zh: false,
        };
        let desktop = crate::Desktop::default();
        let view = json!({"window":"main","panel":"mixer","track":track.id,
            "windowFocus":true,"terminalFocus":false,"revision":doc.revision});
        let draw = |events| {
            let mut output = ctx.run_ui(
                RawInput {
                    events,
                    focused: true,
                    ..Default::default()
                },
                |ui| {
                    crate::mouse::prepare(ui.ctx(), &desktop, &Default::default(), &view, false);
                    ui.horizontal(|ui| {
                        assert_eq!(channel.row(ui, &catalog, 1, &track.inserts[0]), None);
                    });
                },
            );
            output.textures_delta.clear();
            output
        };
        let output = draw(vec![]);
        let pos = output
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                Shape::Text(t) if t.galley.text() == label => {
                    Some(t.pos + t.galley.rect.center().to_vec2())
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("Missing {label}"));
        for count in 1..=2 {
            for pressed in [true, false] {
                draw(vec![
                    Event::PointerMoved(pos),
                    Event::PointerButton {
                        pos,
                        pressed,
                        button: PointerButton::Primary,
                        modifiers: Modifiers::NONE,
                    },
                ]);
            }
            let intent = ctx.data(|d| d.get_temp::<(u64, String)>(Id::new("velto-open-plugin")));
            assert_eq!(
                intent,
                (count == 2).then(|| (doc.revision, "instance".to_owned()))
            );
            assert!(!Popup::is_any_open(&ctx));
        }
    }
}

#[test]
fn offline_first_slot_requires_a_choice_and_shared_instruments_stay_locked() {
    let ctx = Context::default();
    let mut doc = fixture();
    doc.project.as_mut().unwrap().tracks[0].inserts.remove(0);
    assert_eq!(click(&ctx, &doc, "1?"), None);
    assert!(locate(&ctx, &doc, "Bypass").is_none());
    assert_eq!(click(&ctx, &doc, "Treat as effect"), None);
    assert_eq!(click(&ctx, &doc, "1…"), None);
    assert!(locate(&ctx, &doc, "Bypass").is_some());
    doc.revision += 1;
    doc.project.as_mut().unwrap().instrument_parts.push(serde_json::from_value(json!({
        "id":"part","track":"keys","instance":"instance","name":"Keys","midi_channel":1,"output":1
    })).unwrap());
    assert!(locate(&ctx, &doc, "1…").is_none());
    assert!(locate(&ctx, &doc, "1?").is_none());
}

#[test]
fn routed_inserts_allow_bypass_but_block_removal() {
    let ctx = Context::default();
    let mut doc = fixture();
    let project = doc.project.as_mut().unwrap();
    let send = SendRoute {
        id: "key".into(),
        target: "keys:slot:2".into(),
        tap: Tap::Pre,
        gain_db: 0.,
    };
    project.tracks[1].sends.push(send);
    assert_eq!(click(&ctx, &doc, "2…"), None);
    assert!(locate(&ctx, &doc, "Remove effect…").is_none());
    assert!(locate(&ctx, &doc, "Bypass").is_some());
    let project = doc.project.as_mut().unwrap();
    project.tracks[1].sends.clear();
    let track = &mut project.tracks[0];
    track.sends.push(SendRoute {
        id: "return".into(),
        target: "other".into(),
        gain_db: 0.,
        tap: Tap::Output {
            insert: "slot".into(),
            bus: 1,
        },
    });
    let track = &project.tracks[0];
    assert!(connected(project, track, &track.inserts[1]));
    assert!(!connected(project, track, &track.inserts[0]));
}
