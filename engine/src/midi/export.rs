use super::{PPQ, controls::Kind, event, time_map};
use crate::model::{
    Project,
    curves::{Interpolation, MAX_POINTS, Target},
};
use midly::{
    Format, Header, MetaMessage as Meta, MidiMessage, Smf, Timing,
    TrackEventKind::{Meta as Metadata, Midi},
};

pub(super) fn encode(project: &Project) -> Result<Smf<'_>, String> {
    let mut smf = Smf::new(Header::new(Format::Parallel, Timing::Metrical(PPQ.into())));
    let tick = |beat| (project.quarter_at(beat) * f64::from(PPQ)).round() as u32;
    let end = tick(project.beats());
    smf.tracks.push(time_map::conductor(project, end));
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
        let dynamic = project
            .curves
            .instances
            .iter()
            .any(|i| i.target == velocity);
        for c in &track.clips {
            for n in &c.notes {
                let start = c.start + n.start;
                let on = tick(start).min(end - 1);
                let off = tick(start + n.length).clamp(on + 1, end);
                let key = n.midi.into();
                let vel = if dynamic {
                    project.note_velocity(track, c, n)
                } else {
                    n.velocity
                }
                .into();
                events.push((on, 2, 0, channel, MidiMessage::NoteOn { key, vel }));
                events.push((
                    off,
                    0,
                    0,
                    channel,
                    MidiMessage::NoteOff { key, vel: 0.into() },
                ));
            }
        }
        let mut instances: Vec<_> = project
            .curves
            .instances
            .iter()
            .filter(|inst| Target::parse(&inst.target).is_some_and(|t| t.track() == track.id))
            .collect();
        instances.sort_by(|a, b| a.target.cmp(&b.target).then(a.start.total_cmp(&b.start)));
        for (idx, inst) in instances.iter().enumerate() {
            let target = project.curve_target(&inst.target)?;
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
            let source = project
                .curves
                .source(&inst.source)
                .ok_or("Missing MIDI curve source.")?;
            let next = instances.get(idx + 1).filter(|i| i.target == inst.target);
            let mut push = |at, order, value| -> Result<(), String> {
                control_count += 1;
                if control_count > MAX_POINTS {
                    return Err("MIDI export exceeds 20,000 control events.".into());
                }
                events.push((at, 1, order, (channel - 1).into(), kind.message(value)));
                Ok(())
            };
            for (k, (_, beat, value)) in inst.native_points(source).enumerate() {
                if next.is_some_and(|i| i.contains(beat)) {
                    continue;
                }
                let point = &source.points[k];
                let at = tick(beat);
                let mut order = u32::MAX;
                if let Some(seq) = &point.midi {
                    for &(prev, y) in &seq.before {
                        push(at, prev, inst.transform.native(y, domain))?;
                    }
                    order = seq.order;
                }
                push(at, order, value)?;
                if !domain.stepped
                    && point.curve != Interpolation::Hold
                    && let Some(right) = source.points.get(k + 1)
                {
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
                        if let Some(value) = inst.at(source, beat)
                            && value != last
                        {
                            push(t, u32::MAX, value)?;
                            last = value;
                        }
                    }
                }
            }
        }
        // Release old notes, establish controller state, then attack new notes.
        events.sort_by_key(|&(tick, phase, order, ..)| (tick, phase, order));
        let mut lane = vec![event(0, Metadata(Meta::TrackName(track.name.as_bytes())))];
        let mut last = 0;
        for (tick, _, _, channel, message) in events {
            lane.push(event(tick - last, Midi { channel, message }));
            last = tick;
        }
        lane.push(event(end - last, Metadata(Meta::EndOfTrack)));
        smf.tracks.push(lane);
    }
    Ok(smf)
}
