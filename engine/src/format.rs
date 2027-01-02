//! Velto 1. Read one complete revision, then resolve references before publishing it.
mod curves;
mod incremental;
mod key_map;
mod media;
mod midi_chain;
mod mix_snapshots;
mod modulation;
mod parameter_macros;
pub(crate) use incremental::ParseCache;
pub(crate) use media::MediaBounds;
mod time_map;
mod track_groups;
mod track_versions;
mod vca;
use crate::model::media::Region;
use crate::model::parameters::{Curve, Parameter, Point};
use crate::model::plugins::{PluginDevice, PluginFormat};
use crate::model::routing::{Insert, MAX_INSERT_FRAMES, MAX_INSERTS, MAX_SENDS, SendRoute, Tap};
use crate::model::source::{self, Diagnostic};
use crate::model::{BeatRange, Clip, Note, Project, Sound, Track};
use crate::plugin_state::{Index, StateRef};
use std::collections::{HashMap, HashSet};
use std::str::FromStr;

pub(crate) const MAX_NOTES: usize = 100_000;
type Parsed<T> = Result<T, String>;

pub(crate) fn plugin_state_format(plugin: &str) -> Option<PluginFormat> {
    PluginFormat::from_key(plugin.split_once('_')?.0)
}

fn validate_device_state(device: &PluginDevice, state: &StateRef) -> Parsed<()> {
    // Older VST3 placements can carry opaque adapter IDs without a format prefix.
    if device.format == PluginFormat::Vst3 && plugin_state_format(&state.plugin).is_none() {
        return Ok(());
    }
    if state.plugin != device.plugin_id() {
        return Err("Plugin state belongs to another processor class.".into());
    }
    if device.format == PluginFormat::Clap && (state.version != 1 || state.controller.is_some()) {
        return Err("CLAP state requires version 1 and a component stream only.".into());
    }
    Ok(())
}

struct Reader<'a> {
    remaining: &'a str,
    at: usize,
    rest: &'a str,
}

impl<'a> Reader<'a> {
    fn new(source: &'a str) -> Self {
        Self {
            remaining: source,
            at: 0,
            rest: "",
        }
    }

    fn more(&self) -> bool {
        !self.rest.is_empty() && !self.rest.starts_with("//")
    }

    // Requiring the previous line to be exhausted catches typos in optional fields too.
    fn next(&mut self) -> Parsed<Option<&'a str>> {
        if self.more() {
            return Err("Unexpected trailing text. Put each command on its own line.".into());
        }
        while !self.remaining.is_empty() {
            // Keep the unread slice available for exact block comparisons. Match
            // str::lines, which strips a carriage return only before a newline.
            let line = match self.remaining.split_once('\n') {
                Some((line, tail)) => {
                    self.remaining = tail;
                    line.strip_suffix('\r').unwrap_or(line)
                }
                None => std::mem::take(&mut self.remaining),
            };
            self.at += 1;
            if line.len() > source::MAX_LINE {
                return Err("Line exceeds 16 KiB.".into());
            }
            self.rest = line.trim_start();
            if !self.rest.is_empty()
                && !self.rest.starts_with("//")
                && !self.rest.starts_with(crate::model::network::PREFIX)
            {
                return self.word("command").map(Some);
            }
        }
        Ok(None)
    }

    fn word(&mut self, label: &str) -> Parsed<&'a str> {
        let word = source::word(self.rest);
        if word.is_empty() || word.contains('"') {
            return Err(format!(
                "Expected {label}. Check the spacing and double quotes."
            ));
        }
        self.rest = self.rest[word.len()..].trim_start();
        Ok(word)
    }

    fn id(&mut self) -> Parsed<String> {
        let id = self.word("identifier")?;
        if !identifier(id) {
            return Err(
                "Identifiers must start with an ASCII letter or underscore. Use only ASCII letters, digits, underscores and hyphens, up to 128 bytes.".into(),
            );
        }
        Ok(id.to_owned())
    }

    fn text(&mut self) -> Parsed<String> {
        let mut text = String::new();
        let (raw, valid) = source::quoted(self.rest, |c| text.push(c));
        valid?;
        self.rest = self.rest[raw.len()..].trim_start();
        Ok(text)
    }

    fn number<T: FromStr + PartialOrd + std::fmt::Display>(
        &mut self,
        label: &str,
        lo: T,
        hi: T,
    ) -> Parsed<T> {
        self.word(label)?
            .parse()
            .ok()
            .filter(|v| &lo <= v && v <= &hi)
            .ok_or_else(|| format!("{label} must be between {lo} and {hi}."))
    }

    fn bar_beat(&mut self, bars: u32) -> Parsed<(u32, f64)> {
        let (bar, beat) = self
            .word("position")?
            .split_once(':')
            .ok_or("Use bar:beat for the position, for example 1:2.5.")?;
        let bar = bar
            .parse::<u32>()
            .ok()
            .filter(|n| (1..=bars).contains(n))
            .ok_or_else(|| format!("Bar number must be between 1 and {bars}."))?;
        let beat = beat
            .parse::<f64>()
            .map_err(|_| "Expected a numeric beat.")?;
        Ok((bar, beat))
    }

    fn position(&mut self, beats: u32, bars: u32) -> Parsed<f64> {
        let (bar, beat) = self.bar_beat(bars)?;
        if !(1.0..f64::from(beats + 1)).contains(&beat) {
            return Err(format!(
                "Beat must be at least 1 and less than {}.",
                beats + 1
            ));
        }
        Ok(f64::from((bar - 1) * beats) + (beat - 1.0))
    }

    fn rgb(&mut self, target: &str) -> Parsed<[u8; 3]> {
        let rgb = self
            .word("color")?
            .strip_prefix('#')
            .filter(|s| s.len() == 6 && s.bytes().all(|b| b.is_ascii_hexdigit()))
            .and_then(|s| u32::from_str_radix(s, 16).ok())
            .ok_or_else(|| format!("Use #RRGGBB for the {target} color."))?;
        Ok([(rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8])
    }

    fn velocity(&mut self) -> Parsed<u8> {
        if self.more() && self.rest.split_whitespace().next() != Some("id") {
            self.number("Velocity", 1, 127)
        } else {
            Ok(96)
        }
    }
}

pub(crate) use crate::model::{MAX_ID_BYTES, identifier};

