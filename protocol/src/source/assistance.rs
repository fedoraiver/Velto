use super::{Kind, MAX_LINE, Token, line_tokens};
use serde::Serialize;

// Signatures are hints, never a second validator. The engine Reader owns
// syntax, ranges, duplicate checks and forward reference resolution.
const PROJECT: &[&str] = &[
    "velto 1 [id project_id]",
    "title \"name\"",
    "tempo bpm",
    "meter numerator/denominator [groups lengths] [accents lengths]",
    "bars count",
    "section bar \"name\"",
    "track id \"name\"",
    "modulation json",
    "vca id \"name\" gain_db active|paused live|muted",
    "mix_snapshot id count \"name\"",
    "mix_track snapshot_id track_id mix_uid gain_db pan mute solo",
    "parameter_macro id value \"name\"",
    "macro_target macro_id address min max forward|reverse [binding_id]",
    "track_group id active|paused gain,pan,color,mute,solo|none track track [more_tracks]",
    "pattern id bars | beats length",
    "tempo_point id bar:beat bpm [step|linear]",
    "meter_point id bar numerator/denominator [groups lengths] [accents lengths]",
    "instrument_key instance midi [options]",
    "instrument_part id instance track midi_channel output \"name\" [mixer_insert]",
    "plugin_device instance track slot format class_id fingerprint on|bypass",
    "plugin_state instance plugin version component [controller]",
    "curve_source id length",
    "curve_point source id beat value linear|hold|bezier [options]",
    "curve_instance id source start length target transform from to [options]",
    "curve_preset id [stages]",
    "media id \"path\" [seconds | frames count sample_rate]",
    "finish",
];
const TRACK: &[&str] = &[
    "sound sine|triangle|saw|square|noise",
    "color #RRGGBB",
    "mix_uid id",
    "gain dB",
    "pan value",
    "mute true|false",
    "solo true|false",
    "midi_channel channel",
    "midi_processor id transpose semitones | velocity percent offset | scale_cc controller percent [bypass]",
    "key midi [name \"name\"] [comment \"text\"] [color #RRGGBB] [keyswitch]",
    "point parameter id beat value linear|hold",
    "output track_id|@master",
    "send id pre|post target gain_db",
    "insert id latency_frames",
    "track_version id active|inactive \"name\" [selected clip_id]",
    "clip id bar:beat pattern_id [repeat count] [transpose semitones] [uid value] [version id]",
    "frozen_clip id bar:beat pattern_id [options]",
    "frozen_media_clip id bar:beat media_id offset_seconds duration_seconds [options]",
    "media_clip id bar:beat media_id offset_seconds duration_seconds [options] [version id]",
    "end",
];
const VCA: &[&str] = &[
    "member track_id",
    "point gain id beat value linear|hold",
    "end",
];
const PATTERN: &[&str] = &[
    "note bar:beat pitch duration [velocity] [id key]",
    "step pitch \"cells\" [velocity] [id key]",
    "end",
];

fn name(signature: &str) -> &str {
    signature
        .split_once(' ')
        .map_or(signature, |(name, _)| name)
}

pub(super) fn signature(command: &str) -> Option<&'static str> {
    PROJECT
        .iter()
        .chain(TRACK)
        .chain(PATTERN)
        .chain(VCA)
        .copied()
        .find(|s| name(s) == command)
}

fn context(source: &str, offset: usize) -> Option<(usize, Vec<Token>)> {
    let start = source.get(..offset)?.rfind('\n').map_or(0, |i| i + 1);
    let line = source[start..].lines().next().unwrap_or_default();
    if line.len() > MAX_LINE || offset > start + line.len() {
        return None;
    }
    Some((start, line_tokens(line, start).collect()))
}

