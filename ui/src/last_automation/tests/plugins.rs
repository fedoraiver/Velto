use super::*;

const NATIVE: &str = "plugin:fx:vst3_42";
const MAPPED: &str = "plugin:fx:host.7.trim";

fn device_fixture() -> (Studio, Document) {
    let (mut studio, mut doc) = fixture();
    let slot = serde_json::from_value(json!({
        "id":"slot","latency_frames":0,
        "device":{"instance_id":"fx","format":"vst3","class_id":"demo",
            "fingerprint":"pin","bypassed":false}
    }))
    .unwrap();
    doc.project.as_mut().unwrap().tracks[0].inserts.push(slot);
    snapshot(&mut studio, &doc);
    (studio, doc)
}

fn page(doc: &Document) -> Value {
    let native = json!({
        "instance_id":"fx","address":NATIVE,"key":"vst3_42","class_id":"demo",
        "provider":"vst3","source":42,"title":"Trim","type":"number","min":0,"max":1,
        "value":0.25,"readable":true,"writable":false,"undoable":false,
        "automatable":true,"declared_automatable":true,"realtime":true,
        "generation":7,"fingerprint":"pin"
    });
    let mut mapped = native.clone();
    mapped["address"] = MAPPED.into();
    mapped["key"] = "host.7.trim".into();
    mapped["writable"] = true.into();
    mapped["undoable"] = true.into();
    mapped["automatable"] = false.into();
    mapped["normalized_value"] = 0.75.into();
    json!({"ok":true,"result":{"revision":doc.revision,"offset":0,
        "total":2,"items":[native,mapped]}})
}

fn publish(editor: &mut Editor, doc: &Document, response: Value) {
    editor.request_automation_parameters(doc, "fx");
    let (ticket, request) = editor.take_request().unwrap();
    assert_eq!(request["filter"]["instance_id"], "fx");
    editor.receive(ticket, response);
}

#[test]
fn catalog_waits_for_a_complete_current_page_and_never_counts_native_readback() {
    let (mut studio, doc) = device_fixture();
    let editor = &mut studio.settings.plugins.parameters;
    let mut first = page(&doc);
    let second = first["result"]["items"]
        .as_array_mut()
        .unwrap()
        .pop()
        .unwrap();
    publish(editor, &doc, first);
    assert!(editor.automation_parameters(&doc, "fx").is_empty());
    let (ticket, request) = editor.take_request().unwrap();
    assert_eq!(request["offset"], 1);
    editor.receive(
        ticket,
        json!({"ok":true,"result":{"revision":doc.revision,"offset":1,"total":2,"items":[second]}}),
    );
    assert_eq!(
        editor.automation_parameters(&doc, "fx"),
        vec![(NATIVE.to_owned(), "Trim".to_owned(), 0.75)]
    );
    assert!(editor.automation_target(&doc, NATIVE, true).is_none());
    assert_eq!(
        editor.automation_target(&doc, NATIVE, false).unwrap().1,
        NATIVE
    );
    assert_eq!(
        editor.automation_target(&doc, MAPPED, true).unwrap().1,
        NATIVE
    );
    studio.automation_dispatched(&Context::default(), None, None);
    assert!(studio.last_lane(&doc).is_none());
    studio.settings.plugins.observe_wrapper_hosts(&json!({
        "ok":true,"result":{"revision":doc.revision,"failed":[],
        "hosts":[{"generation":8,"instances":[{"instance":"fx"}]}]}
    }));
    let editor = &studio.settings.plugins.parameters;
    assert!(editor.automation_parameters(&doc, "fx").is_empty());
    assert!(editor.automation_target(&doc, MAPPED, true).is_none());
}

#[test]
fn confirmed_mapping_follows_its_device_but_never_a_replacement_or_a_revoked_field() {
    for case in ["class", "pin", "source", "denied", "removed", "generation"] {
        let ctx = Context::default();
        let (mut studio, mut doc) = device_fixture();
        publish(&mut studio.settings.plugins.parameters, &doc, page(&doc));
        let request = crate::panels::write_parameter(&doc, MAPPED, json!(0.75));
        studio.automation_dispatched(&ctx, Some(&request), Some(11));
        studio.receive_events([reply(
            11,
            json!({"ok":true,"result":{"revision":4,"changed":true}}),
        )]);
        doc.revision += 1;
        let tracks = &mut doc.project.as_mut().unwrap().tracks;
        let slot = tracks[0].inserts.pop().unwrap();
        tracks[1].inserts.push(slot);
        tracks[1].name = "Bus".into();
        snapshot(&mut studio, &doc);
        studio.automation_dispatched(&ctx, None, None);
        assert!(studio.last_lane(&doc).is_none());
        publish(&mut studio.settings.plugins.parameters, &doc, page(&doc));
        let lane = studio.last_lane(&doc).unwrap();
        assert_eq!((lane.track.id.as_str(), lane.address), ("other", NATIVE));
        assert_eq!(
            studio.last_automation_label(&ctx, &doc).as_deref(),
            Some("Bus / fx / Trim")
        );

        doc.revision += 1;
        let mut response = page(&doc);
        let slot = &mut doc.project.as_mut().unwrap().tracks[1].inserts[0];
        match case {
            "class" => slot.device.as_mut().unwrap().class_id = "other".into(),
            "pin" => slot.device.as_mut().unwrap().fingerprint = Some("other".into()),
            "removed" => slot.device = None,
            "source" => response["result"]["items"][1]["source"] = 21.into(),
            "generation" => response["result"]["items"][0]["generation"] = 8.into(),
            _ => response = json!({"ok":false,"code":"denied"}),
        }
        snapshot(&mut studio, &doc);
        if studio.last_automation.last.is_some() {
            publish(&mut studio.settings.plugins.parameters, &doc, response);
        }
        studio.automation_dispatched(&ctx, None, None);
        assert!(studio.last_automation.last.is_none(), "{case}");
        assert!(studio.automate_last_parameter(&doc).is_err());
    }
}

#[test]
fn native_parameter_context_menu_navigates_without_enabling_base_writes() {
    let ctx = Context::default();
    ctx.global_style_mut(|style| style.animation_time = 0.);
    let (mut studio, doc) = device_fixture();
    let editor = &mut studio.settings.plugins.parameters;
    let mut response = page(&doc);
    response["result"]["total"] = 1.into();
    response["result"]["items"]
        .as_array_mut()
        .unwrap()
        .truncate(1);
    publish(editor, &doc, response);
    let device = doc
        .project
        .as_ref()
        .unwrap()
        .plugin_devices()
        .next()
        .unwrap()
        .3;
    let mut draw = |events| {
        frame(&ctx, events, |ui| {
            assert!(
                editor
                    .browser(ui, &doc, device, Some(7), false, |_, _, _| None)
                    .is_none()
            );
        })
    };
    draw(vec![]);
    let pos = draw(vec![])["Trim · ParamID 42"];
    for pressed in [true, false] {
        draw(pointer(pos, PointerButton::Secondary, pressed));
    }
    draw(vec![]);
    let item = draw(vec![])["Create automation"];
    for pressed in [true, false] {
        draw(pointer(item, PointerButton::Primary, pressed));
    }
    assert_eq!(
        ctx.data(|data| data.get_temp::<String>(Id::new("create-automation")))
            .as_deref(),
        Some(NATIVE)
    );
    studio.automation_dispatched(&ctx, None, None);
    assert!(!studio.error, "{}", studio.notice);
    assert!(studio.last_lane(&doc).is_none());
}
