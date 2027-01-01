//! Uncompressed MusicXML partwise input. Never resolve a DTD, link or entity.
use super::{Checked, MAX_MEASURES, MAX_PARTS, MAX_XML};
use crate::{
    edit::quoted,
    format::MAX_NOTES,
    model::{BeatRange, time_map::Grouping},
};
use roxmltree::Node;
use std::{
    collections::{HashMap, HashSet},
    fmt::Write,
};

fn child<'a, 'i>(node: Node<'a, 'i>, tag: &str) -> Option<Node<'a, 'i>> {
    node.children().find(|n| n.has_tag_name(tag))
}

fn field<'a, 'i>(node: Node<'a, 'i>, tag: &str) -> Checked<&'a str> {
    let mut values = node.children().filter(|n| n.has_tag_name(tag));
    let value = values.next();
    if values.next().is_some() {
        return Err(format!("Duplicate MusicXML {tag}."));
    }
    value
        .and_then(|n| n.text())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| format!("Missing MusicXML {tag}."))
}

fn number(node: Node<'_, '_>, tag: &str) -> Checked<i64> {
    field(node, tag)?
        .parse()
        .map_err(|_| format!("Expected an integer MusicXML {tag}."))
}

fn optional_number(node: Node<'_, '_>, tag: &str) -> Checked<i64> {
    if child(node, tag).is_some() {
        number(node, tag)
    } else {
        Ok(0)
    }
}

fn label(s: &str) -> Checked<String> {
    let s = s.trim();
    if s.is_empty() || s.len() > 1024 || s.chars().any(char::is_control) {
        return Err("Use a single-line score or part name up to 1024 bytes.".into());
    }
    Ok(quoted(s))
}

#[derive(Clone, PartialEq)]
struct Meter {
    n: u32,
    d: u32,
    grouping: Grouping,
}

impl Meter {
    fn parse(time: Node<'_, '_>) -> Checked<Self> {
        if time.children().filter(|n| n.has_tag_name("beats")).count() != 1
            || time
                .children()
                .filter(|n| n.has_tag_name("beat-type"))
                .count()
                != 1
        {
            return Err("Use one denominator per MusicXML time signature.".into());
        }
        let mut groups = Grouping::parse_lengths(field(time, "beats")?)?;
        let n = groups.iter().copied().map(u32::from).sum();
        if groups.len() == 1 {
            groups.clear();
        }
        let d = number(time, "beat-type")?;
        if !(1..=32).contains(&n) || !matches!(d, 1 | 2 | 4 | 8 | 16) {
            return Err(
                "Invalid MusicXML meter. Use 1 to 32 beats and a denominator of 1, 2, 4, 8 or 16."
                    .into(),
            );
        }
        Ok(Self {
            n,
            d: d as u32,
            grouping: Grouping {
                groups,
                accents: Vec::new(),
            },
        })
    }
}

struct Event {
    start: f64,
    end: f64,
    midi: u8,
    velocity: u8,
}

fn pitch(node: Node<'_, '_>, transpose: i64) -> Checked<u8> {
    let key = match field(node, "step")? {
        "C" => 0,
        "D" => 2,
        "E" => 4,
        "F" => 5,
        "G" => 7,
        "A" => 9,
        "B" => 11,
        _ => return Err("Invalid MusicXML pitch step.".into()),
    };
    let alter = if child(node, "alter").is_some() {
        let value = field(node, "alter")?
            .parse::<f64>()
            .map_err(|_| "Invalid MusicXML alteration.")?;
        if value.fract() != 0. || !(-12.0..=12.0).contains(&value) {
            return Err("MusicXML pitch alterations must resolve to whole semitones.".into());
        }
        value as i64
    } else {
        0
    };
    let octave = number(node, "octave")?;
    if !(-1..=9).contains(&octave) {
        return Err("MusicXML octave is outside -1 to 9.".into());
    }
    let midi = (octave + 1) * 12 + key + alter + transpose;
    if !(0..=127).contains(&midi) {
        return Err("Concert pitch is outside MIDI 0 to 127.".into());
    }
    Ok(midi as u8)
}

fn dynamics(value: &str) -> Checked<u8> {
    // MusicXML dynamics are percentages of MIDI forte (90).
    let n = value
        .parse::<f64>()
        .map_err(|_| "Invalid MusicXML dynamics.")?;
    let velocity = (n * 0.9).round();
    if !(1.0..=127.0).contains(&velocity) {
        return Err("MusicXML dynamics must resolve to velocity 1 to 127.".into());
    }
    Ok(velocity as u8)
}

