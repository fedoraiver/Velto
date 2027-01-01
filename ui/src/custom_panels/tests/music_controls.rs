//! Drive the real panel cells and mixer with synthetic input. No engine or devices.
use super::*;
use crate::preview;

fn panel_with(s: &mut Studio, kind: Kind) {
    s.desktop.create_panel(None, false).unwrap();
    let panel = s.desktop.panels.items.get_mut(&1).unwrap();
    panel.add(kind);
    panel.controls[0].label = "Balance".into();
}

#[test]
fn envelope_follows_mapped_instances_and_refreshes_on_revision() {
    let mut s = track_studio();
    panel_with(&mut s, Kind::Envelope("track:keys:pan".into()));
    let doc = s.doc.as_mut().unwrap();
    let project = doc.project.as_mut().unwrap();
    project.curves = serde_json::from_value(json!({
        "sources":[{"id":"ramp","length":2.0,"points":[
            {"id":"a","beat":0.0,"value":0.0},{"id":"b","beat":2.0,"value":1.0}
        ]}],
        "instances":[{"id":"mapped","source":"ramp","start":0.0,"length":project.beats(),
            "target":"track:keys:pan","transform":{"id":"scale","from":-1.0,"to":1.0}}]
    }))
    .unwrap();
    let ctx = Context::default();
    locate(&ctx, &mut s, "Balance");
    let slope = |s: &mut Studio| {
        let (out, command) = frame(&ctx, s, vec![]);
        assert!(command.is_none());
        out.shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                Shape::Path(path) if path.points.len() > 100 => {
                    Some(path.points.last()?.y - path.points.first()?.y)
                }
                _ => None,
            })
            .expect("Missing envelope overview")
    };
    assert!(slope(&mut s) < 0.);
    let doc = s.doc.as_mut().unwrap();
    doc.revision += 1;
    let transform = &mut doc.project.as_mut().unwrap().curves.instances[0].transform;
    transform.from = 1.;
    transform.to = -1.;
    assert!(slope(&mut s) > 0.);
}

#[test]
fn pan_reset_commits_once_and_preserves_the_automation_readout() {
    let ctx = Context::default();
    let mut s = track_studio();
    let project = s.doc.as_mut().unwrap().project.as_mut().unwrap();
    project.tracks[0].pan = -0.375;
    project.tracks[0].automation = serde_json::from_value(json!([
        {"id":"a","parameter":"pan","beat":0.0,"value":-0.5,"curve":"linear"},
        {"id":"b","parameter":"pan","beat":2.0,"value":1.0,"curve":"hold"}
    ]))
    .unwrap();
    s.state.beat = 1.;
    panel_with(&mut s, Kind::Knob(Number::Track("track:keys:pan".into())));
    let knob = locate(&ctx, &mut s, "-0.375") - vec2(65., 0.);
    let mut requests = vec![];
    for pressed in [true, false, true, false] {
        requests.extend(frame(&ctx, &mut s, pointer(knob, pressed)).1);
    }
    assert_eq!(
        requests,
        [json!({
            "op":"set_parameter","address":"track:keys:pan","value":0.0,"revision":42
        })]
    );
    assert!(click(&ctx, &mut s, "-0.375").is_none());
    let (out, cmd) = frame(&ctx, &mut s, vec![]);
    assert!(cmd.is_none());
    assert!(
        out.shapes
            .iter()
            .any(|shape| matches!(&shape.shape, Shape::Text(t)
        if t.galley.text().contains("Automation at playhead 0.2500")))
    );
}

fn drag(ctx: &Context, s: &mut Studio, start: Pos2, delta: Vec2) -> Vec<Value> {
    let mut requests = vec![];
    for events in [
        pointer(start, true),
        vec![Event::PointerMoved(start + delta * 0.5)],
        vec![Event::PointerMoved(start + delta)],
        pointer(start + delta, false),
        vec![],
    ] {
        requests.extend(frame(ctx, s, events).1);
    }
    requests
}

