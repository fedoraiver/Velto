//! A private mapping with no child process. Only packet ranges and counters
//! matter here. No worker scheduling or wall clock affects the assertions.
use super::*;
use crate::plugins::host::worker::ProcessingGate;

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
fn stop_sounds_rejects_partial_queued_and_racing_main_and_aux_replies() {
    let scope = format!("{:032x}", rand::random::<u128>());
    let map = Mapping::open(&scope, true, Layout::new(0, 1).unwrap()).unwrap();
    let mut endpoint = map.endpoint(7, true).unwrap();
    endpoint.schedule.pipeline_frames = 8;
    let mut packet = map.layout.packet().unwrap();
    let mut first = map.layout.packet().unwrap();
    submit(&mut endpoint, 8);
    assert!(map.inputs().pop(&mut first));
    first.block.samples.fill([1.; 2]);
    first.aux[0].fill([2.; 2]);
    assert!(map.outputs().push(&first));
    submit(&mut endpoint, 3);
    assert!(endpoint.pending);
    assert!(map.consume(7, &mut packet, |_| true));
    // One partially read reply, one queued, one in the processor.
    submit(&mut endpoint, 1);
    assert!(map.consume(7, &mut packet, |_| {
        endpoint.stop_sounds();
        true
    }));
    assert!(!endpoint.pending);
    assert!(!map.outputs().pop(&mut packet));
    // The old producer could have passed its final plan check just before
    // the reset. Even a reply for exactly the next due range must be stale.
    assert!(map.outputs().push(&first));
    let mut main = [[0.; 2]; 8];
    let mut aux = [[[0.; 2]; FRAMES]];
    endpoint.begin();
    endpoint.exchange(&mut main, &mut aux, 3, NoteOns::default());
    assert_eq!(main, [[0.; 2]; 8]);
    assert_eq!(aux[0], [[0.; 2]; FRAMES]);
    assert!(map.consume(7, &mut packet, |p| {
        assert_ne!(p.plan, first.plan);
        assert_eq!(p.block.continuous, 0);
        p.block.samples.fill([3.; 2]);
        p.aux[0].fill([4.; 2]);
        true
    }));
    endpoint.begin();
    endpoint.exchange(&mut main, &mut aux, 3, NoteOns::default());
    assert_eq!(main, [[3.; 2]; 8]);
    assert_eq!(aux[0][3..11], [[4.; 2]; 8]);
    assert_eq!(aux[0][2], [0.; 2]);
    assert_eq!(aux[0][11], [0.; 2]);
    assert_eq!(map.misses.load(Relaxed), 0);
    assert!(map.healthy());
}

#[test]
fn stop_sounds_survives_plan_replacement_and_holds_the_first_attack_for_vst() {
    let mut endpoint = silent_endpoint(48_000);
    let map = endpoint.map.clone();
    let mut replacement = map.endpoint(1, true).unwrap();
    replacement.schedule.pipeline_frames = 8;
    let mut gate = ProcessingGate::default();
    let mut packet = Packet::allocate();
    let mut resets = 0;
    submit(&mut endpoint, 8);
    assert!(gate.can_consume(&map, true, || panic!("ordinary plan")));
    endpoint.stop_sounds();
    endpoint.stop_sounds();
    let (request, _) = replacement.begin();
    request.block.count = 1;
    request.block.notes[0] = Note {
        kind: Note::ON,
        key: 60,
        velocity: 100,
        id: 42,
        ..Default::default()
    };
    replacement.exchange(&mut [[0.; 2]; 8], &mut [], 0, NoteOns::default());
    assert_ne!(map.stop_request(), replacement.plan);
    assert!(!gate.can_consume(&map, true, || resets += 1));
    assert!(!gate.can_consume(&map, true, || resets += 1));
    assert_eq!(resets, 1);
    assert!(gate.take_reactivation());
    assert!(!gate.take_reactivation());
    assert!(gate.can_consume(&map, true, || panic!("duplicate reset")));
    assert!(map.consume(1, &mut packet, |_| panic!("obsolete request")));
    assert!(gate.can_consume(&map, true, || panic!("duplicate reset")));
    let mut attacks = 0;
    assert!(map.consume(1, &mut packet, |p| {
        assert_eq!((p.block.continuous, p.block.count), (0, 1));
        assert_eq!(p.block.notes[0].id, 42);
        attacks += 1;
        true
    }));
    assert_eq!(attacks, 1);
    assert!(!map.pending_input());
    assert!(map.healthy());
}

#[test]
fn stop_sounds_dispatches_idle_clap_reset_without_waiting_or_touching_its_neighbor() {
    let mut endpoint = silent_endpoint(48_000);
    let mut other = silent_endpoint(48_000);
    let mut gate = ProcessingGate::default();
    let mut neighbor = ProcessingGate::default();
    let mut resets = 0;
    submit(&mut other, 8);
    let plan = other.plan;
    endpoint.stop_sounds();
    assert_eq!(endpoint.map.data().plan.load(Acquire), 0);
    assert!(!gate.can_consume(&endpoint.map, false, || resets += 1));
    assert_eq!(resets, 1);
    assert!(!gate.take_reactivation());
    assert!(neighbor.can_consume(&other.map, false, || panic!("wrong track")));
    assert_eq!(other.map.data().plan.load(Acquire), plan);
    assert_eq!(other.map.stop_request(), 0);
    submit(&mut endpoint, 8);
    assert!(gate.can_consume(&endpoint.map, false, || resets += 1));
    assert_eq!(resets, 1);
    endpoint.stop_sounds();
    submit(&mut endpoint, 8);
    assert!(gate.can_consume(&endpoint.map, false, || resets += 1));
    assert_eq!(resets, 2);
    assert!(!gate.take_reactivation());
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