fn pitch(name: &str) -> Parsed<u8> {
    let invalid = || {
        format!(
            "Invalid pitch '{name}'. Use a note name such as C4, F#3 or Bb2, or a MIDI number from 0 to 127."
        )
    };
    if let Ok(n @ 0..=127) = name.parse::<u8>() {
        return Ok(n);
    }
    let mut chars = name.chars();
    let key = match chars.next() {
        Some('C') => 0,
        Some('D') => 2,
        Some('E') => 4,
        Some('F') => 5,
        Some('G') => 7,
        Some('A') => 9,
        Some('B') => 11,
        _ => return Err(invalid()),
    };
    let (alter, octave) = match chars.as_str() {
        s if s.starts_with('#') => (1, &s[1..]),
        s if s.starts_with('b') => (-1, &s[1..]),
        s => (0, s),
    };
    let octave = octave.parse::<i8>().map_err(|_| invalid())?;
    let midi = (i16::from(octave) + 1) * 12 + key + alter;
    if !(0..=127).contains(&midi) {
        return Err(invalid());
    }
    Ok(midi as u8)
}

struct Pattern {
    length: f64,
    // One-based within the definition so moving a cached block never leaves
    // source coordinates from a previous document in its note table.
    notes: Vec<(Note, usize)>,
}

/// A detached block must never smuggle other commands into a project.
pub(crate) fn validate_pattern_block(block: &str, id: &str, beats: u32) -> Parsed<()> {
    let mut reader = Reader::new(block);
    if reader.next()? != Some("pattern") || reader.id()? != id {
        return Err("Stored pattern has a different identity.".into());
    }
    pattern(&mut reader, beats, &mut 0)?;
    if reader.next()?.is_some() {
        return Err("Expected exactly one stored pattern.".into());
    }
    Ok(())
}

/// Use the parser's stable ordering to map piano-roll indices back to chord and step lines.
pub fn pattern_data(block: &str, beats: u32) -> Parsed<(f64, Vec<(Note, usize)>)> {
    let mut reader = Reader::new(block);
    reader.next()?;
    reader.id()?;
    let leading = reader.at - 1;
    let mut parsed = pattern(&mut reader, beats, &mut 0)?;
    if leading != 0 {
        for (_, row) in &mut parsed.notes {
            *row += leading;
        }
    }
    Ok((parsed.length, parsed.notes))
}

fn pattern(r: &mut Reader, beats: u32, count: &mut usize) -> Parsed<Pattern> {
    let length = if r.rest.split_whitespace().next() == Some("beats") {
        r.word("beats")?;
        r.number(
            "Pattern length in beats",
            f64::EPSILON,
            f64::from(4096 * 32),
        )?
    } else {
        f64::from(r.number("Pattern length in bars", 1, 4096_u32)? * beats)
    };
    let bars = (length / f64::from(beats)).ceil() as u32;
    let line = r.at;
    let mut notes = Vec::new();
    let mut ids = HashSet::new();
    let mut counts = HashMap::new();
    loop {
        let first = notes.len();
        match r.next()? {
            Some("end") => break,
            Some("note") => {
                let start = r.position(beats, bars)?;
                let chord = r.word("pitch")?;
                let duration: f64 = r
                    .word("note length")?
                    .parse()
                    .map_err(|_| "Note length must be a positive number of beats.")?;
                if !duration.is_finite()
                    || duration <= 0.0
                    || start + duration > length + 1e-10
                    || start >= length
                {
                    return Err(
                        "Note length must be positive and the note must end within the pattern."
                            .into(),
                    );
                }
                let velocity = r.velocity()?;
                for name in chord.split('+') {
                    notes.push((
                        Note {
                            start,
                            length: duration.min(length - start),
                            midi: pitch(name)?,
                            velocity,
                            ..Default::default()
                        },
                        r.at - line + 1,
                    ));
                }
            }
            Some("step") => {
                let midi = pitch(r.word("pitch")?)?;
                let grid = r.text()?;
                let velocity = r.velocity()?;
                let cells = grid.chars().filter(|c| !c.is_whitespace());
                let width = length / cells.clone().count() as f64;
                for (i, cell) in cells.enumerate() {
                    match cell {
                        'x' => notes.push((
                            Note {
                                start: i as f64 * width,
                                length: width / 2.0,
                                midi,
                                velocity,
                                ..Default::default()
                            },
                            r.at - line + 1,
                        )),
                        '.' => (),
                        _ => {
                            return Err(
                                "A step grid can contain only lowercase x, dots and whitespace."
                                    .into(),
                            );
                        }
                    }
                }
            }
            Some(key) => {
                return Err(format!(
                    "Unexpected '{key}' inside a pattern. Check for a missing 'end'."
                ));
            }
            None => {
                return Err(format!("Pattern opened on line {line} is missing 'end'."));
            }
        }
        if *count + notes.len() > MAX_NOTES {
            return Err("Patterns contain more than 100,000 notes in total.".into());
        }
        let explicit = if r.more() {
            if r.word("note option")? != "id" {
                return Err("Expected an optional note ID.".into());
            }
            Some(r.id()?)
        } else {
            None
        };
        for (index, (note, _)) in notes[first..].iter_mut().enumerate() {
            // Legacy source needs no migration. Editing writes the original local
            // key explicitly so a move or change of pitch never rekeys that event.
            let id = if let Some(key) = &explicit {
                if index == 0 {
                    key.clone()
                } else {
                    format!("{key}_c{index}")
                }
            } else {
                let key = format!("n{:x}_{:x}", note.midi, note.start.to_bits());
                let number = counts.entry(key.clone()).or_insert(0usize);
                *number += 1;
                if *number == 1 {
                    key
                } else {
                    format!("{key}_d{number}")
                }
            };
            if !ids.insert(id.clone()) {
                return Err(format!("Duplicate note ID '{id}' in pattern."));
            }
            note.id = id;
        }
    }
    *count += notes.len();
    notes.sort_by(|(a, _), (b, _)| a.start.total_cmp(&b.start));
    Ok(Pattern { length, notes })
}

struct Placement {
    frozen: bool,
    version: Option<String>,
    id: String,
    uid: String,
    pattern: String,
    media: Option<Region>,
    start: (u32, f64),
    repeat: usize,
    transpose: i16,
    line: usize,
}

