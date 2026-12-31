//! Metadata and synthetic durations only. No audio, plug-ins or helper jobs.
use super::*;
use crate::audio::graph::{Compiler, Stereo, channel_slots};

fn metadata() -> (Project, Graph) {
    let project = crate::format::parse(
        r#"velto 1
title "Track metering"
tempo 120
meter 4/4
bars 1
track mix "Mix"
end
track src "Source"
  insert fx 7
  output mix
end
finish"#,
    )
    .unwrap();
    let mut graph = Graph::default();
    let routing = project.routing().unwrap();
    let (order, slots) = channel_slots(&routing);
    let mut compiler = Compiler::new(&project, 48_000.).unwrap();
    for index in order {
        let controls = compiler.track(index, &routing).unwrap();
        graph.nodes.channels.push(Channel::new(
            index,
            &project.tracks[index],
            &routing,
            &slots,
            None,
            controls.fader,
            controls.midi,
        ));
    }
    (project, graph)
}

#[test]
fn track_load_assigns_buffers_and_sampled_calls_by_track_without_polling_side_effects() {
    let (project, mut graph) = metadata();
    let meters = graph.track_meters(&project);
    let src = &graph.nodes.channels[0];
    assert_eq!(src.track, 1);
    let bytes = 2 * size_of::<Bus>() + 7 * size_of::<Stereo>();
    assert_eq!(src.buffer_bytes(0), bytes);
    assert_eq!(src.buffer_bytes(2), bytes + 4 * size_of::<Bus>());
    let mut status = json!({"track_load": {"src": {"host_mapping_bytes": 4096}}});
    graph.schedule.sampler.publish(0, 48, [12_000, 19_000]);
    for _ in 0..3 {
        meters.annotate(&mut status, &project, 48_000);
        let rows = &status["track_load"];
        assert_eq!(rows["src"]["graph_buffer_bytes"], bytes);
        assert_eq!(rows["src"]["host_mapping_bytes"], 4096);
        assert_eq!(rows["src"]["sampled_graph_processing"]["calls"], 1);
        assert_eq!(rows["src"]["sampled_graph_processing"]["wall_ns"], 31_000);
        assert!(rows["mix"]["sampled_graph_processing"].is_null());
        assert!(rows["mix"]["disk_read_bytes"].is_null());
        assert_eq!(rows["mix"]["host_mapping_bytes"], 0);
    }
}

#[test]
fn track_load_replacement_ignores_old_plan_writes_and_stale_display_indices() {
    let (mut project, mut graph) = metadata();
    let old = graph.track_meters(&project);
    let current = graph.track_meters(&project);
    old.tracks[0].processing.record(old.generation, 48, &[321]);
    let mut status = json!({"track_load": {}});
    current.annotate(&mut status, &project, 48_000);
    assert_eq!(
        status["track_load"]["src"]["graph_generation"],
        current.generation
    );
    assert!(status["track_load"]["src"]["sampled_graph_processing"].is_null());
    graph.schedule.sampler.publish(0, 48, [u64::MAX - 1, 2]);
    current.annotate(&mut status, &project, 48_000);
    assert!(status["track_load"]["src"]["sampled_graph_processing"].is_null());
    project.tracks.reverse();
    let mut reordered = json!({"track_load": {}});
    current.annotate(&mut reordered, &project, 48_000);
    assert_eq!(reordered["track_load"], json!({}));
}

#[test]
fn track_load_bounds_sampling_across_tiny_fragments_and_rotates_all_slots() {
    let (project, mut graph) = metadata();
    assert_eq!(graph.schedule.sampler.select(BLOCK), None);
    graph.track_meters(&project);
    let sampler = &mut graph.schedule.sampler;
    assert_eq!(sampler.select(0), None);
    for slot in [0, 1, 0, 1] {
        assert_eq!(sampler.select(1), Some(slot));
        for _ in 1..BLOCK {
            assert_eq!(sampler.select(1), None);
        }
    }
    assert_eq!(sampler.select(BLOCK), Some(0));
    assert_eq!(sampler.select(BLOCK), Some(1));
}
