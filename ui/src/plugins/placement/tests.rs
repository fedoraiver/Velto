use super::*;
use crate::{arrangement::tests::document, plugins::Manager};
use egui::{Event, Modifiers, PointerButton, Pos2, RawInput, Rect, Shape, vec2};
use velto_protocol::{
    plugins::{InstrumentPart, PluginModule, PluginSource},
    routing::Insert,
};

fn fixture() -> Arc<PluginCatalog> {
    let class = |id: &str, role| PluginClass {
        plugin_id: PluginFormat::Clap.plugin_id(id),
        cid: id.into(),
        name: id.into(),
        vendor: "Test".into(),
        role,
    };
    Arc::new(PluginCatalog {
        discovered: true,
        modules: vec![PluginModule {
            format: PluginFormat::Clap,
            id: "test".into(),
            path: "Fixture.clap".into(),
            source: PluginSource::Cache,
            classes: vec![
                class("Synth", PluginRole::Instrument),
                class("Delay", PluginRole::Effect),
                class("Legacy", PluginRole::Unknown),
            ],
            duplicates: vec![],
            error: None,
            fingerprint: Some("a".repeat(64)),
        }],
        ..Default::default()
    })
}

fn payload(id: &str) -> Payload {
    Payload {
        format: PluginFormat::Clap,
        class_id: id.into(),
        fingerprint: "a".repeat(64),
        revision: 3,
        project_id: "example".into(),
    }
}

fn insert(id: &str, class: &str) -> Insert {
    Insert {
        id: id.into(),
        latency_frames: 12,
        device: Some(
            PluginDevice::new(
                PluginFormat::Clap,
                format!("dev_{id}"),
                class,
                Some(&"a".repeat(64)),
                false,
            )
            .unwrap(),
        ),
    }
}

#[test]
fn insert_before_effects_append_after_them_and_replace_by_instance() {
    let index = Index::new(fixture());
    let (mut doc, _) = document();
    doc.project.as_mut().unwrap().tracks[0].inserts =
        vec![insert("first", "Delay"), insert("last", "Delay")];
    let synth = payload("Synth");
    let plan = check(&index, &doc, "keys", Target::Instrument, &synth).unwrap();
    assert!(!plan.needs_review());
    assert_eq!(
        edit(&synth, plan.track, true, None),
        json!({
            "op":"edit_plugin_device","revision":3,"action":"add","track":"keys","position":0,
            "format":"clap","class_id":"Synth","fingerprint":"a".repeat(64)
        })
    );
    let fx = payload("Delay");
    let append = check(&index, &doc, "keys", Target::Effect(None), &fx).unwrap();
    assert!(!append.needs_review());
    assert_eq!(
        edit(&fx, append.track, false, None),
        json!({
            "op":"edit_plugin_device","revision":3,"action":"add","track":"keys",
            "format":"clap","class_id":"Delay","fingerprint":"a".repeat(64)
        })
    );
    let replace = check(&index, &doc, "keys", Target::Effect(Some("last")), &fx).unwrap();
    assert!(replace.needs_review());
    assert_eq!(
        edit(&fx, replace.track, false, replace.existing),
        json!({
            "op":"edit_plugin_device","revision":3,"action":"replace","instance":"dev_last",
            "format":"clap","class_id":"Delay","fingerprint":"a".repeat(64)
        })
    );
    assert!(check(&index, &doc, "keys", Target::Effect(Some("gone")), &fx).is_err());
}

#[test]
fn role_identity_and_revision_come_from_the_live_document_and_catalog() {
    let (mut doc, _) = document();
    let index = Index::new(fixture());
    let target = Target::Instrument;
    for bad in [
        payload("synth"),
        payload("Delay"),
        Payload {
            revision: 2,
            ..payload("Synth")
        },
        Payload {
            project_id: "other".into(),
            ..payload("Synth")
        },
        Payload {
            fingerprint: "b".repeat(64),
            ..payload("Synth")
        },
        Payload {
            format: PluginFormat::Vst3,
            ..payload("Synth")
        },
    ] {
        assert!(check(&index, &doc, "keys", target, &bad).is_err());
    }
    assert!(
        check(
            &index,
            &doc,
            "keys",
            Target::Effect(None),
            &payload("Synth")
        )
        .is_err()
    );
    assert!(
        check(&index, &doc, "keys", target, &payload("Legacy"))
            .unwrap()
            .needs_review()
    );
    doc.project.as_mut().unwrap().tracks[0]
        .inserts
        .push(insert("first", "Legacy"));
    let plan = check(&index, &doc, "keys", target, &payload("Synth")).unwrap();
    assert!(plan.ambiguous_first && plan.needs_review());
    doc.error = Some("Invalid source".into());
    assert!(check(&index, &doc, "keys", target, &payload("Synth")).is_err());
}