fn track(
    r: &mut Reader,
    id: String,
    bars: u32,
    count: &mut usize,
    point_count: &mut usize,
) -> Parsed<(Track, Vec<Placement>)> {
    let mut track = Track {
        id,
        mix_uid: None,
        key_maps: Default::default(),
        midi_chain: Vec::new(),
        midi_channel: None,
        name: r.text()?,
        line: r.at,
        color: [126, 146, 252],
        sound: Sound::Sine,
        gain_db: -6.0,
        pan: 0.0,
        mute: false,
        solo: false,
        output: None,
        sends: Vec::new(),
        inserts: Vec::new(),
        automation: Vec::new(),
        clips: Vec::new(),
        frozen_clips: Vec::new(),
        versions: Vec::new(),
    };
    let mut seen = HashSet::new();
    let mut ids = HashSet::new();
    let mut point_ids = HashSet::new();
    let mut placements = Vec::new();
    loop {
        let Some(key) = r.next()? else {
            return Err(format!(
                "Track opened on line {} is missing 'end'.",
                track.line
            ));
        };
        if !matches!(
            key,
            "clip"
                | "frozen_clip"
                | "media_clip"
                | "track_version"
                | "frozen_media_clip"
                | "point"
                | "send"
                | "insert"
                | "key"
                | "midi_processor"
        ) && !seen.insert(key)
        {
            return Err(format!("Duplicate track property '{key}'."));
        }
        match key {
            "end" => {
                // Older documents can have both switches on. Keep the track silent
                // without letting its solo suppress other tracks, in either line order.
                if track.mute {
                    track.solo = false;
                }
                track.automation.sort_by(|a, b| {
                    a.parameter
                        .cmp(&b.parameter)
                        .then_with(|| a.beat.total_cmp(&b.beat))
                });
                if track.automation.windows(2).any(|w| {
                    w[0].parameter == w[1].parameter && BeatRange::same_beat(w[0].beat, w[1].beat)
                }) {
                    return Err("Use one point per beat on each parameter.".into());
                }
                return Ok((track, placements));
            }
            "point" => {
                *point_count += 1;
                if *point_count > crate::model::curves::MAX_POINTS {
                    return Err("Project exceeds the limit of 20,000 automation points.".into());
                }
                let parameter = Parameter::from_key(r.word("parameter")?)
                    .filter(|p| p.range().is_some())
                    .ok_or("Choose gain or pan for automation.")?;
                let id = r.id()?;
                if !point_ids.insert((parameter, id.clone())) {
                    return Err(format!(
                        "Duplicate point ID '{id}' for {}.",
                        parameter.key()
                    ));
                }
                let beat = r.number("Point beat", 0., f64::MAX)?;
                let range = parameter.range().unwrap();
                let value = r.number(parameter.key(), *range.start(), *range.end())?;
                let curve = match r.word("curve")? {
                    "linear" => Curve::Linear,
                    "hold" => Curve::Hold,
                    _ => return Err("Choose linear or hold for the outgoing curve.".into()),
                };
                track.automation.push(Point {
                    parameter,
                    id,
                    beat,
                    value,
                    curve,
                });
            }
            "key" => key_map::read(r, &mut track.key_maps.track)?,
            "midi_processor" => midi_chain::read(r, &mut track.midi_chain)?,
            "midi_channel" => track.midi_channel = Some(r.number("MIDI channel", 1, 16)?),
            "mix_uid" => track.mix_uid = Some(r.id()?),
            "gain" => track.gain_db = r.number("Gain (dB)", -90.0, 12.0)?,
            "pan" => track.pan = r.number("Pan", -1.0, 1.0)?,
            "output" => {
                let target = r.word("output track ID or @master")?;
                track.output = (target != "@master").then(|| target.to_owned());
            }
            "send" => {
                if track.sends.len() >= MAX_SENDS {
                    return Err("A track can have at most 16 sends.".into());
                }
                track.sends.push(SendRoute {
                    id: r.id()?,
                    tap: Tap::parse(r.word("send tap")?)?,
                    target: r.word("track ID or track:insert[:bus]")?.to_owned(),
                    gain_db: r.number::<f64>("Send gain (dB)", -90., 12.)? as f32,
                });
            }
            "insert" => {
                if track.inserts.len() >= MAX_INSERTS {
                    return Err("A track can have at most 16 inserts.".into());
                }
                track.inserts.push(Insert {
                    id: r.id()?,
                    latency_frames: r.number("Insert latency (frames)", 0, MAX_INSERT_FRAMES)?,
                    device: None,
                });
            }
            "mute" => {
                track.mute = r
                    .word("mute")?
                    .parse()
                    .map_err(|_| "'mute' must be true or false.")?
            }
            "solo" => {
                track.solo = r
                    .word("solo")?
                    .parse()
                    .map_err(|_| "'solo' must be true or false.")?
            }
            "sound" => {
                track.sound = match r.word("sound")? {
                    "sine" => Sound::Sine,
                    "triangle" => Sound::Triangle,
                    "saw" => Sound::Saw,
                    "square" => Sound::Square,
                    "noise" => Sound::Noise,
                    _ => {
                        return Err(
                            "Choose sine, triangle, saw, square or noise for 'sound'.".into()
                        );
                    }
                }
            }
            "color" => track.color = r.rgb("track")?,
            "track_version" => track_versions::read(r, &mut track)?,
            "clip" | "frozen_clip" | "media_clip" | "frozen_media_clip" => {
                *count += 1;
                if *count > 20_000 {
                    return Err("Project exceeds the limit of 20,000 clips.".into());
                }
                let id = r.id()?;
                if !ids.insert(id.clone()) {
                    return Err(format!("Duplicate clip ID '{id}' in this track."));
                }
                let start = r.bar_beat(bars)?;
                let mut options = HashSet::new();
                let mut media = if matches!(key, "media_clip" | "frozen_media_clip") {
                    Some(Region {
                        edits: Default::default(),
                        source: r.id()?,
                        offset_seconds: r.number("Source offset in seconds", 0., f64::MAX)?,
                        duration_seconds: r.number(
                            "Region duration in seconds",
                            f64::EPSILON,
                            f64::MAX,
                        )?,
                    })
                } else {
                    None
                };
                let pattern = if media.is_none() {
                    r.id()?
                } else {
                    String::new()
                };
                let frozen = matches!(key, "frozen_clip" | "frozen_media_clip");
                let mut version = None;
                let (mut repeat, mut transpose, mut uid) = (None, None, None);
                while r.more() {
                    match r.word("clip option")? {
                        "repeat" if media.is_none() && repeat.is_none() => {
                            repeat = Some(r.number("Repeat count", 1, 256)?)
                        }
                        "transpose" if media.is_none() && transpose.is_none() => {
                            transpose = Some(r.number("Transposition in semitones", -127, 127)?)
                        }
                        "version" if version.is_none() && !frozen => version = Some(r.id()?),
                        "uid" if uid.is_none() => {
                            let value = r.word("clip UID")?;
                            if !value
                                .split_once(':')
                                .is_some_and(|(track, clip)| identifier(track) && identifier(clip))
                            {
                                return Err("Use origin_track:origin_clip for a clip UID.".into());
                            }
                            uid = Some(value.to_owned());
                        }
                        other if media.is_some() => {
                            media::option(
                                r,
                                other,
                                media.as_mut().unwrap(),
                                &mut options,
                                point_count,
                            )?;
                        }
                        other => {
                            return Err(format!("Unknown or duplicate clip option '{other}'."));
                        }
                    }
                }
                placements.push(Placement {
                    frozen,
                    version,
                    uid: uid.unwrap_or_else(|| format!("{}:{id}", track.id)),
                    id,
                    pattern,
                    media,
                    start,
                    repeat: repeat.unwrap_or(1),
                    transpose: transpose.unwrap_or(0),
                    line: r.at,
                });
            }
            _ => {
                return Err(format!(
                    "Unexpected '{key}' inside a track. Check for a missing 'end'."
                ));
            }
        }
    }
}

