use super::*;
use crate::wrapper::loading::Action;
use egui::{Event, Pos2, RawInput, Rect, pos2, vec2};

#[test]
fn close_last_floating_window_cancels_only_the_visible_loading_ticket() {
    let mut studio = Studio {
        doc: Some(Box::new(document(41, "old"))),
        ..Default::default()
    };
    let mut track = || {
        studio
            .plugin_launches
            .panel_request(Some(Panel::Browser), Some(&edit()));
        studio
            .plugin_launches
            .track(&edit(), &studio.desktop)
            .unwrap()
    };
    let earlier = track();
    let latest = track();
    crate::floating::tests::escape(&Context::default(), &mut studio);
    assert!(studio.plugin_launches.edits[&earlier].window.is_some());
    assert!(studio.plugin_launches.edits[&latest].window.is_none());
    assert!(studio.plugin_launches.cancellations.is_empty());
}

fn opening(q: &mut Launches, doc: &Document) -> u64 {
    let (inspect, _) = take(q, doc);
    q.receive(inspect, "list_plugin_hosts", &running(false), false)
        .unwrap();
    let (open, request) = take(q, doc);
    assert_eq!(request["embed_ticket"], open);
    assert_ne!(open, 0);
    q.receive(open, "control_plugin_editor", &editor_ack(true), false)
        .unwrap();
    open
}

#[test]
fn rejected_placement_retries_the_original_edit_with_a_fresh_command_ticket() {
    let mut q = Launches::default();
    let doc = document(41, "old");
    q.panel_request(Some(Panel::Browser), Some(&edit()));
    let ticket = q.track(&edit(), &Desktop::default()).unwrap();
    q.act(ticket, Action::Retry, &doc);
    assert!(q.retry_placement(&doc, Instant::now()).is_none());
    q.edited(
        ticket,
        Some(&doc),
        &json!({"ok":false,"error":"queue full"}),
    );
    q.act(ticket, Action::Retry, &doc);
    let (retry, command) = q.retry_placement(&doc, Instant::now()).unwrap();
    assert_ne!(retry, ticket);
    assert_eq!(command, edit());
    q.edited(ticket, Some(&doc), &success());
    assert!(q.jobs.is_empty());
    q.edited(retry, Some(&doc), &success());
    assert_eq!(q.jobs[0].window.as_ref().unwrap().ticket, ticket);
    assert!(q.edits.is_empty());
    q.act(ticket, Action::Retry, &doc);
    assert!(q.retry_placement(&doc, Instant::now()).is_none());
}

#[test]
fn uncertain_placement_reads_the_project_before_any_resubmission() {
    for (project, revision, allowed) in [
        ("project", 42, false),
        ("other", 41, false),
        ("project", 41, true),
    ] {
        let mut q = Launches::default();
        let doc = document(41, "old");
        q.panel_request(Some(Panel::Browser), Some(&edit()));
        let ticket = q.track(&edit(), &Desktop::default()).unwrap();
        q.edits.get_mut(&ticket).unwrap().state = PlacementState::Unconfirmed;
        q.act(ticket, Action::Retry, &doc);
        assert!(q.retry_placement(&doc, Instant::now()).is_none());
        let check = q.check_placement(Instant::now()).unwrap();
        let reply = json!({"ok":true,"result":{"project_id":project,"revision":revision}});
        assert!(!q.placement_checked(ticket, &doc, &reply));
        assert!(q.placement_checked(check, &doc, &reply));
        assert_eq!(q.retry_placement(&doc, Instant::now()).is_some(), allowed);
    }
}

