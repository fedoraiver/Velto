//! Synthetic desktop gestures and in-memory engine replies only.
use super::*;
use crate::{
    Action, Panel,
    music_controls::{Controls, Number, ShapeKind},
    preview,
    remote::CommandTicket,
};
use egui::{Event as Input, Modifiers, PointerButton, Pos2, RawInput, Rect, Shape, vec2};
use serde_json::json;

mod plugins;

fn fixture() -> (Studio, Document) {
    let (doc, state) = crate::arrangement::tests::document();
    let studio = Studio {
        state,
        doc: Some(Box::new(doc.clone())),
        ..Default::default()
    };
    (studio, doc)
}

fn reply(ticket: u64, value: Value) -> Event {
    Event::Response(
        "set_parameter".into(),
        value,
        None,
        Some(CommandTicket {
            preview: Some(ticket),
            placement: None,
        }),
    )
}

fn snapshot(studio: &mut Studio, doc: &Document) {
    let state = Box::new(studio.state.clone());
    studio.receive_events([Event::Snapshot(
        Instant::now(),
        Some(Box::new(doc.clone())),
        state,
        None,
    )]);
    studio.settings.plugins.parameters.sync(doc);
}

fn adjust(studio: &mut Studio, ctx: &Context, control: &str, value: f64) -> u64 {
    let doc = studio.doc.as_deref().unwrap();
    let cmd = Number::Track(control.into()).write(ctx, doc, value);
    let ticket = preview::dispatch(ctx, Some(&cmd)).unwrap();
    studio.automation_dispatched(ctx, Some(&cmd), Some(ticket));
    ticket
}

fn gain(studio: &mut Studio, ctx: &Context, doc: &mut Document) {
    let ticket = adjust(studio, ctx, "track:keys:gain", -6.);
    let ok = json!({"ok":true, "result":{"revision":doc.revision + 1}});
    studio.receive_events([reply(ticket + 1, ok.clone())]);
    assert!(studio.last_lane(doc).is_none());
    studio.receive_events([reply(ticket, ok)]);
    assert!(studio.last_lane(doc).is_none());
    doc.revision += 1;
    doc.project.as_mut().unwrap().tracks[0].gain_db = -6.;
    snapshot(studio, doc);
    assert_eq!(studio.last_lane(doc).unwrap().address, "track:keys:gain");
}

#[test]
fn only_confirmed_local_base_edits_replace_the_last_parameter() {
    let ctx = Context::default();
    let (mut studio, mut doc) = fixture();
    gain(&mut studio, &ctx, &mut doc);
    for response in [
        json!({"ok":false,"code":"denied"}),
        json!({"ok":false,"code":"conflict"}),
        json!({"ok":true,"result":{"revision":4}}),
        json!({"ok":true,"result":{"revision":5,"changed":false}}),
        json!({"ok":true,"result":{"revision":5,"preview":true}}),
        json!({"ok":true}),
    ] {
        let ticket = adjust(&mut studio, &ctx, "track:other:pan", 0.4);
        studio.receive_events([reply(ticket, response)]);
        assert_eq!(studio.last_lane(&doc).unwrap().address, "track:keys:gain");
    }
    let ticket = adjust(&mut studio, &ctx, "track:keys:pan", 0.3);
    studio.last_automation.rejected(ticket);
    let ok = json!({"ok":true,"result":{"revision":5}});
    studio.receive_events([reply(ticket, ok.clone())]);
    let mut cmd = Number::Track("track:keys:pan".into()).write(&ctx, &doc, 0.5);
    assert_eq!(preview::dispatch(&ctx, None), None);
    studio.automation_dispatched(&ctx, Some(&cmd), None);
    cmd["record_at"] = json!(1.);
    studio.automation_dispatched(&ctx, Some(&cmd), Some(99));
    studio.receive_events([
        reply(99, ok.clone()),
        Event::Response("set_parameter".into(), ok.clone(), None, None),
        Event::Response("undo".into(), ok.clone(), None, None),
        Event::Response("redo".into(), ok, None, None),
    ]);
    assert!(studio.last_automation.pending.is_empty());
    studio.state.playing = true;
    doc.revision += 1;
    doc.project.as_mut().unwrap().tracks[1].pan = 0.75;
    snapshot(&mut studio, &doc);
    assert_eq!(studio.last_lane(&doc).unwrap().address, "track:keys:gain");
    let ticket = adjust(&mut studio, &ctx, "track:other:pan", -0.5);
    doc.revision += 1;
    doc.project.as_mut().unwrap().tracks[1].pan = -0.5;
    studio.receive_events([reply(ticket, json!({"ok":true,"result":{"revision":6}}))]);
    snapshot(&mut studio, &doc);
    assert_eq!(studio.last_lane(&doc).unwrap().address, "track:other:pan");
}

#[test]
fn invalidation_cannot_be_undone_by_reusing_an_id_or_receiving_a_late_reply() {
    for case in [
        "file",
        "project",
        "deleted",
        "workspace",
        "offline",
        "older",
    ] {
        let ctx = Context::default();
        let (mut studio, mut doc) = fixture();
        let session = |workspace| {
            Event::ProjectSession(
                Some("session".into()),
                json!({"path":"demo.veltopack","draft":{"workspace":workspace,"actor_id":"me"}}),
            )
        };
        studio.receive_events([session("shared")]);
        gain(&mut studio, &ctx, &mut doc);
        let pending = adjust(&mut studio, &ctx, "track:keys:pan", 0.5);
        let mut changed = doc.clone();
        match case {
            "file" => changed.file = "copy.velto".into(),
            "project" => changed.project.as_mut().unwrap().id = "new".into(),
            "deleted" => changed.project.as_mut().unwrap().tracks.clear(),
            "workspace" => studio.receive_events([session("independent")]),
            "offline" => studio.receive_events([Event::Offline("Disconnected".into())]),
            _ => changed.revision -= 1,
        }
        snapshot(&mut studio, &changed);
        studio.receive_events([reply(pending, json!({"ok":true,"result":{"revision":5}}))]);
        doc.revision += 1;
        snapshot(&mut studio, &doc);
        assert!(studio.automate_last_parameter(&doc).is_err(), "{case}");
    }
}

