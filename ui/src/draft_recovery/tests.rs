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

fn click(ctx: &Context, studio: &mut Studio, label: &str) -> (FullOutput, Option<Value>) {
    let pos = find(&prompt(ctx, studio), label).expect("Missing recovery control");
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
    assert!(frame(ctx, studio, pointer(true)).1.is_none());
    frame(ctx, studio, pointer(false))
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
    assert!(find(&output, "Save copy").is_none());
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
    assert!(find(&output, "File > Save copy").is_some());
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
