//! Simulate the two worker channels. No files, native pipes or sessions.
use super::*;
use std::time::Duration;

#[cfg(windows)]
const PATH: &str = r"C:\Music\New.veltopack";
#[cfg(windows)]
const CANONICAL: &str = r"\\?\C:\Music\New.veltopack";
#[cfg(not(windows))]
const PATH: &str = "/music/New.veltopack";
#[cfg(not(windows))]
const CANONICAL: &str = PATH;

fn intent() -> Intent {
    Intent {
        path: PATH.into(),
        project_id: "p_new".into(),
        track: "keys".into(),
    }
}

fn package() -> Value {
    json!({"path":CANONICAL,"dirty":false,"error":null})
}

fn document() -> Document {
    serde_json::from_value(json!({
        "file":"private/project.velto","revision":71,"source":"",
        "project":{"id":"p_new","id_persisted":true,"title":"Mock","tempo":120,"meter":[4,4],
            "bars":1,"sections":[],"tracks":[{"id":"keys","name":"Keys","sound":"sine",
            "color":[0,0,0],"line":1,"gain_db":0,"pan":0,"mute":false,"solo":false,"clips":[]}]}
    }))
    .unwrap()
}

fn pending(doc: &Document) -> (Receiver, mpsc::Sender<Offer>) {
    let (tx, rx) = mpsc::channel();
    let mut receiver = Receiver::default();
    assert!(
        receiver
            .poll_with(&package(), doc, |id| {
                assert_eq!(id, "p_new");
                Some(rx)
            })
            .is_none()
    );
    (receiver, tx)
}

fn no_retry(_: String) -> Option<mpsc::Receiver<Offer>> {
    panic!("Repeated handoff discovery")
}

fn offer(intent: Intent) -> (Offer, mpsc::Receiver<bool>) {
    let (accepted, result) = mpsc::channel();
    (
        Offer {
            intent,
            expires: Instant::now() + Duration::from_secs(60),
            accepted,
        },
        result,
    )
}

#[test]
fn manager_only_opens_the_expected_package_desktop() {
    let intent = intent();
    assert_eq!(
        intent.request(),
        json!({"op":"open_session","project":PATH,"desktop":true})
    );
    let status = json!({"pid":42,"project":CANONICAL,"build":velto_protocol::build_info(),"desktop":true,"reused":false});
    assert_eq!(intent.engine_pid(&status), Some(42));
    for (key, bad) in [
        ("pid", json!(0)),
        ("reused", json!(true)),
        ("reused", Value::Null),
        ("pid", json!(u64::MAX)),
        ("desktop", json!(false)),
        ("project", json!(PATH.replace("New", "Old"))),
        ("build", Value::Null),
    ] {
        let mut wrong = status.clone();
        wrong[key] = bad;
        assert_eq!(intent.engine_pid(&wrong), None);
    }
}

#[test]
fn existing_sessions_and_unrelated_desktops_cannot_receive_an_intent() {
    let request = 100..=200;
    assert!(new_desktop(request.clone(), (42, 110), (42, 120)));
    for (engine, desktop) in [
        ((42, 80), (42, 91)),
        ((42, 80), (42, 120)),
        ((42, 110), (99, 120)),
        ((42, 110), (42, 101)),
        ((42, 110), (42, 201)),
    ] {
        assert!(!new_desktop(request.clone(), engine, desktop));
    }
}

#[test]
fn first_package_snapshot_supplies_one_revision_bound_freeze() {
    let doc = document();
    let (mut receiver, tx) = pending(&doc);
    assert!(receiver.poll_with(&package(), &doc, no_retry).is_none());
    let (first, result) = offer(intent());
    let (duplicate, ignored) = offer(intent());
    tx.send(first).unwrap();
    tx.send(duplicate).unwrap();
    assert_eq!(
        receiver.poll_with(&package(), &doc, no_retry),
        Some(json!({"op":"freeze_track","revision":71,"track":"keys"}))
    );
    assert_eq!(result.try_recv(), Ok(true));
    assert!(receiver.poll_with(&package(), &doc, no_retry).is_none());
    assert_eq!(ignored.try_recv(), Err(mpsc::TryRecvError::Disconnected));
}

