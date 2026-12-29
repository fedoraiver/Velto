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
    let frame = |e: &mut Editor, doc: &Document, events| {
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
    let edit = frame(&mut editor, &doc, pointer(end, false)).1.unwrap();
    assert_eq!(edit["op"], "set_parameter");
    assert_eq!(edit["address"], binding.address);
    assert_eq!(edit["revision"], 42);
    assert!(edit["value"].as_i64().unwrap() > 4);
    assert!(frame(&mut editor, &doc, vec![]).1.is_none());
    doc.revision += 1;
    editor.sync(&doc);
    let (texts, _) = frame(&mut editor, &doc, vec![]);
    assert!(texts.contains_key("Unavailable"));
    let mut readback = reply(8);
    readback["result"]["revision"] = 43.into();
    editor.receive_for_test(readback);
    let start = frame(&mut editor, &doc, vec![]).0["8"];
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
    let field: Field = serde_json::from_value(json!({
        "instance_id":"fx","class_id":"demo","key":"order","address":"plugin:fx:order",
        "provider":"vendor_api","source":"rack","type":"array","value":["filter","compressor"],
        "readable":true,"writable":true,"undoable":true,"automatable":false,
        "declared_automatable":false,"realtime":false
    }))
    .unwrap();
    let frame = |events| {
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
                    cmd = field.control(ui, &doc, "Modules", false);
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
    let click = |label: &str| {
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
        } else {
            assert_eq!(
                result,
                Some(json!({
                    "op":"set_parameter","revision":42,"address":"plugin:fx:order",
                    "value":["compressor","filter"]
                }))
            );
        }
    }
}