#[test]
fn close_before_commit_retains_the_device_and_background_start_only() {
    for automatic in [true, false] {
        let mut q = Launches::default();
        let mut prefs = Desktop::default();
        prefs.auto_open_plugin_editors = automatic;
        let before = document(41, "old");
        q.panel_request(Some(Panel::Inspector), Some(&edit()));
        let ticket = q.track(&edit(), &prefs).unwrap();
        assert_eq!(q.edits[&ticket].window.is_some(), automatic);
        if automatic {
            q.act(ticket, Action::Close, &before);
        }
        q.edited(ticket, Some(&before), &success());
        let doc = document(42, "fx");
        q.snapshot(&doc);
        assert!(q.jobs[0].window.is_none());
        let (inspect, _) = take(&mut q, &doc);
        q.receive(inspect, "list_plugin_hosts", &hosts(false), false)
            .unwrap();
        let (start, request) = take(&mut q, &doc);
        assert_eq!(request["action"], "start");
        q.receive(start, "control_plugin_host", &running(false), false)
            .unwrap();
        assert!(q.jobs.is_empty());
        assert!(q.cancellation(&doc).is_none());
        q.manual(&doc, device(&doc, "fx").unwrap().clone(), false);
        opening(&mut q, &doc);
    }
}

#[test]
fn both_entry_points_wait_for_the_exact_measured_client_and_cancel_before_handoff() {
    for manual in [false, true] {
        let (mut q, doc) = placed(&Desktop::default());
        if manual {
            q.clear();
            q.manual(&doc, device(&doc, "fx").unwrap().clone(), false);
        }
        let window = q.jobs[0].window.as_ref().unwrap().ticket;
        let open = opening(&mut q, &doc);
        for (field, value) in [
            ("editor_metrics", Value::Null),
            (
                "editor_metrics",
                json!({"width":0,"height":500,"dpi":144,"scale":1,"scale_status":"unrequested"}),
            ),
            ("placement_pending", json!(true)),
        ] {
            let (ticket, request) = take(&mut q, &doc);
            assert_eq!(request["op"], "list_plugin_editors");
            let mut reply = editors(true, false);
            reply["result"]["editors"]["fx"][field] = value;
            assert!(matches!(
                q.receive(ticket, "list_plugin_editors", &reply, false),
                Ok(Progress::Next(Step::Preparing { generation: 9 }))
            ));
            assert!(q.ready.is_empty());
        }
        let (ticket, _) = take(&mut q, &doc);
        q.receive(ticket, "list_plugin_editors", &editors(true, false), false)
            .unwrap();
        assert_eq!(q.ready.len(), 1);
        q.act(window, Action::Close, &doc);
        assert!(q.ready.is_empty());
        assert_eq!(
            q.cancellation(&doc).unwrap(),
            json!({"op":"control_plugin_editor",
            "action":"close","instance":"fx","generation":9,"revision":42,"embed_ticket":open})
        );
        assert!(matches!(
            q.receive(ticket, "list_plugin_editors", &editors(true, false), false),
            Ok(Progress::Ignored)
        ));
    }
}

#[test]
fn failed_or_expired_editor_retries_only_the_same_live_generation() {
    for timeout in [true, false] {
        let (mut q, doc) = placed(&Desktop::default());
        let window = q.jobs[0].window.as_ref().unwrap().ticket;
        let open = opening(&mut q, &doc);
        let (poll, _) = take(&mut q, &doc);
        let mut result = editors(true, false);
        if timeout {
            q.jobs[0].deadline = Some(Instant::now());
        } else {
            result["result"]["editors"]["fx"]["error"] = json!("Refused");
        }
        assert!(
            q.receive(poll, "list_plugin_editors", &result, false)
                .is_err()
        );
        assert!(q.jobs.is_empty());
        assert_eq!(q.failed.len(), 1);
        assert_eq!(q.cancellation(&doc).unwrap()["embed_ticket"], open);
        q.cancellations.pop_front();
        q.manual(&doc, device(&doc, "fx").unwrap().clone(), false);
        assert!(q.jobs.is_empty());
        q.act(window, Action::Retry, &doc);
        q.act(window, Action::Retry, &doc);
        assert_eq!(q.jobs.len(), 1);
        assert!(matches!(
            q.receive(poll, "list_plugin_editors", &editors(true, false), false),
            Ok(Progress::Ignored)
        ));
        let (check, request) = take(&mut q, &doc);
        assert_eq!(request, json!({"op":"list_plugin_hosts"}));
        let mut reply = running(false);
        if timeout {
            reply["result"]["hosts"][0]["generation"] = json!(10);
        }
        q.receive(check, "list_plugin_hosts", &reply, false)
            .unwrap();
        if timeout {
            assert!(q.jobs.is_empty());
        } else {
            let (new_open, request) = take(&mut q, &doc);
            assert_eq!(request["action"], "open");
            assert_ne!(new_open, open);
            assert_eq!(request["embed_ticket"], new_open);
        }
    }
}

