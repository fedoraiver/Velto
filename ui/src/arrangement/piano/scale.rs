//! The view, filter and input policy are independent. All project addresses
//! and Key Map lookups use the original MIDI pitch, never a folded row index.
mod editor;
#[cfg(test)]
mod tests;

use super::{Track, key_map};
use serde::{Deserialize, Serialize};
use velto_protocol::keyboard::mapping::{ROOTS, Scale};

const FLATS: [&str; 12] = [
    "C", "Db", "D", "Eb", "E", "F", "Gb", "G", "Ab", "A", "Bb", "B",
];
const DEGREES: [&str; 12] = [
    "1", "b2", "2", "b3", "3", "4", "#4", "5", "b6", "6", "b7", "7",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Mode {
    Custom,
    #[serde(untagged)]
    Preset(Scale),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Labels {
    All,
    Roots,
    White,
    Hidden,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Outside {
    Normal,
    Dim,
    Fold,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Spelling {
    Sharps,
    Flats,
    Numbered,
    Custom,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct PianoScale {
    root: u8,
    mode: Mode,
    intervals: [bool; 12],
    outside: Outside,
    labels: Labels,
    spelling: Spelling,
    names: [String; 12],
    snap: bool,
}

impl Default for PianoScale {
    fn default() -> Self {
        Self {
            root: 0,
            mode: Mode::Preset(Scale::Major),
            intervals: std::array::from_fn(|i| Scale::Major.intervals().contains(&(i as u8))),
            outside: Outside::Normal,
            labels: Labels::White,
            spelling: Spelling::Sharps,
            names: Default::default(),
            snap: false,
        }
    }
}

impl PianoScale {
    pub(crate) fn normalize(&mut self) {
        self.root %= 12;
        self.intervals[0] = true;
        for name in &mut self.names {
            *name = name.chars().filter(|c| !c.is_control()).take(24).collect();
        }
    }

    pub(super) fn root(&self, midi: u8) -> bool {
        midi % 12 == self.root
    }

    fn interval(&self, midi: u8) -> u8 {
        (midi + 12 - self.root) % 12
    }

    fn contains(&self, midi: u8) -> bool {
        let offset = self.interval(midi);
        match self.mode {
            Mode::Preset(scale) => scale.intervals().contains(&offset),
            Mode::Custom => offset == 0 || self.intervals[usize::from(offset)],
        }
    }

    pub(super) fn show_label(&self, midi: u8) -> bool {
        match self.labels {
            Labels::All => true,
            Labels::Roots => self.root(midi),
            Labels::White => !super::keys::black(midi),
            Labels::Hidden => false,
        }
    }

    pub(super) fn name(&self, midi: u8, mapped: Option<&str>) -> String {
        if let Some(name) = mapped.filter(|name| !name.trim().is_empty()) {
            return name.to_owned();
        }
        let class = usize::from(midi % 12);
        let pitch = match self.spelling {
            Spelling::Sharps => ROOTS[class],
            Spelling::Flats => FLATS[class],
            Spelling::Custom => {
                let custom = self.names[class].trim();
                if custom.is_empty() {
                    ROOTS[class]
                } else {
                    custom
                }
            }
            Spelling::Numbered => {
                // Movable do. A comma lowers and an apostrophe raises the register.
                let octave = (i16::from(midi) - i16::from(self.root)).div_euclid(12) - 5;
                let mark = if octave < 0 { "," } else { "'" };
                return format!(
                    "{}{}",
                    DEGREES[usize::from(self.interval(midi))],
                    mark.repeat(usize::from(octave.unsigned_abs()))
                );
            }
        };
        format!("{pitch}{}", i16::from(midi / 12) - 1)
    }
}

// A set of MIDI pitches with a dense index for row-to-pitch translation.
// The most significant bit and the first row both represent the highest pitch.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::arrangement) struct Rows {
    mask: u128,
    naturals: u128,
    pitches: [u8; 128],
}

impl Rows {
    pub(super) fn new(mask: u128) -> Self {
        let mut pitches = [0; 128];
        let mut rest = mask;
        let mut naturals = 0;
        for pitch in &mut pitches[..mask.count_ones() as usize] {
            *pitch = 127 - rest.leading_zeros() as u8;
            rest &= !(1 << *pitch);
            if !super::keys::black(*pitch) {
                naturals |= 1 << *pitch;
            }
        }
        Self {
            mask,
            naturals,
            pitches,
        }
    }

    pub(super) fn len(&self) -> usize {
        self.mask.count_ones() as usize
    }

    pub(super) fn visible(&self, midi: u8) -> bool {
        midi < 128 && self.mask & (1 << midi) != 0
    }

    pub(super) fn row(&self, midi: u8) -> usize {
        let at_or_below = u128::MAX >> (127 - midi);
        (self.mask & !at_or_below).count_ones() as usize
    }

    pub(super) fn neighboring_naturals(&self, midi: u8) -> [Option<u8>; 2] {
        let above = self.naturals & !(u128::MAX >> (127 - midi));
        let below = self.naturals & ((1_u128 << midi) - 1);
        [
            (above != 0).then(|| above.trailing_zeros() as u8),
            (below != 0).then(|| 127 - below.leading_zeros() as u8),
        ]
    }

    pub(super) fn midi(&self, row: usize) -> u8 {
        self.pitches[row.min(self.len() - 1)]
    }

    pub(super) fn center(&self, midi: u8) -> usize {
        self.row(nearest(self.mask, midi))
    }
}

// On ties prefer the lower pitch. Search both directions without wrapping
// around MIDI 0 or 127. A custom scale always includes the tonic.
fn nearest(mask: u128, midi: u8) -> u8 {
    (0..=127)
        .find_map(|d| {
            [midi.checked_sub(d), midi.checked_add(d)]
                .into_iter()
                .flatten()
                .find(|&pitch| pitch < 128 && mask & (1 << pitch) != 0)
        })
        .unwrap_or(midi)
}

pub(super) struct Pitches<'a> {
    pub scale: &'a PianoScale,
    pub track: &'a Track,
    pub rows: Rows,
    in_scale: u128,
    switches: u128,
}

impl<'a> Pitches<'a> {
    pub fn new(scale: &'a PianoScale, track: &'a Track) -> Self {
        Self::with_switches(scale, track, |midi| key_map::lookup(track, midi).keyswitch)
    }

    fn with_switches(
        scale: &'a PianoScale,
        track: &'a Track,
        is_switch: impl Fn(u8) -> bool,
    ) -> Self {
        let mut in_scale = 0;
        let mut switches = 0;
        for midi in 0..128 {
            if scale.contains(midi) {
                in_scale |= 1 << midi;
            }
            if (scale.snap || scale.outside != Outside::Normal) && is_switch(midi) {
                switches |= 1 << midi;
            }
        }
        let mask = if scale.outside == Outside::Fold {
            in_scale | switches
        } else {
            u128::MAX
        };
        Self {
            scale,
            track,
            rows: Rows::new(mask),
            in_scale,
            switches,
        }
    }

    pub fn dim(&self, midi: u8) -> bool {
        self.scale.outside == Outside::Dim && (self.in_scale | self.switches) & (1 << midi) == 0
    }

    pub fn input(&self, midi: u8) -> u8 {
        if self.scale.snap && self.switches & (1 << midi) == 0 {
            nearest(self.in_scale & !self.switches, midi)
        } else {
            midi
        }
    }

    // Shift in visible rows so a chord can cross unequal scale intervals.
    // A horizontal drag must preserve even an existing out-of-scale pitch.
    pub fn shifted(&self, midi: u8, rows: i16) -> u8 {
        if rows == 0 {
            return midi;
        }
        let row = self.rows.row(midi) as i16 + rows;
        self.input(self.rows.midi(row.max(0) as usize))
    }
}

// Keep piano-specific state out of the shared beat timeline.
pub(super) struct Roll<'a> {
    pub timeline: super::super::Timeline,
    pub pitches: Pitches<'a>,
}

impl std::ops::Deref for Roll<'_> {
    type Target = super::super::Timeline;
    fn deref(&self) -> &Self::Target {
        &self.timeline
    }
}
