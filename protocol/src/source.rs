//! Velto 1 source assistance. All ranges are half-open UTF-8 byte offsets
//! into one caller-supplied snapshot, including its BOM and line endings.
mod assistance;
pub use assistance::{Completion, Hover, complete, hover};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub const MAX_BYTES: usize = 4 * 1024 * 1024;
pub const MAX_LINE: usize = 16 * 1024;
pub const LIVE_BYTES: usize = 256 * 1024;
pub const MAX_TOKENS: usize = 16_384;

#[derive(Clone, Copy, Debug, Deserialize, Serialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Method {
    Initialize,
    Open,
    Change,
    Diagnostics,
    Completion,
    Hover,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Diagnostic {
    pub line: usize,
    pub start: usize,
    pub end: usize,
    pub message: String,
}

impl Diagnostic {
    pub fn new(source: &str, line: usize, message: String) -> Self {
        let start: usize = source
            .split_inclusive('\n')
            .take(line.saturating_sub(1))
            .map(str::len)
            .sum();
        let body = source[start..].lines().next().unwrap_or_default();
        Self {
            line,
            start,
            end: start + body.len(),
            message,
        }
    }
}

/// Shared with the engine's strict Reader, including adjacent comments.
pub fn word(rest: &str) -> &str {
    let token = rest.split_whitespace().next().unwrap_or_default();
    token.split_once("//").map_or(token, |(word, _)| word)
}

/// Consume one quoted field. Even on a bad escape return its full raw extent
/// for highlighting. The strict reader still rejects the first error.
pub fn quoted(rest: &str, mut push: impl FnMut(char)) -> (&str, Result<(), &'static str>) {
    let Some(body) = rest.strip_prefix('"') else {
        return ("", Err("Enclose the text in double quotes."));
    };
    let mut chars = body.chars();
    let mut result = Ok(());
    let mut empty = true;
    while let Some(c) = chars.next() {
        let c = match c {
            '"' => {
                let tail = chars.as_str();
                if empty {
                    result = result.and(Err("Text cannot be empty."));
                } else if !tail.is_empty()
                    && !tail.starts_with("//")
                    && !tail.starts_with(char::is_whitespace)
                {
                    result = result.and(Err(
                        "Add a space between the closing quote and the next argument.",
                    ));
                }
                return (&rest[..rest.len() - tail.len()], result);
            }
            '\\' => match chars.next() {
                Some(c @ ('\\' | '"')) => c,
                _ => {
                    result = Err("Only double quotes and backslashes can be escaped.");
                    continue;
                }
            },
            c => c,
        };
        empty &= c.is_whitespace();
        push(c);
    }
    (rest, result.and(Err("Missing closing double quote.")))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Keyword,
    Identifier,
    Number,
    String,
    Comment,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Token {
    pub start: usize,
    pub end: usize,
    pub kind: Kind,
}

fn classify(command: &str, index: usize, text: &str, previous: &str) -> Kind {
    if index == 0 && assistance::signature(text).is_some() {
        return Kind::Keyword;
    }
    if matches!(command, "note" | "step") && previous == "id" {
        return Kind::Identifier;
    }
    if matches!(
        (command, index, text),
        ("velto", 2, "id")
            | ("pattern", 2, "beats")
            | ("midi_processor", 2, "transpose" | "velocity" | "scale_cc")
            | ("midi_processor", 4.., "bypass")
            | ("note" | "step", 3.., "id")
            | ("clip" | "frozen_clip", 4.., "repeat" | "transpose" | "uid")
            | ("clip", 4.., "version")
            | ("media_clip", 6.., "version")
            | ("track_version", 2, "active" | "inactive")
            | ("track_version", 4, "selected")
            | ("media", 3, "frames")
            | ("meter" | "meter_point", 2.., "groups" | "accents")
            | (
                "key" | "instrument_key",
                2..,
                "name" | "comment" | "color" | "keyswitch"
            )
            | (
                "media_clip" | "frozen_media_clip",
                6..,
                "uid"
                    | "gain_db"
                    | "fade_in_seconds"
                    | "fade_out_seconds"
                    | "fade_in_shape"
                    | "fade_out_shape"
                    | "reverse"
                    | "muted"
                    | "pitch_semitones"
                    | "stretch_ratio"
                    | "envelope"
                    | "warp"
            )
    ) {
        return Kind::Keyword;
    }
    if matches!((command, index), ("step", 1) | ("note", 2))
        || text.starts_with('#')
        || text.starts_with(|c: char| c.is_ascii_digit() || matches!(c, '+' | '-' | '.'))
            && (text.parse::<f64>().is_ok()
                || text
                    .split([':', '/', '+', ','])
                    .all(|part| part.parse::<f64>().is_ok()))
    {
        return Kind::Number;
    }
    Kind::Identifier
}

/// Recovery is line-local. An unfinished string cannot hide later declarations.
fn line_tokens(line: &str, offset: usize) -> impl Iterator<Item = Token> + '_ {
    let mut rest = if offset == 0 {
        line.strip_prefix('\u{feff}').unwrap_or(line)
    } else {
        line
    };
    let mut command = "";
    let mut previous = "";
    let mut index = 0;
    std::iter::from_fn(move || {
        rest = rest.trim_start();
        if rest.is_empty() || line.len() > MAX_LINE {
            return None;
        }
        let start = offset + line.len() - rest.len();
        let (raw, kind) = if rest.starts_with("//") {
            (rest, Kind::Comment)
        } else if rest.starts_with('"') {
            (quoted(rest, |_| {}).0, Kind::String)
        } else {
            let raw = word(rest);
            if index == 0 {
                command = raw;
            }
            (raw, classify(command, index, raw, previous))
        };
        previous = raw;
        index += 1;
        rest = &rest[raw.len()..];
        Some(Token {
            start,
            end: start + raw.len(),
            kind,
        })
    })
}

/// Return only styled spans. The caller must keep all gaps and any plain tail.
pub fn tokens(source: &str) -> impl Iterator<Item = Token> + '_ {
    let source = if source.len() > LIVE_BYTES {
        ""
    } else {
        source
    };
    source
        .split_inclusive('\n')
        .scan(0, |start, line| {
            let offset = *start;
            *start += line.len();
            let body = line.strip_suffix('\n').unwrap_or(line);
            Some(line_tokens(body.strip_suffix('\r').unwrap_or(body), offset))
        })
        .flatten()
        .take(MAX_TOKENS)
}

#[cfg(test)]
mod tests;
