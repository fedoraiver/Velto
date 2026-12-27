//! Standard MIDI files exchange musical events. File parsing and writing stay off
//! the device callback, and imports go through the same revision checks as text edits.
use super::{Change, Outcome, Session, invalid, io_error};
use crate::{edit::quoted, format::MAX_NOTES, identity, model::Project};
use midly::{
    Format, Header, MetaMessage as Meta, MidiMessage, Smf, Timing, TrackEvent,
    TrackEventKind::{self, Meta as Metadata, Midi},
};
use std::{
    collections::{BTreeMap, VecDeque},
    fmt::Write,
    fs::File,
    io::Read,
    path::PathBuf,
};
use tempfile::NamedTempFile;

const MAX_BYTES: usize = 4 * 1024 * 1024;
// At the longest legal project length (4096 bars of 32/1), even a single
// delta spanning the entire song still fits into MIDI's 28-bit delta field.
const PPQ: u16 = 480;

impl Session {
    fn midi_path(&self, path: &str) -> Outcome<PathBuf> {
        let path = self.path.parent().unwrap().join(path.trim());
        if !path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("mid") || ext.eq_ignore_ascii_case("midi"))
        {
            return Err(invalid("Expected a .mid or .midi file."));
        }
        Ok(path)
    }

    pub(super) fn import_midi(&mut self, revision: u64, path: &str) -> Outcome<()> {
        self.check(revision)?;
        if let Some(error) = &self.doc.error {
            return Err(invalid(error));
        }
        let path = self.midi_path(path)?;
        if !path.is_file() {
            return Err(invalid("Choose an existing MIDI file."));
        }
        let mut bytes = Vec::new();
        File::open(&path)
            .map_err(io_error)?
            .take(MAX_BYTES as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(io_error)?;
        if bytes.len() > MAX_BYTES {
            return Err(invalid("MIDI file exceeds 4 MiB."));
        }
        let mut source = decode(&bytes).map_err(invalid)?;
        let project = self.project()?;
        if project.id_persisted {
            identity::set(&mut source, &project.id);
        }
        if self.doc.source.contains("\r\n") {
            source = source.replace('\n', "\r\n");
        }
        self.save(source, Change::Edit)?;
        self.state.playing = false;
        self.state.beat = 0.;
        self.state.loop_start = 0.;
        self.state.loop_end = 0.;
        let track = &self.doc.project.as_ref().unwrap().tracks[0];
        self.state.track = Some(track.id.clone());
        self.state.clip = track.clips.first().map(|c| c.id.clone());
        self.update_audio();
        Ok(())
    }

    pub(super) fn export_midi(&self, path: &str) -> Outcome<()> {
        if let Some(error) = &self.doc.error {
            return Err(invalid(error));
        }
        let path = self.midi_path(path)?;
        let mut file = NamedTempFile::new_in(path.parent().unwrap()).map_err(io_error)?;
        encode(self.project()?)
            .write_std(file.as_file_mut())
            .map_err(io_error)?;
        file.as_file().sync_all().map_err(io_error)?;
        file.persist_noclobber(path)
            .map_err(|e| io_error(e.error))?;
        Ok(())
    }
}

fn event(delta: u32, kind: TrackEventKind<'_>) -> TrackEvent<'_> {
    TrackEvent {
        delta: delta.into(),
        kind,
    }
}

fn encode(project: &Project) -> Smf<'_> {
    let mut smf = Smf::new(Header::new(Format::Parallel, Timing::Metrical(PPQ.into())));
    let (numerator, denominator) = project.meter;
    let ticks = f64::from(PPQ) * 4. / f64::from(denominator);
    let end = (project.beats() * ticks).round() as u32;
    let tempo = (60_000_000. / project.tempo).round() as u32;
    smf.tracks.push(vec![
        event(0, Metadata(Meta::TrackName(project.title.as_bytes()))),
        event(0, Metadata(Meta::Tempo(tempo.into()))),
        event(
            0,
            Metadata(Meta::TimeSignature(
                numerator as u8,
                denominator.ilog2() as u8,
                24,
                8,
            )),
        ),
        event(end, Metadata(Meta::EndOfTrack)),
    ]);
    for (i, track) in project.tracks.iter().enumerate() {
        let mut events = Vec::new();
        for c in &track.clips {
            for n in &c.notes {
                let start = c.start + n.start;
                let on = ((start * ticks).round() as u32).min(end - 1);
                let off = (((start + n.length) * ticks).round() as u32).clamp(on + 1, end);
                events.push((on, true, n.midi, n.velocity));
                events.push((off, false, n.midi, 0));
            }
        }
        // Release before retriggering at the same tick. Leave channel 10 for percussion.
        events.sort_by_key(|&(tick, on, ..)| (tick, on));
        let index = (i % 15) as u8;
        let channel = (index + u8::from(index >= 9)).into();
        let mut lane = vec![event(0, Metadata(Meta::TrackName(track.name.as_bytes())))];
        let mut last = 0;
        for (tick, on, key, vel) in events {
            let (key, vel) = (key.into(), vel.into());
            let message = if on {
                MidiMessage::NoteOn { key, vel }
            } else {
                MidiMessage::NoteOff { key, vel }
            };
            lane.push(event(tick - last, Midi { channel, message }));
            last = tick;
        }
        lane.push(event(end - last, Metadata(Meta::EndOfTrack)));
        smf.tracks.push(lane);
    }
    smf
}

