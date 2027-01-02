use super::*;
use egui::{Context, Event, Modifiers, PointerButton, Pos2, RawInput, Rect, Shape, vec2};

fn document() -> Document {
    serde_json::from_value(json!({
        "file":"mock.velto","revision":42,"source":"",
        "project":{"id":"test","id_persisted":true,"title":"Mock","tempo":120.,"meter":[4,4],
            "bars":1,"sections":[],"tracks":[{"id":"keys","name":"Keys","sound":"sine","color":[0,0,0],"line":1,
            "gain_db":0,"pan":0,"mute":false,"solo":false,"clips":[],
            "inserts":[{"id":"slot","latency_frames":0,"device":{"instance_id":"fx","format":"vst3","class_id":"demo","bypassed":false}}]}]}
    })).unwrap()
}

fn reply(value: i64) -> Value {
    json!({"ok":true,"result":{"revision":42,"total":1,"offset":0,"items":[{
        "instance_id":"fx","address":"plugin:fx:voices","key":"voices","class_id":"demo",
        "provider":"vendor_api","source":"polyphony","type":"integer","min":1,"max":16,
        "step":1,"unit":"voices","value":value,"readable":true,"writable":true,"undoable":true,
        "automatable":false,"declared_automatable":false,"realtime":false
    }]}})
}

#[test]
fn pages_share_one_query_reject_stale_replies_and_drop_revoked_values() {
    let mut e = Editor::default();
    let mut doc = document();
    e.sync(&doc);
    e.page("fx");
    e.page("fx");
    let (ticket, request) = e.take_request().unwrap();
    assert_eq!(
        request,
        json!({"op":"query","entity":"parameters","filter":{"instance_id":"fx"},"offset":0,"limit":500})
    );
    assert!(e.take_request().is_none());
    let mut first = reply(4);
    first["result"]["total"] = 2.into();
    e.receive(ticket, first);
    assert!(e.page("fx").rows.is_empty());
    let (second, request) = e.take_request().unwrap();
    assert_eq!(request["offset"], 1);
    let mut last = reply(6);
    last["result"]["total"] = 2.into();
    last["result"]["offset"] = 1.into();
    last["result"]["items"][0]["key"] = "other".into();
    last["result"]["items"][0]["address"] = "plugin:fx:other".into();
    e.receive(second, last);
    assert_eq!(e.page("fx").rows.len(), 2);
    e.pages.get_mut("fx").unwrap().updated = None;
    e.page("fx");
    let (ticket, _) = e.take_request().unwrap();
    e.receive(
        ticket,
        json!({"ok":false,"code":"denied","error":"Revoked"}),
    );
    assert_eq!(e.page("fx").error.as_deref(), Some("Revoked"));
    assert!(e.page("fx").rows.is_empty());
    doc.revision += 1;
    e.sync(&doc);
    e.receive(ticket, reply(4));
    assert!(e.pages.is_empty());
}

