use super::*;
use crate::remote::CommandTicket;
use serde_json::json;

fn key() -> Id {
    Id::new(("project", "track", "pan"))
}

fn send(ctx: &Context, until: Until, n: u64) -> u64 {
    let request = json!({"op":"set_parameter","value":n});
    stage(ctx, key(), &request, until, n);
    dispatch(ctx, Some(&request)).unwrap()
}

#[test]
fn only_the_actual_request_can_keep_the_release_frame() {
    let ctx = Context::default();
    let requested = json!({"op":"edit_track","track":"a"});
    let other = json!({"op":"edit_track","track":"b"});
    for outgoing in [None, Some(&other)] {
        stage(&ctx, key(), &requested, Until::Document(8), 4);
        assert_eq!(get::<i32>(&ctx, key()), Some(4));
        assert!(dispatch(&ctx, outgoing).is_none());
        assert_eq!(get::<i32>(&ctx, key()), None);
    }
    let alt = key().with("send");
    stage(&ctx, key(), &requested, Until::Document(8), 5);
    stage(&ctx, alt, &requested, Until::Document(8), 6);
    let ticket = dispatch(&ctx, Some(&requested)).unwrap();
    assert!(dispatch(&ctx, Some(&requested)).is_none());
    assert_eq!(get::<i32>(&ctx, alt), Some(6));
    reply(&ctx, ticket, &Value::Null);
    assert_eq!(get::<i32>(&ctx, key()), None);
    assert_eq!(get::<i32>(&ctx, alt), None);
}

#[test]
fn a_late_reply_cannot_revert_a_newer_gesture_or_restore_an_old_one() {
    let ctx = Context::default();
    for first in [true, false] {
        let old = send(&ctx, Until::Document(5), 1);
        let latest = send(&ctx, Until::Document(5), 2);
        reply(&ctx, old, &json!({"ok":false}));
        let ok = json!({"ok":true,"result":{"revision":6}});
        if first {
            reply(&ctx, latest, &ok);
        }
        for _ in 0..12 {
            status(&ctx);
            document(&ctx, 5);
            assert_eq!(get::<u64>(&ctx, key()), Some(2));
        }
        document(&ctx, 6);
        reply(&ctx, latest, &ok);
        assert_eq!(get::<u64>(&ctx, key()), None);
    }
    for result in [json!({"revision":5}), json!({"changed":false})] {
        let id = send(&ctx, Until::Document(5), 3);
        reply(&ctx, id, &json!({"ok":true,"result":result}));
        assert_eq!(get::<u64>(&ctx, key()), None);
    }
}

#[test]
fn status_and_plugin_values_have_distinct_confirmation_sources() {
    let ctx = Context::default();
    let first = send(&ctx, Until::Status, 1);
    let latest = send(&ctx, Until::Status, 2);
    let ok = json!({"ok":true,"result":{"revision":7}});
    reply(&ctx, first, &ok);
    status(&ctx);
    assert_eq!(get::<u64>(&ctx, key()), Some(2));
    observe(
        &ctx,
        &Event::Response(
            "set_transport".into(),
            ok.clone(),
            None,
            Some(CommandTicket {
                preview: Some(latest),
                placement: None,
            }),
        ),
    );
    assert_eq!(get::<u64>(&ctx, key()), Some(2));
    status(&ctx);
    assert_eq!(get::<u64>(&ctx, key()), None);
    let id = send(&ctx, Until::Readback, 3);
    assert!(acknowledged(&ctx, key()).is_none());
    reply(&ctx, id, &ok);
    status(&ctx);
    document(&ctx, 9);
    assert!(acknowledged(&ctx, key()).is_some());
    assert_eq!(get::<u64>(&ctx, key()), Some(3));
    clear(&ctx, key());
    assert_eq!(get::<u64>(&ctx, key()), None);
}

#[test]
fn equal_revisions_do_not_leak_across_workspaces_or_reconnections() {
    let ctx = Context::default();
    let session = |workspace, dirty| {
        Event::ProjectSession(
            Some("session".into()),
            json!({"path":"a","dirty":dirty,"draft":{"actor_id":"me","workspace":workspace}}),
        )
    };
    observe(&ctx, &session("shared", false));
    let id = send(&ctx, Until::Document(1), 1);
    observe(&ctx, &session("shared", true));
    assert_eq!(get::<u64>(&ctx, key()), Some(1));
    observe(&ctx, &session("independent", true));
    assert_eq!(get::<u64>(&ctx, key()), None);
    observe(&ctx, &Event::Offline("disconnected".into()));
    let second = send(&ctx, Until::Document(1), 2);
    assert_ne!(id, second);
    reply(&ctx, id, &Value::Null);
    assert_eq!(get::<u64>(&ctx, key()), Some(2));
    offline(&ctx);
    assert_eq!(get::<u64>(&ctx, key()), None);
}
