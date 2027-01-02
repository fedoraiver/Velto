//! Session commands for shared transport state.
use super::{Outcome, Session, invalid};

impl Session {
    pub(super) fn cut_sounds(&mut self, track: Option<&str>, stop: bool) -> Outcome<()> {
        if let Some(id) = track
            && !self.project()?.tracks.iter().any(|t| t.id == id)
        {
            return Err(invalid("Unknown track."));
        }
        if self
            .audio
            .as_ref()
            .is_some_and(|audio| !audio.can_stop_sounds())
        {
            return Err(("busy", "The sound control queue is full.".into()));
        }
        if stop {
            self.stop_timed();
        }
        self.silence_live(track);
        if let Some(audio) = &mut self.audio {
            audio.stop_sounds(track);
        }
        Ok(())
    }

    pub(super) fn clamp_region(&mut self, beats: f64) {
        let state = &mut self.state;
        if state.loop_start >= beats {
            state.loop_start = 0.;
        }
        if state.loop_end > beats {
            state.loop_end = 0.;
        }
    }

    pub(super) fn update_audio(&mut self) {
        let epoch = self.ara_epoch();
        if let (Some(audio), Some(project)) = (&mut self.audio, &self.doc.project) {
            self.hosts.reconcile_rate(audio.sample_rate());
            if !self.state.playing {
                self.state.peaks = [0.; 2];
                self.state.track_peaks.clear();
                self.state.modulation.clear();
            }
            let mut end = self.state.loop_end;
            if end == 0. {
                end = project.beats();
            }
            if self.state.looping
                && self.state.playing
                && (self.state.loop_start > 0. || self.state.loop_end > 0.)
                && !(self.state.loop_start..end).contains(&self.state.beat)
            {
                self.state.beat = self.state.loop_start;
            }
            let ara = self
                .ara
                .worker(project, &self.media, audio.sample_rate(), epoch);
            match audio.update_hosted(project, &self.state, &self.hosts, &mut self.media, ara) {
                Ok(warning) => audio.report_published_plan(&mut self.state, warning),
                Err(message) => {
                    self.state.playing = false;
                    self.state.audio_error = Some(message);
                    self.close_devices();
                }
            }
        }
    }

    pub(super) fn set_transport(
        &mut self,
        metronome: Option<bool>,
        loop_start: Option<f64>,
        loop_end: Option<f64>,
        master_gain: Option<f32>,
    ) -> Outcome<()> {
        if metronome.is_none()
            && loop_start.is_none()
            && loop_end.is_none()
            && master_gain.is_none()
        {
            return Err(invalid("Supply at least one transport setting."));
        }
        let start = loop_start.unwrap_or(self.state.loop_start);
        let end = loop_end.unwrap_or(self.state.loop_end);
        let gain = master_gain.unwrap_or(self.state.master_gain);
        if !(-90.0..=12.0).contains(&gain) {
            return Err(invalid("Master gain must be between -90 and +12 dB."));
        }
        let beats = self.project()?.beats();
        let stop = if end == 0. { beats } else { end };
        if !(0.0..=beats).contains(&stop) || !(0.0..stop).contains(&start) {
            return Err(invalid(
                "The loop must start before its end and fit within the project.",
            ));
        }
        let region_changed =
            self.state.looping && (self.state.loop_start != start || self.state.loop_end != end);
        self.state.loop_start = start;
        self.state.loop_end = end;
        self.state.master_gain = gain;
        self.state.metronome = metronome.unwrap_or(self.state.metronome);
        self.update_audio();
        if region_changed {
            self.recording_transition(false);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs,
        time::{Duration, Instant},
    };

    fn session() -> (tempfile::TempDir, Session) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.velto");
        fs::write(&path, "velto 1\ntitle \"Test\"\ntempo 120\nmeter 4/4\nbars 1\npattern p 1\nnote 1:1 A4 1\nend\ntrack t \"T\"\npan -1\nclip c 1:1 p\nend\nfinish").unwrap();
        let s = Session::open(path, dir.path().join("settings.json"));
        (dir, s)
    }

    #[test]
    fn invalid_transport_is_atomic_and_never_enters_history() {
        let (_dir, mut s) = session();
        let revision = s.doc.revision;
        s.set_transport(Some(true), Some(1.), Some(3.), Some(-6.))
            .unwrap();
        assert!(
            s.set_transport(Some(false), Some(3.), None, Some(6.))
                .is_err()
        );
        assert!(s.set_transport(None, None, Some(5.), None).is_err());
        assert!(s.set_transport(None, None, None, Some(-91.)).is_err());
        assert!(s.set_transport(None, None, None, None).is_err());
        assert!(s.state.metronome);
        assert_eq!(
            (s.state.loop_start, s.state.loop_end, s.state.master_gain),
            (1., 3., -6.)
        );
        assert_eq!(s.doc.revision, revision);
        assert!(s.undo.is_empty());
        s.clamp_region(2.);
        assert_eq!((s.state.loop_start, s.state.loop_end), (1., 0.));
        s.clamp_region(1.);
        assert_eq!(s.state.loop_start, 0.);
    }

    #[test]
    fn export_uses_snapshot_excludes_click_and_never_clobbers() {
        let (dir, mut s) = session();
        let revision = s.doc.revision;
        s.set_transport(Some(true), Some(1.), Some(3.), Some(-6.))
            .unwrap();
        s.state.looping = true;
        s.state.beat = 1.5;
        assert!(s.export_wav("wrong.mp3".into()).is_err());
        s.export_wav("mix.wav".into()).unwrap();
        assert!(s.export_wav("mix.wav".into()).is_err());
        s.doc.project.as_mut().unwrap().tracks[0].mute = true;
        let deadline = Instant::now() + Duration::from_secs(5);
        while s.state.exports.iter().any(|job| !job.state.finished()) {
            s.refresh();
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(1));
        }
        let progress = s.state.export.as_ref().unwrap();
        assert!(progress.done && progress.error.is_none(), "{progress:?}");
        assert_eq!((progress.frames, progress.written), (96000, 96000));
        assert_eq!(s.state.beat, 1.5);
        assert_eq!(revision, s.doc.revision);
        let file = dir.path().join("mix.wav");
        let bytes = fs::read(&file).unwrap();
        assert_eq!(bytes.len(), 44 + 96000 * 4);
        assert_eq!(&bytes[..4], b"RIFF");
        assert_eq!(&bytes[8..16], b"WAVEfmt ");
        assert_eq!(&bytes[24..28], &48_000u32.to_le_bytes());
        assert_eq!(&bytes[36..40], b"data");
        assert_eq!(&bytes[40..44], &384_000u32.to_le_bytes());
        assert!(
            bytes[44..]
                .as_chunks::<4>()
                .0
                .iter()
                .all(|frame| frame[2..] == [0, 0])
        );
        assert!(bytes[44..44 + 24000 * 4].iter().any(|b| *b != 0));
        assert!(bytes[44 + 24000 * 4..].iter().all(|b| *b == 0));
        assert!(s.export_wav("mix.wav".into()).is_err());
        assert_eq!(fs::read(&file).unwrap(), bytes);
    }
}