#[test]
fn knob_handoff_keeps_the_hit_target_and_next_relative_origin_until_document_sync() {
    let ctx = Context::default();
    let mut s = track_studio();
    panel_with(&mut s, Kind::Knob(Number::Track("track:keys:pan".into())));
    let start = locate(&ctx, &mut s, "0.000") - vec2(65., 0.);
    let end = start - vec2(0., 25.);
    assert!(frame(&ctx, &mut s, pointer(start, true)).1.is_none());
    let (out, request) = frame(&ctx, &mut s, vec![Event::PointerMoved(end)]);
    assert!(request.is_none());
    let target = find(&out, "0.250");
    let (out, request) = frame(&ctx, &mut s, pointer(end, false));
    assert_eq!(find(&out, "0.250"), target);
    assert_eq!(
        request,
        Some(json!({
            "op":"set_parameter","address":"track:keys:pan","revision":42,"value":0.25
        }))
    );
    let ticket = preview::dispatch(&ctx, request.as_ref()).unwrap();
    for i in 0..12 {
        if i == 4 {
            preview::reply(&ctx, ticket, &json!({"ok":true,"result":{"revision":43}}));
        }
        let (out, request) = frame(&ctx, &mut s, vec![]);
        assert!(request.is_none());
        assert_eq!(find(&out, "0.250"), target);
    }
    assert_eq!(
        s.doc.as_ref().unwrap().project.as_ref().unwrap().tracks[0].pan,
        0.
    );
    // The same pad is immediately usable while the first document is still in flight.
    let end = start - vec2(0., 10.);
    assert!(frame(&ctx, &mut s, pointer(start, true)).1.is_none());
    let (out, request) = frame(&ctx, &mut s, vec![Event::PointerMoved(end)]);
    find(&out, "0.350");
    assert!(request.is_none());
    let (out, request) = frame(&ctx, &mut s, pointer(end, false));
    find(&out, "0.350");
    assert_eq!(request.as_ref().unwrap()["value"], 0.35);
    let second = preview::dispatch(&ctx, request.as_ref()).unwrap();
    assert_ne!(ticket, second);
    preview::reply(&ctx, second, &json!({"ok":false,"error":"conflict"}));
    let doc = s.doc.as_mut().unwrap();
    doc.revision = 43;
    doc.project.as_mut().unwrap().tracks[0].pan = 0.25;
    preview::document(&ctx, 43);
    let (out, request) = frame(&ctx, &mut s, vec![]);
    assert!(request.is_none());
    assert_eq!(find(&out, "0.250"), target);
}

#[test]
fn mixer_and_custom_faders_share_pending_gain_and_drop_it_on_rejection() {
    let ctx = Context::default();
    let mut s = track_studio();
    let gain = Number::Track("track:keys:gain".into());
    panel_with(&mut s, Kind::Fader(gain));
    s.desktop
        .workspace
        .apply(Op::Move(Panel::Mixer, Some(Panel::Custom(1)), Side::Left));
    let readouts = |out: &FullOutput| {
        let mut labels: Vec<_> = out
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                Shape::Text(t) if t.galley.text().ends_with(" dB") => Some((
                    t.pos + t.galley.rect.center().to_vec2(),
                    t.galley.text().to_owned(),
                )),
                _ => None,
            })
            .collect();
        labels.sort_by(|a, b| a.0.x.total_cmp(&b.0.x));
        labels
    };
    locate(&ctx, &mut s, "Balance");
    let original = readouts(&frame(&ctx, &mut s, vec![]).0);
    let start = original.iter().find(|(_, t)| t == "-6.00 dB").unwrap().0 - vec2(8., 50.);
    let end = start - vec2(0., 36.);
    assert!(frame(&ctx, &mut s, pointer(start, true)).1.is_none());
    let (out, request) = frame(&ctx, &mut s, vec![Event::PointerMoved(end)]);
    assert!(request.is_none());
    let moved = readouts(&out)[0].1.clone();
    assert_ne!(moved, "-6.00 dB");
    let (out, request) = frame(&ctx, &mut s, pointer(end, false));
    assert_eq!(readouts(&out)[0].1, moved);
    assert_eq!(request.as_ref().unwrap()["address"], "track:keys:gain");
    let ticket = preview::dispatch(&ctx, request.as_ref()).unwrap();
    for _ in 0..12 {
        let (out, request) = frame(&ctx, &mut s, vec![]);
        assert!(request.is_none());
        assert_eq!(
            readouts(&out).iter().filter(|(_, t)| *t == moved).count(),
            2
        );
    }
    preview::reply(&ctx, ticket, &json!({"ok":false,"error":"conflict"}));
    let (out, request) = frame(&ctx, &mut s, vec![]);
    assert!(request.is_none());
    assert_eq!(readouts(&out), original);
}