#[test]
fn explicit_external_editor_never_acquires_an_embed_ticket() {
    let doc = document(42, "fx");
    let mut q = Launches::default();
    q.manual(&doc, device(&doc, "fx").unwrap().clone(), true);
    let (check, _) = take(&mut q, &doc);
    q.receive(check, "list_plugin_hosts", &running(false), false)
        .unwrap();
    let (_, request) = take(&mut q, &doc);
    assert_eq!(request["action"], "open");
    assert!(request.get("embed_ticket").is_none());
    let ticket = request["external_ticket"].as_u64().unwrap();
    assert_ne!(ticket, 0);
    q.cancel_editor("fx");
    let close = q.cancellation(&doc).unwrap();
    assert_eq!(close["external_ticket"], ticket);
    assert_eq!(close["action"], "close");
    assert!(close.get("embed_ticket").is_none());
}

#[test]
fn cancellation_in_flight_does_not_affect_the_next_instance_or_project() {
    let (mut q, mut doc) = placed(&Desktop::default());
    let open = opening(&mut q, &doc);
    let (late, _) = take(&mut q, &doc);
    let mut other = doc.project.as_ref().unwrap().tracks[0].inserts[0].clone();
    other.id = "other".into();
    other.device.as_mut().unwrap().instance_id = "second".into();
    doc.project.as_mut().unwrap().tracks[0].inserts.push(other);
    q.manual(&doc, device(&doc, "second").unwrap().clone(), false);
    q.cancel_editor("fx");
    assert_eq!(q.cancellation(&doc).unwrap()["embed_ticket"], open);
    assert_eq!(q.jobs.len(), 1);
    assert_eq!(q.jobs[0].device.instance_id, "second");
    assert!(matches!(
        q.receive(late, "list_plugin_editors", &editors(true, false), false),
        Ok(Progress::Ignored)
    ));
    doc.file = "other.velto".into();
    q.snapshot(&doc);
    assert!(q.jobs.is_empty());
    assert!(q.cancellation(&doc).is_none());
}

fn frame(ctx: &Context, studio: &mut Studio, doc: &Document, events: Vec<Event>) -> Vec<String> {
    labels(ctx, studio, doc, events)
        .into_iter()
        .map(|(text, _)| text)
        .collect()
}

fn labels(
    ctx: &Context,
    studio: &mut Studio,
    doc: &Document,
    events: Vec<Event>,
) -> Vec<(String, Pos2)> {
    draw_windows(ctx, studio, doc, events)
        .shapes
        .iter()
        .filter_map(|s| match &s.shape {
            egui::Shape::Text(t) => {
                Some((t.galley.text().to_owned(), t.pos + t.galley.size() * 0.5))
            }
            _ => None,
        })
        .collect()
}

fn draw_windows(
    ctx: &Context,
    studio: &mut Studio,
    doc: &Document,
    events: Vec<Event>,
) -> egui::FullOutput {
    let mut output = ctx.run_ui(
        RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(920., 680.))),
            focused: true,
            events,
            ..Default::default()
        },
        |ui| {
            let mut work = Rect::from_min_size(pos2(0., 40.), vec2(920., 600.));
            assert!(studio.wrappers(ui, &mut work, doc).is_none());
        },
    );
    output.textures_delta.clear();
    output
}

