//! A layer stores the scale once. Its physical keys participate in the same
//! shortcut lookup as ordinary bindings, below explicit overrides.
use super::*;

use serde::{Deserialize, Serialize};

pub const ROOTS: [&str; 12] = [
    "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Scale {
    #[default]
    Chromatic,
    Major,
    NaturalMinor,
    HarmonicMinor,
    Dorian,
    Phrygian,
    Lydian,
    Mixolydian,
    Locrian,
    MajorPentatonic,
    MinorPentatonic,
    Blues,
}

impl Scale {
    pub const ALL: [Self; 12] = [
        Self::Chromatic,
        Self::Major,
        Self::NaturalMinor,
        Self::HarmonicMinor,
        Self::Dorian,
        Self::Phrygian,
        Self::Lydian,
        Self::Mixolydian,
        Self::Locrian,
        Self::MajorPentatonic,
        Self::MinorPentatonic,
        Self::Blues,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Chromatic => "Chromatic",
            Self::Major => "Major",
            Self::NaturalMinor => "Natural minor",
            Self::HarmonicMinor => "Harmonic minor",
            Self::Dorian => "Dorian",
            Self::Phrygian => "Phrygian",
            Self::Lydian => "Lydian",
            Self::Mixolydian => "Mixolydian",
            Self::Locrian => "Locrian",
            Self::MajorPentatonic => "Major pentatonic",
            Self::MinorPentatonic => "Minor pentatonic",
            Self::Blues => "Blues",
        }
    }

    pub fn intervals(self) -> &'static [u8] {
        match self {
            Self::Chromatic => &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11],
            Self::Major => &[0, 2, 4, 5, 7, 9, 11],
            Self::NaturalMinor => &[0, 2, 3, 5, 7, 8, 10],
            Self::HarmonicMinor => &[0, 2, 3, 5, 7, 8, 11],
            Self::Dorian => &[0, 2, 3, 5, 7, 9, 10],
            Self::Phrygian => &[0, 1, 3, 5, 7, 8, 10],
            Self::Lydian => &[0, 2, 4, 6, 7, 9, 11],
            Self::Mixolydian => &[0, 2, 4, 5, 7, 9, 10],
            Self::Locrian => &[0, 1, 3, 5, 6, 8, 10],
            Self::MajorPentatonic => &[0, 2, 4, 7, 9],
            Self::MinorPentatonic => &[0, 3, 5, 7, 10],
            Self::Blues => &[0, 3, 5, 6, 7, 10],
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Layout {
    #[default]
    Piano,
    HomeRow,
    Rows,
    Custom,
}

impl Layout {
    pub const ALL: [Self; 4] = [Self::Piano, Self::HomeRow, Self::Rows, Self::Custom];

    pub fn name(self) -> &'static str {
        match self {
            Self::Piano => "Piano keys",
            Self::HomeRow => "Home row",
            Self::Rows => "Three rows",
            Self::Custom => "Custom order",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Mapping {
    pub scale: Scale,
    pub root: u8,
    pub octave: i8,
    pub layout: Layout,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub keys: String,
}

impl Default for Mapping {
    fn default() -> Self {
        Self {
            scale: Scale::Chromatic,
            root: 0,
            octave: 4,
            layout: Layout::Piano,
            keys: String::new(),
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Orders {
    piano: String,
    home_row: String,
    rows: String,
}

static ORDERS: std::sync::LazyLock<Orders> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!("../../../assets/keyboard-layouts.json"))
        .expect("Invalid bundled keyboard layouts")
});

impl Mapping {
    pub fn order(&self) -> &str {
        match self.layout {
            Layout::Piano => &ORDERS.piano,
            Layout::HomeRow => &ORDERS.home_row,
            Layout::Rows => &ORDERS.rows,
            Layout::Custom => &self.keys,
        }
    }

    pub fn tonic(&self) -> i16 {
        (i16::from(self.octave) + 1) * 12 + i16::from(self.root)
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.root >= 12 || !(0..=127).contains(&self.tonic()) {
            return Err(
                "Expected a root from 0 to 11 and a starting MIDI note from 0 to 127".into(),
            );
        }
        if self.layout == Layout::Custom {
            let mut seen = HashSet::new();
            for key in self.keys.split_whitespace() {
                let key = normalize(key)?;
                if key == "escape" || key.contains('+') || !seen.insert(key.clone()) {
                    return Err(format!("Invalid or repeated physical key '{key}'"));
                }
            }
            if seen.is_empty() || seen.len() > 64 {
                return Err("Enter between 1 and 64 distinct physical keys".into());
            }
        }
        Ok(())
    }

    pub fn bindings(&self) -> Keymap {
        let intervals = self.scale.intervals();
        self.order()
            .split_whitespace()
            .enumerate()
            .map_while(|(i, key)| {
                let note = self.tonic()
                    + 12 * (i / intervals.len()) as i16
                    + i16::from(intervals[i % intervals.len()]);
                let key = key.to_ascii_lowercase();
                (0..=127).contains(&note).then(|| Binding {
                    id: format!("scale-{key}"),
                    key,
                    physical: true,
                    priority: i32::MIN,
                    command: "midi.note".into(),
                    args: json!({"note":note}),
                    ..Default::default()
                })
            })
            .collect()
    }
}

pub fn note_name(note: u8) -> String {
    format!(
        "{}{}",
        ROOTS[usize::from(note % 12)],
        i16::from(note / 12) - 1
    )
}