#[test]
fn master_handoff_waits_for_status_after_the_matching_reply() {
    let ctx = Context::default();
    let mut s = track_studio();
    panel_with(&mut s, Kind::Knob(Number::MasterGain));
    let start = locate(&ctx, &mut s, "0.00 dB") - vec2(65., 0.);
    let end = start + vec2(0., 20.);
    assert!(frame(&ctx, &mut s, pointer(start, true)).1.is_none());
    let (out, request) = frame(&ctx, &mut s, vec![Event::PointerMoved(end)]);
    find(&out, "-5.00 dB");
    assert!(request.is_none());
    let (out, request) = frame(&ctx, &mut s, pointer(end, false));
    find(&out, "-5.00 dB");
    assert_eq!(
        request,
        Some(json!({"op":"set_transport","master_gain":-5.0}))
    );
    let ticket = preview::dispatch(&ctx, request.as_ref()).unwrap();
    preview::status(&ctx);
    for i in 0..12 {
        if i == 5 {
            preview::reply(
                &ctx,
                ticket,
                &json!({"ok":true,"result":{"status":{"master_gain":-5.0}}}),
            );
        }
        let (out, request) = frame(&ctx, &mut s, vec![]);
        find(&out, "-5.00 dB");
        assert!(request.is_none());
    }
    assert_eq!(s.state.master_gain, 0.);
    s.state.master_gain = -4.75;
    preview::status(&ctx);
    let (out, request) = frame(&ctx, &mut s, vec![]);
    assert!(request.is_none());
    find(&out, "-4.75 dB");
}

#[test]
fn pending_pan_is_scoped_to_the_valid_project_address_and_revision() {
    let ctx = Context::default();
    let (mut doc, state) = crate::arrangement::tests::document();
    let pan = Number::Track("track:keys:pan".into());
    let read = |doc: &Document| pan.read(&ctx, doc, &state).unwrap().value;
    let stage = |doc: &Document| {
        let request = pan.write(&ctx, doc, 0.123456);
        assert_eq!(request["value"], 0.123456);
        assert!(preview::dispatch(&ctx, Some(&request)).is_some());
        assert_eq!(read(doc), f64::from(0.123456_f32));
    };
    stage(&doc);
    let other = Number::Track("track:other:pan".into());
    assert_eq!(other.read(&ctx, &doc, &state).unwrap().value, 0.);
    let mut different = doc.clone();
    different.project.as_mut().unwrap().id = "another".into();
    assert_eq!(read(&different), 0.);
    doc.error = Some("Invalid project".into());
    assert_eq!(read(&doc), 0.);
    doc.error = None;
    assert_eq!(read(&doc), 0.);
    stage(&doc);
    let track = doc.project.as_mut().unwrap().tracks.remove(0);
    assert!(pan.read(&ctx, &doc, &state).is_none());
    doc.project.as_mut().unwrap().tracks.push(track);
    assert_eq!(read(&doc), 0.);
    stage(&doc);
    doc.revision += 1;
    assert_eq!(read(&doc), 0.);
    stage(&doc);
    preview::offline(&ctx);
    assert_eq!(read(&doc), 0.);
}

