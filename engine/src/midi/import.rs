use super::{
    MAX_BYTES, TickNote,
    controls::{Control, Controls},
    name,
};
use crate::{
    edit::{quoted, write_curves},
    format::MAX_NOTES,
    model::{
        Project,
        curves::MAX_POINTS,
        time_map::{Curve, Grouping},
    },
};
use midly::{
    Format, MetaMessage as Meta, MidiMessage, Timing,
    TrackEventKind::{Meta as Metadata, Midi},
};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    fmt::Write,
};

#[derive(Default)]
struct Lane {
    name: String,
    channel: u8,
    notes: Vec<TickNote>,
    controls: Vec<(u64, u32, Control)>,
}

pub(super) struct FileData {
    map: Project,
    ppq: u64,
    lanes: Vec<Lane>,
}

// Resolve the conductor only after reading all tracks. MIDI ticks always
// count quarters, while the denominator sets the width of a Velto beat.
fn map(
    title: String,
    ppq: u64,
    end: u64,
    mut meters: BTreeMap<u64, ((u32, u32), u8)>,
    mut groupings: BTreeMap<u64, Grouping>,
    mut tempos: BTreeMap<u64, u32>,
) -> Result<Project, String> {
    let bpm = |us| 60_000_000. / f64::from(us);
    let mut grouping = |tick, (n, d): (u32, u32), clocks: u8| -> Result<Grouping, String> {
        if let Some(grouping) = groupings.remove(&tick) {
            grouping.validate(n)?;
            return Ok(grouping);
        }
        let unit = 96 / d;
        let width = u32::from(clocks) / unit;
        let mut grouping = Grouping::default();
        if width > 1 && width * unit == u32::from(clocks) && n.is_multiple_of(width) {
            grouping.groups = vec![width as u8; (n / width) as usize];
        }
        Ok(grouping)
    };
    let (initial, clocks) = meters.remove(&0).unwrap_or(((4, 4), 24));
    let mut p = Project {
        title,
        id: String::new(),
        id_persisted: false,
        bars: 4096,
        tempo: bpm(tempos.remove(&0).unwrap_or(500_000)),
        meter: initial,
        time_map: Default::default(),
        track_groups: Vec::new(),
        instrument_parts: Vec::new(),
        mix_snapshots: Vec::new(),
        parameter_macros: Vec::new(),
        modulation: Default::default(),
        vcas: Vec::new(),
        curves: Default::default(),
        media: Default::default(),
        sections: vec![],
        tracks: vec![],
    };
    p.time_map.initial_grouping = grouping(0, initial, clocks)?;
    let (mut first, mut start, mut meter) = (1, 0, p.meter);
    for (tick, (next, clocks)) in meters {
        let next_grouping = grouping(tick, next, clocks)?;
        if next == meter && &next_grouping == p.grouping_at(p.bar_start(first as u32)) {
            continue;
        }
        let units = (tick - start) * u64::from(meter.1);
        let width = ppq * 4 * u64::from(meter.0);
        if units % width != 0 {
            return Err("MIDI meter changes must be on bar boundaries.".into());
        }
        first += units / width;
        if first > 4096 {
            return Err("MIDI arrangement exceeds 4096 bars.".into());
        }
        p.push_grouped_meter(format!("meter{first}"), first as u32, next, next_grouping)?;
        start = tick;
        meter = next;
    }
    if !groupings.is_empty() {
        return Err("Velto group metadata requires a matching MIDI time signature.".into());
    }
    let bars = first - 1
        + ((end - start) * u64::from(meter.1))
            .div_ceil(ppq * 4 * u64::from(meter.0))
            .max(1);
    if bars > 4096 {
        return Err("MIDI arrangement exceeds 4096 bars.".into());
    }
    p.bars = bars as u32;
    for (tick, us) in tempos {
        if p.time_map.tempos.len() + p.time_map.meters.len() >= 16_384 {
            return Err("MIDI exceeds 16,384 time map changes.".into());
        }
        p.push_tempo(
            format!("tempo{tick}"),
            p.beat_at_quarter(tick as f64 / ppq as f64),
            bpm(us),
            Curve::Step,
        )?;
    }
    Ok(p)
}