#[test]
fn stopping_host_requires_a_status_check_then_an_explicit_restart_click() {
    let ctx = Context::default();
    ctx.global_style_mut(|s| s.animation_time = 0.);
    let (launches, doc) = placed(&Desktop::default());
    let mut studio = Studio {
        plugin_launches: launches,
        ..Default::default()
    };
    let mut page = hosts(false);
    page["result"]["failed"] =
        json!([{"generation":9,"track":"keys","instances":["fx"],"restartable":false}]);
    page["result"]["stopping"] = json!([{"generation":9,"instances":["fx"]}]);
    let click = |studio: &mut Studio, label: &str| {
        frame(&ctx, studio, &doc, vec![]);
        let items = labels(&ctx, studio, &doc, vec![]);
        let pos = items
            .iter()
            .find(|(text, _)| text == label)
            .unwrap_or_else(|| panic!("{items:?}"))
            .1;
        for pressed in [true, false] {
            frame(&ctx, studio, &doc, button(pos, pressed));
        }
    };
    for label in ["Check status", "Restart plug-in…"] {
        let q = &mut studio.plugin_launches;
        let (ticket, request) = take(q, &doc);
        assert_eq!(request, json!({"op":"list_plugin_hosts"}));
        assert!(
            q.receive(ticket, "list_plugin_hosts", &page, false)
                .is_err()
        );
        assert!(q.jobs.is_empty());
        click(&mut studio, label);
        page["result"]["stopping"] = json!([{"generation":7,"instances":["other"]}]);
        page["result"]["failed"][0]["restartable"] = json!(true);
    }
    let q = &mut studio.plugin_launches;
    let (ticket, check) = take(q, &doc);
    assert_eq!(check, json!({"op":"list_plugin_hosts"}));
    q.receive(ticket, "list_plugin_hosts", &page, false)
        .unwrap();
    let (_, restart) = take(q, &doc);
    assert_eq!(
        restart,
        json!({"op":"control_plugin_host","action":"restart",
        "revision":42,"instance":"fx","generation":9})
    );
}

fn button(pos: Pos2, pressed: bool) -> Vec<Event> {
    vec![
        Event::PointerMoved(pos),
        Event::PointerButton {
            pos,
            pressed,
            button: egui::PointerButton::Primary,
            modifiers: egui::Modifiers::NONE,
        },
    ]
}

fn publish_glass(ctx: &Context, studio: &mut Studio) {
    studio.settings.plugins.receive(
        "list_plugins",
        &json!({"ok":true,"result":{
        "busy":false,"discovered":true,"modules":[{"id":"module","format":"vst3",
        "fingerprint":"a".repeat(64),"source":"file","path":"Fixture.vst3","duplicates":[],
        "classes":[{"cid":CID,"name":"Glass","vendor":"Fixture","role":"instrument"}]}]}}),
    );
    studio.settings.plugins.publish_catalog(ctx, true);
}