#[test]
fn knob_drag_stages_one_base_edit_and_discards_cancelled_or_stale_input() {
    let ctx = Context::default();
    let mut s = track_studio();
    panel_with(&mut s, Kind::Knob(Number::Track("track:keys:pan".into())));
    let start = locate(&ctx, &mut s, "0.000") - vec2(65., 0.);
    let delta = vec2(0., -25.);
    let only = json!({"op":"set_parameter","address":"track:keys:pan","value":0.25,"revision":42});
    assert_eq!(drag(&ctx, &mut s, start, delta), [only]);
    for cancel in ["gone", "stale", "offline", "invalid"] {
        let start = locate(&ctx, &mut s, "0.000") - vec2(65., 0.);
        assert!(frame(&ctx, &mut s, pointer(start, true)).1.is_none());
        let preview = frame(&ctx, &mut s, vec![Event::PointerMoved(start + delta)]);
        assert!(preview.1.is_none());
        find(&preview.0, "0.250");
        let mut events = vec![];
        match cancel {
            "gone" => events.push(Event::PointerGone),
            "stale" => s.doc.as_mut().unwrap().revision += 1,
            "offline" => s.offline = Some("Disconnected".into()),
            _ => s.doc.as_mut().unwrap().error = Some("Invalid project".into()),
        }
        assert!(frame(&ctx, &mut s, events).1.is_none());
        s.offline = None;
        s.doc.as_mut().unwrap().error = None;
        assert!(
            frame(&ctx, &mut s, pointer(start + delta, false))
                .1
                .is_none()
        );
        assert!(frame(&ctx, &mut s, vec![]).1.is_none());
    }
    s.offline = Some("Disconnected".into());
    assert!(drag(&ctx, &mut s, start, delta).is_empty());
}

#[test]
fn exact_entry_accepts_the_first_keystroke_and_selects_only_once() {
    let ctx = Context::default();
    let mut s = track_studio();
    panel_with(&mut s, Kind::Fader(Number::Track("track:keys:pan".into())));
    assert!(click(&ctx, &mut s, "0.000").is_none());
    // Type immediately, before another idle frame can settle the popup.
    for text in ["-", "0.625"] {
        assert!(
            frame(&ctx, &mut s, vec![Event::Text(text.into())])
                .1
                .is_none()
        );
    }
    assert_eq!(
        click(&ctx, &mut s, "Apply"),
        Some(json!({"op":"set_parameter","address":"track:keys:pan","revision":42,"value":-0.625}))
    );
    assert!(frame(&ctx, &mut s, vec![]).1.is_none());
}

#[test]
fn exact_entry_preserves_precision_and_rejects_invalid_or_cancelled_values() {
    let ctx = Context::default();
    let mut s = track_studio();
    panel_with(&mut s, Kind::Fader(Number::Track("track:keys:pan".into())));
    for value in ["NaN", "1.0001", "-0.123456"] {
        assert!(click(&ctx, &mut s, "0.000").is_none());
        locate(&ctx, &mut s, "Apply");
        assert!(
            frame(&ctx, &mut s, vec![Event::Text(value.into())])
                .1
                .is_none()
        );
        if value.starts_with('-') {
            let request = click(&ctx, &mut s, "Apply");
            assert_eq!(
                request,
                Some(json!({
                    "op":"set_parameter","address":"track:keys:pan","revision":42,"value":-0.123456
                }))
            );
            let ticket = preview::dispatch(&ctx, request.as_ref()).unwrap();
            let (out, command) = frame(&ctx, &mut s, vec![]);
            find(&out, "-0.123");
            assert!(command.is_none());
            assert!(click(&ctx, &mut s, "-0.123").is_none());
            locate(&ctx, &mut s, "-0.123456");
            assert!(click(&ctx, &mut s, "Apply").is_none());
            preview::reply(&ctx, ticket, &json!({"ok":false,"error":"conflict"}));
        } else {
            locate(&ctx, &mut s, "Enter a value in range");
            assert!(click(&ctx, &mut s, "Apply").is_none());
            assert!(click(&ctx, &mut s, "Cancel").is_none());
        }
    }
    assert!(click(&ctx, &mut s, "0.000").is_none());
    locate(&ctx, &mut s, "Apply");
    assert!(
        frame(&ctx, &mut s, vec![Event::Text("0.65".into())])
            .1
            .is_none()
    );
    assert!(click(&ctx, &mut s, "Cancel").is_none());
    assert!(frame(&ctx, &mut s, vec![]).1.is_none());
    assert!(click(&ctx, &mut s, "0.000").is_none());
    locate(&ctx, &mut s, "Apply");
    assert!(
        frame(&ctx, &mut s, vec![Event::Text("0.25".into())])
            .1
            .is_none()
    );
    s.doc.as_mut().unwrap().revision += 1;
    assert!(frame(&ctx, &mut s, vec![]).1.is_none());
    assert!(!Popup::is_any_open(&ctx));
}