impl FileData {
    pub(super) fn read(bytes: &[u8]) -> Result<Self, String> {
        let (header, tracks) = midly::parse(bytes).map_err(|e| e.to_string())?;
        let declared = tracks.size_hint().0;
        if !(1..=1025).contains(&declared)
            || header.format == Format::Sequential
            || (header.format == Format::SingleTrack && declared != 1)
        {
            return Err("Use MIDI format 0 or 1 with at most 1025 tracks.".into());
        }
        let ppq = match header.timing {
            Timing::Metrical(q) if q.as_int() != 0 => u64::from(q.as_int()),
            _ => return Err("MIDI input requires metrical timing with positive PPQ.".into()),
        };
        let mut title = String::from("MIDI import");
        let (mut tempos, mut meters) = (BTreeMap::new(), BTreeMap::new());
        let mut groupings = BTreeMap::new();
        let mut lanes = Vec::new();
        let mut end = 0;
        let (mut track_count, mut events, mut note_count, mut controls) = (0, 0, 0, 0);
        for track in tracks {
            track_count += 1;
            if track_count > declared {
                return Err("MIDI track count does not match its header.".into());
            }
            let mut tick = 0_u64;
            let mut track_name = None;
            let mut ended = false;
            let mut active = BTreeMap::<(u8, u8), VecDeque<(u64, u8)>>::new();
            let mut channels = BTreeMap::<u8, Lane>::new();
            for e in track.map_err(|e| e.to_string())? {
                if ended {
                    return Err("Unexpected data after a MIDI track end.".into());
                }
                events += 1;
                if events > 500_000 {
                    return Err("MIDI file exceeds 500,000 events.".into());
                }
                let e = e.map_err(|e| e.to_string())?;
                tick += u64::from(e.delta.as_int());
                match e.kind {
                    Metadata(Meta::TrackName(s)) => track_name = name(s),
                    Metadata(Meta::EndOfTrack) => ended = true,
                    Metadata(Meta::Tempo(t)) => {
                        let value = t.as_int();
                        if !(150_000..=3_000_000).contains(&value) {
                            return Err("MIDI tempo must be 20 to 400 BPM.".into());
                        }
                        tempos.insert(tick, value);
                    }
                    Metadata(Meta::TimeSignature(n, d, clocks, _)) => {
                        if !(1..=32).contains(&n) || d > 4 {
                            return Err("Unsupported MIDI time signature.".into());
                        }
                        meters.insert(tick, ((n.into(), 1 << d), clocks));
                    }
                    Metadata(Meta::SequencerSpecific(data))
                        if data.starts_with(super::time_map::GROUP_TAG) =>
                    {
                        let (&count, lengths) = data[super::time_map::GROUP_TAG.len()..]
                            .split_first()
                            .ok_or("Missing MIDI group count.")?;
                        if count > 32
                            || lengths.len() < count as usize
                            || lengths.len() - count as usize > 32
                        {
                            return Err("Invalid MIDI group count.".into());
                        }
                        let (groups, accents) = lengths.split_at(count as usize);
                        let value = Grouping {
                            groups: groups.to_vec(),
                            accents: accents.to_vec(),
                        };
                        if groupings.insert(tick, value).is_some() || groupings.len() > 4096 {
                            return Err("Use one MIDI group message per bar.".into());
                        }
                    }
                    Midi { channel, message } => {
                        let channel = channel.as_int() + 1;
                        match message {
                            MidiMessage::NoteOn { key, vel } if vel.as_int() > 0 => {
                                note_count += 1;
                                if note_count > MAX_NOTES {
                                    return Err("MIDI file exceeds 100,000 notes.".into());
                                }
                                active
                                    .entry((channel, key.as_int()))
                                    .or_default()
                                    .push_back((tick, vel.as_int()));
                            }
                            MidiMessage::NoteOff { key, .. } | MidiMessage::NoteOn { key, .. } => {
                                let key = key.as_int();
                                if let Some((start, velocity)) = active
                                    .get_mut(&(channel, key))
                                    .and_then(VecDeque::pop_front)
                                {
                                    let stop = tick.max(start + 1);
                                    end = end.max(stop);
                                    channels.entry(channel).or_default().notes.push(TickNote {
                                        start,
                                        end: stop,
                                        key,
                                        velocity,
                                    });
                                }
                            }
                            _ => {
                                if let Some(control) = Control::decode(channel, message) {
                                    controls += 1;
                                    if controls > MAX_POINTS {
                                        return Err("MIDI exceeds 20,000 controls.".into());
                                    }
                                    channels
                                        .entry(channel)
                                        .or_default()
                                        .controls
                                        .push((tick, events, control));
                                }
                            }
                        }
                    }
                    _ => (),
                }
            }
            if !ended || active.values().any(|q| !q.is_empty()) {
                return Err("Incomplete MIDI track or unterminated notes.".into());
            }
            end = end.max(tick);
            if track_count == 1
                && let Some(name) = &track_name
            {
                title = name.clone();
            }
            let base = track_name.unwrap_or_else(|| format!("Track {track_count}"));
            let multi = channels.len() > 1;
            for (channel, mut lane) in channels {
                if lanes.len() >= 1024 {
                    return Err("MIDI exceeds 1024 track/channel pairs.".into());
                }
                lane.channel = channel;
                lane.name = if multi {
                    format!("{base} (ch {channel})")
                } else {
                    base.clone()
                };
                lane.notes.sort_by_key(|n| n.start);
                // A first value at the final tick still needs a nonempty
                // interval. Releases on an existing lane need no extra bar.
                let mut seen = BTreeSet::new();
                for &(at, _, control) in &lane.controls {
                    if seen.insert(control.kind) {
                        end = end.max(at + 1);
                    }
                }
                lanes.push(lane);
            }
        }
        if track_count != declared {
            return Err("MIDI track count does not match its header.".into());
        }
        let map = map(title, ppq, end, meters, groupings, tempos)?;
        Ok(Self { map, ppq, lanes })
    }

