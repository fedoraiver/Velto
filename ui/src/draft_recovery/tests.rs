use super::*;
use crate::Document;
use egui::{Event, FullOutput, Modifiers, PointerButton, Pos2, RawInput, Rect, Shape, vec2};

const RESTORE: &str = "Restore to my draft";
const BACKUP: &str = "Back up the workspace and open the saved version";

fn snapshot(offer: Value) -> Studio {
    let mut studio = Studio::default();
    studio.doc = Some(Box::new(Document {
        file: "example.veltopack".into(),
        revision: 7,
        project: None,
        source: String::new(),
        error: None,
    }));
    studio.collection.set_package(json!({
        "path": "example.veltopack", "dirty": true, "recovery": offer
    }));
    studio
}

fn frame(ctx: &Context, studio: &mut Studio, events: Vec<Event>) -> (FullOutput, Option<Value>) {
    let mut request = None;
    let input = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(780., 540.))),
        events,
        ..Default::default()
    };
    let mut output = ctx.run_ui(input, |ui| {
        let under = ui.interact(
            ui.max_rect(),
            Id::new("under"),
            egui::Sense::click_and_drag(),
        );
        assert!(!under.clicked() && !under.dragged());
        if let Some(command) = studio.recovery_dialog(ui.ctx()) {
            assert!(request.replace(command).is_none());
        }
    });
    output.textures_delta.clear();
    (output, request)
}

fn prompt(ctx: &Context, studio: &mut Studio) -> FullOutput {
    assert!(frame(ctx, studio, vec![]).1.is_none());
    let (output, request) = frame(ctx, studio, vec![]);
    assert!(request.is_none());
    output
}

