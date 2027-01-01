//! Scheduling only. A job returns its slot identifiers and a generation.
//! These checks never call a source, device, plug-in, or sample processor.
use super::*;
use std::{sync::mpsc, time::Duration};

const LIMIT: Duration = Duration::from_secs(5);

struct Markers {
    generation: usize,
    slots: Vec<usize>,
    completed: bool,
}

#[derive(Default)]
struct Visit {
    generation: usize,
    local: Vec<usize>,
    adopted: Vec<usize>,
    prepared: usize,
    gate: Option<(mpsc::Receiver<()>, mpsc::Sender<()>)>,
}

impl Work<Markers> for Visit {
    fn prepare(&mut self, markers: &mut Markers) {
        self.prepared += 1;
        markers.generation = self.generation;
        markers.completed = false;
    }

    fn local(&mut self, slots: &[usize]) {
        self.local.extend(slots);
        if let Some((executing, proceed)) = self.gate.take() {
            executing.recv_timeout(LIMIT).unwrap();
            proceed.send(()).unwrap();
        }
    }

    fn adopt(&mut self, markers: &mut Markers, count: usize) {
        assert!(markers.completed);
        assert_eq!(markers.generation, self.generation);
        self.adopted.extend(&markers.slots[..count]);
    }
}

fn markers(slots: &[usize]) -> Markers {
    Markers {
        generation: 0,
        slots: slots.to_vec(),
        completed: false,
    }
}

#[test]
fn fork_overlaps_owner_and_export_adopts_each_branch_once() {
    let stage = Stage::partition(&[1, 2, 4, 6, 7, 9], 2, 2, |i| i != 4);
    assert_eq!(stage.local, [1, 4, 7]);
    assert_eq!(stage.remote, [vec![2, 9], vec![6]]);
    let (began, executing) = mpsc::channel();
    let (proceed, release) = mpsc::channel();
    let mut lanes = [
        Lane::new(markers(&stage.remote[0]), move |batch, _| {
            began.send(()).unwrap();
            release.recv_timeout(LIMIT).unwrap();
            batch.completed = true;
        })
        .unwrap(),
        Lane::new(markers(&stage.remote[1]), |batch, _| batch.completed = true).unwrap(),
    ];
    let mut visit = Visit {
        generation: 1,
        gate: Some((executing, proceed)),
        ..Default::default()
    };
    stage.execute(&mut lanes, true, &mut visit);
    assert_eq!(visit.local, [1, 4, 7]);
    assert_eq!(visit.adopted, [2, 9, 6]);
    assert_eq!(visit.prepared, 2);
}

#[test]
fn late_result_is_discarded_across_two_device_passes_and_lane_reuse() {
    let stage = Stage::partition(&[0, 1], 1, 2, |_| true);
    let (resume, gate) = mpsc::channel();
    let mut lane = Lane::new(markers(&[1]), move |batch, _| {
        if batch.generation == 1 {
            gate.recv_timeout(LIMIT).unwrap();
        }
        batch.completed = true;
    })
    .unwrap();
    for generation in 1..=2 {
        let mut visit = Visit {
            generation,
            ..Default::default()
        };
        stage.execute(std::slice::from_mut(&mut lane), false, &mut visit);
        assert_eq!(visit.prepared, usize::from(generation == 1));
        assert_eq!(visit.local, [0, 1]);
        assert!(visit.adopted.is_empty());
    }
    resume.send(()).unwrap();
    assert_eq!(lane.wait().generation, 1);
    for generation in 3..=64 {
        let mut visit = Visit {
            generation,
            ..Default::default()
        };
        stage.execute(std::slice::from_mut(&mut lane), true, &mut visit);
        assert_eq!(visit.adopted, [1]);
        assert_eq!(visit.local, [0]);
    }
}

