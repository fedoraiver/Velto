//! Exercise the inspector with a simulated document and pointer input only.
use super::*;
use egui::{Context, Event, Modifiers, PointerButton, Pos2, RawInput, Rect, Shape, vec2};

fn click(
    doc: &Document,
    collection: &Collection,
    blocked: bool,
    label: &str,
) -> (bool, Option<Value>) {
    let ctx = Context::default();
    let mut command = None;
    let mut frame = |events| {
        let mut output = ctx.run_ui(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(340., 240.))),
                events,
                ..Default::default()
            },
            |ui| {
                let track = &doc.project.as_ref().unwrap().tracks[0];
                command = inspector(ui, doc, track, false, collection, blocked);
            },
        );
        output.textures_delta.clear();
        output.shapes.into_iter().find_map(|s| match s.shape {
            Shape::Text(t) if t.galley.text() == label => {
                Some(t.pos + t.galley.rect.center().to_vec2())
            }
            _ => None,
        })
    };
    frame(vec![]);
    let Some(pos) = frame(vec![]) else {
        return (false, command);
    };
    for pressed in [true, false] {
        frame(vec![
            Event::PointerMoved(pos),
            Event::PointerButton {
                pos,
                pressed,
                button: PointerButton::Primary,
                modifiers: Modifiers::NONE,
            },
        ]);
    }
    (true, command)
}

#[test]
fn freeze_requires_an_open_package_and_a_clean_connected_document() {
    let (mut doc, _) = crate::arrangement::tests::document();
    let mut collection = Collection::default();
    assert_eq!(
        click(&doc, &collection, false, "Freeze track"),
        (false, None)
    );
    assert_eq!(
        click(&doc, &collection, false, "Freeze track…"),
        (false, None)
    );
    collection.set_package(json!({"path":"Song.veltopack"}));
    assert_eq!(click(&doc, &collection, true, "Freeze track"), (true, None));
    doc.error = Some("Invalid source".into());
    assert_eq!(
        click(&doc, &collection, false, "Freeze track"),
        (true, None)
    );
    doc.error = None;
    let id = &doc.project.as_ref().unwrap().tracks[0].id;
    assert_eq!(
        click(&doc, &collection, false, "Freeze track"),
        (
            true,
            Some(json!({"op":"freeze_track","revision":doc.revision,"track":id}))
        )
    );
}

#[test]
fn frozen_tracks_thaw_in_place_and_empty_tracks_offer_no_freeze() {
    let (mut doc, _) = crate::arrangement::tests::document();
    let mut collection = Collection::default();
    collection.set_package(json!({"path":"Song.veltopack"}));
    let track = &mut doc.project.as_mut().unwrap().tracks[0];
    let clips = std::mem::take(&mut track.clips);
    let id = track.id.clone();
    assert_eq!(
        click(&doc, &collection, false, "Freeze track"),
        (false, None)
    );
    doc.project.as_mut().unwrap().tracks[0].frozen_clips = clips;
    doc.revision += 1;
    assert_eq!(click(&doc, &collection, true, "Thaw track"), (true, None));
    assert_eq!(
        click(&doc, &collection, false, "Thaw track"),
        (
            true,
            Some(json!({"op":"thaw_track","revision":doc.revision,"track":id}))
        )
    );
    collection.disconnect();
    assert_eq!(click(&doc, &collection, false, "Thaw track"), (false, None));
}

#[test]
fn hosted_freeze_requests_local_approval_only_for_active_track_devices() {
    use velto_protocol::{plugins::PluginDevice, routing::Insert};

    let (mut doc, _) = crate::arrangement::freeze_names::tests::document();
    let mut collection = Collection::default();
    collection.set_package(json!({"path":"Song.veltopack"}));
    let track = &mut doc.project.as_mut().unwrap().tracks[0];
    track.frozen_clips.clear();
    track.inserts.push(Insert {
        id: "slot".into(),
        latency_frames: 0,
        device: Some(
            PluginDevice::vst3("fx".into(), "0123456789ABCDEF0123456789ABCDEF", None, false)
                .unwrap(),
        ),
    });
    let id = track.id.clone();
    assert_eq!(click(&doc, &collection, true, "Freeze track"), (true, None));
    assert_eq!(
        click(&doc, &collection, false, "Freeze track").1,
        Some(
            json!({"op":"freeze_track","revision":doc.revision,"track":id,
            "request_plugin_hosts":true})
        )
    );
    doc.project.as_mut().unwrap().tracks[0].inserts[0]
        .device
        .as_mut()
        .unwrap()
        .bypassed = true;
    assert_eq!(
        click(&doc, &collection, false, "Freeze track").1,
        Some(json!({"op":"freeze_track","revision":doc.revision,"track":id}))
    );
}