struct TickNote {
    start: u64,
    end: u64,
    key: u8,
    velocity: u8,
}

fn name(bytes: &[u8]) -> Option<String> {
    let s: String = String::from_utf8_lossy(bytes)
        .chars()
        .filter(|c| !c.is_control())
        .take(256)
        .collect();
    (!s.trim().is_empty()).then(|| s.trim().to_owned())
}

fn decode(bytes: &[u8]) -> Result<String, String> {
    let (header, tracks) = midly::parse(bytes).map_err(|e| e.to_string())?;
    let declared = tracks.size_hint().0;
    if !(1..=1025).contains(&declared)
        || header.format == Format::Sequential
        || (header.format == Format::SingleTrack && declared != 1)
    {
        return Err("Use MIDI format 0 or 1 with at most 1024 note tracks.".into());
    }
    let ppq = match header.timing {
        Timing::Metrical(q) if q.as_int() != 0 => u64::from(q.as_int()),
        _ => return Err("MIDI input requires metrical timing with positive PPQ.".into()),
    };
    let mut title = String::from("MIDI import");
    let mut tempo = None;
    let mut meter = None;
    let mut lanes = Vec::new();
    let mut end = 0;
    let (mut track_count, mut events, mut note_count) = (0, 0, 0);
    // Stream each track instead of allocating an event object for every message.
    for track in tracks {
        track_count += 1;
        if track_count > declared {
            return Err("MIDI track count does not match its header.".into());
        }
        let mut tick = 0_u64;
        let mut track_name = None;
        let mut ended = false;
        let mut active = BTreeMap::<(u8, u8), VecDeque<(u64, u8)>>::new();
        let mut notes = BTreeMap::<u8, Vec<TickNote>>::new();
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
                    if !(150_000..=3_000_000).contains(&value)
                        || (tempo.is_some() || tick > 0) && tempo.unwrap_or(500_000) != value
                    {
                        return Err("MIDI requires a fixed tempo of 20 to 400 BPM.".into());
                    }
                    tempo = Some(value);
                }
                Metadata(Meta::TimeSignature(n, d, ..)) => {
                    if !(1..=32).contains(&n)
                        || d > 4
                        || (meter.is_some() || tick > 0) && meter.unwrap_or((4, 2)) != (n, d)
                    {
                        return Err("MIDI requires a single supported time signature.".into());
                    }
                    meter = Some((n, d));
                }
                Midi { channel, message } => {
                    let channel = channel.as_int();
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
                                notes.entry(channel).or_default().push(TickNote {
                                    start,
                                    end: stop,
                                    key,
                                    velocity,
                                });
                            }
                        }
                        _ => (),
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
        let multi = notes.len() > 1;
        for (channel, mut notes) in notes {
            if lanes.len() >= 1024 {
                return Err("MIDI exceeds 1024 track/channel pairs.".into());
            }
            let name = if multi {
                format!("{base} (ch {})", channel + 1)
            } else {
                base.clone()
            };
            notes.sort_by_key(|n| n.start);
            lanes.push((name, notes));
        }
    }
    if track_count != declared {
        return Err("MIDI track count does not match its header.".into());
    }
    if lanes.is_empty() {
        return Err("No complete MIDI notes to import.".into());
    }

    let (numerator, exponent) = meter.unwrap_or((4, 2));
    let denominator = 1_u64 << exponent;
    let ticks_per_bar = ppq * 4 * u64::from(numerator);
    let bars = (end * denominator).div_ceil(ticks_per_bar);
    if bars > 4096 {
        return Err("MIDI arrangement exceeds 4096 bars.".into());
    }
    let bpm = 60_000_000. / f64::from(tempo.unwrap_or(500_000));
    let mut source = format!(
        "velto 1\ntitle {}\ntempo {bpm}\nmeter {numerator}/{denominator}\nbars {bars}\n",
        quoted(&title)
    );
    for (i, (name, notes)) in lanes.into_iter().enumerate() {
        writeln!(
            source,
            "\ntrack t{i} {}\n  sound triangle\n  clip part 1:1 p{i}\nend\npattern p{i} {bars}",
            quoted(&name)
        )
        .unwrap();
        for n in notes {
            let start = n.start * denominator;
            let bar = start / ticks_per_bar + 1;
            let beat = (start % ticks_per_bar) as f64 / (ppq * 4) as f64 + 1.;
            let length = ((n.end - n.start) * denominator) as f64 / (ppq * 4) as f64;
            writeln!(
                source,
                "  note {bar}:{beat} {} {length} {}",
                n.key, n.velocity
            )
            .unwrap();
            if source.len() > MAX_BYTES {
                return Err("Converted MIDI project exceeds 4 MiB.".into());
            }
        }
        source.push_str("end\n");
    }
    source.push_str("finish\n");
    Ok(source)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{api::Command, format};
    use std::fs;

    const ORIGINAL: &str = "velto 1\ntitle \"Test\"\ntempo 100\nmeter 6/8\nbars 2\ntrack t \"Example\"\n  clip a 1:2.5 motif\nend\npattern motif 1\n  note 1:1 C4 0.75 79\nend\nfinish\n";

    #[test]
    fn files_round_trip_meter_names_duration_and_history() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.velto");
        fs::write(&path, ORIGINAL).unwrap();
        let mut s = Session::open(path, dir.path().join("settings.json"));
        let revision = s.doc.revision;
        s.export_midi("notes.mid").unwrap();
        let file = dir.path().join("notes.mid");
        let bytes = fs::read(&file).unwrap();
        let smf = Smf::parse(&bytes).unwrap();
        assert_eq!(smf.header.format, Format::Parallel);
        assert_eq!(smf.tracks.len(), 2);
        assert_eq!(smf.tracks[1][1].delta.as_int(), 360);
        assert_eq!(smf.tracks[1][2].delta.as_int(), 180);
        assert!(s.export_midi("notes.mid").is_err());
        assert_eq!(fs::read(&file).unwrap(), bytes);
        assert_eq!(s.doc.revision, revision);
        assert_eq!(
            s.import_midi(revision - 1, "notes.mid").unwrap_err().0,
            "conflict"
        );
        s.import_midi(revision, "notes.mid").unwrap();
        let p = s.project().unwrap();
        assert!(!p.id_persisted);
        assert_eq!((p.bars, p.meter, p.tempo), (2, (6, 8), 100.));
        assert_eq!(p.tracks[0].name, "Example");
        let n = &p.tracks[0].clips[0].notes[0];
        assert_eq!((n.midi, n.velocity, n.start, n.length), (60, 79, 1.5, 0.75));
        assert_eq!(s.doc.revision, revision + 1);
        s.execute(Command::Undo {
            revision: revision + 1,
        })
        .unwrap();
        assert_eq!(fs::read_to_string(&s.path).unwrap(), ORIGINAL);
        s.execute(Command::PersistProjectId {
            revision: s.doc.revision,
        })
        .unwrap();
        let id = s.project().unwrap().id.clone();
        s.import_midi(s.doc.revision, "notes.mid").unwrap();
        assert!(s.project().unwrap().id_persisted);
        assert_eq!(s.project().unwrap().id, id);
    }

    #[test]
    fn type_zero_channels_and_zero_velocity_note_off() {
        let mut smf = Smf::new(Header::new(
            Format::SingleTrack,
            Timing::Metrical(PPQ.into()),
        ));
        let on = |channel: u8, vel: u8| Midi {
            channel: channel.into(),
            message: MidiMessage::NoteOn {
                key: 60.into(),
                vel: vel.into(),
            },
        };
        smf.tracks.push(vec![
            event(0, Metadata(Meta::TrackName(b"Part\n\"A\""))),
            event(0, on(0, 90)),
            event(0, on(1, 60)),
            event(240, on(1, 0)),
            event(240, on(0, 0)),
            event(0, Metadata(Meta::EndOfTrack)),
        ]);
        let mut bytes = Vec::new();
        smf.write_std(&mut bytes).unwrap();
        let p = format::parse(&decode(&bytes).unwrap()).unwrap();
        assert_eq!(p.tracks.len(), 2);
        assert_eq!(p.tracks[0].name, "Part\"A\" (ch 1)");
        assert_eq!(p.tracks[0].clips[0].notes[0].length, 1.);
        assert_eq!(p.tracks[1].clips[0].notes[0].length, 0.5);
        assert!(decode(&bytes[..bytes.len() - 1]).is_err());
        smf.tracks[0].insert(2, event(10, Metadata(Meta::Tempo(600_000.into()))));
        bytes.clear();
        smf.write_std(&mut bytes).unwrap();
        assert!(decode(&bytes).unwrap_err().contains("fixed tempo"));
    }

    #[test]
    fn invalid_files_leave_original_and_history_untouched() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.velto");
        fs::write(&path, ORIGINAL).unwrap();
        let mut s = Session::open(path, dir.path().join("settings.json"));
        let revision = s.doc.revision;
        fs::write(dir.path().join("broken.mid"), b"MThd").unwrap();
        File::create(dir.path().join("large.mid"))
            .unwrap()
            .set_len(MAX_BYTES as u64 + 1)
            .unwrap();
        for file in ["broken.mid", "large.mid", "test.velto", "missing.mid"] {
            assert!(s.import_midi(revision, file).is_err());
        }
        assert_eq!(s.doc.revision, revision);
        assert!(s.undo.is_empty());
        assert_eq!(fs::read_to_string(&s.path).unwrap(), ORIGINAL);
    }
}