fn tie(node: Node<'_, '_>) -> Checked<(bool, bool)> {
    let (mut start, mut stop) = (false, false);
    let sound = node.children().filter(|n| n.has_tag_name("tie"));
    let notation = node
        .children()
        .filter(|n| n.has_tag_name("notations"))
        .flat_map(|n| n.children().filter(|c| c.has_tag_name("tied")));
    for t in sound.chain(notation) {
        match t.attribute("type") {
            Some("start") => start = true,
            Some("stop") => stop = true,
            Some("continue") => {
                start = true;
                stop = true;
            }
            _ => return Err("Invalid MusicXML tie type.".into()),
        }
    }
    Ok((start, stop))
}

#[derive(Default)]
struct Lane {
    notes: Vec<Event>,
    open: HashMap<(String, String, u8), usize>,
    divisions: i64,
    transpose: i64,
    velocity: Option<u8>,
}

impl Lane {
    fn attributes(&mut self, node: Node<'_, '_>) -> Checked<()> {
        if child(node, "divisions").is_some() {
            self.divisions = number(node, "divisions")?;
            if !(1..=10_080_000).contains(&self.divisions) {
                return Err("Expected 1 to 10080000 MusicXML divisions per quarter.".into());
            }
        }
        if let Some(t) = child(node, "transpose") {
            if t.attribute("number").is_some() || child(t, "double").is_some() {
                return Err("Use a single chromatic transposition per part.".into());
            }
            let c = number(t, "chromatic")?;
            let o = optional_number(t, "octave-change")?;
            if !(-127..=127).contains(&c) || !(-10..=10).contains(&o) {
                return Err("Invalid MusicXML transposition.".into());
            }
            self.transpose = c + o * 12;
        }
        Ok(())
    }

    fn push(&mut self, node: Node<'_, '_>, start: f64, end: f64) -> Checked<()> {
        let mut pitches = node.children().filter(|n| n.has_tag_name("pitch"));
        let p = pitches
            .next()
            .ok_or("Only pitched MIDI notes and rests are supported.")?;
        if pitches.next().is_some() {
            return Err("Expected one MusicXML pitch per note.".into());
        }
        let midi = pitch(p, self.transpose)?;
        let velocity = node
            .attribute("dynamics")
            .map(dynamics)
            .transpose()?
            .or(self.velocity)
            .unwrap_or(96);
        let key = |tag| -> Checked<String> {
            if child(node, tag).is_none() {
                return Ok("1".into());
            }
            let s = field(node, tag)?;
            if s.len() > 64 {
                return Err("MusicXML voice or staff identifier is too long.".into());
            }
            Ok(s.into())
        };
        let id = (key("voice")?, key("staff")?, midi);
        let (begin, stop) = tie(node)?;
        let index = if stop {
            let i = self
                .open
                .remove(&id)
                .ok_or("MusicXML tie stop has no matching start.")?;
            if !BeatRange::same_beat(self.notes[i].end, start) {
                return Err("Tied notes must be contiguous.".into());
            }
            self.notes[i].end = end;
            i
        } else {
            self.notes.push(Event {
                start,
                end,
                midi,
                velocity,
            });
            self.notes.len() - 1
        };
        if begin && self.open.insert(id, index).is_some() {
            return Err("Ambiguous simultaneous MusicXML ties.".into());
        }
        Ok(())
    }