#[test]
fn host_replacement_invalidates_cached_and_in_flight_rows_without_a_revision() {
    let mut manager = crate::plugins::Manager::default();
    let doc = document();
    let hosts = |generation| {
        json!({"ok":true,"result":{"revision":42,"failed":[],
        "hosts":[{"generation":generation,"instances":[{"instance":"fx"}]}]}})
    };
    let parameters = |generation, value| {
        let mut page = reply(value);
        page["result"]["items"][0]["generation"] = json!(generation);
        page
    };
    manager.observe_wrapper_hosts(&hosts(7));
    manager.parameters.sync(&doc);
    manager.parameters.page("fx");
    manager.parameters.receive_for_test(parameters(7, 4));
    let first = &manager.parameters.pages["fx"].rows[0];
    let key = first.key(project_key(&doc).unwrap());
    let mut other = first.clone();
    other.generation = Some(8);
    assert_ne!(other.key(project_key(&doc).unwrap()), key);
    let mut invalid = hosts(8);
    invalid["ok"] = false.into();
    manager.observe_wrapper_hosts(&invalid);
    manager.observe_wrapper_hosts(&hosts(7));
    assert_eq!(manager.parameters.page("fx").rows.len(), 1);
    manager.parameters.pages.get_mut("fx").unwrap().updated = None;
    manager.parameters.page("fx");
    let (old, _) = manager.parameters.take_request().unwrap();
    manager.observe_wrapper_hosts(&hosts(8));
    assert!(manager.parameters.page("fx").rows.is_empty());
    let (new, _) = manager.parameters.take_request().unwrap();
    manager.parameters.receive(old, parameters(7, 5));
    assert!(manager.parameters.page("fx").rows.is_empty());
    manager.parameters.receive(new, parameters(7, 6));
    assert!(manager.parameters.page("fx").rows.is_empty());
    manager.parameters.pages.get_mut("fx").unwrap().updated = None;
    manager.parameters.page("fx");
    manager.parameters.receive_for_test(parameters(8, 8));
    assert_eq!(manager.parameters.page("fx").rows[0].generation, Some(8));
    manager.observe_wrapper_hosts(&json!({"ok":true,"result":{"revision":42,"hosts":[],
        "failed":[{"generation":8,"instances":["fx"]}]}}));
    assert!(manager.parameters.page("fx").rows.is_empty());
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

#[test]
fn panel_drags_once_and_displays_authoritative_readback() {
    let ctx = Context::default();
    let mut doc = document();
    let mut editor = Editor::default();
    editor.sync(&doc);
    editor.page("fx");
    editor.receive_for_test(reply(4));
    let binding = editor.page("fx").rows[0].binding(doc.project.as_ref().unwrap());
    let key = editor.pages["fx"].rows[0].key(project_key(&doc).unwrap());
    let frame = |e: &mut Editor, doc: &Document, events| {
        e.sync(doc);
        let mut cmd = None;
        let mut output = ctx.run_ui(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(340., 160.))),
                focused: true,
                events,
                ..Default::default()
            },
            |ui| {
                ui.horizontal(|ui| {
                    cmd = e.panel(ui, doc, &binding, "Voices", false);
                });
            },
        );
        output.textures_delta.clear();
        let texts = output
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                Shape::Text(t) => Some((
                    t.galley.text().to_string(),
                    t.pos + t.galley.rect.center().to_vec2(),
                )),
                _ => None,
            })
            .collect::<BTreeMap<_, _>>();
        (texts, cmd)
    };
    let (texts, _) = frame(&mut editor, &doc, vec![]);
    // DragValue paints its number and suffix as separate text atoms.
    let start = texts["4"];
    assert!(texts.contains_key(" voices"));
    let end = start + vec2(10., 0.);
    assert_eq!(frame(&mut editor, &doc, pointer(start, true)).1, None);
    assert_eq!(
        frame(&mut editor, &doc, vec![Event::PointerMoved(end)]).1,
        None
    );
    // DragValue applies motion after painting. Hold the pointer still for
    // the final drag frame, then release at the same point.
    let (drag, cmd) = frame(&mut editor, &doc, vec![]);
    assert!(cmd.is_none());
    let (release, edit) = frame(&mut editor, &doc, pointer(end, false));
    let edit = edit.unwrap();
    assert_eq!(edit["op"], "set_parameter");
    assert_eq!(edit["address"], binding.address);
    assert_eq!(edit["revision"], 42);
    assert!(edit["value"].as_i64().unwrap() > 4);
    let shown = edit["value"].to_string();
    assert!(drag.contains_key(&shown) && release.contains_key(&shown));
    let ticket = preview::dispatch(&ctx, Some(&edit)).unwrap();
    let accepted = json!({"ok":true,"result":{"revision":43,"changed":true}});
    preview::reply(&ctx, ticket + 1, &accepted);
    assert!(preview::acknowledged(&ctx, key).is_none());
    for _ in 0..12 {
        let (texts, cmd) = frame(&mut editor, &doc, vec![]);
        assert!(texts.contains_key(&shown) && !texts.contains_key("4"));
        assert!(cmd.is_none());
    }
    assert_eq!(editor.pages["fx"].rows[0].value, ParameterValue::Integer(4));
    assert_eq!(doc.revision, 42);
    // A poll straddling the write acknowledgement must not retire the edit.
    editor.pages.get_mut("fx").unwrap().updated = None;
    editor.page("fx");
    let mut first = reply(4);
    first["result"]["total"] = 2.into();
    editor.receive_for_test(first);
    preview::reply(&ctx, ticket, &accepted);
    let mut last = reply(1);
    last["result"]["total"] = 2.into();
    last["result"]["offset"] = 1.into();
    last["result"]["items"][0]["key"] = "other".into();
    last["result"]["items"][0]["address"] = "plugin:fx:other".into();
    editor.receive_for_test(last);
    let (texts, cmd) = frame(&mut editor, &doc, vec![]);
    assert!(texts.contains_key(&shown) && cmd.is_none());
    let (stale, request) = editor.take_request().unwrap();
    assert_eq!(request["offset"], 0);
    doc.revision += 1;
    preview::document(&ctx, doc.revision);
    let (texts, cmd) = frame(&mut editor, &doc, vec![]);
    assert!(texts.contains_key(&shown) && cmd.is_none());
    assert_eq!(editor.pages["fx"].rows.len(), 1);
    let (fresh, _) = editor.take_request().unwrap();
    editor.receive(stale, reply(4));
    assert!(preview::acknowledged(&ctx, key).is_some());
    let mut readback = reply(8);
    readback["result"]["revision"] = 43.into();
    let mut unrelated = readback.clone();
    unrelated["result"]["items"][0]["key"] = "rate".into();
    unrelated["result"]["items"][0]["address"] = "plugin:fx:rate".into();
    editor.receive(fresh, unrelated);
    assert!(preview::acknowledged(&ctx, key).is_some());
    for (property, value) in [("generation", json!(9)), ("source", json!("other"))] {
        let mut unrelated = readback.clone();
        unrelated["result"]["items"][0][property] = value;
        editor.pages.get_mut("fx").unwrap().updated = None;
        editor.page("fx");
        editor.receive_for_test(unrelated);
        assert!(preview::acknowledged(&ctx, key).is_some());
    }
    editor.pages.get_mut("fx").unwrap().updated = None;
    editor.page("fx");
    editor.receive_for_test(readback);
    assert!(preview::get::<ParameterValue>(&ctx, key).is_none());
    let (texts, cmd) = frame(&mut editor, &doc, vec![]);
    assert!(!texts.contains_key(&shown) && cmd.is_none());
    let start = texts["8"];
    let end = start + vec2(10., 0.);
    assert!(frame(&mut editor, &doc, pointer(start, true)).1.is_none());
    assert!(
        frame(&mut editor, &doc, vec![Event::PointerMoved(end)])
            .1
            .is_none()
    );
    doc.revision += 1;
    editor.sync(&doc);
    editor.page("fx");
    let mut newer = reply(6);
    newer["result"]["revision"] = 44.into();
    editor.receive_for_test(newer);
    let (readback, edit) = frame(&mut editor, &doc, pointer(end, false));
    assert!(edit.is_none());
    assert!(readback.contains_key("6"));
    doc.project.as_mut().unwrap().id = "another".into();
    assert!(
        frame(&mut editor, &doc, vec![])
            .0
            .contains_key("Unavailable")
    );
}