#[test]
fn mismatches_and_expired_offers_are_rejected_once() {
    for change in 0..10 {
        let mut doc = document();
        let mut package = package();
        let (mut receiver, tx) = pending(&doc);
        let (mut offer, result) = offer(intent());
        match change {
            0 => offer.intent.path = PATH.replace("New", "Old"),
            1 => offer.intent.project_id = "other".into(),
            2 => offer.intent.track = "missing".into(),
            3 => offer.expires = Instant::now(),
            4 => doc.revision += 1,
            5 => doc.project.as_mut().unwrap().id = "other".into(),
            6 => doc.project.as_mut().unwrap().tracks.clear(),
            7 => doc.error = Some("Invalid save".into()),
            8 => package["path"] = json!(PATH.replace("New", "Old")),
            _ => package["dirty"] = json!(true),
        }
        tx.send(offer).unwrap();
        assert!(
            receiver.poll_with(&package, &doc, no_retry).is_none(),
            "change {change}"
        );
        assert_eq!(result.try_recv(), Ok(false), "change {change}");
        assert!(
            receiver
                .poll_with(&package, &document(), no_retry)
                .is_none()
        );
    }
}

#[test]
fn a_missing_or_invalid_first_snapshot_never_arms_on_reconnect() {
    let mut temporary = document();
    temporary.project.as_mut().unwrap().id_persisted = false;
    for (package_value, doc) in [
        (Value::Null, document()),
        (
            json!({"path":"relative.veltopack","dirty":false}),
            document(),
        ),
        (
            json!({"path":PATH,"dirty":false,"error":"Broken link"}),
            document(),
        ),
        (package(), temporary),
    ] {
        let mut receiver = Receiver::default();
        assert!(receiver.poll_with(&package_value, &doc, no_retry).is_none());
        assert!(
            receiver
                .poll_with(&package(), &document(), no_retry)
                .is_none()
        );
    }
}

#[test]
fn disconnected_workers_and_late_tracks_cannot_trigger_a_freeze() {
    let doc = document();
    let (mut receiver, tx) = pending(&doc);
    let (message, result) = offer(intent());
    drop(result);
    tx.send(message).unwrap();
    assert!(receiver.poll_with(&package(), &doc, no_retry).is_none());

    let mut empty = document();
    empty.project.as_mut().unwrap().tracks.clear();
    let (mut receiver, tx) = pending(&empty);
    let (message, result) = offer(intent());
    tx.send(message).unwrap();
    assert!(receiver.poll_with(&package(), &doc, no_retry).is_none());
    assert_eq!(result.try_recv(), Ok(false));
}

#[test]
fn a_change_while_waiting_cancels_even_if_the_original_snapshot_returns() {
    let doc = document();
    let (mut receiver, tx) = pending(&doc);
    let mut changed = document();
    changed.revision += 1;
    assert!(receiver.poll_with(&package(), &changed, no_retry).is_none());
    let (message, _) = offer(intent());
    assert!(tx.send(message).is_err());
    assert!(receiver.poll_with(&package(), &doc, no_retry).is_none());
}

#[test]
fn project_data_cannot_supply_a_command_or_override_its_revision() {
    let mut injected = package();
    injected["freeze_track"] = json!({"op":"freeze_track","track":"keys","revision":1});
    let mut receiver = Receiver::default();
    assert!(
        receiver
            .poll_with(&injected, &document(), |_| None)
            .is_none()
    );
    assert!(
        receiver
            .poll_with(&package(), &document(), no_retry)
            .is_none()
    );
    let mut packet = serde_json::to_value(intent()).unwrap();
    packet["op"] = json!("set_settings");
    assert!(serde_json::from_value::<Intent>(packet).is_err());
}
