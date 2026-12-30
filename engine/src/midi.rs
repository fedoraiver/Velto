//! Standard MIDI files exchange musical events. File parsing and writing stay off
//! the device callback, and imports go through the same revision checks as text edits.
#[path = "midi/controls.rs"]
pub(super) mod controls;
#[path = "midi/export.rs"]
mod export;
#[path = "midi/import.rs"]
mod import;
#[path = "midi/time_map.rs"]
mod time_map;
use super::{Change, Outcome, Session, invalid, io_error};
use crate::identity;
use midly::{
    MetaMessage as Meta, TrackEvent,
    TrackEventKind::{self, Meta as Metadata},
};
use std::{fs::File, io::Read, path::PathBuf};
use tempfile::NamedTempFile;

const MAX_BYTES: usize = 4 * 1024 * 1024;
// At the longest legal project length (4096 bars of 32/1), even a single
// delta spanning the entire song still fits into MIDI's 28-bit delta field.
const PPQ: u16 = 480;

impl Session {
    fn midi_path(&self, path: &str) -> Outcome<PathBuf> {
        let path = self.output_base().parent().unwrap().join(path.trim());
        crate::package_workspace::check_destination(&path).map_err(invalid)?;
        if !path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("mid") || ext.eq_ignore_ascii_case("midi"))
        {
            return Err(invalid("Expected a .mid or .midi file."));
        }
        Ok(path)
    }

    fn read_midi(&self, revision: u64, path: &str) -> Outcome<import::FileData> {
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
        import::FileData::read(&bytes).map_err(invalid)
    }

    pub(super) fn import_midi_controls(
        &mut self,
        revision: u64,
        path: &str,
        track: &str,
        beat: f64,
        from: f64,
        channel: Option<u8>,
    ) -> Outcome<serde_json::Value> {
        let data = self.read_midi(revision, path)?;
        let project = self.project()?;
        let (edits, count) = data
            .controls(project, track, beat, from, channel)
            .map_err(invalid)?
            .edits(&project.curves, &self.retained_curve_ids()?)
            .map_err(invalid)?;
        if edits.is_empty() {
            return Err(invalid(
                "No MIDI controls in the selected range and channel.",
            ));
        }
        let mut result = self.transaction(revision, edits, false)?;
        result["controls"] = count.into();
        Ok(result)
    }

    pub(super) fn import_midi(&mut self, revision: u64, path: &str) -> Outcome<()> {
        let mut source = self
            .read_midi(revision, path)?
            .arrangement(&self.pattern_ids()?, &self.retained_curve_ids()?)
            .map_err(invalid)?;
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
        export::encode(self.project()?, &midly::Arena::new())
            .map_err(invalid)?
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

#[cfg(test)]
#[path = "midi/control_tests.rs"]
mod control_tests;
#[cfg(test)]
mod tests {
    use super::*;
    use crate::{api::Command, format};
    use midly::{Format, Header, MidiMessage, Smf, Timing, TrackEventKind::Midi};
    use std::fs;
    fn decode(bytes: &[u8]) -> Result<String, String> {
        import::FileData::read(bytes)?.arrangement(&Default::default(), &Default::default())
    }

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
            transaction_id: None,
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
        let p = format::parse(&decode(&bytes).unwrap()).unwrap();
        assert_eq!(p.time_map.tempos[0].tempo, 100.);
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