impl Editor {
    fn receive_for_test(&mut self, response: Value) {
        let (ticket, _) = self.take_request().unwrap();
        self.receive(ticket, response);
    }
}

#[test]
fn module_order_is_a_local_draft_until_apply_and_keeps_stable_ids() {
    let doc = document();
    let ctx = Context::default();
    let field = json!({
        "instance_id":"fx","class_id":"demo","key":"order","address":"plugin:fx:order",
        "provider":"vendor_api","source":"rack","type":"array","value":["filter","compressor"],
        "readable":true,"writable":true,"undoable":true,"automatable":false,
        "declared_automatable":false,"realtime":false
    });
    let mut editor = Editor::default();
    editor.sync(&doc);
    editor.page("fx");
    editor.receive_for_test(
        json!({"ok":true,"result":{"revision":42,"total":1,"offset":0,"items":[field]}}),
    );
    let binding = editor.pages["fx"].rows[0].binding(doc.project.as_ref().unwrap());
    let key = editor.pages["fx"].rows[0].key(project_key(&doc).unwrap());
    let mut frame = |events| {
        let mut cmd = None;
        let mut output = ctx.run_ui(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(560., 400.))),
                focused: true,
                events,
                ..Default::default()
            },
            |ui| {
                ui.horizontal(|ui| {
                    cmd = editor.panel(ui, &doc, &binding, "Modules", false);
                });
            },
        );
        output.textures_delta.clear();
        let labels = output
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                Shape::Text(t) => Some((
                    t.galley.text().to_string(),
                    t.pos + t.galley.rect.center().to_vec2(),
                )),
                _ => None,
            })
            .collect::<Vec<_>>();
        (labels, cmd)
    };
    let mut click = |label: &str| {
        assert!(frame(vec![]).1.is_none());
        let (texts, cmd) = frame(vec![]);
        assert!(cmd.is_none());
        let pos = texts
            .iter()
            .find(|(name, _)| name == label)
            .unwrap_or_else(|| panic!("Missing {label} in {texts:?}"))
            .1;
        assert!(frame(pointer(pos, true)).1.is_none());
        frame(pointer(pos, false)).1
    };
    for end in ["Cancel", "Apply"] {
        assert!(click("2 items").is_none());
        assert!(click("Down").is_none());
        let result = click(end);
        if end == "Cancel" {
            assert!(result.is_none());
            assert!(preview::dispatch(&ctx, None).is_none());
            assert!(preview::get::<ParameterValue>(&ctx, key).is_none());
        } else {
            assert_eq!(
                result,
                Some(json!({
                    "op":"set_parameter","revision":42,"address":"plugin:fx:order",
                    "value":["compressor","filter"]
                }))
            );
            let ticket = preview::dispatch(&ctx, result.as_ref()).unwrap();
            assert_eq!(
                preview::get::<ParameterValue>(&ctx, key),
                Some(ParameterValue::Order(vec![
                    "compressor".into(),
                    "filter".into()
                ]))
            );
            preview::reply(&ctx, ticket, &json!({"ok":false,"code":"denied"}));
            assert!(preview::get::<ParameterValue>(&ctx, key).is_none());
        }
    }
}

