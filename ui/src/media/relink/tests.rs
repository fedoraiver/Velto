use super::*;
use egui::{Context, Event, Modifiers, PointerButton, Pos2, RawInput, Rect, Shape, vec2};

const FOLDER: &str = r"\\?\C:\Library";
const FILE: &str = r"\\?\C:\Library\Lead.wav";

fn frame(
    ctx: &Context,
    panel: &mut Relink,
    doc: &Document,
    events: Vec<Event>,
) -> (Option<Value>, BTreeMap<String, Pos2>) {
    let mut request = None;
    let mut out = ctx.run_ui(
        RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(510., 830.))),
            events,
            ..Default::default()
        },
        |ui| request = panel.draw(ui, doc, false),
    );
    out.textures_delta.clear();
    let labels = out
        .shapes
        .into_iter()
        .filter_map(|s| match s.shape {
            Shape::Text(t) => Some((
                t.galley.text().to_owned(),
                t.pos + t.galley.rect.center().to_vec2(),
            )),
            _ => None,
        })
        .collect();
    (request, labels)
}

fn click(ctx: &Context, panel: &mut Relink, doc: &Document, label: &str) -> Option<Value> {
    assert!(frame(ctx, panel, doc, vec![]).0.is_none());
    let pos = frame(ctx, panel, doc, vec![]).1[label];
    let events = |pressed| {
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
    assert!(frame(ctx, panel, doc, events(true)).0.is_none());
    frame(ctx, panel, doc, events(false)).0
}

fn ready(revision: u64) -> Value {
    json!({"ok":true,"result":{
        "preview_id":"example","state":"ready","revision":revision,"verified":2,
        "items":[
            {"id":"voice","path":"old/lead.wav","state":"verified","uses":2,"linked":false,"candidates":[1]},
            {"id":"keys","path":"old/keys.wav","state":"ambiguous","uses":1,"linked":false,"candidates":[1,2]}
        ],
        "candidates":{"1":{"path":FILE,"bytes":5,"fingerprint":"example"},
                      "2":{"path":"other.wav","bytes":5,"fingerprint":"other"}},
        "limited":false,"skipped":0
    }})
}

#[test]
fn batch_relink_ui_path_preview_preserves_request_and_conflicts_default_to_skip() {
    let (doc, _) = crate::media::tests::document();
    let ctx = Context::default();
    let mut panel = Relink {
        directory: FOLDER.into(),
        ..Default::default()
    };
    assert!(click(&ctx, &mut panel, &doc, "Locate missing media…").is_none());
    let labels = frame(&ctx, &mut panel, &doc, vec![]).1;
    assert!(labels.contains_key(display_path(FOLDER).as_ref()));
    let request = click(&ctx, &mut panel, &doc, "Verify and preview").unwrap();
    assert_eq!(
        request,
        json!({"op":"preview_media_relink","directory":FOLDER,"revision":doc.revision})
    );
    panel.receive("preview_media_relink", &ready(doc.revision));
    let labels = frame(&ctx, &mut panel, &doc, vec![]).1;
    assert!(labels.contains_key(display_path(FILE).as_ref()));
    assert!(labels.contains_key("Skip"));
    let apply = click(&ctx, &mut panel, &doc, "Confirm relink · 1").unwrap();
    assert_eq!(
        apply,
        json!({
            "op":"apply_media_relink","revision":doc.revision,
            "preview_id":"example","choices":{"voice":1}
        })
    );
    assert_eq!(panel.directory, FOLDER);
    panel.receive(
        "apply_media_relink",
        &json!({"ok":true,"result":{"revision":doc.revision+1}}),
    );
    assert!(panel.completed(doc.revision).is_empty());
    assert_eq!(
        panel.completed(doc.revision + 1),
        vec![
            ("voice".to_owned(), "available".to_owned()),
            ("keys".to_owned(), "missing".to_owned())
        ]
    );
}

#[test]
fn batch_relink_manual_choice_is_sent_only_on_confirmation() {
    let (doc, _) = crate::media::tests::document();
    let ctx = Context::default();
    let mut panel = Relink {
        open: true,
        revision: Some(doc.revision),
        pending: Some("preview_media_relink"),
        ..Default::default()
    };
    panel.receive("preview_media_relink", &ready(doc.revision));
    assert!(click(&ctx, &mut panel, &doc, "Skip").is_none());
    assert!(click(&ctx, &mut panel, &doc, "other.wav").is_none());
    let request = click(&ctx, &mut panel, &doc, "Confirm relink · 2").unwrap();
    assert_eq!(request["choices"], json!({"voice":1, "keys":2}));
    assert!(request.get("path").is_none());
}

#[test]
fn batch_relink_cancel_and_stale_poll_never_confirm_a_previous_choice() {
    let (mut doc, _) = crate::media::tests::document();
    let ctx = Context::default();
    let mut panel = Relink {
        open: true,
        ticket: Some("example".into()),
        revision: Some(doc.revision),
        pending: Some("poll_media_relink"),
        ..Default::default()
    };
    let cancel = click(&ctx, &mut panel, &doc, "Cancel").unwrap();
    assert_eq!(
        cancel,
        json!({"op":"cancel_media_relink","preview_id":"example"})
    );
    panel.receive("poll_media_relink", &ready(doc.revision));
    assert!(panel.choices.is_empty() && panel.review.is_none());
    panel.open = true;
    panel.revision = Some(doc.revision);
    panel.pending = Some("preview_media_relink");
    let mut result = ready(doc.revision);
    result["result"]["limited"] = json!(true);
    panel.receive("preview_media_relink", &result);
    assert!(panel.review.is_some() && panel.choices.is_empty());
    doc.revision += 1;
    assert!(frame(&ctx, &mut panel, &doc, vec![]).0.is_none());
    assert!(panel.ticket.is_none() && panel.review.is_none());
}

#[test]
fn batch_relink_same_revision_revocation_and_late_replies_clear_the_panel() {
    let mut panel = Relink {
        open: true,
        directory: FOLDER.into(),
        revision: Some(7),
        pending: Some("preview_media_relink"),
        ..Default::default()
    };
    let op = "preview_media_relink";
    let serial = panel.issue(op).unwrap();
    panel.response(serial, op, &ready(7));
    panel.sync(Some("example"));
    assert_eq!(panel.choices["voice"], 1);
    panel.pending = Some("poll_media_relink");
    let old = panel.issue("poll_media_relink").unwrap();
    panel.sync(None);
    panel.sync(Some("example"));
    panel.response(old, "poll_media_relink", &ready(7));
    assert!(panel.review.is_none() && panel.ticket.is_none() && panel.choices.is_empty());
    assert!(panel.directory.is_empty() && !panel.open);
    panel.open = true;
    panel.revision = Some(7);
    panel.pending = Some(op);
    let fresh = panel.issue(op).unwrap();
    panel.response(serial, op, &ready(7));
    assert!(panel.review.is_none());
    let mut result = ready(7);
    result["result"]["preview_id"] = json!("new");
    panel.response(fresh, op, &result);
    assert_eq!(panel.ticket.as_deref(), Some("new"));
    panel.sync(Some("different"));
    assert!(panel.review.is_none() && panel.choices.is_empty());
}

#[test]
fn batch_relink_failed_request_clears_pending_and_allows_retry() {
    let mut panel = Relink {
        open: true,
        directory: FOLDER.into(),
        revision: Some(7),
        pending: Some("preview_media_relink"),
        ..Default::default()
    };
    let op = "preview_media_relink";
    let serial = panel.issue(op).unwrap();
    panel.response(serial, op, &json!({"ok":false,"code":"denied"}));
    assert!(panel.pending.is_none() && panel.ticket.is_none() && panel.review.is_none());
    assert!(panel.message.is_some());
    assert_eq!(panel.directory, FOLDER);
}

#[test]
fn batch_relink_shared_choice_sends_all_ids_and_no_candidate_paths() {
    let (doc, _) = crate::media::tests::document();
    let ctx = Context::default();
    let mut panel = Relink {
        open: true,
        revision: Some(doc.revision),
        pending: Some("preview_media_relink"),
        ..Default::default()
    };
    let mut reply = ready(doc.revision);
    for item in reply["result"]["items"].as_array_mut().unwrap() {
        item["linked"] = json!(true);
        item["path"] = json!("Media/0001-lead.wav");
        item["state"] = json!("ambiguous");
        item["candidates"] = json!([1, 2]);
    }
    panel.receive("preview_media_relink", &reply);
    assert!(click(&ctx, &mut panel, &doc, "Skip").is_none());
    assert!(click(&ctx, &mut panel, &doc, "other.wav").is_none());
    let request = click(&ctx, &mut panel, &doc, "Confirm relink · 2").unwrap();
    assert_eq!(
        request,
        json!({"op":"apply_media_relink","revision":doc.revision,
        "preview_id":"example","choices":{"voice":2,"keys":2}})
    );
}
