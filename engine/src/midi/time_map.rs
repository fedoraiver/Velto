use super::{Meta, Metadata, PPQ, TrackEvent, event};
use crate::model::{
    Project,
    time_map::{Curve, Grouping},
};

// SMF has one regular click interval. Keep irregular groups and independent
// accents in a versioned sequencer-specific message at the same tick.
pub(super) const GROUP_TAG: &[u8] = b"\x7dVeltoGroups\x01";

pub(super) fn conductor<'a>(
    p: &'a Project,
    end: u32,
    arena: &'a midly::Arena,
) -> Vec<TrackEvent<'a>> {
    let ppq = f64::from(PPQ);
    let tick = |q: f64| (q * ppq).round() as u32;
    let tempo = |micros: f64| Meta::Tempo((micros.round() as u32).into());
    let mut events = Vec::new();
    let mut signature = |at, (n, d): (u32, u32), grouping: &Grouping| {
        let accents = grouping.accent_lengths();
        let unit = (96 / d) as u8;
        let clocks = accents
            .first()
            .filter(|v| accents.iter().all(|x| x == *v))
            .and_then(|v| unit.checked_mul(*v))
            .unwrap_or(unit);
        events.push((at, Meta::TimeSignature(n as u8, d.ilog2() as u8, clocks, 8)));
        if !grouping.groups.is_empty() || !grouping.accents.is_empty() {
            let mut data = GROUP_TAG.to_vec();
            data.push(grouping.groups.len() as u8);
            data.extend_from_slice(&grouping.groups);
            data.extend_from_slice(&grouping.accents);
            events.push((at, Meta::SequencerSpecific(arena.add(&data))));
        }
    };
    signature(0, p.meter, &p.time_map.initial_grouping);
    for point in &p.time_map.meters {
        signature(tick(point.quarter), point.meter, &point.grouping);
    }

    // SMF only supports tempo steps. Use the exact elapsed time per slice,
    // limiting subdivisions even on the longest supported project.
    let remaining = 16_384usize.saturating_sub(p.time_map.meters.len() + p.time_map.tempos.len());
    let stride = end
        .div_ceil(remaining.max(1) as u32)
        .max(u32::from(PPQ) / 16);
    let mut from = 0;
    let mut bpm = p.tempo;
    let seconds = |at: u32| p.seconds_at(p.beat_at_quarter(f64::from(at) / ppq));
    for point in &p.time_map.tempos {
        let to = tick(point.quarter);
        if point.curve == Curve::Linear && point.tempo != bpm {
            let mut start = seconds(from);
            while from < to {
                let next = (from + stride).min(to);
                let stop = seconds(next);
                let micros = (stop - start) * 1e6 * ppq / f64::from(next - from);
                events.push((from, tempo(micros)));
                from = next;
                start = stop;
            }
        } else if from < to {
            events.push((from, tempo(60_000_000. / bpm)));
        }
        from = to;
        bpm = point.tempo;
    }
    events.push((from, tempo(60_000_000. / bpm)));
    events.sort_by_key(|e| e.0);
    let mut lane = vec![event(0, Metadata(Meta::TrackName(p.title.as_bytes())))];
    let mut last = 0;
    for (at, meta) in events {
        lane.push(event(at - last, Metadata(meta)));
        last = at;
    }
    lane.push(event(end - last, Metadata(Meta::EndOfTrack)));
    lane
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conductor_messages_follow_quarter_notes_and_integrated_ramp_duration() {
        let p = crate::format::parse("velto 1\ntitle \"Map\"\ntempo 120\nmeter 4/4\nbars 3\nmeter_point m 2 6/8\ntempo_point t 3:1 180 linear\ntrack keys \"Keys\"\nend\nfinish").unwrap();
        let mut at = 0;
        let mut micros = 0;
        let mut elapsed = 0.;
        let mut meters = Vec::new();
        for msg in conductor(&p, 4800, &midly::Arena::new()) {
            let delta = msg.delta.as_int();
            at += delta;
            elapsed += f64::from(delta) / f64::from(PPQ) * f64::from(micros) / 1e6;
            match msg.kind {
                Metadata(Meta::Tempo(us)) => micros = us.as_int(),
                Metadata(Meta::TimeSignature(n, d, _, _)) => meters.push((at, n, d)),
                _ => (),
            }
        }
        assert_eq!(meters, [(0, 4, 2), (1920, 6, 3)]);
        assert_eq!(at, 4800);
        assert!((elapsed - p.seconds_at(p.beats())).abs() < 0.00001);
    }
}