#[test]
fn first_paint_drag_and_close_keep_the_same_ticket_across_placement() {
    let ctx = Context::default();
    let mut studio = Studio::default();
    studio.desktop.theme.base.interface_animations = false;
    let original_layout = studio.desktop.wrapper_layout.clone();
    publish_glass(&ctx, &mut studio);
    let doc = document(41, "old");
    let q = &mut studio.plugin_launches;
    q.panel_request(Some(Panel::Arrangement), Some(&edit()));
    let ticket = q.track(&edit(), &studio.desktop).unwrap();
    let id = Id::new(("wrapper-loading", ticket));
    let labels = frame(&ctx, &mut studio, &doc, vec![]);
    assert!(labels.iter().any(|s| s == "Glass · Keys"), "{labels:?}");
    assert!(labels.iter().any(|s| s == "Waiting for placement…"));
    let initial = ctx.memory(|m| m.area_rect(id)).unwrap();
    assert_eq!(initial.size(), vec2(320., 140.));
    let title = initial.min + vec2(64., 18.);
    let moved = title + vec2(67., 34.);
    frame(&ctx, &mut studio, &doc, button(title, true));
    frame(&ctx, &mut studio, &doc, vec![Event::PointerMoved(moved)]);
    frame(&ctx, &mut studio, &doc, vec![]);
    frame(&ctx, &mut studio, &doc, button(moved, false));
    let dragged = ctx.memory(|m| m.area_rect(id)).unwrap();
    assert!(dragged.min.distance(initial.min + (moved - title)) < 1.);
    studio
        .plugin_launches
        .edited(ticket, Some(&doc), &success());
    let doc = document(42, "fx");
    studio.plugin_launches.snapshot(&doc);
    frame(&ctx, &mut studio, &doc, vec![]);
    assert_eq!(ctx.memory(|m| m.area_rect(id)), Some(dragged));
    let open = opening(&mut studio.plugin_launches, &doc);
    let close = dragged.right_top() + vec2(-20., 19.);
    frame(&ctx, &mut studio, &doc, button(close, true));
    let (last, _) = take(&mut studio.plugin_launches, &doc);
    studio
        .plugin_launches
        .receive(last, "list_plugin_editors", &editors(true, false), false)
        .unwrap();
    assert_eq!(studio.plugin_launches.ready.len(), 1);
    frame(&ctx, &mut studio, &doc, button(close, false));
    assert!(studio.plugin_launches.ready.is_empty());
    assert!(studio.plugin_launches.jobs.is_empty());
    assert_eq!(
        studio.plugin_launches.cancellation(&doc).unwrap()["embed_ticket"],
        open
    );
    assert_eq!(studio.desktop.wrapper_layout, original_layout);
}

#[test]
fn manual_open_waits_in_the_dock_and_an_open_view_only_receives_focus() {
    let ctx = Context::default();
    let doc = document(42, "fx");
    let mut studio = Studio::default();
    studio.desktop.auto_open_plugin_editors = false;
    studio.desktop.wrapper_layout = serde_json::from_value(json!({
        "windows":{"fx":{"dock":"left"}},"docks":{"left":350}
    }))
    .unwrap();
    let original = studio.desktop.wrapper_layout.clone();
    let gesture = |s: &mut Studio| {
        ctx.data_mut(|d| d.insert_temp(Id::new("velto-open-plugin"), (42_u64, "fx".to_owned())));
        s.open_plugin_from_panel(&ctx, &doc);
    };
    gesture(&mut studio);
    gesture(&mut studio);
    assert_eq!(studio.plugin_launches.jobs.len(), 1);
    frame(&ctx, &mut studio, &doc, vec![]);
    let rect = studio.plugin_launches.jobs[0]
        .window
        .as_ref()
        .unwrap()
        .rect
        .unwrap();
    assert!(rect.left() >= 0. && rect.right() <= 350.);
    assert_eq!(studio.desktop.wrapper_layout, original);
    studio.plugin_launches.clear();
    studio
        .settings
        .plugins
        .observe_wrapper_hosts(&running(true));
    studio.wrapper.open("fx", 9, true);
    gesture(&mut studio);
    assert!(studio.plugin_launches.jobs.is_empty());
}