fn reference(command: &str, field: usize) -> Option<&'static str> {
    match (command, field) {
        ("macro_target", 1) => Some("parameter_macro"),
        ("mix_track", 1) => Some("mix_snapshot"),
        ("member", 1) | ("mix_track", 2) => Some("track"),
        ("mix_track", 3) => Some("mix_uid"),
        ("clip" | "frozen_clip", 3) => Some("pattern"),
        ("media_clip" | "frozen_media_clip", 3) => Some("media"),
        ("track_group", 4..) => Some("track"),
        ("output", 1) | ("send" | "instrument_part", 3) | ("plugin_device", 2) => Some("track"),
        ("instrument_part", 2) | ("instrument_key" | "plugin_state", 1) => Some("plugin_device"),
        ("curve_instance", 2) | ("curve_point", 1) => Some("curve_source"),
        _ => None,
    }
}

fn declarations<'a>(source: &'a str, kind: &'static str) -> impl Iterator<Item = (usize, &'a str)> {
    source.lines().enumerate().filter_map(move |(index, line)| {
        let line = if index == 0 {
            line.strip_prefix('\u{feff}').unwrap_or(line)
        } else {
            line
        };
        if line.len() > MAX_LINE {
            return None;
        }
        let line = line.trim_start();
        let id = super::word(
            line.strip_prefix(kind)?
                .strip_prefix(char::is_whitespace)?
                .trim_start(),
        );
        crate::identifier(id).then_some((index + 1, id))
    })
}

#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct Hover {
    pub start: usize,
    pub end: usize,
    pub signature: &'static str,
    pub declaration_line: Option<usize>,
}

pub fn hover(source: &str, offset: usize) -> Option<Hover> {
    let (_, fields) = context(source, offset)?;
    let (index, token) = fields
        .iter()
        .enumerate()
        .find(|(_, t)| (t.start..t.end).contains(&offset))?;
    if matches!(token.kind, Kind::String | Kind::Comment) {
        return None;
    }
    let command = &source[fields[0].start..fields[0].end];
    let mut declaration_line = None;
    if let Some(kind) = reference(command, index) {
        let id = &source[token.start..token.end];
        let mut matches = declarations(source, kind).filter(|(_, key)| *key == id);
        if let Some((line, _)) = matches.next()
            && matches.next().is_none()
        {
            declaration_line = Some(line);
        }
    }
    Some(Hover {
        start: token.start,
        end: token.end,
        signature: signature(command)?,
        declaration_line,
    })
}

#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct Completion {
    pub start: usize,
    pub end: usize,
    pub text: String,
}

fn commands(before: &str) -> &'static [&'static str] {
    for line in before.trim_start_matches('\u{feff}').lines().rev() {
        match super::word(line.trim_start()) {
            "pattern" => return PATTERN,
            "track" => return TRACK,
            "vca" => return VCA,
            "end" => break,
            _ => {}
        }
    }
    PROJECT
}

/// Offer explicit, local edits only at a token end or in empty space.
pub fn complete(source: &str, offset: usize) -> Vec<Completion> {
    let Some((line, fields)) = context(source, offset) else {
        return vec![];
    };
    let mut index = fields.partition_point(|t| t.start < offset);
    if fields.get(index).is_some_and(|t| t.start == offset) {
        return vec![];
    }
    let mut start = offset;
    if let Some(prev) = index.checked_sub(1).and_then(|i| fields.get(i))
        && prev.end >= offset
    {
        if prev.end > offset || matches!(prev.kind, Kind::String | Kind::Comment) {
            return vec![];
        }
        index -= 1;
        start = prev.start;
    }
    let prefix = &source[start..offset];
    let item = |key: &str| Completion {
        start,
        end: offset,
        text: key.to_owned(),
    };
    let accepts = |key: &str| key != prefix && key.starts_with(prefix);
    if index == 0 {
        return commands(&source[..line])
            .iter()
            .map(|s| name(s))
            .filter(|key| accepts(key))
            .map(item)
            .collect();
    }
    let command = &source[fields[0].start..fields[0].end];
    let Some(kind) = reference(command, index) else {
        return vec![];
    };
    declarations(source, kind)
        .map(|(_, id)| id)
        .filter(|key| accepts(key))
        .take(32)
        .map(item)
        .collect()
}