    fn measure(
        &mut self,
        m: Node<'_, '_>,
        meter: &Meter,
        origin: f64,
        remaining: &mut usize,
    ) -> Checked<()> {
        let mut cursor = 0_i64;
        let mut previous = None;
        let mut moved = false;
        for node in m.children().filter(|n| n.is_element()) {
            let kind = node.tag_name().name();
            match kind {
                "attributes" => {
                    if moved {
                        return Err(
                            "Mid-measure MusicXML attribute changes are unsupported.".into()
                        );
                    }
                    self.attributes(node)?;
                    continue;
                }
                "direction" | "sound" => {
                    let sound = if kind == "sound" {
                        Some(node)
                    } else {
                        child(node, "sound")
                    };
                    if let Some(v) = sound.and_then(|s| s.attribute("dynamics")) {
                        self.velocity = Some(dynamics(v)?);
                    }
                    continue;
                }
                "note" | "forward" | "backup" => {}
                _ => continue,
            }
            moved = true;
            if self.divisions == 0 {
                return Err("Set MusicXML divisions before the first duration.".into());
            }
            let duration = number(node, "duration")?;
            if duration <= 0 || duration > self.divisions * 128 {
                return Err("MusicXML duration must be positive and fit in the measure.".into());
            }
            let chord = child(node, "chord").is_some();
            let start = if chord {
                previous.ok_or("MusicXML chord has no preceding pitched note.")?
            } else {
                cursor
            };
            let end = if kind == "backup" {
                start - duration
            } else {
                start + duration
            };
            let unit = self.divisions * 4;
            if end < 0 || end * i64::from(meter.d) > unit * i64::from(meter.n) {
                return Err("MusicXML duration or cursor is outside the measure.".into());
            }
            if !chord {
                cursor = end;
            }
            previous = None;
            if kind != "note" {
                continue;
            }
            if child(node, "rest").is_some() {
                if chord || child(node, "pitch").is_some() {
                    return Err("Invalid pitched MusicXML rest.".into());
                }
                continue;
            }
            if child(node, "grace").is_some()
                || node.attribute("attack").is_some()
                || node.attribute("release").is_some()
            {
                return Err(
                    "Use measured notes without independent attack or release offsets.".into(),
                );
            }
            previous = Some(start);
            *remaining = remaining
                .checked_sub(1)
                .ok_or("MusicXML exceeds the note limit.")?;
            let beat = |tick: i64| origin + (tick * i64::from(meter.d)) as f64 / unit as f64;
            self.push(node, beat(start), beat(end))?;
        }
        Ok(())
    }
}

fn meter_in(m: Node<'_, '_>) -> Checked<Option<Meter>> {
    let mut times = m
        .children()
        .filter(|n| n.has_tag_name("attributes"))
        .flat_map(|n| n.children().filter(|n| n.has_tag_name("time")));
    let meter = times.next().map(Meter::parse).transpose()?;
    if times.next().is_some() {
        return Err("Use one MusicXML time signature per measure.".into());
    }
    Ok(meter)
}

