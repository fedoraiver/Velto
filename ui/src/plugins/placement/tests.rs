use super::*;
use crate::{arrangement::tests::document, plugins::Manager};
use egui::{Event, Modifiers, PointerButton, Pos2, RawInput, Rect, Shape, vec2};
use velto_protocol::{plugins::InstrumentPart, routing::Insert};

fn fixture() -> Arc<PluginCatalog> {
    let class = |id: &str, role| PluginClass {
        plugin_id: PluginFormat::Clap.plugin_id(id),
        cid: id.into(),
        name: id.into(),
        vendor: "Test".into(),
        role,
    };
    Arc::new(
        serde_json::from_value(json!({
            "discovered":true, "busy":false, "modules":[{
                "format":"clap", "id":"test", "path":"Fixture.clap", "source":"cache",
                "classes":[
                    class("Synth", PluginRole::Instrument),
                    class("Delay", PluginRole::Effect),
                    class("Legacy", PluginRole::Unknown)
                ],
                "duplicates":[], "fingerprint":"a".repeat(64)
            }]
        }))
        .unwrap(),
    )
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
            output: 1 + i as u32,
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
fn ui_path_picker_hover_preserves_class_and_fingerprint_even_when_disabled() {
    let (doc, _) = document();
    let track = &doc.project.as_ref().unwrap().tracks[0];
    for disabled in [false, true] {
        let ctx = Context::default();
        ctx.global_style_mut(|style| {
            style.animation_time = 0.;
            style.interaction.tooltip_delay = 0.;
        });
        let mut catalog = fixture();
        let module = &mut Arc::make_mut(&mut catalog).modules[0];
        let friendly = format!("C:\\{}\u{65c5}\\Synth.clap", "Studio\\".repeat(42));
        let raw_path = format!(r"\\?\{friendly}");
        module.path.clone_from(&raw_path);
        module.error = disabled.then(|| "Unavailable".to_owned());
        publish(&ctx, Some(&catalog));
        let draw = |events| {
            frame(&ctx, events, |ui| {
                let (_, selected) = choose(ui, &doc, track, &[Target::Instrument], false, false)?;
                Some(edit(&selected, track, true, None))
            })
        };
        let label = if disabled {
            "! Synth · Test · Unavailable"
        } else {
            "Synth · Test"
        };
        draw(vec![]);
        let pos = locate(&draw(vec![]).0, label);
        assert!(draw(vec![Event::PointerMoved(pos)]).1.is_none());
        draw(vec![]);
        let (hover, request) = draw(vec![]);
        assert!(request.is_none());
        let displayed = if cfg!(windows) { &friendly } else { &raw_path };
        let expected = format!("{label}\nSynth\n{displayed}");
        assert!(
            hover
                .shapes
                .iter()
                .any(|s| matches!(&s.shape, Shape::Text(t)
            if t.galley.text().starts_with(&format!("{expected}\n")))),
            "Missing picker tooltip for {label}"
        );
        assert_eq!(index(&ctx).unwrap().catalog.modules[0].path, raw_path);
        assert!(draw(pointer(pos, true)).1.is_none());
        let request = draw(pointer(pos, false)).1;
        assert_eq!(
            request,
            (!disabled).then(|| edit(&payload("Synth"), track, true, None))
        );
    }
}

#[test]
fn ui_path_failed_module_displays_the_network_share_without_changing_the_error() {
    let ctx = Context::default();
    ctx.global_style_mut(|style| style.animation_time = 0.);
    let mut catalog = fixture();
    let module = &mut Arc::make_mut(&mut catalog).modules[0];
    module.classes.clear();
    module.path = r"\\?\UNC\studio\shared\broken.clap".into();
    let error = r"Unexpected token \\?\C:\literal";
    module.error = Some(error.into());
    let index = Index::new(catalog);
    let draw = |events| {
        frame(&ctx, events, |ui| {
            index.failures(ui, "", false);
            None
        })
        .0
    };
    let pos = locate(&draw(vec![]), "Unavailable plug-in modules");
    draw(pointer(pos, true));
    draw(pointer(pos, false));
    let result = draw(vec![]);
    let label = if cfg!(windows) {
        r"\\studio\shared\broken.clap"
    } else {
        r"\\?\UNC\studio\shared\broken.clap"
    };
    locate(&result, label);
    locate(&result, error);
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
        let view = draw(&doc, vec![]).0;
        locate(&view, "Test");
        assert!(
            !view.shapes.iter().any(|s| matches!(&s.shape, Shape::Text(t)
            if t.galley.text().contains("CLAP")))
        );
        let pos = locate(&view, "Replace with instrument");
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
fn inspector_catalog_uses_slot_rules_and_reviews_unknown_roles_and_replacements() {
    for (menu, row, confirm, expected) in [
        ("Add plug-in", "Synth · Test", None, "first"),
        ("Add plug-in", "Delay · Test", None, "append"),
        (
            "Add plug-in",
            "Legacy · Test · Use as instrument",
            Some("Use as instrument"),
            "first",
        ),
        (
            "Add plug-in",
            "Legacy · Test · Use as effect",
            Some("Use as effect"),
            "append",
        ),
        (
            "Replace plug-in",
            "Delay · Test",
            Some("Replace with effect"),
            "replace",
        ),
    ] {
        let ctx = Context::default();
        ctx.global_style_mut(|style| style.animation_time = 0.);
        let mut manager = Manager::default();
        manager.receive(
            "list_plugins",
            &json!({"ok":true,"result":fixture().as_ref()}),
        );
        manager.receive(
            "list_plugin_hosts",
            &json!({"ok":true,"result":{
                "revision":3, "hosts":[], "failed":[], "available":true, "formats":{"clap":true}
            }}),
        );
        manager.publish_catalog(&ctx, true);
        let (mut doc, _) = document();
        doc.project.as_mut().unwrap().tracks[0].inserts = vec![insert("slot", "Delay")];
        let project = doc.project.as_ref().unwrap();
        let track = &project.tracks[0];
        let draw = |manager: &mut Manager, events| {
            frame(&ctx, events, |ui| {
                manager.inspector(ui, &doc, project, track, false)
            })
        };
        let click = |manager: &mut Manager, label: &str| {
            assert_eq!(draw(manager, vec![]).1, None);
            let (view, request) = draw(manager, vec![]);
            assert_eq!(request, None);
            let pos = locate(&view, label);
            assert_eq!(draw(manager, pointer(pos, true)).1, None);
            draw(manager, pointer(pos, false)).1
        };
        // Slot zero schedules a parts summary even with the Inspector collapsed.
        assert_eq!(draw(&mut manager, vec![]).1, None);
        assert_eq!(
            manager.take_status_request(&[]),
            Some(json!({"op":"list_plugin_devices"}))
        );
        assert_eq!(draw(&mut manager, vec![]).1, None);
        assert_eq!(manager.take_status_request(&[]), None);
        manager.receive(
            "list_plugin_devices",
            &json!({"ok":true,"result":{
                "project_id":project.id,"revision":doc.revision,"parts":[],"devices":[{
                    "instance_id":"dev_slot","track":"keys","slot":"slot","position":0,
                    "format":"clap","class_id":"Delay","fingerprint":"a".repeat(64)
                }]
            }}),
        );
        assert_eq!(click(&mut manager, "Plug-in devices"), None);
        assert_eq!(manager.take_status_request(&[]), None);
        assert_eq!(click(&mut manager, menu), None);
        let mut request = click(&mut manager, row);
        if let Some(confirm) = confirm {
            assert_eq!(request, None);
            let draw = |events| frame(&ctx, events, |ui| dialog(ui.ctx(), &doc, false));
            assert_eq!(draw(vec![]).1, None);
            let pos = locate(&draw(vec![]).0, confirm);
            assert_eq!(draw(pointer(pos, true)).1, None);
            request = draw(pointer(pos, false)).1;
        }
        let class = row.split(" · ").next().unwrap();
        let replace = (expected == "replace").then(|| track.inserts[0].device.as_ref().unwrap());
        assert_eq!(
            request,
            Some(edit(&payload(class), track, expected == "first", replace))
        );
    }
}

#[test]
fn inspector_replacement_targets_cannot_redirect_to_another_insert() {
    let ctx = Context::default();
    publish(&ctx, Some(&fixture()));
    let (mut doc, _) = document();
    let track = &mut doc.project.as_mut().unwrap().tracks[0];
    track.inserts = vec![insert("first", "Synth"), insert("last", "Delay")];
    let targets = |instance| inspector_targets(&ctx, track, Some(instance));
    assert!(matches!(
        targets("dev_first").as_slice(),
        [Target::Instrument]
    ));
    assert!(matches!(
        targets("dev_last").as_slice(),
        [Target::Effect(Some("last"))]
    ));
    assert!(targets("gone").is_empty());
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
fn clearing_slot_search_restores_visible_rows_in_both_pickers() {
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
    let (doc, _) = document();
    let track = &doc.project.as_ref().unwrap().tracks[0];
    for (target, label, top) in [
        (Target::Instrument, "Instrument", 20.),
        (Target::Effect(None), "Add effect", 300.),
    ] {
        let ctx = Context::default();
        ctx.global_style_mut(|style| style.animation_time = 0.);
        publish(&ctx, Some(&catalog));
        let draw = |events| {
            let (output, request) = frame(&ctx, events, |ui| {
                ui.add_space(top);
                slot(ui, &doc, track, target, false)
            });
            assert_eq!(request, None);
            output
        };
        let visible_rows = |output: &egui::FullOutput| {
            output
                .shapes
                .iter()
                .filter(|shape| match &shape.shape {
                    Shape::Text(text) => {
                        text.galley.text().contains(" · Test")
                            && shape
                                .clip_rect
                                .contains(text.pos + text.galley.rect.center().to_vec2())
                    }
                    _ => false,
                })
                .count()
        };
        let button = locate(&draw(vec![]), label);
        draw(pointer(button, true));
        draw(pointer(button, false));
        draw(vec![]);
        let initial = draw(vec![]);
        let count = visible_rows(&initial);
        assert!(count >= 4, "{label} initially showed only {count} rows");

        let search = locate(&initial, "Find name, path or class ID");
        draw(pointer(search, true));
        draw(pointer(search, false));
        draw(vec![Event::Text("Legacy".into())]);
        assert_eq!(visible_rows(&draw(vec![])), 1);
        draw(vec![Event::Text(" absent".into())]);
        let empty = draw(vec![]);
        assert_eq!(visible_rows(&empty), 0);
        locate(&empty, "No matching plug-ins");

        let key = |key, modifiers| Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        };
        draw(vec![
            key(egui::Key::A, Modifiers::COMMAND),
            key(egui::Key::Backspace, Modifiers::NONE),
        ]);
        assert_eq!(visible_rows(&draw(vec![])), count, "{label}");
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
    let row = locate(&list, "Synth · Test");
    assert!(draw(pointer(row, true)).1.is_none());
    assert_eq!(
        draw(pointer(row, false)).1,
        Some(edit(&payload("Synth"), track, true, None))
    );
}

fn linked() -> (Arc<PluginCatalog>, Value) {
    let mut catalog = fixture();
    let modules = &mut Arc::make_mut(&mut catalog).modules;
    let mut vst3 = modules[0].clone();
    vst3.id = "v3".into();
    vst3.path = "Synth.vst3".into();
    vst3.format = PluginFormat::Vst3;
    vst3.fingerprint = Some("b".repeat(64));
    vst3.classes.truncate(1);
    vst3.classes[0].cid = "1".repeat(32);
    vst3.classes[0].plugin_id = PluginFormat::Vst3.plugin_id(&vst3.classes[0].cid);
    modules.push(vst3);
    let mapping = json!([{"vendor":"Test","name":"Synth","role":"instrument",
        "ids":{"clap":"Synth","vst3":"1".repeat(32)}}]);
    (catalog, mapping)
}

#[test]
fn grouped_slot_and_inspector_choose_only_the_preferred_available_format() {
    let (catalog, mapping) = linked();
    let (doc, _) = document();
    let track = &doc.project.as_ref().unwrap().tracks[0];
    for inspector in [true, false] {
        for mode in ["default", "prefer_clap", "filter"] {
            let ctx = Context::default();
            let order = if mode == "prefer_clap" {
                [
                    PluginFormat::Clap,
                    PluginFormat::Vst3,
                    PluginFormat::Vst2,
                    PluginFormat::Auv3,
                    PluginFormat::Auv2,
                ]
            } else {
                products::PRIORITY
            };
            publish_with_options(
                &ctx,
                Some(&catalog),
                Some(&mapping),
                &Formats::default(),
                order,
            );
            let draw = |events| {
                frame(&ctx, events, |ui| {
                    let targets = [Target::Instrument, Target::Effect(None)];
                    let (target, payload) = choose(
                        ui,
                        &doc,
                        track,
                        &targets[..if inspector { 2 } else { 1 }],
                        inspector,
                        false,
                    )?;
                    place(ui, &doc, track, target, payload, false)
                })
            };
            let click = |label| {
                let pos = locate(&draw(vec![]).0, label);
                assert_eq!(draw(pointer(pos, true)).1, None);
                draw(pointer(pos, false)).1
            };
            let (view, _) = draw(vec![]);
            let labels: Vec<_> = view
                .shapes
                .iter()
                .filter_map(|s| match &s.shape {
                    Shape::Text(t) if t.galley.text().contains("Synth") => Some(t.galley.text()),
                    _ => None,
                })
                .collect();
            assert_eq!(labels, ["Synth · Test"]);
            if mode == "filter" {
                assert!(click("Find name, path or class ID").is_none());
                assert!(draw(vec![Event::Text("Fixture.clap".into())]).1.is_none());
            }
            if mode != "prefer_clap" {
                let cmd = click("Synth · Test").unwrap();
                assert_eq!(cmd["format"], "vst3");
                assert_eq!(cmd["class_id"], "1".repeat(32));
                assert_eq!(cmd["fingerprint"], "b".repeat(64));
            } else {
                assert_eq!(
                    click("Synth · Test"),
                    Some(edit(&payload("Synth"), track, true, None))
                );
            }
        }
    }
}

#[test]
fn explicit_format_links_require_selection_and_survive_desktop_round_trip() {
    let (catalog, expected) = linked();
    let ctx = Context::default();
    ctx.global_style_mut(|style| style.animation_time = 0.);
    let mut desktop = crate::Desktop::default();
    let click = |desktop: &mut crate::Desktop, label: &str| {
        let mut draw = |events| {
            frame(&ctx, events, |ui| {
                settings(ui, desktop, &catalog, false);
                None
            })
            .0
        };
        draw(vec![]);
        let pos = locate(&draw(vec![]), label);
        draw(pointer(pos, true));
        draw(pointer(pos, false));
    };
    click(&mut desktop, "Group plug-in formats");
    click(&mut desktop, "Synth · Test · Instrument");
    click(&mut desktop, "CLAP · Synth");
    click(&mut desktop, "Link selected formats");
    assert!(!desktop.extra.contains_key("plugin_products"));
    click(&mut desktop, &format!("VST3 · {}", "1".repeat(32)));
    click(&mut desktop, "Link selected formats");
    let mut restored = crate::Desktop::load(json!(desktop)).unwrap();
    assert_eq!(restored.extra["plugin_products"], expected);
    click(&mut restored, "Remove mapping");
    assert_eq!(restored.extra["plugin_products"], json!([]));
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
