use super::*;
use std::collections::HashSet;
use velto_protocol::{
    Track,
    plugins::{PluginDevice, PluginFormat},
    routing::{Insert, SendRoute, Tap},
};

const METRICS: Metrics = Metrics {
    size: vec2(168., 360.),
    folded: 84.,
    pitch: vec2(226., 398.),
};

fn project(count: usize) -> Project {
    let mut project = crate::arrangement::tests::document().0.project.unwrap();
    let empty = project.tracks.pop().unwrap();
    project.tracks = (0..count)
        .map(|i| Track {
            id: format!("strip_{i}"),
            ..empty.clone()
        })
        .collect();
    project
}

fn send(track: &mut Track, tap: Tap, target: &str) {
    track.sends.push(SendRoute {
        id: format!("send_{}", track.sends.len()),
        tap,
        target: target.into(),
        gain_db: 0.,
    });
}

fn arrange(p: &Project, view: Vec2, folded: &[usize], internal: &[&str]) -> Vec<Rect> {
    let mut board = Board::default();
    board.sync(p);
    for &i in folded {
        board.0.get_mut(&p.tracks[i].id).unwrap().folded = true;
    }
    let owned: HashSet<_> = internal.iter().map(|s| s.to_string()).collect();
    assert!(board.arrange(p, &owned, METRICS, view));
    assert_eq!(board.0.len(), p.tracks.len() + 1);
    let first = board.clone();
    assert!(board.arrange(p, &owned, METRICS, view));
    assert_eq!(first, board);
    let rects: Vec<_> = ids(p).map(|id| METRICS.bounds(board.0[id])).collect();
    let gap = METRICS.pitch - METRICS.size;
    for (i, &rect) in rects.iter().enumerate() {
        assert!(rect.is_finite() && rect.is_positive());
        for other in &rects[..i] {
            assert!(!rect.expand2(gap - Vec2::splat(0.5)).intersects(*other));
        }
    }
    for (i, edges) in p.routing().unwrap().edges.iter().enumerate() {
        for edge in edges {
            if edge.send.is_none() || edge.output_bus.is_some() || owned.contains(&p.tracks[i].id) {
                let j = edge.target.unwrap_or(p.tracks.len());
                assert!(rects[i].right() + gap.x - 0.5 < rects[j].left());
            }
        }
    }
    rects
}

fn rows(group: &[Rect]) -> usize {
    let mut rows = usize::from(!group.is_empty());
    for pair in group.windows(2) {
        let delta = pair[1].min - pair[0].min;
        if delta.y > 0.5 {
            rows += 1;
        } else {
            assert!(delta.y.abs() < 0.5 && delta.x > 0.);
        }
    }
    rows
}

fn bounds(group: &[Rect]) -> Rect {
    group.iter().fold(Rect::NOTHING, |all, &r| all.union(r))
}

#[test]
fn direct_strips_wrap_in_arrangement_order_from_empty_to_hundreds() {
    for n in [0, 1, 2, 5, 13, 32, 100, 257] {
        let p = project(n);
        let wide = arrange(&p, vec2(2100., 550.), &[], &[]);
        let tall = arrange(&p, vec2(490., 1460.), &[], &[]);
        let wide_rows = rows(&wide[..n]);
        let tall_rows = rows(&tall[..n]);
        if n > 1 {
            assert!(wide_rows < tall_rows, "{n}: {wide_rows} / {tall_rows}");
        }
        if n >= 100 {
            let narrow = arrange(&p, vec2(490., 550.), &[], &[]);
            let narrow_rows = rows(&narrow[..n]);
            assert!(wide_rows < narrow_rows && narrow_rows < tall_rows);
            assert!(wide_rows > 2 && tall_rows < n);
        }
    }
}

#[test]
fn eighteen_inputs_choose_independent_wraps_for_each_destination() {
    for buses in [2, 3] {
        let mut p = project(18 + buses);
        let view = vec2(980., 920.);
        let direct = arrange(&p, view, &[], &[]);
        let groups = [0..9, 9..15, 15..18];
        for (bus, range) in groups.iter().enumerate().take(buses) {
            for i in range.clone() {
                p.tracks[i].output = Some(format!("strip_{}", 18 + bus));
            }
        }
        let routed = arrange(&p, view, &[], &[]);
        assert_ne!(routed, direct);
        let wraps = groups.clone().map(|range| rows(&routed[range]));
        assert!(wraps[0] > wraps[2], "{wraps:?}");
        let mut occupied = Vec::new();
        for (i, range) in groups.into_iter().enumerate() {
            let mut block = bounds(&routed[range]);
            if i < buses {
                block = block.union(routed[18 + i]);
            }
            assert!(occupied.iter().all(|&r| !block.intersects(r)));
            occupied.push(block);
        }
    }
}