    pub(super) fn arrangement(
        self,
        patterns: &std::collections::HashSet<String>,
        reserved: &std::collections::HashSet<String>,
    ) -> Result<String, String> {
        if self.lanes.iter().all(|l| l.notes.is_empty()) {
            return Err("No complete MIDI notes. Use import_midi_controls to add controls to an existing track.".into());
        }
        let p = &self.map;
        let beat = |tick: u64| p.beat_at_quarter(tick as f64 / self.ppq as f64);
        let mut text = format!(
            "velto 1\ntitle {}\ntempo {}\nmeter {}/{}{}\nbars {}\n",
            quoted(&p.title),
            p.tempo,
            p.meter.0,
            p.meter.1,
            p.time_map.initial_grouping,
            p.bars
        );
        for m in &p.time_map.meters {
            writeln!(
                text,
                "meter_point {} {} {}/{}{}",
                m.id, m.bar, m.meter.0, m.meter.1, m.grouping
            )
            .unwrap();
        }
        for t in &p.time_map.tempos {
            let (bar, pos) = p.bar_position(t.beat);
            writeln!(text, "tempo_point {} {bar}:{pos} {} step", t.id, t.tempo).unwrap();
        }
        let mut controls = Controls::default();
        let width = f64::from(p.meter.0);
        let mut ids = (0..)
            .map(|n| format!("p{n}"))
            .filter(|id| !patterns.contains(id));
        for (i, lane) in self.lanes.into_iter().enumerate() {
            let pattern = ids.next().unwrap();
            let track = format!("t{i}");
            writeln!(
                text,
                "\ntrack {track} {}\n  midi_channel {}\n  sound triangle\n  clip part 1:1 {pattern}\nend\npattern {pattern} beats {}",
                quoted(&lane.name), lane.channel, p.beats()
            ).unwrap();
            for n in lane.notes {
                // Pattern positions use the header numerator, even across meter changes.
                let start = beat(n.start);
                let bar = (start / width).floor() as u32 + 1;
                writeln!(
                    text,
                    "  note {bar}:{} {} {} {}",
                    1. + start % width,
                    n.key,
                    beat(n.end) - start,
                    n.velocity
                )
                .unwrap();
            }
            text.push_str("end\n");
            for (tick, order, control) in lane.controls {
                controls.push(&track, control, beat(tick), p.beats(), order);
            }
        }
        write_curves(&mut text, &controls.curves(&p.curves, reserved)?);
        text.push_str("finish\n");
        if text.len() > MAX_BYTES {
            return Err("Converted MIDI project exceeds 4 MiB.".into());
        }
        Ok(text)
    }

    pub(super) fn controls(
        self,
        project: &Project,
        track: &str,
        beat: f64,
        from: f64,
        channel: Option<u8>,
    ) -> Result<Controls, String> {
        if !project.tracks.iter().any(|t| t.id == track)
            || !(0.0..project.beats()).contains(&beat)
            || !(0.0..self.map.beats()).contains(&from)
            || channel.is_some_and(|c| !(1..=16).contains(&c))
        {
            return Err(
                "Choose a track, a beat inside each project and a channel from 1 to 16.".into(),
            );
        }
        let offset = self.map.quarter_at(from);
        let origin = project.quarter_at(beat);
        let end = project
            .beat_at_quarter(origin + self.map.quarter_at(self.map.beats()) - offset)
            .min(project.beats());
        let mut controls = Controls::default();
        let mut state = BTreeMap::new();
        let mut events: Vec<_> = self.lanes.into_iter().flat_map(|l| l.controls).collect();
        events.sort_by_key(|e| (e.0, e.1));
        for (tick, order, control) in events {
            if channel.is_some_and(|ch| control.channel != ch) {
                continue;
            }
            let q = tick as f64 / self.ppq as f64;
            let key = (control.channel, control.kind);
            if q < offset {
                state.insert(key, (order, control));
            } else if q == offset {
                state.remove(&key);
                controls.push(track, control, beat, end, order);
            } else {
                let at = project.beat_at_quarter(origin + (q - offset));
                if at <= end {
                    controls.push(track, control, at, end, order);
                }
            }
        }
        for (order, control) in state.into_values() {
            controls.push(track, control, beat, end, order);
        }
        Ok(controls)
    }
}
