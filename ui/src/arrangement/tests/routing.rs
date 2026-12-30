//! Exercise the real arrangement with in-memory project snapshots and egui events.
use super::*;

fn click_label(h: &mut Harness, label: &str) -> Option<Value> {
    let pos = h
        .labels
        .iter()
        .find(|(text, _)| text == label)
        .unwrap_or_else(|| panic!("Missing {label} in {:?}", h.labels))
        .1;
    assert_eq!(h.frame(vec![Event::PointerMoved(pos)]), None);
    assert_eq!(h.button(pos, true), None);
    h.button(pos, false)
}

fn toggle(h: &mut Harness) {
    assert_eq!(click_label(h, "Routing"), None);
    assert_eq!(h.frame(vec![]), None);
}

#[test]
fn output_menu_edits_the_clicked_track_without_selecting_or_reordering_it() {
    let mut h = Harness::new(false);
    let output = pos2(
        h.canvas.curve_ruler.unwrap().left - 18.,
        h.viewport.top() + 99.,
    );
    assert_eq!(h.button(output, true), None);
    assert_eq!(h.button(output, false), None);
    assert!(h.menu_open);
    h.frame(vec![]);
    h.frame(vec![]);
    assert_eq!(
        click_label(&mut h, "Keys · keys"),
        Some(json!({"op":"edit_track","action":"update","revision":3,
            "track":"other","output":"keys"}))
    );
    assert_eq!(h.frame(vec![]), None);
    h.doc.error = Some("Invalid source".into());
    h.frame(vec![]);
    assert_eq!(h.button(output, true), None);
    assert_eq!(h.button(output, false), None);
    assert!(!h.menu_open);
}

#[test]
fn routing_drag_and_header_drag_have_separate_origins() {
    let mut h = Harness::in_window(false, true);
    let normal = h.canvas.curve_ruler.unwrap();
    toggle(&mut h);
    let routed = h.canvas.curve_ruler.unwrap();
    assert_eq!(routed.left, normal.left + headers::PORTS_WIDTH);
    assert_eq!(routed.right, normal.right);
    let origin = h.viewport.min;
    let outlet = origin + vec2(31.5, 75.);
    let inlet = origin + vec2(10.5, 135.);
    assert_eq!(
        h.drag(outlet, inlet),
        json!({"op":"edit_track","action":"update","revision":3,
            "track":"keys","output":"other"})
    );
    h.doc.project.as_mut().unwrap().tracks[0].output = Some("other".into());
    h.doc.revision += 1;
    assert_eq!(h.frame(vec![]), None);
    assert!(h.cables.contains(&(outlet, inlet)));
    let header = origin + vec2(headers::PORTS_WIDTH + 55., 60.);
    let destination = inlet + vec2(80., 12.);
    let clip_y = |h: &Harness| h.labels.iter().find(|(s, _)| s == "a").unwrap().1.y;
    let before = clip_y(&h);
    assert_eq!(h.button(header, true), None);
    assert_eq!(h.frame(vec![Event::PointerMoved(destination)]), None);
    let shift = clip_y(&h) - before;
    assert!(shift > 0. && shift < 60.);
    assert!(h.cables.iter().any(|(from, to)| {
        (from.y - outlet.y - shift).abs() <= 1.
            && (inlet.y - to.y - shift).abs() <= 1.
            && from.x == outlet.x
            && to.x == inlet.x
    }));
    for _ in 0..12 {
        assert_eq!(h.frame(vec![]), None);
    }
    assert!(
        h.cables
            .contains(&(outlet + vec2(0., 60.), inlet - vec2(0., 60.)))
    );
    let released=h.button(destination,false);
    crate::preview::dispatch(&h.ctx,released.as_ref()).unwrap();
    assert_eq!(
        released,
        Some(json!({"op":"transaction","revision":4,"edits":[
            {"op":"edit_track","action":"update","track":"keys","position":1}
        ]}))
    );
    for _ in 0..3 {
        assert!(
            h.cables
                .contains(&(outlet + vec2(0., 60.), inlet - vec2(0., 60.)))
        );
        assert_eq!(h.frame(vec![]), None);
    }
    // A competing revision supersedes the pending order.
    h.doc.revision += 1;
    assert_eq!(h.frame(vec![]), None);
    assert!(h.cables.contains(&(outlet, inlet)));
    h.canvas.tool = Tool::Draw;
    let lane = pos2(routed.left + 40., inlet.y);
    assert_eq!(h.button(outlet, true), None);
    assert_eq!(h.frame(vec![Event::PointerMoved(lane)]), None);
    assert_eq!(h.button(lane, false), None);
    toggle(&mut h);
    assert_eq!(h.canvas.curve_ruler.unwrap().left, normal.left);
    assert!(h.cables.is_empty());
}

#[test]
fn selected_bus_inputs_follow_scrolled_rows_and_master_stays_pinned() {
    let mut h = Harness::new(false);
    let tracks = &mut h.doc.project.as_mut().unwrap().tracks;
    let empty = tracks[1].clone();
    for i in 2..10 {
        let mut track = empty.clone();
        track.id = format!("track{i}");
        tracks.push(track);
    }
    tracks[5].name = "Low Kick".into();
    tracks[6].name = "Soft Hats".into();
    tracks[7].id = "bus".into();
    tracks[5].output = Some("bus".into());
    tracks[6].output = Some("bus".into());
    h.status.track = Some("bus".into());
    h.status.clip = None;
    toggle(&mut h);
    h.canvas.tracks.center(5.);
    assert_eq!(h.frame(vec![]), None);
    let center = (h.viewport.top() + 45. + h.viewport.bottom() - 8.) * 0.5;
    let x = h.viewport.left();
    let divider = pos2(h.canvas.curve_ruler.unwrap().left, center);
    let moved = pos2(x + headers::PORTS_WIDTH + 280., center);
    assert_eq!(h.button(divider, true), None);
    assert_eq!(h.frame(vec![Event::PointerMoved(moved)]), None);
    assert_eq!(h.button(moved, false), None);
    assert_eq!(h.desktop.workspace.track_header_width, Some(280.));
    assert_eq!(h.canvas.curve_ruler.unwrap().left, moved.x);
    let input = pos2(x + 10.5, center + 120.);
    for y in [center, center + 60.] {
        assert!(h.cables.contains(&(pos2(x + 31.5, y), input)));
    }
    let master = h.viewport.min + vec2(21., 22.5);
    assert!(h.cables.contains(&(pos2(x + 31.5, input.y), master)));
    assert_eq!(
        h.drag(pos2(x + 31.5, center), master),
        json!({"op":"edit_track","action":"update","revision":3,
            "track":"track5","output":"@master"})
    );
}