#[test]
fn interleaved_tracks_keep_the_shared_return_beside_the_main_sending_bus() {
    let mut p = project(10);
    for (i, bus) in [6, 7, 8, 6, 7, 6].into_iter().enumerate() {
        p.tracks[i].output = Some(format!("strip_{bus}"));
    }
    for i in [0, 2, 5] {
        send(&mut p.tracks[i], Tap::Post, "strip_9");
    }
    let r = arrange(&p, vec2(530., 3400.), &[], &[]);
    let primary = bounds(&[r[0], r[3], r[5], r[6]]);
    let dry = bounds(&[r[1], r[4], r[7]]);
    assert!(!primary.intersects(dry));
    assert!(!primary.intersects(r[9]));
    assert!(r[9].bottom() < dry.top());
}

#[test]
fn folded_rows_reclaim_space_without_changing_the_size_of_open_strips() {
    let p = project(12);
    let view = vec2(660., 1180.);
    let open = arrange(&p, view, &[], &[]);
    let mixed = arrange(&p, view, &[0, 1, 2, 3, 4, 5, 6, 7, 8], &[]);
    rows(&mixed[..12]);
    assert!(bounds(&mixed).area() < bounds(&open).area());
    for (i, r) in mixed.iter().enumerate() {
        assert!((r.size() - METRICS.node_size(i < 9)).length() < 0.01);
    }
}

#[test]
fn multi_output_and_network_split_arms_flow_through_nested_buses() {
    let mut p = project(10);
    for (source, target) in [
        (0, 1),
        (1, 2),
        (2, 5),
        (3, 4),
        (4, 5),
        (5, 8),
        (6, 7),
        (7, 8),
    ] {
        p.tracks[source].output = Some(format!("strip_{target}"));
    }
    send(&mut p.tracks[1], Tap::Post, "strip_3");
    p.tracks[6].inserts.push(Insert {
        id: "rack".into(),
        latency_frames: 0,
        device: Some(
            PluginDevice::new(PluginFormat::Vst2, "kit".into(), "DEADBEEF", None, true).unwrap(),
        ),
    });
    send(
        &mut p.tracks[6],
        Tap::Output {
            insert: "rack".into(),
            bus: 16,
        },
        "strip_9",
    );
    let before = serde_json::to_value(&p).unwrap();
    let internal = ["strip_1", "strip_2", "strip_3", "strip_4", "strip_5"];
    for view in [vec2(1800., 480.), vec2(470., 1220.)] {
        let placed = arrange(&p, view, &[2, 5], &internal);
        assert!(placed[1].left() < placed[3].left());
        assert!(placed[6].left() < placed[9].left());
    }
    assert_eq!(before, serde_json::to_value(&p).unwrap());
}

#[test]
fn shared_return_follows_senders_while_ordinary_sends_and_keys_allow_back_edges() {
    let mut p = project(10);
    for i in [0, 1, 2] {
        send(&mut p.tracks[i], Tap::Post, "strip_9");
    }
    p.tracks[1].mute = true;
    p.tracks[0].inserts.push(Insert {
        id: "key".into(),
        latency_frames: 0,
        device: None,
    });
    send(&mut p.tracks[8], Tap::Pre, "strip_2");
    send(&mut p.tracks[7], Tap::Post, "strip_0:key");
    let placed = arrange(&p, vec2(3600., 520.), &[], &[]);
    assert_eq!(rows(&placed[..9]), 1);
    assert!(placed[9].left() > placed[0].right());
    assert!(placed[9].right() < placed[3].left());
}

#[test]
fn sidechain_can_bring_whole_bus_groups_closer_without_moving_their_outputs_downstream() {
    let mut p = project(10);
    for i in 0..5 {
        p.tracks[i].output = Some(format!("strip_{}", i + 5));
    }
    let view = vec2(620., 2200.);
    let before = arrange(&p, view, &[], &[]);
    p.tracks[4].inserts.push(Insert {
        id: "key".into(),
        latency_frames: 0,
        device: None,
    });
    send(&mut p.tracks[0], Tap::Pre, "strip_4:key");
    let after = arrange(&p, view, &[], &[]);
    let distance = |r: &[Rect]| (r[4].top() - r[0].top()).abs();
    assert!(distance(&after) < distance(&before));
    for (a, b) in before.iter().zip(&after) {
        assert!((a.left() - b.left()).abs() < 0.01);
    }
}