pub(super) fn decode(xml: &str, reserved: &HashSet<String>) -> Checked<String> {
    if xml.len() > MAX_XML
        || xml.contains("<!ENTITY")
        || xml.matches('=').take(100_001).count() > 100_000
    {
        return Err("MusicXML exceeds input limits or contains entity declarations.".into());
    }
    // Many writers include the standard external DTD declaration. Ignore it without
    // fetching anything. Reject internal subsets and any further declarations.
    let mut cleaned;
    let xml = if let Some(pos) = xml.find("<!DOCTYPE") {
        let rest = &xml[pos..];
        let end = rest
            .find('>')
            .ok_or("Unterminated MusicXML document type.")?;
        if !rest.starts_with("<!DOCTYPE score-partwise ")
            || rest[..end].contains(['[', ']'])
            || rest[end..].contains("<!DOCTYPE")
        {
            return Err("Unsupported MusicXML document type.".into());
        }
        cleaned = xml.to_owned();
        cleaned.replace_range(pos..pos + end + 1, "");
        &cleaned
    } else {
        xml
    };
    let doc = roxmltree::Document::parse_with_options(
        xml,
        roxmltree::ParsingOptions {
            allow_dtd: false,
            nodes_limit: 250_000,
            entity_resolver: None,
        },
    )
    .map_err(|e| format!("Invalid MusicXML: {e}"))?;
    let root = doc.root_element();
    if !root.has_tag_name("score-partwise") {
        return Err("Expected an uncompressed score-partwise MusicXML document.".into());
    }
    for node in doc.descendants() {
        if node.is_pi()
            || matches!(
                node.tag_name().name(),
                "repeat"
                    | "ending"
                    | "measure-repeat"
                    | "multiple-rest"
                    | "octave-shift"
                    | "unpitched"
                    | "senza-misura"
            )
        {
            return Err(
                "Expand repeats and octave shifts and use measured, pitched MusicXML notes.".into(),
            );
        }
    }
    let title = child(root, "work")
        .and_then(|w| child(w, "work-title"))
        .or_else(|| child(root, "movement-title"))
        .and_then(|n| n.text())
        .unwrap_or("MusicXML");
    let list = child(root, "part-list").ok_or("Missing MusicXML part list.")?;
    let mut names = HashMap::new();
    for part in list.children().filter(|n| n.has_tag_name("score-part")) {
        let id = part
            .attribute("id")
            .filter(|s| !s.is_empty() && s.len() <= 128)
            .ok_or("Invalid MusicXML part ID.")?;
        let name = child(part, "part-name")
            .and_then(|n| n.text())
            .unwrap_or(id);
        if names.len() >= MAX_PARTS || names.insert(id, label(name)?).is_some() {
            return Err("Use up to 128 unique MusicXML parts.".into());
        }
    }
    let parts: Vec<_> = root.children().filter(|n| n.has_tag_name("part")).collect();
    if parts.is_empty() || parts.len() != names.len() {
        return Err("MusicXML part list does not match the score.".into());
    }
    let mut meters = Vec::new();
    for m in parts[0].children().filter(|n| n.has_tag_name("measure")) {
        let meter = meter_in(m)?
            .or_else(|| meters.last().cloned())
            .ok_or("Specify an initial MusicXML time signature.")?;
        meters.push(meter);
    }
    let bars = meters.len();
    if !(1..=4096).contains(&bars) || bars * parts.len() > MAX_MEASURES {
        return Err("Use 1 to 4096 bars and at most 32768 measures across all parts.".into());
    }
    let tempo = parts[0]
        .children()
        .find(|n| n.has_tag_name("measure"))
        .and_then(|m| {
            m.descendants().find_map(|n| {
                n.has_tag_name("sound")
                    .then(|| n.attribute("tempo"))
                    .flatten()
            })
        })
        .unwrap_or("120")
        .parse::<f64>()
        .map_err(|_| "Invalid MusicXML tempo.")?;
    if !(20.0..=400.0).contains(&tempo) {
        return Err("MusicXML tempo must be between 20 and 400 BPM.".into());
    }
    let first = &meters[0];
    let mut source = format!(
        "velto 1\ntitle {}\ntempo {tempo}\nmeter {}/{}{}\nbars {bars}\n",
        label(title)?,
        first.n,
        first.d,
        first.grouping
    );
    for (i, m) in meters.iter().enumerate().skip(1) {
        if *m != meters[i - 1] {
            writeln!(
                source,
                "meter_point m{i} {} {}/{}{}",
                i + 1,
                m.n,
                m.d,
                m.grouping
            )
            .unwrap();
        }
    }
    let beats = meters.iter().map(|m| m.n).sum::<u32>();
    let mut ids = (0..)
        .map(|i| format!("score{i}"))
        .filter(|id| !reserved.contains(id));
    let mut remaining = MAX_NOTES;
    for (i, part) in parts.into_iter().enumerate() {
        let name = part
            .attribute("id")
            .and_then(|id| names.remove(id))
            .ok_or("Unknown or duplicate MusicXML part.")?;
        let mut lane = Lane::default();
        let mut origin = 0.;
        let measures: Vec<_> = part
            .children()
            .filter(|n| n.has_tag_name("measure"))
            .collect();
        if measures.len() != bars {
            return Err("MusicXML parts must have the same number of measures.".into());
        }
        for (j, (measure, meter)) in measures.into_iter().zip(&meters).enumerate() {
            if measure.attribute("implicit") == Some("yes") {
                return Err("Write pickups as full measures with rests.".into());
            }
            if i != 0 && meter_in(measure)?.is_some_and(|m| (m.n, m.d) != (meter.n, meter.d)) {
                return Err("MusicXML parts disagree on the time signature.".into());
            }
            lane.measure(measure, meter, origin, &mut remaining)
                .map_err(|e| format!("Part {}, measure {}: {e}", i + 1, j + 1))?;
            origin += f64::from(meter.n);
        }
        if !lane.open.is_empty() {
            return Err("MusicXML contains an unfinished tie.".into());
        }
        let id = ids.next().unwrap();
        writeln!(source,"track part{i} {name}\n  sound triangle\n  clip score 1:1 {id}\nend\npattern {id} beats {beats}").unwrap();
        // Pattern-local positions use the header numerator throughout the pattern.
        let width = f64::from(first.n);
        lane.notes.sort_by(|a, b| a.start.total_cmp(&b.start));
        for n in lane.notes {
            writeln!(
                source,
                "  note {}:{} {} {} {}",
                (n.start / width).floor() as u32 + 1,
                1. + n.start % width,
                n.midi,
                n.end - n.start,
                n.velocity
            )
            .unwrap();
        }
        source.push_str("end\n");
        if source.len() > MAX_XML {
            return Err("Converted MusicXML project exceeds 4 MiB.".into());
        }
    }
    source.push_str("finish\n");
    Ok(source)
}