#[test]
fn preview_reuses_a_queued_late_result_only_as_scratch() {
    let stage = Stage::partition(&[0, 1, 2, 3], 1, 2, |_| true);
    let (release, gate) = mpsc::channel();
    let mut lane = Lane::new(markers(&stage.remote[0]), move |batch, _| {
        assert!(!batch.completed);
        batch.completed = true;
        // Hold back a complete result until the owner has taken every slot.
        assert_eq!(gate.recv_timeout(LIMIT).unwrap(), batch.generation);
    })
    .unwrap();

    for generation in 1..=32 {
        let mut visit = Visit {
            generation,
            ..Default::default()
        };
        stage.execute(std::slice::from_mut(&mut lane), false, &mut visit);
        assert_eq!(visit.prepared, 1);
        assert_eq!(visit.local, [0, 2, 3, 1]);
        assert!(visit.adopted.is_empty());

        release.send(generation).unwrap();
        // Leave this result in the queue for the next preview to encounter.
        lane.confirm_publication(LIMIT);
    }
    assert_eq!(lane.ready().unwrap().generation, 32);
}

#[test]
fn preview_overload_takes_each_slot_once_and_leaves_later_levels_local() {
    let sources = Stage::partition(&[0, 1, 2, 3, 4, 5, 6, 7], 1, 2, |_| true);
    let level = Stage::partition(&[10, 11, 12, 13], 1, 2, |_| true);
    let (resume, gate) = mpsc::channel();
    let mut lanes = [
        Lane::new(markers(&sources.remote[0]), move |batch, prefix| {
            if batch.generation == 1 {
                gate.recv_timeout(LIMIT).unwrap();
            }
            let mut completed = 0;
            prefix.for_each(&mut batch.slots, |_| completed += 1);
            batch.completed = completed == batch.slots.len();
            if batch.generation == 1 {
                assert_eq!(completed, 0);
            }
        })
        .unwrap(),
    ];

    let mut first = Visit {
        generation: 1,
        ..Default::default()
    };
    sources.execute(&mut lanes, false, &mut first);
    assert_eq!(first.prepared, 1);
    assert_eq!(first.local, [0, 2, 4, 6, 7, 5, 3, 1]);
    assert!(first.adopted.is_empty());

    let mut busy = Visit {
        generation: 2,
        ..Default::default()
    };
    level.execute(&mut lanes, false, &mut busy);
    assert_eq!(busy.prepared, 0);
    assert_eq!(busy.local, [10, 12, 11, 13]);
    assert!(busy.adopted.is_empty());
    resume.send(()).unwrap();
    assert!(!lanes[0].wait().completed);

    let mut next = Visit {
        generation: 3,
        ..Default::default()
    };
    sources.execute(&mut lanes, true, &mut next);
    assert_eq!(next.local, [0, 2, 4, 6]);
    assert_eq!(next.adopted, [1, 3, 5, 7]);
}

#[test]
fn missing_lanes_and_narrow_stages_remain_complete() {
    let slots = [4, 7, 8, 12];
    for (helpers, minimum) in [(0, 2), (3, 5), (3, 2)] {
        let stage = Stage::partition(&slots, helpers, minimum, |_| true);
        let mut visit = Visit::default();
        stage.execute(&mut [], false, &mut visit);
        visit.local.sort_unstable();
        assert_eq!(visit.local, slots);
        assert_eq!(visit.prepared, 0);
        assert_eq!(
            stage.remote.is_empty(),
            helpers == 0 || minimum > slots.len()
        );
    }
}

#[test]
fn routing_metadata_respects_enabled_keys_and_display_reordering() {
    let mut project = crate::format::parse(
        r#"velto 1
title "Schedule"
tempo 120
meter 4/4
bars 1
track mix "Mix"
  insert duck 4
  solo true
end
track key "Key"
  send detector pre mix:duck 0
end
track dry "Dry"
  output mix
end
track spare "Unused"
end
finish"#,
    )
    .unwrap();
    for _ in 0..2 {
        let route = project.routing().unwrap();
        let levels: Vec<Vec<_>> = super::super::channel_levels(&route)
            .iter()
            .map(|group| {
                group
                    .iter()
                    .map(|&i| project.tracks[i].id.as_str())
                    .collect()
            })
            .collect();
        assert_eq!(levels, [vec!["dry", "key"], vec!["mix"]]);
        project.tracks.reverse();
    }
}

