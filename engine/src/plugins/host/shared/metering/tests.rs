//! Counter inputs only. No device, processor, mapping or wall clock is needed.
use super::*;
use std::time::Duration;

#[test]
fn rack_meter_separates_queue_wait_and_each_stage_without_resampling() {
    let mut packet = PacketTimings::default();
    let meter = RackMeter::default();
    assert!(meter.read(7, 3).is_none());
    for (wait, first, second) in [(20_000, 4_000, 8_000), (50_000, 5_000, 2_000)] {
        packet.reset(wait);
        packet.push(Duration::from_nanos(first));
        packet.push(Duration::from_nanos(second));
        meter.record(7, 48, packet.values());
    }
    for _ in 0..3 {
        let snapshot = meter.read(7, 3).unwrap();
        let first = snapshot.processing(1, 48_000).unwrap();
        assert_eq!(first["frames"], 96);
        assert_eq!(first["calls"], 2);
        assert_eq!(first["wall_ns"], 9_000);
        assert_eq!(first["peak_wall_ns"], 5_000);
        assert_eq!(first["wall_over_audio"], 0.0045);
        assert!(first["cpu_time_ns"].is_null());
        let second = snapshot.processing(2, 48_000).unwrap();
        assert_eq!(second["peak_wall_ns"], 8_000);
        assert_eq!(second["last_wall_ns"], 2_000);
        assert_eq!(snapshot.queue_wait().unwrap()["total_ns"], 70_000);
        assert!(snapshot.processing(3, 48_000).is_none());
    }
}

#[test]
fn rack_meter_rejects_other_generations_invalid_width_and_interrupted_publication() {
    let meter = RackMeter::default();
    let mut packet = PacketTimings::default();
    packet.reset(10);
    for _ in 0..STAGES {
        packet.push(Duration::from_nanos(4));
    }
    meter.record(1, 128, packet.values());
    packet.push(Duration::from_nanos(5));
    assert!(packet.values().is_empty());
    meter.record(1, 128, packet.values());
    meter.record(1, 128, &[10, 12]);
    meter.record(2, 128, &[20; STAGES + 1]);
    assert!(meter.read(2, STAGES + 1).is_none());
    assert!(meter.read(1, 2).is_none());
    assert_eq!(meter.read(1, STAGES + 1).unwrap().calls, 1);
    meter.sequence.store(3, Release);
    assert!(meter.read(1, STAGES + 1).is_none());
}

#[test]
fn rack_meter_exhaustion_never_wraps_or_charges_invalid_wait_to_processing() {
    assert_eq!(queue_ns(100, 102, 10_000_000), 200);
    for bad in [(1, 2, 0), (0, 2, 3), (4, 3, 10), (1, u64::MAX, 1)] {
        assert_eq!(queue_ns(bad.0, bad.1, bad.2), UNKNOWN);
    }
    let meter = RackMeter::default();
    meter.record(3, 1, &[UNKNOWN, u64::MAX - 4, 0]);
    meter.record(3, 1, &[5, 10, 14]);
    let snapshot = meter.read(3, 3).unwrap();
    assert!(snapshot.queue_wait().is_none());
    assert!(snapshot.processing(1, 48_000).is_none());
    assert_eq!(snapshot.processing(2, 48_000).unwrap()["wall_ns"], 14);
    meter.frames.store(u64::MAX - 1, Relaxed);
    meter.record(3, 2, &[0, 1, 2]);
    assert!(meter.read(3, 3).is_none());
    meter.sequence.store(u64::MAX - 1, Relaxed);
    meter.record(3, 1, &[0, 1, 2]);
    meter.record(3, 1, &[0, 1, 2]);
    assert_eq!(meter.sequence.load(Relaxed), u64::MAX);
    assert!(meter.read(3, 3).is_none());
}

#[test]
fn rack_meter_readers_only_observe_complete_packets_under_contention() {
    let meter = RackMeter::default();
    std::thread::scope(|scope| {
        scope.spawn(|| {
            for _ in 0..4096 {
                meter.record(9, 7, &[11, 3, 5]);
            }
        });
        for _ in 0..4096 {
            if let Some(s) = meter.read(9, 3) {
                assert_eq!(s.frames, s.calls * 7);
                assert_eq!(s.values[0].total, s.calls * 11);
                assert_eq!(s.values[1].total, s.calls * 3);
                assert_eq!(s.values[2].total, s.calls * 5);
            }
        }
    });
    assert_eq!(meter.read(9, 3).unwrap().calls, 4096);
}
