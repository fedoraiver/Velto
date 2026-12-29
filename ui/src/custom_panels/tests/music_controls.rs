//! Drive the real panel cells and mixer with synthetic input. No engine or devices.
use super::*;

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
            assert!(frame(&ctx, &mut s, vec![]).1.is_none());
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
    let knob = locate(&ctx, &mut s, "0.000") - vec2(44., 0.);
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