#[test]
fn mixer_drag_and_master_entry_use_distinct_commands() {
    let ctx = Context::default();
    let mut s = track_studio();
    s.desktop.workspace.apply(Op::Show(Panel::Mixer));
    s.state.peaks = [0.1, 0.35];
    s.state.track_peaks = vec![[0.05, 0.2]];
    let readout = locate(&ctx, &mut s, "0.000");
    let knob = readout
        - vec2(
            (s.desktop.theme.strip + 48. + s.desktop.theme.padding) * 0.5,
            0.,
        );
    assert_eq!(
        drag(&ctx, &mut s, knob, vec2(0., -25.)),
        [json!({
            "op":"set_parameter","address":"track:keys:pan","value":0.25,"revision":42
        })]
    );
    let gain = locate(&ctx, &mut s, "-6.00 dB") - vec2(8., 50.);
    let requests = drag(&ctx, &mut s, gain, vec2(0., -36.));
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0]["address"], "track:keys:gain");
    assert_eq!(requests[0]["revision"], 42);
    assert!(
        requests[0]["value"]
            .as_f64()
            .is_some_and(|v| (-90.0..=12.0).contains(&v))
    );
    assert!(click(&ctx, &mut s, "0.00 dB").is_none());
    locate(&ctx, &mut s, "Apply");
    assert!(
        frame(&ctx, &mut s, vec![Event::Text("-4.625".into())])
            .1
            .is_none()
    );
    assert_eq!(
        click(&ctx, &mut s, "Apply"),
        Some(json!({"op":"set_transport","master_gain":-4.625}))
    );
    s.doc.as_mut().unwrap().error = Some("Invalid document".into());
    assert!(drag(&ctx, &mut s, knob, vec2(0., -25.)).is_empty());
}

#[test]
fn editor_persists_styles_and_read_only_bindings_without_installing_shortcuts() {
    let ctx = Context::default();
    let mut s = track_studio();
    s.desktop.keys.clear();
    s.desktop.layers.clear();
    s.state.track_peaks = vec![[0.2, 0.05]];
    s.desktop.titlebar = serde_json::from_value(json!({"compact_menu":false})).unwrap();
    for label in [
        "View",
        "Manage panels",
        "Mixer",
        "Minimal",
        "Slim",
        "3 s",
        "New panel",
        "+ Knob",
        "Track parameter",
        "Keys · keys · Pan",
        "Ring",
        "Drag horizontally",
        "+ Fader",
        "Relative drag",
        "+ Level meter",
        "Off",
        "+ Envelope",
    ] {
        assert!(click(&ctx, &mut s, label).is_none(), "{label}");
    }
    // Match the keyboard editor's commit when clearing all bindings.
    s.desktop.keymaps.capture(&s.desktop.keys).unwrap();
    let saved = serde_json::to_value(&s.desktop).unwrap();
    assert_eq!(saved["mixer"]["knob"], "minimal");
    assert_eq!(saved["mixer"]["slim"], true);
    assert_eq!(saved["mixer"]["hold"], "long");
    let items = &saved["panels"]["items"]["1"]["controls"];
    assert_eq!(items[0]["options"]["knob"], "ring");
    assert_eq!(items[0]["options"]["horizontal_drag"], true);
    assert_eq!(items[1]["options"]["relative"], true);
    assert_eq!(items[2]["options"]["hold"], "off");
    assert_eq!(items[3]["kind"]["envelope"], "track:keys:gain");
    assert!(!saved.to_string().contains("permissions"));
    let mut reopened = track_studio();
    reopened.desktop = Desktop::load(saved).unwrap();
    assert!(reopened.desktop == s.desktop);
    assert!(reopened.desktop.keys.is_empty() && reopened.desktop.layers.is_empty());
    let ctx = Context::default();
    let knob = locate(&ctx, &mut reopened, "0.000") - vec2(65., 0.);
    assert_eq!(
        drag(&ctx, &mut reopened, knob, vec2(25., 0.)),
        [json!({
            "op":"set_parameter","address":"track:keys:pan","value":0.25,"revision":42
        })]
    );
    reopened
        .doc
        .as_mut()
        .unwrap()
        .project
        .as_mut()
        .unwrap()
        .tracks
        .clear();
    locate(&ctx, &mut reopened, "Unavailable");
}
