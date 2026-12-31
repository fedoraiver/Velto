//! A private mapping with no child process. Only packet ranges and counters
//! matter here. No worker scheduling or wall clock affects the assertions.
use super::*;

fn silent_endpoint(rate: u32) -> Endpoint {
    let scope = format!("{:032x}", rand::random::<u128>());
    let map = Mapping::open(&scope, true, Layout::new(0, 0).unwrap()).unwrap();
    let mut endpoint = map.endpoint(1, false).unwrap();
    endpoint.schedule.pipeline_frames = live_pipeline_frames(rate);
    endpoint
}

fn submit(endpoint: &mut Endpoint, frames: usize) {
    let mut silence = [[0.; 2]; FRAMES];
    endpoint.begin();
    endpoint.exchange(&mut silence[..frames], &mut [], 0, NoteOns::default());
}

#[test]
fn host_pipeline_preserves_the_full_missed_frame_budget_at_both_bounds() {
    for (rate, blocks) in [(48_000, 4), (96_000, 8)] {
        let mut endpoint = silent_endpoint(rate);
        for _ in 0..blocks {
            submit(&mut endpoint, FRAMES);
        }
        assert_eq!(endpoint.map.misses.load(Relaxed), 0);
        for _ in 0..31 {
            submit(&mut endpoint, FRAMES);
        }
        submit(&mut endpoint, 127);
        assert!(endpoint.map.healthy());
        assert_eq!(endpoint.map.late_output_frames.load(Relaxed), 4095);
        submit(&mut endpoint, 1);
        assert!(!endpoint.map.healthy());
        assert_eq!(endpoint.map.late_output_frames.load(Relaxed), 4096);
        assert_eq!(endpoint.map.misses.load(Relaxed), 33);
    }
}

#[test]
fn host_pipeline_keeps_dense_fragment_capacity_and_retires_on_input_loss() {
    let mut endpoint = silent_endpoint(96_000);
    let frames = super::super::Schedule::SAFE_FRAMES;
    assert_eq!(frames, 8);
    // No consumer. The ring holds two full 1024-frame spans at this density.
    for _ in 0..256 {
        submit(&mut endpoint, frames);
    }
    assert!(endpoint.map.healthy());
    assert_eq!(endpoint.map.late_output_frames.load(Relaxed), 1024);
    assert_eq!(endpoint.map.misses.load(Relaxed), 128);
    submit(&mut endpoint, frames);
    assert!(!endpoint.map.healthy());
    assert_eq!(endpoint.map.misses.load(Relaxed), 129);
    assert_eq!(endpoint.map.late_output_frames.load(Relaxed), 1024);
}

#[test]
fn host_pipeline_counts_only_due_frames_and_recovers_mid_reply() {
    let mut endpoint = silent_endpoint(48_000);
    let mut first = Packet::allocate();
    submit(&mut endpoint, 128);
    assert!(endpoint.map.inputs().pop(&mut first));
    for frames in [128, 128, 127] {
        submit(&mut endpoint, frames);
    }
    // A short fragment straddles the first deadline at frame 512.
    submit(&mut endpoint, 8);
    assert_eq!(endpoint.late, 7);
    assert!(endpoint.map.outputs().push(&first));
    submit(&mut endpoint, 8);
    assert!(endpoint.pending);
    assert_eq!(endpoint.late, 0);
    // Frames 15..128 are still available. Only 128..132 are missing.
    submit(&mut endpoint, 117);
    assert!(!endpoint.pending);
    assert_eq!(endpoint.late, 4);
    assert_eq!(endpoint.map.late_output_frames.load(Relaxed), 11);
    assert_eq!(endpoint.map.misses.load(Relaxed), 2);
    assert!(endpoint.map.healthy());
}
