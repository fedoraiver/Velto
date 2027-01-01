use super::*;
use crate::{music_controls::Controls, plugins::Manager, theme::Theme};
use velto_protocol::parameters::{Curve, Point};

fn group() -> Vca {
    Vca {
        id: "kit".into(),
        name: "Kit".into(),
        tracks: vec!["keys".into()],
        gain_db: -6.,
        paused: false,
        mute: false,
        automation: Vec::new(),
        line: 6,
    }
}

fn pointer(pos: Pos2, pressed: bool) -> Vec<Event> {
    vec![
        Event::PointerMoved(pos),
        Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        },
    ]
}

fn input(events: Vec<Event>) -> RawInput {
    RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(620., 540.))),
        focused: true,
        events,
        ..Default::default()
    }
}

#[test]
fn vca_fader_previews_until_release_and_drops_lost_or_stale_drags() {
    let ctx = Context::default();
    let frame = |rev: u64, events| {
        let mut result = None;
        let mut output = ctx.run_ui(input(events), |ui| {
            ui.push_id(rev, |ui| {
                result = Some(controls::fader(ui, 0.));
            });
        });
        output.textures_delta.clear();
        result.unwrap()
    };
    let start = pos2(12., 28.);
    let end = pos2(12., 92.);
    assert_eq!(frame(3, vec![]), (0., None));
    assert!(frame(3, pointer(start, true)).1.is_none());
    let (preview, request) = frame(3, vec![Event::PointerMoved(end)]);
    assert!(preview < 0. && request.is_none());
    assert_eq!(frame(3, pointer(end, false)), (preview, Some(preview)));
    assert!(frame(3, pointer(start, true)).1.is_none());
    assert_eq!(frame(3, vec![Event::PointerGone]), (0., None));
    assert_eq!(frame(3, pointer(end, false)), (0., None));
    assert!(frame(3, pointer(start, true)).1.is_none());
    assert_eq!(frame(4, vec![Event::PointerMoved(end)]), (0., None));
    assert_eq!(frame(4, pointer(end, false)), (0., None));
}

#[test]
fn vca_member_reads_track_automation_then_modulation_without_changing_the_base() {
    let (mut doc, mut status) = crate::arrangement::tests::document();
    let p = doc.project.as_mut().unwrap();
    p.tracks[0].automation.push(Point {
        id: "a".into(),
        parameter: Parameter::Gain,
        beat: 0.,
        value: -4.,
        curve: Curve::Hold,
    });
    let vca = group();
    assert_eq!(member_db(p, &status, &p.tracks[0]), 0.);
    status.playing = true;
    assert_eq!(member_db(p, &status, &p.tracks[0]), -4.);
    p.modulation = serde_json::from_value(json!({
        "nodes":[{"id":"osc","source":{"kind":"lfo","waveform":"square",
            "rate_hz":1,"phase":0,"amplitude":1}}],
        "connections":[{"id":"wire","source":"osc","target":"track:keys:gain",
            "depth":2,"inverted":false,"bypass":false}]
    }))
    .unwrap();
    status.modulation = vec![1., -2.];
    let value = member_db(p, &status, &p.tracks[0]);
    assert_eq!(value + vca.offset_db(Some(status.beat)).unwrap(), -8.);
    p.modulation.connections[0].bypass = true;
    assert_eq!(member_db(p, &status, &p.tracks[0]), -4.);
    assert_eq!(p.tracks[0].gain_db, 0.);
    assert_eq!(display_db(None), "−∞");
}

#[test]
fn vca_create_uses_selected_track_and_membership_writes_only_stable_ids() {
    let (doc, status) = crate::arrangement::tests::document();
    let p = doc.project.as_ref().unwrap();
    let ctx = Context::default();
    let theme = Theme::default();
    let manager = Manager::default();
    let mixer = Mixer {
        doc: &doc,
        status: &status,
        project: p,
        controls: Controls {
            theme: &theme,
            zh: false,
            options: Default::default(),
            sensitivity: 1.,
        },
        plugins: &manager,
        effects_height: 0.,
    };
    let mut state = Editor::default();
    let mut frame = |events| {
        let mut request = None;
        let mut output = ctx.run_ui(input(events), |ui| {
            request = state.show(ui, &mixer);
        });
        output.textures_delta.clear();
        (output, request)
    };
    let (output, _) = frame(vec![]);
    let create = output
        .shapes
        .iter()
        .find_map(|shape| match &shape.shape {
            Shape::Text(text) if text.galley.text() == "Create VCA" => {
                Some(text.pos + text.galley.rect.center().to_vec2())
            }
            _ => None,
        })
        .unwrap();
    assert!(frame(pointer(create, true)).1.is_none());
    let request = frame(pointer(create, false)).1.unwrap();
    assert_eq!(request["op"], "edit_vca");
    assert_eq!(request["action"], "create");
    assert_eq!(request["revision"], doc.revision);
    assert_eq!(request["tracks"], json!(["keys"]));
    assert!(velto_protocol::identifier(request["id"].as_str().unwrap()));
    let add = membership(doc.revision, &group(), &p.tracks[1], true);
    assert_eq!(add["tracks"], json!(["keys", "other"]));
    let remove = membership(doc.revision, &group(), &p.tracks[0], false);
    assert_eq!(remove["tracks"], json!([]));
    assert_eq!(add["id"], "kit");
    assert!(add.get("output").is_none());
    assert!(p.vcas.is_empty());
}
