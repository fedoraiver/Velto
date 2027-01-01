use super::*;
use egui::{Context, Event, Modifiers, PointerButton, Pos2, RawInput, Rect, Shape, vec2};

fn document() -> Document {
    serde_json::from_value(json!({
        "file":"test.velto","revision":7,"source":"",
        "project":{"id":"test","id_persisted":true,"title":"Test","tempo":120.0,"meter":[4,4],
            "bars":4,"sections":[],"tracks":[{"id":"lead","name":"Lead","sound":"sine",
            "color":[0,0,0],"line":1,"gain_db":0,"pan":0,"mute":false,"solo":false,"clips":[],
            "inserts":[{"id":"slot","latency_frames":0,"device":{
                "instance_id":"current","format":"clap","class_id":"org.test.Current",
                "fingerprint":null,"bypassed":false}}]}]}
    }))
    .unwrap()
}

fn frame(
    ctx: &Context,
    panel: &mut Panel,
    doc: &Document,
    events: Vec<Event>,
) -> (egui::FullOutput, Option<Value>) {
    let mut command = None;
    let mut output = ctx.run_ui(
        RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(480., 900.))),
            focused: true,
            events,
            ..Default::default()
        },
        |ui| command = panel.show(ui, doc, &doc.project.as_ref().unwrap().tracks[0], false),
    );
    output.textures_delta.clear();
    (output, command)
}

fn click(ctx: &Context, panel: &mut Panel, doc: &Document, text: &str) -> Option<Value> {
    let (output, command) = frame(ctx, panel, doc, vec![]);
    assert!(command.is_none());
    let pos = output
        .shapes
        .iter()
        .find_map(|s| match &s.shape {
            Shape::Text(t) if t.galley.text() == text => {
                Some(t.pos + t.galley.rect.center().to_vec2())
            }
            _ => None,
        })
        .unwrap_or_else(|| panic!("Missing {text}"));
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
    frame(ctx, panel, doc, pointer(true));
    frame(ctx, panel, doc, pointer(false)).1
}

fn reply(panel: &Panel, confirmation: Option<&str>) -> Value {
    json!({"ok":true,"result":{
        "revision":7, "track":"lead", "owner":"source", "preset":"saved",
        "selection":panel.load, "confirmation":confirmation, "parameter_curves":1,
        "parts":[], "references":{}, "sends":[], "output":null, "problem":null,
        "slots":[{"slot":"color","latency_frames":12,"state_version":1,
            "name":"Color","pinned_module":"missing",
            "device":{"instance_id":"processor","format":"clap","class_id":"org.test.Color",
                "fingerprint":"a".repeat(64),"bypassed":false}
        }]
    }})
}

#[test]
fn inspector_saves_reviews_cancels_and_applies_only_the_checked_selection() {
    let ctx = Context::default();
    let doc = document();
    let mut panel = Panel::default();
    let click = |panel: &mut Panel, text| click(&ctx, panel, &doc, text);
    assert_eq!(
        click(&mut panel, "Chain presets"),
        Some(json!({"op":"list_chain_presets"}))
    );
    panel.name = "Test chain".into();
    assert_eq!(
        click(&mut panel, "Save entire chain"),
        Some(json!({
            "op":"save_chain_preset","revision":7,"track":"lead","name":"Test chain"
        }))
    );
    panel.receive(
        "save_chain_preset",
        &json!({"ok":true,"result":{"preset":{
            "id":"saved", "name":"Test chain","slots":1,"states":1,"sends":0,"parameter_curves":1
        }}}),
    );
    let preview = click(&mut panel, "Preview chain mappings").unwrap();
    assert_eq!(preview["op"], "preview_chain_preset");
    assert_eq!(preview["allow_missing"], false);
    let initial = reply(&panel, None);
    panel.receive("preview_chain_preset", &initial);
    assert_eq!(click(&mut panel, "Cancel"), None);
    panel.receive("preview_chain_preset", &initial);
    assert!(panel.load.is_none() && panel.preview.is_none());
    assert_eq!(
        click(&mut panel, "Preview chain mappings"),
        Some(preview.clone())
    );
    panel.receive("preview_chain_preset", &initial);
    assert_eq!(
        click(&mut panel, "Keep unverified or missing plug-ins offline"),
        None
    );
    let mut check = preview;
    check["allow_missing"] = true.into();
    assert_eq!(click(&mut panel, "Check mappings"), Some(check.clone()));
    let checked = reply(&panel, Some("proof"));
    panel.receive("preview_chain_preset", &checked);
    panel.receive("preview_chain_preset", &initial);
    check["op"] = "apply_chain_preset".into();
    check["confirmation"] = "proof".into();
    assert_eq!(click(&mut panel, "Apply plug-in chain"), Some(check));
    assert!(panel.preview.is_none());
}

#[test]
fn changing_the_project_revision_discards_the_review() {
    let ctx = Context::default();
    let mut doc = document();
    let mut panel = Panel::default();
    frame(&ctx, &mut panel, &doc, vec![]);
    panel.load = Some(
        serde_json::from_value(json!({
            "revision":7, "track":"lead", "preset":"saved", "allow_missing":true
        }))
        .unwrap(),
    );
    let checked = reply(&panel, Some("proof"));
    panel.receive("preview_chain_preset", &checked);
    assert!(panel.preview.is_some());
    doc.revision += 1;
    assert!(frame(&ctx, &mut panel, &doc, vec![]).1.is_none());
    panel.receive("preview_chain_preset", &checked);
    assert!(panel.preview.is_none());
}