#[test]
fn shared_owners_and_returns_cannot_lose_their_instrument() {
    let (mut doc, _) = document();
    let project = doc.project.as_mut().unwrap();
    project.tracks[0].inserts.push(insert("first", "Synth"));
    for (i, track) in ["keys", "other"].into_iter().enumerate() {
        project.instrument_parts.push(InstrumentPart {
            id: format!("part{i}"),
            instance: "dev_first".into(),
            track: track.into(),
            name: track.into(),
            midi_channel: 1 + i as u8,
            output: 1 + i as u8,
            mixer_insert: None,
        });
    }
    let index = Index::new(fixture());
    for track in ["keys", "other"] {
        assert_eq!(
            check(&index, &doc, track, Target::Instrument, &payload("Synth")).err(),
            Some(SHARED)
        );
        assert!(check(&index, &doc, track, Target::Effect(None), &payload("Delay")).is_ok());
    }
    assert_eq!(
        check(
            &index,
            &doc,
            "keys",
            Target::Effect(Some("first")),
            &payload("Delay")
        )
        .err(),
        Some(SHARED)
    );
}

#[test]
fn buses_and_full_chains_reject_new_instruments_but_full_chains_allow_replacement() {
    let (mut doc, _) = document();
    let index = Index::new(fixture());
    let synth = payload("Synth");
    doc.project.as_mut().unwrap().tracks[1].output = Some("keys".into());
    assert!(check(&index, &doc, "keys", Target::Instrument, &synth).is_err());
    let project = doc.project.as_mut().unwrap();
    project.tracks[1].output = None;
    project.tracks[0].inserts = (0..MAX_INSERTS)
        .map(|i| insert(&format!("fx{i}"), "Delay"))
        .collect();
    assert_eq!(
        check(&index, &doc, "keys", Target::Instrument, &synth).err(),
        Some(FULL)
    );
    doc.project.as_mut().unwrap().tracks[0].inserts[0] = insert("first", "Synth");
    assert!(
        check(&index, &doc, "keys", Target::Instrument, &synth)
            .unwrap()
            .needs_review()
    );
}

#[test]
fn the_manager_shares_one_catalog_and_only_requests_static_metadata() {
    let mut manager = Manager::default();
    let ctx = Context::default();
    let tools = [json!({"name":"list_plugins"})];
    assert_eq!(
        manager.take_status_request(&tools),
        Some(json!({"op":"list_plugins"}))
    );
    assert!(manager.take_status_request(&tools).is_none());
    manager.receive(
        "list_plugins",
        &json!({"ok":true,"result":fixture().as_ref()}),
    );
    manager.publish_catalog(&ctx, true);
    let first = index(&ctx).unwrap();
    manager.publish_catalog(&ctx, true);
    assert!(Arc::ptr_eq(&first, &index(&ctx).unwrap()));
    assert!(Arc::ptr_eq(&manager.catalog, &catalog(&ctx)));
    manager.publish_catalog(&ctx, false);
    assert!(catalog(&ctx).modules.is_empty());
    assert!(index(&ctx).is_none());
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

fn frame(
    ctx: &Context,
    events: Vec<Event>,
    mut show: impl FnMut(&mut Ui) -> Option<Value>,
) -> (egui::FullOutput, Option<Value>) {
    let mut request = None;
    let mut output = ctx.run_ui(
        RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(640., 440.))),
            events,
            focused: true,
            ..Default::default()
        },
        |ui| {
            if let Some(cmd) = show(ui) {
                assert!(request.replace(cmd).is_none());
            }
        },
    );
    output.textures_delta.clear();
    (output, request)
}

