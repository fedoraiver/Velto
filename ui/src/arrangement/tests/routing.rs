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

fn open_ruler_menu(h: &mut Harness) {
    let pos = pos2(
        h.canvas.curve_ruler.unwrap().left + 65.,
        h.viewport.top() + 12.,
    );
    for pressed in [true, false] {
        assert_eq!(
            h.frame(vec![
                Event::PointerMoved(pos),
                Event::PointerButton {
                    pos,
                    button: PointerButton::Secondary,
                    pressed,
                    modifiers: Modifiers::NONE,
                },
            ]),
            None
        );
    }
    assert!(h.menu_open);
    for _ in 0..2 {
        assert_eq!(h.frame(vec![]), None);
    }
}

fn choose_view(h: &mut Harness, label: &str) {
    open_ruler_menu(h);
    assert_eq!(click_label(h, label), None);
    assert_eq!(h.frame(vec![]), None);
    assert!(!h.menu_open);
}

#[test]
fn arrangement_ruler_changes_routing_modes_without_editing_or_moving_tracks() {
    let mut h = Harness::new(false);
    let left = h.canvas.curve_ruler.unwrap().left;
    choose_view(&mut h, "Curves");
    assert!(h.curve_lanes);
    choose_view(&mut h, "Routing");
    for (label, legend) in [("Parallel send", "Send"), ("Sidechain", "SC")] {
        choose_view(&mut h, label);
        assert!(
            h.labels
                .iter()
                .any(|(s, p)| s == legend && p.x < h.viewport.left() + headers::PORTS_WIDTH)
        );
        assert_eq!(
            h.canvas.curve_ruler.unwrap().left,
            left + headers::PORTS_WIDTH
        );
        assert!(h.cables.is_empty());
    }
    choose_view(&mut h, "Main output");
    assert!(!h.cables.is_empty());
    choose_view(&mut h, "Routing");
    assert_eq!(h.canvas.curve_ruler.unwrap().left, left);
    assert!(h.cables.is_empty());
    assert!(h.curve_lanes);
    choose_view(&mut h, "Curves");
    assert!(!h.curve_lanes);
    open_ruler_menu(&mut h);
    assert!(!h.labels.iter().any(|(s, _)| s == "Parallel send"));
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
    choose_view(&mut h, "Routing");
    let routed = h.canvas.curve_ruler.unwrap();
    assert_eq!(routed.left, normal.left + headers::PORTS_WIDTH);
    assert_eq!(routed.right, normal.right);
    let origin = h.viewport.min;
    let outlet = origin + vec2(31.5, 53.);
    let inlet = origin + vec2(10.5, 113.);
    assert!(h.cables.contains(&(outlet, origin + vec2(21., 11.5))));
    assert_eq!(
        h.drag(outlet, inlet),
        json!({"op":"edit_track","action":"update","revision":3,
            "track":"keys","output":"other"})
    );
    h.doc.project.as_mut().unwrap().tracks[0].output = Some("other".into());
    h.doc.revision += 1;
    assert_eq!(h.frame(vec![]), None);
    assert!(h.cables.contains(&(outlet, inlet)));
    let header = origin + vec2(headers::PORTS_WIDTH + 55., 38.);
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
    let released = h.button(destination, false);
    crate::preview::dispatch(&h.ctx, released.as_ref()).unwrap();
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
    choose_view(&mut h, "Routing");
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
    choose_view(&mut h, "Routing");
    // The section strip is the only reason to reserve a second header row.
    h.doc
        .project
        .as_mut()
        .unwrap()
        .sections
        .push((2, "Pulse".into()));
    h.canvas.tracks.center(5.);
    assert_eq!(h.frame(vec![]), None);
    let center = (h.viewport.top() + 45. + h.viewport.bottom() - crate::zoom::BAR) * 0.5;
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
        assert!(
            h.cables
                .iter()
                .any(|(a, b)| a.distance(pos2(x + 31.5, y)) < 0.01 && b.distance(input) < 0.01),
            "{:?} {input:?} {y}",
            h.cables
        );
    }
    let master = h.viewport.min + vec2(21., 22.5);
    assert!(
        h.cables
            .iter()
            .any(|(a, b)| a.distance(pos2(x + 31.5, input.y)) < 0.01 && b.distance(master) < 0.01)
    );
    assert_eq!(
        h.drag(pos2(x + 31.5, center), master),
        json!({"op":"edit_track","action":"update","revision":3,
            "track":"track5","output":"@master"})
    );
}
