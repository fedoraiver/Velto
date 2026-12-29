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

    fn adopt(&mut self, markers: &mut Markers) {
        assert!(markers.completed);
        assert_eq!(markers.generation, self.generation);
        self.adopted.extend(&markers.slots);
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
        Lane::new(markers(&stage.remote[0]), move |batch| {
            began.send(()).unwrap();
            release.recv_timeout(LIMIT).unwrap();
            batch.completed = true;
        })
        .unwrap(),
        Lane::new(markers(&stage.remote[1]), |batch| batch.completed = true).unwrap(),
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
    let mut lane = Lane::new(markers(&[1]), move |batch| {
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

#[test]
fn compiled_slots_match_public_levels_and_protect_insert_ownership() {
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