fn pointer(pos: Pos2, button: PointerButton, pressed: bool) -> Vec<Input> {
    vec![
        Input::PointerMoved(pos),
        Input::PointerButton {
            pos,
            button,
            pressed,
            modifiers: Modifiers::NONE,
        },
    ]
}

fn frame(
    ctx: &Context,
    events: Vec<Input>,
    mut draw: impl FnMut(&mut egui::Ui),
) -> HashMap<String, Pos2> {
    let mut output = ctx.run_ui(
        RawInput {
            focused: true,
            events,
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1280., 840.))),
            ..Default::default()
        },
        |ui| draw(ui),
    );
    output.textures_delta.clear();
    output
        .shapes
        .into_iter()
        .filter_map(|shape| match shape.shape {
            Shape::Text(t) => Some((
                t.galley.text().to_owned(),
                t.pos + t.galley.rect.center().to_vec2(),
            )),
            _ => None,
        })
        .collect()
}

#[test]
fn right_click_targets_the_clicked_control_without_a_write_or_a_new_last_parameter() {
    for (key, shape) in [
        ("pan", ShapeKind::Knob),
        ("gain", ShapeKind::Vertical([0.; 2])),
    ] {
        let ctx = Context::default();
        ctx.global_style_mut(|style| style.animation_time = 0.);
        let (mut studio, doc) = fixture();
        let address = format!("track:other:{key}");
        let number = Number::Track(address.clone());
        let mut pad = Pos2::ZERO;
        let mut draw = |events| {
            let labels = frame(&ctx, events, |ui| {
                let reading = number.read(ui.ctx(), &doc, &studio.state).unwrap();
                let id = ui.id().with(reading.binding);
                let controls = Controls {
                    theme: &studio.desktop.theme.base,
                    options: Default::default(),
                    sensitivity: 1.,
                    zh: false,
                };
                assert_eq!(
                    controls.edit(ui, shape, key, &reading, vec2(128., 128.)),
                    None
                );
                pad = ui.ctx().read_response(id).unwrap().rect.center();
            });
            (pad, labels)
        };
        let (pos, _) = draw(vec![]);
        draw(vec![Input::PointerMoved(pos)]);
        for pressed in [true, false] {
            draw(pointer(pos, PointerButton::Secondary, pressed));
        }
        draw(vec![]);
        let item = draw(vec![]).1["Create automation"];
        for pressed in [true, false] {
            draw(pointer(item, PointerButton::Primary, pressed));
        }
        assert_eq!(
            ctx.data(|data| data.get_temp::<String>(Id::new("create-automation"))),
            Some(address)
        );
        assert_eq!(preview::dispatch(&ctx, None), None);
        studio.automation_dispatched(&ctx, None, None);
        assert!(!studio.error, "{}", studio.notice);
        assert!(studio.last_lane(&doc).is_none());
        assert_eq!(studio.doc.as_ref().unwrap().revision, doc.revision);
    }
}

#[test]
fn edit_menu_names_the_confirmed_target_and_uses_the_workspace_action() {
    let ctx = Context::default();
    ctx.global_style_mut(|style| style.animation_time = 0.);
    let (mut studio, mut doc) = fixture();
    gain(&mut studio, &ctx, &mut doc);
    // Exercise the top-level Edit menu with the expanded title bar.
    studio.desktop.titlebar = serde_json::from_value(json!({"compact_menu": false})).unwrap();
    let action = Action::AutomateLastParameter;
    let mut selected = None;
    let mut draw = |events| {
        frame(&ctx, events, |ui| {
            studio.views.clear();
            assert!(
                studio
                    .shortcut(ui.ctx(), &doc, Panel::Arrangement, "main")
                    .is_none()
            );
            let height = studio.desktop.titlebar.height(&studio.desktop.theme);
            let rect = Rect::from_min_size(Pos2::ZERO, vec2(ui.available_width(), height));
            let mut bar = crate::layout::child(
                ui,
                rect,
                Id::new("header"),
                egui::Layout::left_to_right(egui::Align::Center),
            );
            if let Some(a) = studio.header(&mut bar, &doc) {
                selected = Some(a);
                assert!(studio.execute(a, &doc, ui.ctx()).is_none());
            }
        })
    };
    draw(vec![]);
    let edit = draw(vec![])["Edit"];
    for pressed in [true, false] {
        draw(pointer(edit, PointerButton::Primary, pressed));
    }
    draw(vec![]);
    let target = format!("{} · Keys / Gain", action.name());
    let item = draw(vec![])[&target];
    for pressed in [true, false] {
        draw(pointer(item, PointerButton::Primary, pressed));
    }
    assert_eq!(selected, Some(action));
    assert!(!studio.error, "{}", studio.notice);
    assert_eq!(studio.canvas.automation.count("keys"), 1);
    assert_eq!(studio.canvas.automation.count("other"), 0);
    assert_ne!(tr(true, action.name()), action.name());
    assert_eq!(studio.doc.as_ref().unwrap().revision, doc.revision);
}
