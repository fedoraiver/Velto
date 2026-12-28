use super::{PPQ, controls::Kind, event, time_map};
use crate::model::{
    BeatRange, Project,
    curves::{Interpolation, MAX_POINTS, Target},
};
use midly::{
    Format, Header, MetaMessage as Meta, MidiMessage, Smf, Timing,
    TrackEventKind::{Meta as Metadata, Midi},
};

pub(super) fn encode<'a>(project: &'a Project, arena: &'a midly::Arena) -> Result<Smf<'a>, String> {
    let mut smf = Smf::new(Header::new(Format::Parallel, Timing::Metrical(PPQ.into())));
    let tick = |beat| (project.quarter_at(beat) * f64::from(PPQ)).round() as u32;
    let end = tick(project.beats());
    smf.tracks.push(time_map::conductor(project, end, arena));
    let lanes = project.curves.prepare_lanes()?;
    let mut control_count = 0;
    let mut samples = 0;
    for (i, track) in project.tracks.iter().enumerate() {
        let mut events = Vec::new();
        let index = (i % 15) as u8;
        let channel = track
            .midi_channel
            .map_or(index + u8::from(index >= 9), |c| c - 1)
            .into();
        let velocity = format!("track:{}:velocity", track.id);
        let velocities = lanes.get(velocity.as_str());
        for c in &track.clips {
            for n in &c.notes {
                let start = c.start + n.start;
                let on = tick(start).min(end - 1);
                let off = tick(start + n.length).clamp(on + 1, end);
                let key = n.midi.into();
                let vel = velocities
                    .and_then(|lane| lane.at_for_note(start, &n.id))
                    .map_or(n.velocity, |value| value as u8)
                    .into();
                events.push((on, 2, channel, MidiMessage::NoteOn { key, vel }));
                events.push((off, 0, channel, MidiMessage::NoteOff { key, vel: 0.into() }));
            }
        }
        let mut controls = Vec::new();
        for (&address, lane) in &lanes {
            let target = project.curve_target(address)?;
            if target.track() != track.id {
                continue;
            }
            let (channel, kind) = match target {
                Target::Cc {
                    channel,
                    controller,
                    ..
                } => (channel, Kind::Cc(controller)),
                Target::PitchBend { channel, .. } => (channel, Kind::Bend),
                Target::ChannelPressure { channel, .. } => (channel, Kind::Pressure),
                _ => continue,
            };
            let domain = target.domain();
            // MIDI 1 channel messages must not spread one note's expression to a chord.
            let mut placements = lane.global().peekable();
            while let Some((inst, source)) = placements.next() {
                let next = placements.peek().map(|(i, _)| *i);
                let mut push = |beat: f64, order, value| -> Result<(), String> {
                    control_count += 1;
                    if control_count > MAX_POINTS {
                        return Err("MIDI export exceeds 20,000 control events.".into());
                    }
                    controls.push((beat, order, (channel - 1).into(), kind.message(value)));
                    Ok(())
                };
                for (k, (_, beat, value)) in inst.native_points(source).enumerate() {
                    if next.is_some_and(|i| i.contains(beat)) {
                        continue;
                    }
                    let point = &source.points[k];
                    let mut order = u32::MAX;
                    if let Some(seq) = &point.midi {
                        for &(prev, y) in &seq.before {
                            push(beat, prev, inst.transform.native(y, domain))?;
                        }
                        order = seq.order;
                    }
                    push(beat, order, value)?;
                    if !domain.stepped
                        && point.curve != Interpolation::Hold
                        && let Some(right) = source.points.get(k + 1)
                    {
                        let at = tick(beat);
                        let until = tick(inst.project_beat(source, right.beat));
                        let mut last = value;
                        // MIDI carries discrete changes. Keep exact knots, and
                        // sample continuous segments at 32 steps per quarter.
                        for t in (at + 15..until).step_by(15) {
                            samples += 1;
                            if samples > 500_000 {
                                return Err("MIDI export exceeds 500,000 curve samples.".into());
                            }
                            let beat = project.beat_at_quarter(f64::from(t) / f64::from(PPQ));
                            if let Some(value) = inst.at_effective(source, beat)
                                && value != last
                            {
                                push(beat, u32::MAX, value)?;
                                last = value;
                            }
                        }
                    }
                }
            }
        }
        // Wire order only breaks ties at the same project beat. Distinct beats
        // can round to one tick after stretching or repeating a curve.
        controls.sort_by(|a, b| a.0.total_cmp(&b.0));
        for group in controls.chunk_by_mut(|a, b| BeatRange::same_beat(a.0, b.0)) {
            group.sort_by_key(|c| c.1);
        }
        events.extend(
            controls
                .into_iter()
                .map(|(beat, _, channel, message)| (tick(beat), 1, channel, message)),
        );
        // Stable sort keeps controller chronology between releases and attacks.
        events.sort_by_key(|&(tick, phase, ..)| (tick, phase));
        let mut lane = vec![event(0, Metadata(Meta::TrackName(track.name.as_bytes())))];
        let mut last = 0;
        for (tick, _, channel, message) in events {
            lane.push(event(tick - last, Midi { channel, message }));
            last = tick;
        }
        lane.push(event(end - last, Metadata(Meta::EndOfTrack)));
        smf.tracks.push(lane);
    }
    Ok(smf)
}
