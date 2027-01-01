//! Notation is a projection of live MIDI occurrences. It owns no editable note data.
use crate::{BeatRange, Clip, Note, Project, Track};
use serde::{Deserialize, Serialize};

mod staff;
pub use staff::{Head, Ink, Staff};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImportPreview {
    pub revision: u64,
    pub fingerprint: String,
    pub title: String,
    pub parts: usize,
    pub notes: usize,
    pub bars: u32,
    pub meter: (u32, u32),
    pub meter_changes: usize,
    pub lowest: u8,
    pub highest: u8,
}

pub fn midi_tracks(project: &Project) -> impl Iterator<Item = &Track> {
    project
        .tracks
        .iter()
        .filter(|t| t.clips.iter().any(|c| c.media.is_none()))
}

/// Use concert pitch. Diatonic positions count lines and spaces from C-1.
pub fn spelling(midi: u8) -> (char, bool, i16) {
    let pc = midi % 12;
    let step = [0, 0, 1, 1, 2, 3, 3, 4, 4, 5, 5, 6][usize::from(pc)];
    (
        b"CDEFGAB"[step] as char,
        matches!(pc, 1 | 3 | 6 | 8 | 10),
        i16::from(midi / 12) - 1,
    )
}

pub fn pitch_name(midi: u8) -> String {
    let (name, sharp, octave) = spelling(midi);
    format!("{name}{}{octave}", if sharp { "#" } else { "" })
}

fn step(midi: u8) -> i16 {
    let (name, _, octave) = spelling(midi);
    (octave + 1) * 7 + (name as i16 - 'C' as i16).rem_euclid(7)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Clef {
    Treble,
    Bass,
}

impl Clef {
    pub fn for_track(track: &Track) -> Self {
        let mut total = 0usize;
        let mut low = 0;
        for n in track
            .clips
            .iter()
            .filter(|c| c.media.is_none())
            .flat_map(|c| &c.notes)
        {
            total += 1;
            low += usize::from(n.midi < 60);
        }
        if low * 2 > total {
            Self::Bass
        } else {
            Self::Treble
        }
    }

    fn bottom(self) -> i16 {
        step(match self {
            Self::Treble => 64,
            Self::Bass => 43,
        })
    }

    pub fn natural(self, position: i16) -> Option<u8> {
        let n = self.bottom().checked_add(position)?;
        let midi =
            i32::from(n.div_euclid(7)) * 12 + [0, 2, 4, 5, 7, 9, 11][n.rem_euclid(7) as usize];
        (0..=127).contains(&midi).then_some(midi as u8)
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Bar {
    pub number: u32,
    pub meter: (u32, u32),
    pub start: f64,
    pub end: f64,
}

impl Bar {
    pub fn new(project: &Project, number: u32) -> Self {
        let start = project.bar_start(number);
        Self {
            number,
            start,
            end: project.bar_start(number + 1),
            meter: project.meter_at(start),
        }
    }

    pub fn fragment<'a>(self, clip: &Clip, note: &'a Note) -> Option<Fragment<'a>> {
        let from = clip.start + note.start;
        let to = from + note.length;
        let start = from.max(self.start);
        let end = to.min(self.end);
        if clip.media.is_some() || end <= start || BeatRange::same_beat(start, end) {
            return None;
        }
        Some(Fragment {
            note,
            start,
            end,
            incoming: from < start && !BeatRange::same_beat(from, start),
            outgoing: to > end && !BeatRange::same_beat(to, end),
        })
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Fragment<'a> {
    pub note: &'a Note,
    /// Absolute project beats, clipped to this bar only.
    pub start: f64,
    pub end: f64,
    pub incoming: bool,
    pub outgoing: bool,
}

/// Convert a written duration at a project position, even across a denominator change.
pub fn length(project: &Project, start: f64, quarters: f64) -> f64 {
    project.beat_at_quarter(project.quarter_at(start) + quarters) - start
}

/// Gather one voice per occurrence so ties survive changes in polyphony.
pub struct Part<'a> {
    pub track: &'a Track,
    pub clef: Clef,
    pub bars: Vec<Vec<(usize, Fragment<'a>)>>,
}

impl<'a> Part<'a> {
    pub fn collect(
        project: &Project,
        track: &'a Track,
        budget: &mut usize,
    ) -> Result<Self, String> {
        let mut notes = Vec::new();
        for clip in track.clips.iter().filter(|c| c.media.is_none()) {
            for n in &clip.notes {
                notes.push((clip.start + n.start, clip, n));
            }
        }
        notes.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut bars = vec![Vec::new(); project.bars as usize];
        let mut ends = Vec::new();
        for (start, clip, n) in notes {
            let voice = ends
                .iter()
                .position(|&end| end <= start || BeatRange::same_beat(end, start))
                .unwrap_or(ends.len());
            if voice >= 256 {
                return Err("A score part supports at most 256 simultaneous voices.".into());
            }
            if voice == ends.len() {
                ends.push(start);
            }
            ends[voice] = start + n.length;
            let first = project.bar_position(start).0;
            let last = project.bar_position(start + n.length).0.min(project.bars);
            let mut found = false;
            for number in first..=last {
                if let Some(f) = Bar::new(project, number).fragment(clip, n) {
                    *budget = budget
                        .checked_sub(1)
                        .ok_or("Too many tied note segments for one score.")?;
                    bars[number as usize - 1].push((voice + 1, f));
                    found = true;
                }
            }
            if !found {
                return Err("A score note is too short to resolve.".into());
            }
        }
        Ok(Self {
            track,
            clef: Clef::for_track(track),
            bars,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn score_clef_round_trips_naturals_across_octaves() {
        for clef in [Clef::Bass, Clef::Treble] {
            for midi in 0..=127 {
                let (_, sharp, _) = spelling(midi);
                assert_eq!(
                    clef.natural(step(midi) - clef.bottom()),
                    Some(midi - u8::from(sharp))
                );
            }
        }
        assert_eq!(pitch_name(0), "C-1");
        assert_eq!(pitch_name(61), "C#4");
        assert_eq!(pitch_name(127), "G9");
    }
}
