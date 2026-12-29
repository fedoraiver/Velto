//! Pure transport metadata, also available to tests without a processor.
use super::{
    abi::Time,
    shared::{FRAMES, Packet},
};

impl Time {
    pub(super) fn at(
        packet: &Packet,
        stage: usize,
        rate: u32,
        first: usize,
        changed: bool,
    ) -> Option<Self> {
        let block = &packet.block;
        let ctx = *block.contexts.get(stage)?;
        let ramp = &packet.ramps[stage];
        if rate == 0
            || block.frames as usize > FRAMES
            || first >= block.frames as usize
            || ctx.project < 0
            || ctx.playing > 1
            || (ctx.playing != 0 && !ramp.is_valid())
            || block.cycling > 1
            || !ctx.quarter.is_finite()
            || !(0. ..=ctx.quarter).contains(&ctx.bar)
            || !ctx.tempo.is_finite()
            || ctx.tempo <= 0.
            || !(1..=i32::MAX as u32).contains(&ctx.numerator)
            || !(1..=i32::MAX as u32).contains(&ctx.denominator)
            || (block.cycling != 0
                && !(block.cycle_start >= 0.
                    && block.cycle_end.is_finite()
                    && block.cycle_end > block.cycle_start))
        {
            return None;
        }
        let offset = if ctx.playing == 1 { first } else { 0 };
        let sample = ctx.project.checked_add(offset as i64)?;
        let rate = f64::from(rate);
        // The first frame may have snapped to a rounded map boundary. Resolve
        // later splits from absolute time to avoid carrying that rounding error.
        let (quarter, tempo, bar) = if offset == 0 {
            (ctx.quarter, ctx.tempo, ctx.bar)
        } else {
            let quarter = ramp.quarter_at_frame(sample as u64, rate, ctx.bar, ctx.denominator);
            let tempo = ramp.tempo_at_quarter(quarter);
            let length = 4. * f64::from(ctx.numerator) / f64::from(ctx.denominator);
            let bar = ctx.bar + ((quarter - ctx.bar) / length).floor() * length;
            if !quarter.is_finite()
                || quarter < ctx.quarter
                || !tempo.is_finite()
                || tempo <= 0.
                || !bar.is_finite()
            {
                return None;
            }
            (quarter, tempo, bar)
        };
        // Transport changed, playing, cycling. Valid PPQ, tempo, bar, optional
        // cycle and meter. No wall clock, SMPTE or external MIDI clock.
        let flags = i32::from(changed)
            | ((ctx.playing as i32) << 1)
            | if block.cycling != 0 { 4 | (1 << 12) } else { 0 }
            | (1 << 9)
            | (1 << 10)
            | (1 << 11)
            | (1 << 13);
        Some(Self {
            sample: sample as f64,
            rate,
            quarter,
            tempo,
            bar,
            cycle_start: block.cycle_start,
            cycle_end: block.cycle_end,
            numerator: ctx.numerator as i32,
            denominator: ctx.denominator as i32,
            flags,
            ..Default::default()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::host::shared::Context;

    #[test]
    fn automation_split_clocks_match_absolute_project_frames() {
        let p = crate::format::parse(
            "velto 1\ntitle \"Clock\"\ntempo 93\nmeter 6/8\nbars 5\n\
             tempo_point up 3:1 237 linear\ntempo_point down 4:1 51 linear\n\
             tempo_point step 5:1 132 step\ntrack t \"T\"\nend\nfinish",
        )
        .unwrap();
        let mut packet = Packet::allocate();
        packet.block.frames = FRAMES as u32;
        packet.block.cycling = 1;
        packet.block.cycle_start = 1.;
        packet.block.cycle_end = 15.;
        let rate = 44100.;
        // Cross an ordinary bar line, then start exactly on rounded tempo
        // points. The falling ramp and the two constant segments follow.
        for start in [
            p.frame_at(6., rate) - 62,
            p.frame_at(12., rate),
            p.frame_at(18., rate),
            p.frame_at(24., rate),
        ] {
            let beat = p.beat_at_frame(start, rate);
            let (bar, _) = p.bar_position(beat);
            packet.block.contexts[1] = Context {
                project: start as i64,
                playing: 1,
                quarter: p.quarter_at(beat),
                tempo: p.tempo_at(beat),
                bar: p.quarter_at(p.bar_start(bar)),
                numerator: 6,
                denominator: 8,
                ..Default::default()
            };
            packet.ramps[1] = p.ramp_at_frame(start, rate);
            for offset in [0, 1, 61, 62, 63, FRAMES - 1] {
                let time = Time::at(&packet, 1, rate as u32, offset, offset == 0).unwrap();
                let frame = start + offset as u64;
                let beat = p.beat_at_frame(frame, rate);
                let (bar, _) = p.bar_position(beat);
                assert_eq!(time.sample, frame as f64);
                assert!((time.quarter - p.quarter_at(beat)).abs() < 1e-12);
                assert!((time.tempo - p.tempo_at(beat)).abs() < 1e-10);
                assert_eq!(time.bar, p.quarter_at(p.bar_start(bar)));
                assert_eq!((time.numerator, time.denominator), (6, 8));
                assert_eq!((time.cycle_start, time.cycle_end), (1., 15.));
                assert_eq!(time.flags & 7, 6 | i32::from(offset == 0));
            }
        }
    }

    #[test]
    fn stopped_clock_is_pinned_and_invalid_split_metadata_is_rejected() {
        let mut packet = Packet::allocate();
        packet.block.frames = 32;
        packet.block.contexts[0] = Context {
            project: 48000,
            quarter: 2.,
            tempo: 120.,
            numerator: 4,
            denominator: 4,
            ..Default::default()
        };
        let time = Time::at(&packet, 0, 48000, 31, false).unwrap();
        assert_eq!((time.sample, time.quarter, time.tempo), (48000., 2., 120.));
        assert_eq!(time.flags & 7, 0);
        assert!(Time::at(&packet, 0, 48000, 32, false).is_none());
        assert!(Time::at(&packet, 0, 0, 1, false).is_none());
        packet.block.contexts[0].playing = 1;
        // A cleared packet has no valid tempo segment for advancing time.
        assert!(Time::at(&packet, 0, 48000, 1, false).is_none());
    }
}