fn read(
    r: &mut Reader,
    temporary_id: &str,
    states: &mut Index,
    patterns: &mut incremental::Patterns,
) -> Parsed<Project> {
    let lines = r.remaining.lines();
    if r.next()? != Some("velto") || r.word("version number")? != "1" {
        return Err("The first command must be 'velto 1'.".into());
    }
    let id_persisted = r.more();
    let id = if id_persisted {
        if r.word("project option")? != "id" {
            return Err("Expected 'velto 1' or 'velto 1 id identifier'.".into());
        }
        r.id()?
    } else {
        temporary_id.to_owned()
    };
    let (mut title, mut tempo, mut meter, mut bars) = (None, None, None, None);
    for _ in 0..4 {
        match r.next()? {
            Some("title") if title.is_none() => title = Some(r.text()?),
            Some("tempo") if tempo.is_none() => {
                tempo = Some(r.number("Tempo (BPM)", 20.0, 400.0)?)
            }
            Some("bars") if bars.is_none() => {
                bars = Some(r.number("Project length in bars", 1, 4096)?)
            }
            Some("meter") if meter.is_none() => meter = Some(r.meter()?),
            Some(other) => {
                return Err(format!(
                    "Duplicate or unknown header field '{other}'. Specify title, tempo, meter and bars exactly once each."
                ));
            }
            None => {
                return Err("Incomplete header. Specify title, tempo, meter and bars.".into());
            }
        }
    }
    let (meter, initial_grouping) = meter.ok_or("Missing 'meter'.")?;
    let mut project = Project {
        id,
        id_persisted,
        title: title.ok_or("Missing 'title'.")?,
        tempo: tempo.ok_or("Missing 'tempo'.")?,
        meter,
        bars: bars.ok_or("Missing 'bars'.")?,
        time_map: crate::model::time_map::TimeMap {
            initial_grouping,
            ..Default::default()
        },
        track_groups: Vec::new(),
        instrument_parts: Vec::new(),
        mix_snapshots: Vec::new(),
        parameter_macros: Vec::new(),
        curves: Default::default(),
        modulation: Default::default(),
        vcas: Vec::new(),
        sections: Vec::new(),
        media: Vec::new(),
        tracks: Vec::new(),
    };
    let beats = project.meter.0;
    let mut timing = time_map::Points::default();
    let mut macros = parameter_macros::Pending::default();
    let mut curves = curves::Pending::default();
    let mut modulation_line = None;
    let mut tracks = Vec::new();
    let mut sources = HashMap::new();
    let mut devices = HashMap::new();
    let mut instrument_keys = HashMap::new();
    let mut part_lines = Vec::new();
    let mut device_ids = HashSet::new();
    let (mut ids, mut sections) = (HashSet::new(), HashSet::new());
    let (mut note_count, mut clip_count, mut point_count) = (0, 0, 0);
    loop {
        match r.next()? {
            Some(kind @ ("tempo_point" | "meter_point")) => timing.read(r, kind, project.bars)?,
            Some(kind @ ("parameter_macro" | "macro_target")) => macros.read(r, kind)?,
            Some("mix_snapshot") => mix_snapshots::read(r, &mut project.mix_snapshots)?,
            Some("instrument_key") => {
                let id = r.id()?;
                let (_, map) = instrument_keys
                    .entry(id)
                    .or_insert_with(|| (r.at, Default::default()));
                key_map::read(r, map)?;
            }
            Some("instrument_part") => {
                if project.instrument_parts.len() >= 1024 {
                    return Err("Use at most one instrument part per track.".into());
                }
                let part = crate::model::plugins::InstrumentPart {
                    id: r.id()?,
                    instance: r.id()?,
                    track: r.id()?,
                    midi_channel: r.number("MIDI channel", 1, 16)?,
                    output: crate::model::routing::parse_bus_number(r.word("instrument output")?)
                        .ok_or("Use a canonical positive 32-bit instrument output.")?,
                    name: r.text()?,
                    mixer_insert: if r.more() {
                        Some(r.number("Mixer insert", 1, 500)?)
                    } else {
                        None
                    },
                };
                crate::edit::parts::validate_fields(&part)?;
                part_lines.push(r.at);
                project.instrument_parts.push(part);
            }
            Some("plugin_device") => {
                let id = r.id()?;
                let slot = (r.id()?, r.id()?);
                let format = PluginFormat::from_key(r.word("plugin format")?)
                    .ok_or("Expected vst3, vst2, clap, auv2 or auv3.")?;
                let class = if format == PluginFormat::Clap && r.rest.starts_with('"') {
                    r.text()?
                } else {
                    r.word("processor class ID")?.to_owned()
                };
                let hash = r.word("module fingerprint or -")?;
                let bypassed = match r.word("bypass")? {
                    "on" => false,
                    "bypass" => true,
                    _ => return Err("Expected on or bypass.".into()),
                };
                let device = PluginDevice::new(
                    format,
                    id.clone(),
                    &class,
                    (hash != "-").then_some(hash),
                    bypassed,
                )?;
                if !device_ids.insert(id) || devices.insert(slot, (r.at, device)).is_some() {
                    return Err("Use a unique plugin instance and one device per insert.".into());
                }
            }
            Some("plugin_state") => {
                let id = r.id()?;
                let mut state = StateRef {
                    plugin: r.id()?,
                    version: r.number("State version", 1, u32::MAX)?,
                    component: r.word("component reference")?.parse()?,
                    controller: if r.more() {
                        Some(r.word("controller reference")?.parse()?)
                    } else {
                        None
                    },
                };
                if let Some(class) = state.plugin.strip_prefix("vst2_") {
                    if !PluginFormat::Vst2.valid_id(class) {
                        return Err("Expected a nonzero VST2 uniqueID (8 hex digits).".into());
                    }
                    if state.version != 1 || state.controller.is_some() {
                        return Err(
                            "VST2 state requires version 1 and a component stream only.".into()
                        );
                    }
                    state.plugin = PluginFormat::Vst2.plugin_id(class);
                } else if let Some((key, class)) = state.plugin.split_once('_')
                    && let Some(format) = PluginFormat::from_key(key)
                    && format.is_audio_unit()
                {
                    if !format.valid_id(class) {
                        return Err("Expected an Audio Unit type, subtype and manufacturer (8 hex digits each, all nonzero).".into());
                    }
                    if state.version != 1 || state.controller.is_some() {
                        return Err(
                            "Audio Unit state requires version 1 and a component stream only."
                                .into(),
                        );
                    }
                    state.plugin = format.plugin_id(class);
                }
                if states.insert(id.clone(), state).is_some() {
                    return Err(format!("Duplicate plugin instance ID '{id}'."));
                }
            }
            Some(kind @ ("curve_source" | "curve_point" | "curve_instance" | "curve_preset")) => {
                curves.read(r, kind, &mut project.curves, &mut point_count)?
            }
            Some("media") => {
                let id = r.id()?;
                if sources.insert(id.clone(), project.media.len()).is_some() {
                    return Err(format!("Duplicate media ID '{id}'."));
                }
                if sources.len() > 4096 {
                    return Err("Project exceeds the limit of 4,096 media references.".into());
                }
                project.media.push(media::source(r, id)?);
            }
            Some("section") => {
                let bar = r.number("Section start bar", 1, project.bars)?;
                if !sections.insert(bar) {
                    return Err(format!("Bar {bar} already has a section marker."));
                }
                project.sections.push((bar, r.text()?));
            }
            Some("pattern") => patterns.read(r, beats, &mut note_count)?,
            Some("vca") => vca::read(r, &mut project, &mut point_count)?,
            Some("track_group") => track_groups::read(r, &mut project)?,
            Some("modulation") => {
                if modulation_line.replace(r.at).is_some() {
                    return Err("Use only one modulation declaration.".into());
                }
                modulation::read_line(r, &mut project)?;
            }
            Some("track") => {
                if tracks.len() >= 1024 {
                    return Err("Project exceeds the limit of 1,024 tracks.".into());
                }
                let id = r.id()?;
                if !ids.insert(id.clone()) {
                    return Err(format!("Duplicate track ID '{id}'."));
                }
                tracks.push(track(
                    r,
                    id,
                    project.bars,
                    &mut clip_count,
                    &mut point_count,
                )?);
            }
            Some("finish") => break,
            Some(other) => {
                return Err(format!("Unknown top-level command '{other}'."));
            }
            None => {
                return Err("Missing 'finish' at the end of the project.".into());
            }
        }
    }
    if r.next()?.is_some() {
        return Err("Commands cannot follow 'finish'.".into());
    }
    if tracks.is_empty() {
        return Err("A project must contain at least one track.".into());
    }
    project.sections.sort_by_key(|s| s.0);
    timing.resolve(r, &mut project)?;

    // Resolve forward references in a second pass. A repeated pattern is a single selectable clip.
    let mut total = 0;
    let mut placements_seen = HashSet::new();
    let end = project.beats();
    for (mut track, placements) in tracks {
        // Later meter declarations can change the last valid automation beat.
        if let Some(point) = track.automation.iter().find(|p| p.beat > end) {
            r.at = track.line;
            return Err(format!(
                "Automation point '{}' is past the end of the project.",
                point.id
            ));
        }
        let mut owners = HashMap::new();
        for p in placements {
            r.at = p.line;
            if let Some(version) = p.version {
                owners.insert(p.line, version);
            }
            if !placements_seen.insert(p.uid.clone()) {
                return Err(format!("Duplicate clip UID '{}'.", p.uid));
            }
            let start = project.position_beat(p.start.0, p.start.1)?;
            if let Some(region) = p.media {
                region.validate()?;
                let index = sources
                    .get(&region.source)
                    .ok_or_else(|| format!("Unknown media source '{}'.", region.source))?;
                if !region.within(&project.media[*index]) {
                    return Err(format!("Clip '{}' exceeds the source interval.", p.id));
                }
                let range = region
                    .range(&project, start)
                    .ok_or_else(|| format!("Media clip '{}' must fit in the project.", p.id))?;
                let destination = if p.frozen {
                    &mut track.frozen_clips
                } else {
                    &mut track.clips
                };
                destination.push(Clip {
                    uid: p.uid,
                    id: p.id,
                    media: Some(region),
                    pattern: String::new(),
                    pattern_line: 0,
                    line: p.line,
                    start,
                    length: range.end - start,
                    notes: Vec::new(),
                });
                continue;
            }
            let definition = patterns
                .get_mut(&p.pattern)
                .ok_or_else(|| format!("Unknown pattern '{}'.", p.pattern))?;
            let src = definition.pattern();
            let length = src.length * p.repeat as f64;
            if start + length > end {
                return Err(format!(
                    "Clip '{}' extends beyond the end of the project.",
                    p.id
                ));
            }
            let count = src.notes.len() * p.repeat;
            total += count;
            if total > MAX_NOTES {
                return Err("Expanding all clips would exceed 100,000 notes.".into());
            }
            let mut notes = Vec::with_capacity(count);
            // Local tokens depend only on the pattern and repeat index. A
            // shorter expansion is a prefix of one already checked.
            let check_ids = p.repeat > definition.checked_repeats;
            let mut instances = HashSet::new();
            for i in 0..p.repeat {
                for (n, _) in &src.notes {
                    let midi = i16::from(n.midi) + p.transpose;
                    if !(0..=127).contains(&midi) {
                        return Err(format!(
                            "Transposing clip '{}' would put a note outside the MIDI range of 0 to 127.",
                            p.id
                        ));
                    }
                    let id = if i == 0 {
                        format!("{}:{}", p.uid, n.id)
                    } else {
                        format!("{}:{}_r{i}", p.uid, n.id)
                    };
                    if check_ids {
                        let token = &id[p.uid.len() + 1..];
                        if token.len() > 128
                            || (p.repeat > 1 && !instances.insert(token.to_owned()))
                        {
                            return Err(
                                "Expanded note IDs must be unique and at most 128 bytes.".into()
                            );
                        }
                    }
                    notes.push(Note {
                        id,
                        source_id: format!("{}:{}", p.pattern, n.id),
                        start: n.start + src.length * i as f64,
                        midi: midi as u8,
                        length: n.length,
                        velocity: n.velocity,
                    });
                }
            }
            definition.checked_repeats = definition.checked_repeats.max(p.repeat);
            let destination = if p.frozen {
                &mut track.frozen_clips
            } else {
                &mut track.clips
            };
            destination.push(Clip {
                uid: p.uid,
                id: p.id,
                media: None,
                pattern: p.pattern,
                line: p.line,
                pattern_line: definition.line,
                start,
                length,
                notes,
            });
        }
        track_versions::partition(r, &mut track, owners)?;
        if !track.frozen_clips.is_empty()
            && (track.clips.len() != 1 || track.clips[0].media.is_none())
        {
            r.at = track.line;
            return Err("A frozen track requires exactly one active media clip. Thaw it before changing placements.".into());
        }
        for slot in &mut track.inserts {
            if let Some((line, mut device)) = devices.remove(&(track.id.clone(), slot.id.clone())) {
                if let Some(state) = states.get(&device.instance_id)
                    && let Err(reason) = validate_device_state(&device, state)
                {
                    r.at = line;
                    return Err(reason);
                }
                if let Some((_, map)) = instrument_keys.remove(&device.instance_id) {
                    track
                        .key_maps
                        .instances
                        .insert(device.instance_id.clone(), map);
                }
                // The source retains each device's original switch and state.
                // The rendered placement already contains this chain, so neither
                // playback nor later exports may run it or admit its keys again.
                device.bypassed |= !track.frozen_clips.is_empty();
                slot.device = Some(device);
            }
        }
        project.tracks.push(track);
    }
    if let Some((line, _)) = devices.into_values().min_by_key(|(line, _)| *line) {
        r.at = line;
        return Err("Unknown plugin insert. Move or remove its device first.".into());
    }
    if let Some((line, _)) = instrument_keys.into_values().min_by_key(|(line, _)| *line) {
        r.at = line;
        return Err("A key map requires a placed instrument instance.".into());
    }
    if let Err((index, reason)) = crate::edit::parts::validate(&project) {
        r.at = part_lines[index];
        return Err(reason);
    }
    mix_snapshots::validate(&project)?;
    track_groups::validate(r, &project)?;
    macros.resolve(r, &mut project, states)?;
    vca::validate(r, &project)?;
    curves.resolve(r, &mut project)?;
    project.validate_ara_bindings()?;
    if let Some(line) = modulation_line
        && let Err(reason) = project.modulation.plan(&project)
    {
        r.at = line;
        return Err(reason);
    }
    if let Err((line, reason)) = crate::audio::validate_routing(&project) {
        // For a single destination, highlight its line. Otherwise identify the strip.
        r.at = lines
            .skip(line)
            .take_while(|row| row.split("//").next().unwrap().trim() != "end")
            .position(|row| {
                matches!(
                    row.split_whitespace().next(),
                    Some("output" | "send" | "insert")
                )
            })
            .map_or(line, |i| line + i + 1);
        return Err(reason);
    }
    Ok(project)
}