#[test]
fn measured_status_hands_off_once_after_the_last_loading_frame() {
    let ctx = Context::default();
    let (launches, doc) = placed(&Desktop::default());
    let mut studio = Studio {
        doc: Some(Box::new(document(42, "fx"))),
        plugin_launches: launches,
        ..Default::default()
    };
    frame(&ctx, &mut studio, &doc, vec![]);
    let (check, _) = take(&mut studio.plugin_launches, &doc);
    studio.plugin_launch_reply(check, "list_plugin_hosts", &running(false));
    let (open, _) = take(&mut studio.plugin_launches, &doc);
    studio.plugin_launch_reply(open, "control_plugin_editor", &editor_ack(false));
    let (poll, _) = take(&mut studio.plugin_launches, &doc);
    let mut unmeasured = editors(true, false);
    unmeasured["result"]["editors"]["fx"]["editor_metrics"] = Value::Null;
    studio.plugin_launch_reply(poll, "list_plugin_editors", &unmeasured);
    let labels = frame(&ctx, &mut studio, &doc, vec![]);
    assert!(
        labels
            .iter()
            .any(|s| s == "Preparing the plug-in interface…")
    );
    assert!(
        !studio
            .wrapper
            .focus_existing(&doc, &studio.settings.plugins, "fx")
    );
    let (poll, _) = take(&mut studio.plugin_launches, &doc);
    studio.plugin_launch_reply(poll, "list_plugin_editors", &editors(true, false));
    assert_eq!(studio.plugin_launches.ready.len(), 1);
    ctx.run_ui(RawInput::default(), |ui| {
        studio.show_plugin_loading(ui, ui.max_rect(), &doc);
    })
    .drop_without_applying_deltas();
    assert!(studio.plugin_launches.ready.is_empty());
    assert!(
        studio
            .wrapper
            .focus_existing(&doc, &studio.settings.plugins, "fx")
    );
    studio.plugin_launch_reply(poll, "list_plugin_editors", &editors(true, false));
    assert!(studio.plugin_launches.ready.is_empty());
    assert!(studio.plugin_launches.cancellation(&doc).is_none());
}

#[test]
fn loading_title_can_fold_without_cancelling_or_replaying_placement() {
    // A missing catalog can leave only the full-length processor ID.
    for named in [true, false] {
        check_loading_fold(named);
    }
}

fn check_loading_fold(named: bool) {
    let ctx = Context::default();
    ctx.global_style_mut(|s| s.animation_time = 0.);
    let mut studio = Studio::default();
    if named {
        publish_glass(&ctx, &mut studio);
    }
    let doc = document(41, "old");
    let q = &mut studio.plugin_launches;
    q.panel_request(Some(Panel::Arrangement), Some(&edit()));
    let ticket = q.track(&edit(), &studio.desktop).unwrap();
    let id = Id::new(("wrapper-loading", ticket));
    let rect = || ctx.memory(|m| m.area_rect(id)).unwrap();
    frame(&ctx, &mut studio, &doc, vec![]);
    let full = rect();
    for folded in [true, false, true] {
        let pos = ctx.read_response(id.with("fold")).unwrap().rect.center();
        for pressed in [true, false] {
            frame(&ctx, &mut studio, &doc, button(pos, pressed));
        }
        let labels = frame(&ctx, &mut studio, &doc, vec![]);
        assert_eq!(
            labels.iter().any(|s| s == "Waiting for placement…"),
            !folded
        );
        assert_eq!(rect().height() < full.height(), folded);
        if named {
            assert!(labels.iter().any(|s| s == "Glass · Keys"));
            assert_eq!(rect().width() < full.width(), folded);
        }
        assert!(rect().width() <= full.width());
        let out = draw_windows(&ctx, &mut studio, &doc, vec![]);
        let fill = ctx.global_style().visuals.widgets.open.weak_bg_fill;
        let slot = ctx.read_response(id.with("fold")).unwrap().rect;
        assert!(out.shapes.iter().any(|s| matches!(&s.shape, egui::Shape::Rect(bg)
            if bg.fill == fill && bg.rect.contains(slot.center()) && bg.rect.width() >= rect().width() - 4.
        )));
        if !folded {
            assert_eq!(rect().size(), full.size());
        }
        assert_eq!(rect().min, full.min);
        assert!(studio.plugin_launches.edits.contains_key(&ticket));
        assert!(studio.plugin_launches.cancellation(&doc).is_none());
    }
    let close = rect().right_top() + vec2(-20., 19.);
    for pressed in [true, false] {
        frame(&ctx, &mut studio, &doc, button(close, pressed));
    }
    frame(&ctx, &mut studio, &doc, vec![]);
    assert!(ctx.read_response(id.with("fold")).is_none());
}