fn locate(output: &egui::FullOutput, label: &str) -> Pos2 {
    output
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

#[test]
fn browser_replacement_waits_for_a_separate_confirmation_and_rechecks_revision() {
    for stale in [false, true] {
        let ctx = Context::default();
        ctx.global_style_mut(|style| style.animation_time = 0.);
        publish(&ctx, Some(&fixture()));
        let (mut doc, _) = document();
        doc.project.as_mut().unwrap().tracks[0]
            .inserts
            .push(insert("first", "Synth"));
        let track = &doc.project.as_ref().unwrap().tracks[0];
        assert!(
            frame(&ctx, vec![], |ui| place(
                ui,
                &doc,
                track,
                Target::Instrument,
                payload("Synth"),
                false
            ))
            .1
            .is_none()
        );
        let draw = |doc: &Document, events| frame(&ctx, events, |ui| dialog(ui.ctx(), doc, false));
        assert!(draw(&doc, vec![]).1.is_none());
        let pos = locate(&draw(&doc, vec![]).0, "Replace with instrument");
        assert!(draw(&doc, pointer(pos, true)).1.is_none());
        if stale {
            doc.revision += 1;
        }
        let cmd = draw(&doc, pointer(pos, false)).1;
        if stale {
            assert!(cmd.is_none());
        } else {
            let cmd = cmd.unwrap();
            assert_eq!(cmd["action"], "replace");
            assert_eq!(cmd["instance"], "dev_first");
            assert!(cmd.get("position").is_none());
            let id = prompt(&ctx);
            assert!(ctx.data(|d| d.get_temp::<Prompt>(id)).is_none());
        }
    }
}

#[test]
fn occupied_slots_keep_the_second_click_when_the_picker_has_a_long_list() {
    let mut catalog = fixture();
    let classes = &mut Arc::make_mut(&mut catalog).modules[0].classes;
    for i in 0..24 {
        let cid = format!("Extra{i}");
        classes.push(PluginClass {
            plugin_id: PluginFormat::Clap.plugin_id(&cid),
            cid: cid.clone(),
            name: cid,
            vendor: "Test".into(),
            role: PluginRole::Unknown,
        });
    }
    for (target, class, panel) in [
        (Target::Instrument, "Synth", "arrangement"),
        (Target::Effect(Some("slot")), "Delay", "mixer"),
    ] {
        let ctx = Context::default();
        ctx.global_style_mut(|style| style.animation_time = 0.);
        publish(&ctx, Some(&catalog));
        let (mut doc, _) = document();
        doc.project.as_mut().unwrap().tracks[0].inserts = vec![insert("slot", class)];
        let track = &doc.project.as_ref().unwrap().tracks[0];
        let desktop = crate::Desktop::default();
        let view = json!({"window":"main","panel":panel,"track":track.id,
            "windowFocus":true,"terminalFocus":false,"revision":doc.revision});
        let draw = |events| {
            let (output, request) = frame(&ctx, events, |ui| {
                crate::mouse::prepare(ui.ctx(), &desktop, &Default::default(), &view, false);
                ui.add_space(210.);
                slot(ui, &doc, track, target, false)
            });
            assert_eq!(request, None);
            output
        };
        let pos = locate(&draw(vec![]), class);
        let intent = || ctx.data(|d| d.get_temp::<(u64, String)>(Id::new("velto-open-plugin")));
        draw(pointer(pos, true));
        draw(pointer(pos, false));
        draw(vec![]);
        let list = draw(vec![]);
        locate(&list, "Refresh list");
        assert!(egui::Popup::is_any_open(&ctx));
        assert_eq!(intent(), None);
        draw(pointer(pos, true));
        draw(pointer(pos, false));
        assert_eq!(intent(), Some((doc.revision, "dev_slot".to_owned())));
        assert!(!egui::Popup::is_any_open(&ctx));
    }
}

#[test]
fn clicking_a_filtered_instrument_row_places_only_that_processor() {
    let ctx = Context::default();
    ctx.global_style_mut(|style| style.animation_time = 0.);
    publish(&ctx, Some(&fixture()));
    let (doc, _) = document();
    let track = &doc.project.as_ref().unwrap().tracks[0];
    let draw = |events| {
        frame(&ctx, events, |ui| {
            slot(ui, &doc, track, Target::Instrument, false)
        })
    };
    let pos = locate(&draw(vec![]).0, "Instrument");
    assert!(draw(pointer(pos, true)).1.is_none());
    assert!(draw(pointer(pos, false)).1.is_none());
    draw(vec![]);
    let (list, cmd) = draw(vec![]);
    assert!(cmd.is_none());
    assert!(
        !list
            .shapes
            .iter()
            .any(|s| matches!(&s.shape, Shape::Text(t) if t.galley.text().contains("Delay")))
    );
    let row = locate(&list, "CLAP · Synth · Test");
    assert!(draw(pointer(row, true)).1.is_none());
    assert_eq!(
        draw(pointer(row, false)).1,
        Some(edit(&payload("Synth"), track, true, None))
    );
}

#[test]
fn a_drop_uses_the_same_command_as_the_picker_and_invalid_payloads_never_edit() {
    let (doc, _) = document();
    let track = &doc.project.as_ref().unwrap().tracks[0];
    for offline in [false, true] {
        let ctx = Context::default();
        publish(&ctx, Some(&fixture()));
        let draw = |events| {
            frame(&ctx, events, |ui| {
                slot(ui, &doc, track, Target::Instrument, false)
            })
        };
        let pos = locate(&draw(vec![]).0, "Instrument");
        for (id, valid) in [("Delay", false), ("Synth", true)] {
            draw(pointer(Pos2::new(520., 230.), true));
            egui::DragAndDrop::set_payload(&ctx, payload(id));
            draw(vec![Event::PointerMoved(pos)]);
            if offline {
                publish(&ctx, None);
            }
            let cmd = draw(pointer(pos, false)).1;
            let expected = (valid && !offline).then(|| edit(&payload(id), track, true, None));
            assert_eq!(cmd, expected);
            assert!(draw(vec![]).1.is_none());
        }
    }
}