fn metadata_graph() -> (super::super::Graph, Vec<Vec<usize>>) {
    use super::super::{Graph, Status, channel_levels};
    let project = crate::format::parse(
        r#"velto 1
title "Plan metadata"
tempo 120
meter 4/4
bars 1
track bus "Mix"
  insert key 0
end
track a "A"
  insert fx1 1
  send detector pre bus:key 0
  output bus
end
track b "B"
  insert fx2 3
  output bus
end
track c "C"
  output bus
end
track d "D"
  output bus
end
track e "E"
  output bus
end
track f "F"
  output bus
end
finish"#,
    )
    .unwrap();
    let routing = project.routing().unwrap();
    let expected = channel_levels(&routing);
    // Control-side compilation only. Do not render or submit the prepared plan.
    let graph = Graph::compile(
        &project,
        &Status::default(),
        48000.,
        0,
        0,
        96000,
        routing,
        vec![],
        None,
        false,
    )
    .unwrap();
    (graph, expected)
}

#[test]
fn preview_adopts_only_unclaimed_buffers_even_if_the_helper_finished_every_slot() {
    let (mut graph, _) = metadata_graph();
    let stages = [SOURCES, 1].map(|_| Stage::partition(&[2, 3, 4, 5], 1, 2, |_| true));
    let mut batch = Batch::new(&stages, &graph.nodes.channels, 0, false);
    let storage = |node: &Channel| (node.buffer.as_ptr(), node.post.as_ptr());
    for stage in [SOURCES, 1] {
        let mut dispatch = Dispatch {
            nodes: &mut graph.nodes,
            offline: false,
            fragment: Fragment::default(),
            stage,
        };
        dispatch.prepare(&mut batch);
        let jobs = &batch.stages[stage];
        let (first, last) = (jobs[0].0, jobs[1].0);
        let original = storage(&dispatch.nodes.channels[first]);
        let returned = storage(&jobs[0].1);
        let taken = storage(&dispatch.nodes.channels[last]);
        let discarded = storage(&jobs[1].1);

        dispatch.adopt(&mut batch, 1);
        let adopted = storage(&dispatch.nodes.channels[first]);
        assert_eq!(adopted.0, returned.0);
        let post = if stage == SOURCES {
            original.1
        } else {
            returned.1
        };
        assert_eq!(adopted.1, post);
        assert_eq!(storage(&dispatch.nodes.channels[last]), taken);
        assert_eq!(storage(&batch.stages[stage][1].1), discarded);
    }
}

#[test]
fn track_load_adopts_only_the_measured_pass_inside_the_accepted_prefix() {
    let (mut graph, _) = metadata_graph();
    let stages = [SOURCES, 1].map(|_| Stage::partition(&[2, 3, 4, 5], 1, 2, |_| true));
    let mut batch = Batch::new(&stages, &graph.nodes.channels, 0, false);
    for stage in [SOURCES, 1] {
        for selected in [0, 1] {
            let slot = batch.stages[stage][selected].0;
            let track = graph.nodes.channels[slot].track;
            graph.nodes.channels[slot].measured_ns = [11, 12];
            let mut dispatch = Dispatch {
                nodes: &mut graph.nodes,
                offline: false,
                fragment: Fragment {
                    measured_track: Some(track),
                    ..Default::default()
                },
                stage,
            };
            dispatch.prepare(&mut batch);
            batch.stages[stage][selected].1.measured_ns = [21, 22];
            dispatch.adopt(&mut batch, 1);
            let mut expected = [11, 12];
            if selected == 0 {
                expected[stage] += 10;
            }
            assert_eq!(dispatch.nodes.channels[slot].measured_ns, expected);
        }
    }
}

#[test]
fn compiled_slots_match_public_levels_and_protect_insert_ownership() {
    let (graph, expected) = metadata_graph();
    let channels = &graph.nodes.channels;
    for offline in [false, true] {
        let schedule =
            Schedule::with_helpers(channels, Dependencies::compile(channels), offline, 1);
        let actual: Vec<Vec<_>> = schedule
            .dependencies
            .levels
            .iter()
            .map(|level| level.iter().map(|&i| channels[i].track).collect())
            .collect();
        assert_eq!(actual, expected);
        assert_eq!(schedule.dependencies.incoming[6].len(), 7);
        let first = &schedule.stages[1];
        assert_eq!(first.remote.len(), 1);
        assert!(first.local.contains(&0));
        assert_eq!(first.local.contains(&1), !offline);
        assert_eq!(first.remote[0].contains(&1), offline);
        assert_eq!(schedule.stages[2].local, [6]);
    }
}