pub fn parse(source: &str) -> Result<Project, String> {
    parse_with_id(source, &crate::identity::fresh())
}

pub fn parse_with_id(source: &str, temporary_id: &str) -> Result<Project, String> {
    parse_document(source, temporary_id).map(|(project, _)| project)
}

pub(crate) fn parse_with_states(source: &str) -> Parsed<(Project, Index)> {
    parse_document(source, &crate::identity::fresh())
}

pub(crate) fn parse_document(source: &str, temporary_id: &str) -> Parsed<(Project, Index)> {
    parse_detailed(source, temporary_id, None)
        .map_err(|(line, message)| format!("Line {line}: {message}"))
}

pub(crate) fn diagnostic(source: &str) -> Option<Diagnostic> {
    parse_detailed(source, "draft", None)
        .err()
        .map(|(line, message)| Diagnostic::new(source, line, message))
}

fn parse_detailed(
    source: &str,
    temporary_id: &str,
    cache: Option<&mut ParseCache>,
) -> Result<(Project, Index), (usize, String)> {
    if source.len() > source::MAX_BYTES {
        return Err((1, "Project file exceeds 4 MiB.".into()));
    }
    let mut r = Reader::new(source.strip_prefix('\u{feff}').unwrap_or(source));
    let mut states = Index::new();
    let mut patterns = incremental::Patterns::new(cache);
    let project = read(&mut r, temporary_id, &mut states, &mut patterns)
        .map_err(|message| (r.at.max(1), message))?;
    if source.contains(crate::model::network::PREFIX) {
        crate::edit::validate_networks(&project, source).map_err(|message| {
            let line = source
                .lines()
                .position(|line| line.trim_start().starts_with(crate::model::network::PREFIX));
            (line.unwrap_or_default() + 1, message)
        })?;
    }
    patterns.commit();
    Ok((project, states))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = r#"velto 1
title "Drum // \"Brass\" \\ Room" // trailing comment
meter 3/8
tempo 120
bars 4
section 3 "B"
section 1 "A"
track keys "Electric piano"
    color #12ABef
    sound triangle
    gain -12.5
    pan -0.25
    solo true
    clip first 2:1.5 motif transpose 12 repeat 2
end
pattern motif 1
    note 1:1 C4+E4+Gb4 1.5
    step 35 "x. .x" 72
end
finish"#;

    #[test]
    fn vst2_requires_matching_component_state_and_preserves_legacy_vst3_ids() {
        let blob = format!("sha256:1:{}", "a".repeat(64));
        let source = SOURCE.replace("    gain", "    insert slot 0\n    gain").replace(
            "finish",
            &format!(
                "plugin_state fx vst2_deadbeef 1 {blob}\nplugin_device fx keys slot vst2 deadBeef - on\nfinish"
            ),
        );
        let (project, states) = parse_with_states(&source).unwrap();
        let device = project.plugin_devices().next().unwrap().3;
        assert_eq!(device.class_id, "DEADBEEF");
        assert_eq!(states["fx"].plugin, "vst2_DEADBEEF");
        assert_eq!(states["fx"].plugin, device.plugin_id());
        for (from, to, reason) in [
            ("deadBeef", "00000000", "uniqueID"),
            ("vst2_deadbeef", "vst2_00000000", "uniqueID"),
            ("vst2_deadbeef", "vst2_FFFFFFF", "uniqueID"),
            ("vst2_deadbeef 1", "vst2_deadbeef 2", "version 1"),
            ("vst2_deadbeef", "vst2_DEADBEE0", "another processor"),
            ("vst2_deadbeef", "clap_legacy", "another processor"),
            ("vst2_deadbeef", "mock_rack", "another processor"),
            ("vst2 deadBeef", "clap deadBeef", "another processor"),
            ("vst2 deadBeef", "dll deadBeef", "Expected vst3"),
        ] {
            let error = parse(&source.replace(from, to)).unwrap_err();
            assert!(error.contains(reason), "{to}: {error}");
        }
        let controller = source.replace(&blob, &format!("{blob} {blob}"));
        assert!(
            parse(&controller)
                .unwrap_err()
                .contains("component stream only")
        );
        let vst3 = source.replace("vst2 deadBeef", "vst3 00112233445566778899AABBCCDDEEFF");
        assert!(parse(&vst3).unwrap_err().contains("another processor"));
        let legacy = vst3.replace("vst2_deadbeef 1", "mock_rack 7");
        let (_, states) =
            parse_with_states(&legacy.replace(&blob, &format!("{blob} {blob}"))).unwrap();
        assert_eq!(states["fx"].version, 7);
        assert!(states["fx"].controller.is_some());
    }

    #[test]
    fn audio_unit_state_and_curves_keep_their_format_offline() {
        let blob = format!("sha256:1:{}", "a".repeat(64));
        let cid = "61756d756162636441424344";
        for (key, other) in [("auv2", "auv3"), ("auv3", "auv2")] {
            let unplaced = SOURCE.replace(
                "finish",
                &format!("plugin_state fx {key}_{cid} 1 {blob}\nfinish"),
            );
            let (_, states) = parse_with_states(&unplaced).unwrap();
            assert_eq!(
                states["fx"].plugin,
                format!("{key}_61756D756162636441424344")
            );
            for bad in [
                unplaced.replace(cid, "000000006162636441424344"),
                unplaced.replace(cid, "1234"),
                unplaced.replace(" 1 sha256", " 2 sha256"),
                unplaced.replace(&blob, &format!("{blob} {blob}")),
            ] {
                assert!(parse(&bad).is_err());
            }
            let address = format!("plugin:fx:{key}_42");
            let source = unplaced
                .replace("    gain", "    insert slot 0\n    gain")
                .replace(
                    "finish",
                    &format!(
                        "plugin_device fx keys slot {key} {cid} - bypass\n\
                    curve_source shape 1\ncurve_point shape p 0 0.5 linear\n\
                    curve_instance lane shape 0 1 {address} m 0 1\nfinish"
                    ),
                );
            let project = parse(&source).unwrap();
            let device = project.plugin_devices().next().unwrap().3;
            assert_eq!(device.plugin_id(), states["fx"].plugin);
            assert!(device.bypassed);
            assert_eq!(project.curve_target(&address).unwrap().track(), "keys");
            assert!(parse(&source.replace(&address, &format!("plugin:fx:{other}_42"))).is_err());
            assert!(parse(&source.replace(&format!("{key}_"), &format!("{other}_"))).is_err());
        }
    }

    #[test]
    fn vst2_curves_resolve_only_on_the_matching_format_and_instance() {
        let source = SOURCE
            .replace("    gain", "    insert slot 0\n    gain")
            .replace(
                "finish",
                "curve_source shape 1\ncurve_point shape p 0 0 linear\n\
                 curve_instance lane shape 0 1 plugin:fx:vst2_0 m 0 1\n\
                 plugin_device fx keys slot vst2 ffffffff - on\nfinish",
            );
        let project = parse(&source).unwrap();
        let target = project.curve_target("plugin:fx:vst2_0").unwrap();
        assert_eq!(target.track(), "keys");
        for invalid in ["fx:vst3_0", "fx:clap_0", "fx:vst2_01", "other:vst2_0"] {
            assert!(parse(&source.replace("fx:vst2_0", invalid)).is_err());
        }
    }

    #[test]
    fn clap_parts_accept_canonical_outputs_and_keep_auxiliary_addresses_distinct() {
        let source = r#"velto 1
title "Wide outputs"
tempo 120
meter 4/4
bars 1
instrument_part main rack keys 1 1 "Keys"
instrument_part low rack bass 2 4294967295 "Bass"
track keys "Keys"
  insert instrument 0
  send part_low instrument:4294967294 bass -6
  send other instrument:4294967295 bass -9
end
track bass "Bass"
end
plugin_device rack keys instrument clap org.example.Rack - on
finish"#;
        for key in ["auv2", "auv3"] {
            let au = source.replace(
                "clap org.example.Rack",
                &format!("{key} 61756D756162636441424344"),
            );
            assert_eq!(parse(&au).unwrap().instrument_parts[1].output, u32::MAX);
        }
        let project = parse(source).unwrap();
        assert_eq!(project.instrument_parts[1].output, u32::MAX);
        let route = project.routing().unwrap();
        assert_eq!(
            route.timing[0].inserts[0].output_buses,
            [u32::MAX - 1, u32::MAX]
        );
        for output in ["0", "+1", "01", "-1", "4294967296"] {
            let bad = source.replace("keys 1 1", &format!("keys 1 {output}"));
            let error = parse(&bad).unwrap_err();
            assert!(error.starts_with("Line 6:"), "{output}: {error}");
            assert!(error.contains("instrument output"), "{output}: {error}");
        }
        assert!(parse(&source.replace("4294967294", "128")).is_err());
    }

    #[test]
    fn instrument_parts_resolve_forward_references_and_report_the_declaration_line() {
        let source = r#"velto 1
title "Parts"
tempo 120
meter 4/4
bars 4
instrument_part low rack bass 2 2 "Bass"// secondary first
instrument_part main rack keys 1 1 "Keys"
instrument_part solo other lead 1 1 "Lead" 1
track keys "Keys"
  insert instrument 0
  send part_low instrument:1 bass -6
end
track bass "Bass"
end
track lead "Lead"
  insert instrument 0
end
plugin_device rack keys instrument vst3 0123456789ABCDEF0123456789ABCDEF - on
plugin_device other lead instrument vst3 0123456789ABCDEF0123456789ABCDEF - on
finish"#;
        assert_eq!(parse(source).unwrap().instrument_parts.len(), 3);
        for (from, to, line) in [
            ("low rack bass", "low rack absent", 6),
            ("low rack bass", "low missing bass", 6),
            ("solo other", "main other", 8),
            ("solo other lead", "solo other bass", 8),
            (
                "send part_low",
                "send manual instrument:1 bass -9\n  send part_low",
                6,
            ),
            ("send part_low", "send manual", 6),
            ("\"Bass\"//", "\"Bass\u{2028}line\"//", 6),
            ("\"Bass\"//", "\"Bass\r\nline\"//", 6),
            ("\"Bass\"//", "\"Bass\" 1 2//", 6),
            ("\"Bass\"//", "\"Bass\"1//", 6),
        ] {
            let error = parse(&source.replace(from, to)).unwrap_err();
            assert!(error.starts_with(&format!("Line {line}:")), "{to}: {error}");
        }
    }

    #[test]
    fn automation_bounds_follow_meter_changes_after_the_track() {
        let song = |meter: &str, beat: f64| {
            SOURCE
                .replace(
                    "    gain -12.5",
                    &format!("    gain -12.5\n    point gain fade {beat} -6 linear"),
                )
                .replace("finish", &format!("meter_point change 3 {meter}\nfinish"))
        };
        let long = parse(&song("6/8", 18.0)).unwrap();
        assert_eq!(long.beats(), 18.);
        assert_eq!(long.tracks[0].automation[0].beat, long.beats());
        let short = parse(&song("2/8", 11.)).unwrap_err();
        assert!(short.contains("Automation point 'fade'"), "{short}");
    }

    #[test]
    fn forward_refs_and_relative_beats() {
        let p = parse(&format!("\u{feff}{}\r\n", SOURCE.replace('\n', "\r\n"))).unwrap();
        assert_eq!(p.title, "Drum // \"Brass\" \\ Room");
        assert_eq!(p.sections, [(1, "A".to_owned()), (3, "B".to_owned())]);
        assert_eq!((p.beats(), p.seconds_per_beat()), (12.0, 0.25));
        let t = &p.tracks[0];
        assert_eq!((t.color, t.sound), ([18, 171, 239], Sound::Triangle));
        assert_eq!(
            (t.gain_db, t.pan, t.solo, t.mute),
            (-12.5, -0.25, true, false)
        );
        let c = &t.clips[0];
        assert_eq!((t.line, c.line, c.pattern_line), (8, 14, 16));
        assert_eq!((c.start, c.length, c.notes.len()), (3.5, 6.0, 10));
        assert_eq!(
            c.notes.iter().take(5).map(|n| n.midi).collect::<Vec<_>>(),
            [72, 76, 78, 47, 47]
        );
        assert_eq!((c.notes[0].velocity, c.notes[4].velocity), (96, 72));
        assert_eq!(
            (c.notes[4].start, c.notes[4].length, c.notes[5].start),
            (2.25, 0.375, 3.0)
        );
    }

    #[test]
    fn diagnostics_identify_the_invalid_field() {
        let source = SOURCE.replace("tempo 120", "tempo NaN");
        assert_eq!(
            parse(&source).unwrap_err(),
            "Line 4: Tempo (BPM) must be between 20 and 400."
        );
    }

    #[test]
    fn points_to_the_source_line_on_bad_edits() {
        for (old, new, line) in [
            ("velto 1", "velto 2", 1),
            ("120", "NaN", 4),
            ("3/8", "3/7", 3),
            ("3 \"B\"", "1 \"B\"", 7),
            ("track keys", "track 1x", 8),
            ("#12ABef", "#xx1234", 9),
            ("triangle", "other", 10),
            ("-12.5", "inf", 11),
            ("pan -0.25", "pan -2", 12),
            ("solo true", "solo no", 13),
            ("motif transpose", "missing transpose", 14),
            ("repeat 2", "repeat 3", 14),
            ("transpose 12", "transpose 95", 14),
            ("2:1.5", "2:NaN", 14),
            ("1:1 C4", "1:3.5 C4", 17),
            ("C4", "C11", 17),
            ("Gb4 1.5", "Gb4 NaN", 17),
            ("x. .x", "X.x.", 18),
            (" 72", " 128", 18),
            (" 72", "72", 18),
            ("finish", "// unfinished", 20),
            ("finish", "finish\nextra", 21),
        ] {
            let message = parse(&SOURCE.replace(old, new)).unwrap_err();
            assert!(
                message.starts_with(&format!("Line {line}: ")),
                "{new} => {message}"
            );
        }
    }

    #[test]
    fn bounds_identifiers_and_defaults() {
        let source =
            "velto 1\ntitle \"ABC\"\nmeter 4/4\ntempo 98.2\nbars 256\ntrack x \"a\"\nend\nfinish";
        let p = parse(source).unwrap();
        let track = &p.tracks[0];
        assert!(track.clips.is_empty());
        assert_eq!(
            (track.sound, track.color, track.gain_db),
            (Sound::Sine, [126, 146, 252], -6.0)
        );
        for extra in [
            "end\ntrack x \"b\"",
            "pan 1\npan 0",
            "clip a 1:1 z\nclip a 1:1 z",
            "end\npattern a 1\nend\npattern a 1",
        ] {
            let msg = parse(&source.replace("end\nfinish", &format!("{extra}\nend\nfinish")))
                .unwrap_err();
            assert!(msg.contains("Duplicate"), "{msg}");
        }
        let too_many = format!(
            "clip a 1:1 p repeat 256\nend\npattern p 1\nstep C1 \"{}\"\nend\nfinish",
            "x".repeat(400)
        );
        assert!(
            parse(&source.replace("end\nfinish", &too_many))
                .unwrap_err()
                .contains("100,000")
        );
        assert_eq!((pitch("C-1").unwrap(), pitch("G9").unwrap()), (0, 127));
        assert_eq!(pitch("F#3"), pitch("Gb3"));
    }
}
