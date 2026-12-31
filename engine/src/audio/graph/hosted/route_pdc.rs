//! Timing metadata and signed silence only. No endpoint or renderer is needed.
use super::super::{BLOCK, Compiler, channel_slots};
use super::*;

#[test]
fn fallback_keeps_the_dry_delay_in_step_across_a_partial_submission() {
    // Negative zero tags one frame without introducing a nonzero sample.
    let mut main = [[0.; 2]; 23];
    main[2][0] = -0.;
    let mut latency = Delay::new(11);
    let mut input = [[0.; 2]; BLOCK];
    let submitted = prepare_fragment(false, &mut latency, &mut main, &mut input, 7).unwrap();
    assert_eq!(submitted.len(), 7);
    assert!(input[2][0].is_sign_negative());
    assert_eq!(latency.next, 7);
    assert!(prepare_fragment(false, &mut latency, &mut main[7..], &mut input, 0).is_none());
    assert_eq!(latency.next, 1);
    for (i, frame) in main.iter().enumerate() {
        assert_eq!(frame[0].is_sign_negative(), i == 13);
    }

    assert!(prepare_fragment(true, &mut latency, &mut main, &mut input, 0).is_none());
    assert_eq!(latency.next, 1);
    assert!(main.iter().flatten().all(|x| x.to_bits() == 0));
}

#[test]
fn each_group_uses_its_planned_total_once_and_its_own_native_stage_offsets() {
    let project = crate::format::parse(
        r#"velto 1
title "Group timing"
tempo 120
meter 4/4
bars 1
track fx "Effects"
  insert keyed 0
  insert first 0
  insert second 0
end
track key "Key"
  insert upstream 73
  send control pre fx:keyed 0
end
plugin_device gate fx keyed vst2 DEADBEEF - on
plugin_device a fx first vst2 DEADBEEF - on
plugin_device b fx second vst2 DEADBEEF - on
finish"#,
    )
    .unwrap();
    // The host writes each group's total at its first slot, leaving the
    // remaining occupied slots at zero. Only the native offset is internal.
    let stages = Schedule::metadata(&[0, 7]);
    for (keyed, chain) in [(13, 18), (390, 395), (171, 176)] {
        let mut plan = project.clone();
        plan.tracks[0].inserts[0].latency_frames = keyed;
        plan.tracks[0].inserts[1].latency_frames = chain;
        let host = Clock::new(plan, &Status::default(), 48_000.);
        let route = host.project.routing().unwrap();
        let (_, slots) = channel_slots(&route);
        let mut compiler = Compiler::new(&host.project, host.rate).unwrap();
        let controls = compiler.track(0, &route).unwrap();
        let fx = Channel::new(
            0,
            &host.project.tracks[0],
            &route,
            &slots,
            None,
            controls.fader,
            controls.midi,
        );
        assert_eq!(fx.inserts[0].align.frames.len(), 73);
        assert_eq!(fx.inserts[0].latency.frames.len(), keyed);
        assert_eq!(fx.inserts[1].arrival, 73 + keyed);
        assert_eq!(fx.inserts[1].latency.frames.len(), chain);
        assert!(fx.inserts[2].latency.frames.is_empty());
        assert_eq!(fx.latency, 73 + keyed + chain);
        assert_eq!(route.latency_frames, fx.latency);
        assert_eq!(route.edges[1][0].delay_frames, keyed + chain);
        assert_eq!(route.edges[1][1].delay_frames, 0);

        let mut clock = StripClock::new(0, 48_000, None);
        clock.advance(route.latency_frames);
        let mut packet = Packet::allocate();
        let arrival = fx.inserts[1].arrival;
        assert_eq!(
            host.fragment(&mut packet, &stages, Some(clock), arrival, 0, 8),
            8
        );
        let contexts = &packet.block.contexts;
        assert_eq!(contexts[0].project, chain as i64);
        assert_eq!(contexts[1].project, chain as i64 - 7);
    }
}