fn find(output: &FullOutput, needle: &str) -> Option<Pos2> {
    output.shapes.iter().find_map(|s| match &s.shape {
        Shape::Text(t) if t.galley.text().contains(needle) => {
            Some(t.pos + t.galley.rect.center().to_vec2())
        }
        _ => None,
    })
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

fn click(ctx: &Context, studio: &mut Studio, label: &str) -> (FullOutput, Option<Value>) {
    let pos = find(&prompt(ctx, studio), label).expect("Missing recovery control");
    assert!(frame(ctx, studio, pointer(pos, true)).1.is_none());
    frame(ctx, studio, pointer(pos, false))
}

#[test]
fn modal_title_drag_keeps_the_backdrop_and_requires_a_new_restore_click() {
    let ctx = Context::default();
    let mut studio = snapshot(json!({"id":"a","can_restore":true,"base_verified":true}));
    let title = "Recover an earlier workspace?";
    let before = prompt(&ctx, &mut studio);
    let start = find(&before, title).unwrap();
    let button = find(&before, RESTORE).unwrap();
    let layer = ctx.memory(|m| m.top_modal_layer()).unwrap();
    let rect = || ctx.memory(|m| m.area_rect(layer.id)).unwrap();
    let original = rect();
    let delta = vec2(81., 55.);
    let end = start + delta;
    for events in [
        pointer(start, true),
        vec![Event::PointerMoved(end)],
        pointer(end, false),
    ] {
        let (out, request) = frame(&ctx, &mut studio, events);
        assert!(request.is_none());
        assert!(
            !out.viewport_output[&ViewportId::ROOT]
                .commands
                .contains(&ViewportCommand::Close)
        );
    }
    let moved = prompt(&ctx, &mut studio);
    assert!(find(&moved, title).unwrap().distance(end) <= 1.);
    assert!(find(&moved, RESTORE).unwrap().distance(button + delta) <= 1.);
    assert_eq!(rect().size(), original.size());
    assert_eq!(ctx.memory(|m| m.top_modal_layer()), Some(layer));

    // The old title is now over the backdrop. It must not reach the workspace.
    assert!(!rect().contains(start));
    for pressed in [true, false] {
        assert!(
            frame(&ctx, &mut studio, pointer(start, pressed))
                .1
                .is_none()
        );
    }
    let body = find(&moved, "example.veltopack").unwrap();
    let at_rest = rect();
    for events in [
        pointer(body, true),
        vec![Event::PointerMoved(body + delta)],
        pointer(body + delta, false),
    ] {
        assert!(frame(&ctx, &mut studio, events).1.is_none());
    }
    assert_eq!(rect(), at_rest);
    assert_eq!(
        click(&ctx, &mut studio, RESTORE).1.unwrap()["action"],
        "restore"
    );
}

#[test]
fn dirty_state_and_incomplete_offers_never_grant_recovery() {
    let ctx = Context::default();
    for offer in [
        Value::Null,
        json!({}),
        json!({"id":"a"}),
        json!({"id":" ","can_restore":true}),
        json!({"id":"a","can_restore":"true"}),
    ] {
        let mut studio = snapshot(offer);
        assert!(!studio.recovery_pending());
        assert!(find(&prompt(&ctx, &mut studio), BACKUP).is_none());
    }
}

#[test]
fn restore_once_then_wait_for_the_package_snapshot() {
    let ctx = Context::default();
    let mut studio = snapshot(json!({"id":"a","can_restore":true,"base_verified":true}));
    let output = prompt(&ctx, &mut studio);
    assert!(find(&output, "your private draft").is_some());
    assert!(find(&output, "Save a copy…").is_none());
    assert_eq!(
        click(&ctx, &mut studio, RESTORE).1,
        Some(json!({
            "op":"resolve_workspace_recovery", "revision":7, "id":"a", "action":"restore"
        }))
    );
    assert!(click(&ctx, &mut studio, BACKUP).1.is_none());
    studio.recovery_reply(&json!({"ok":true, "result":{"revision":8,"preserved_path":"backup"}}));
    assert!(studio.recovery_pending());
    assert_eq!(studio.doc.as_ref().unwrap().revision, 7);
    assert!(click(&ctx, &mut studio, RESTORE).1.is_none());
    studio
        .collection
        .set_package(json!({"path":"example.veltopack","dirty":true}));
    assert!(!studio.recovery_pending());
    assert!(find(&prompt(&ctx, &mut studio), RESTORE).is_none());
}

#[test]
fn unverified_base_warns_about_isolation_and_retries_with_the_current_revision() {
    let ctx = Context::default();
    let mut studio = snapshot(json!({"id":"b","can_restore":true,"base_verified":false}));
    let output = prompt(&ctx, &mut studio);
    assert!(find(&output, "cannot overwrite").is_some());
    assert!(find(&output, "File > Save a copy…").is_some());
    assert_eq!(
        click(&ctx, &mut studio, RESTORE).1.unwrap()["action"],
        "restore"
    );
    studio.recovery_reply(&json!({"ok":false,"error":"Revision changed"}));
    studio.doc.as_mut().unwrap().revision = 9;
    assert!(find(&prompt(&ctx, &mut studio), "Revision changed").is_some());
    assert_eq!(
        click(&ctx, &mut studio, BACKUP).1,
        Some(json!({
            "op":"resolve_workspace_recovery","revision":9,"id":"b","action":"discard"
        }))
    );
}

#[test]
fn unavailable_restore_offers_only_backup_or_cancel() {
    let ctx = Context::default();
    let mut studio = snapshot(json!({"id":"c","can_restore":false,"error":"Invalid workspace"}));
    let output = prompt(&ctx, &mut studio);
    assert!(find(&output, "Invalid workspace").is_some());
    assert!(find(&output, RESTORE).is_none());
    assert!(find(&output, "Cancel").is_some());
    assert_eq!(
        click(&ctx, &mut studio, BACKUP).1,
        Some(json!({
            "op":"resolve_workspace_recovery","revision":7,"id":"c","action":"discard"
        }))
    );
}

#[test]
fn a_missing_revision_or_an_old_reply_cannot_resolve_a_new_offer() {
    let ctx = Context::default();
    let mut studio = snapshot(json!({"id":"old","can_restore":true}));
    let doc = studio.doc.take();
    assert!(click(&ctx, &mut studio, RESTORE).1.is_none());
    studio.doc = doc;
    assert_eq!(click(&ctx, &mut studio, BACKUP).1.unwrap()["id"], "old");
    studio.collection.package["recovery"] = json!({"id":"new","can_restore":false});
    studio.recovery_reply(&json!({"ok":true,"result":{"revision":8}}));
    assert!(studio.recovery_pending());
    assert_eq!(click(&ctx, &mut studio, BACKUP).1.unwrap()["id"], "new");
}

#[test]
fn cancel_only_closes_the_main_viewport() {
    let ctx = Context::default();
    let mut studio = snapshot(json!({"id":"d","can_restore":true}));
    let before = studio.collection.package.clone();
    let (output, request) = click(&ctx, &mut studio, "Cancel");
    assert!(request.is_none());
    assert!(
        output.viewport_output[&ViewportId::ROOT]
            .commands
            .contains(&ViewportCommand::Close)
    );
    assert_eq!(studio.collection.package, before);
    assert_eq!(studio.doc.as_ref().unwrap().revision, 7);
    assert!(!crate::titlebar::confirming_close(&ctx));
}

#[test]
fn folded_recovery_retains_the_modal_layer_and_does_not_confirm_the_hidden_body() {
    for duration in [0., 0.12] {
        let ctx = Context::default();
        ctx.global_style_mut(|s| s.animation_time = duration);
        let mut studio = snapshot(json!({"id":"a","can_restore":true,"base_verified":true}));
        let first = prompt(&ctx, &mut studio);
        let layer = ctx.memory(|m| m.top_modal_layer()).unwrap();
        let rect = || ctx.memory(|m| m.area_rect(layer.id)).unwrap();
        let expanded = rect();
        let hidden = find(&first, RESTORE).unwrap();
        let toggle = |studio: &mut Studio| {
            // Outside run_ui, read_response can still see the sizing pass.
            // Wait for the button to occupy its measured title position.
            assert!(frame(&ctx, studio, vec![]).1.is_none());
            let pos = ctx
                .read_response(layer.id.with("modal-fold"))
                .unwrap()
                .rect
                .center();
            for pressed in [true, false] {
                assert!(frame(&ctx, studio, pointer(pos, pressed)).1.is_none());
            }
            for _ in 0..15 {
                assert!(frame(&ctx, studio, vec![]).1.is_none());
            }
        };
        toggle(&mut studio);
        assert!(
            rect().height() < expanded.height(),
            "duration {duration} {:?} vs {expanded:?}",
            rect()
        );
        assert!(rect().width() < expanded.width());
        let folded = prompt(&ctx, &mut studio);
        assert!(find(&folded, RESTORE).is_none());
        let heading = find(&folded, "Recover an earlier workspace?").unwrap();
        let style = ctx.global_style();
        let popup = egui::Frame::popup(&style);
        let button = |name| ctx.read_response(layer.id.with(name)).unwrap().rect;
        let row = button("modal-fold").union(button("modal-close"));
        assert_eq!(rect(), popup.outer_rect(row));
        assert!(folded.shapes.iter().any(|s| matches!(&s.shape,
            Shape::Rect(r) if r.fill == style.visuals.widgets.open.weak_bg_fill
                && r.rect == popup.fill_rect(row) && r.rect.contains(heading)
        )));
        assert_eq!(ctx.memory(|m| m.top_modal_layer()), Some(layer));
        for pressed in [true, false] {
            assert!(
                frame(&ctx, &mut studio, pointer(hidden, pressed))
                    .1
                    .is_none()
            );
        }
        let delta = vec2(54., 21.);
        let end = heading + delta;
        for events in [
            pointer(heading, true),
            vec![Event::PointerMoved(end)],
            pointer(end, false),
        ] {
            assert!(frame(&ctx, &mut studio, events).1.is_none());
        }
        assert_eq!(ctx.memory(|m| m.top_modal_layer()), Some(layer));
        assert_eq!(rect(), popup.outer_rect(row).translate(delta));
        toggle(&mut studio);
        assert!(find(&prompt(&ctx, &mut studio), RESTORE).is_some());
        assert!(rect().min.distance(expanded.min + delta) <= 1.);
        assert_eq!(rect().size(), expanded.size());
        assert_eq!(
            click(&ctx, &mut studio, RESTORE).1.unwrap()["action"],
            "restore"
        );
    }
}

#[test]
fn collapsed_recovery_close_cancels_without_acting_on_the_offer() {
    let ctx = Context::default();
    ctx.global_style_mut(|s| s.animation_time = 0.);
    let mut studio = snapshot(json!({"id":"a","can_restore":true,"base_verified":true}));
    prompt(&ctx, &mut studio);
    let layer = ctx.memory(|m| m.top_modal_layer()).unwrap();
    for id in ["modal-fold", "modal-close"] {
        let drawn = prompt(&ctx, &mut studio);
        assert_eq!(find(&drawn, RESTORE).is_some(), id == "modal-fold");
        let pos = ctx.read_response(layer.id.with(id)).unwrap().rect.center();
        for pressed in [true, false] {
            let (drawn, request) = frame(&ctx, &mut studio, pointer(pos, pressed));
            assert!(request.is_none());
            assert_eq!(
                drawn.viewport_output[&ViewportId::ROOT]
                    .commands
                    .contains(&ViewportCommand::Close),
                !pressed && id == "modal-close"
            );
        }
    }
    assert_eq!(studio.doc.as_ref().unwrap().revision, 7);
}