#[test]
fn audio_unit_parameters_require_a_matching_provider_address_and_device() {
    for (format, other) in [(PluginFormat::Auv2, "auv3"), (PluginFormat::Auv3, "auv2")] {
        let cid = "61756D756162636441424344";
        let mut doc = document();
        doc.project.as_mut().unwrap().tracks[0].inserts[0].device =
            Some(PluginDevice::new(format, "fx".into(), cid, None, false).unwrap());
        for (provider, key) in [
            (format.key(), format.key()),
            (other, format.key()),
            (other, other),
        ] {
            let mut e = Editor::default();
            e.sync(&doc);
            e.page("fx");
            let mut page = reply(1);
            let address = format!("plugin:fx:{key}_42");
            page["result"]["items"][0] = json!({"instance_id":"fx","address":address,"key":format!("{key}_42"),"class_id":cid,"generation":7,"provider":provider,"source":42,"type":"number","min":0,"max":1,"unit":"normalized","value":0.25,"readable":true,"writable":false,"undoable":false,"automatable":true,"declared_automatable":true,"realtime":true});
            e.receive_for_test(page);
            let rows = e.automation_parameters(&doc, "fx");
            if format.can_add() && provider == format.key() {
                assert_eq!(rows, vec![(address.clone(), address.clone(), 0.25)]);
                assert!(e.automation_target(&doc, &address, false).is_some());
                assert!(e.automation_target(&doc, &address, true).is_none());
            } else {
                assert!(rows.is_empty());
            }
        }
    }
}
