use super::*;
use crate::session::plugin_editor::Launch;
use velto_protocol::editor_surface::ScaleStatus;

fn watch(now: Instant) -> Watch {
    Watch {
        connection: 7,
        revision: 42,
        instance: "fx".into(),
        generation: Some(9),
        ticket: Some(Ticket {
            connection: 7,
            id: 31,
        }),
        sent_window: false,
        pending: None,
        expires: now + Duration::from_secs(1),
    }
}

#[test]
fn editor_events_require_the_original_desktop_ticket_revision_and_generation() {
    let now = Instant::now();
    let mut editors = Editors::default();
    let w = watch(now);
    assert!(!w.current(&editors, Some(7), 42, now));
    editors.launches.push(Launch {
        instance: "fx".into(),
        generation: 9,
        ticket: w.ticket.unwrap(),
        embedded: true,
        cancelled: false,
    });
    assert!(w.current(&editors, Some(7), 42, now));
    for owner in [None, Some(8)] {
        assert!(!w.current(&editors, owner, 42, now));
    }
    assert!(!w.current(&editors, Some(7), 43, now));
    assert!(!w.current(&editors, Some(7), 42, w.expires));
    editors.launches[0].generation = 10;
    assert!(!w.current(&editors, Some(7), 42, now));
    editors.launches[0].generation = 9;
    editors.launches[0].ticket.id += 1;
    assert!(!w.current(&editors, Some(7), 42, now));
    editors.launches[0].ticket = w.ticket.unwrap();
    editors.launches[0].cancelled = true;
    assert!(!w.current(&editors, Some(7), 42, now));
    editors.release("fx", 9);
    assert!(!w.current(&editors, Some(7), 42, now));
    assert!(editors.pending.is_none() && editors.opening.is_none() && editors.approved.is_empty());
}

#[test]
fn editor_events_coalesce_only_valid_settled_client_measurements() {
    let m = EditorMetrics {
        width: 800,
        height: 500,
        dpi: 144,
        scale: 1.,
        scale_status: ScaleStatus::Unrequested,
    };
    let mut w = watch(Instant::now());
    assert!(w.take(11, "project").is_none());
    w.observe_window(None, false);
    w.observe_window(Some(EditorMetrics { width: 0, ..m }), false);
    w.observe_window(Some(m), true);
    assert_eq!(
        w.take(11, "project").unwrap(),
        json!({
            "watch":11, "project_id":"project", "revision":42, "instance":"fx",
            "generation":9, "embed_ticket":31, "phases":["window_created"]
        })
    );
    w.observe_window(Some(m), true);
    assert!(w.take(11, "project").is_none());
    w.observe_window(Some(m), false);
    assert_eq!(
        w.take(11, "project").unwrap()["phases"],
        json!(["client_measured"])
    );
    assert!(w.take(11, "project").is_none());

    let mut w = watch(Instant::now());
    w.observe_window(None, false);
    w.observe_window(Some(m), false);
    assert_eq!(
        w.take(12, "project").unwrap()["phases"],
        json!(["window_created", "client_measured"])
    );
}

#[test]
fn editor_events_host_ready_contains_no_window_permission_or_measurement() {
    let mut w = Watch {
        generation: None,
        ticket: None,
        pending: Some(Change::Host(9)),
        ..watch(Instant::now())
    };
    assert_eq!(
        w.take(8, "project").unwrap(),
        json!({
            "watch":8, "project_id":"project", "revision":42, "instance":"fx",
            "generation":9, "embed_ticket":null, "phases":["host_ready"]
        })
    );
    assert!(w.take(8, "project").is_none());
}
