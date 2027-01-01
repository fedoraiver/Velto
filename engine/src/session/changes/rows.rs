//! Locate edits in validated text. Line numbers only identify objects inside one
//! revision. The patch retains their stable keys and the original bytes.
use super::{Document, Project};
use std::collections::HashMap;

pub(super) struct Row<'a> {
    pub key: String,
    pub text: &'a str,
    pub offset: usize,
    // A single chord or step line can own more than one source event.
    pub notes: Vec<String>,
}

pub(super) struct Rows<'a> {
    pub lines: Vec<Row<'a>>,
    pub positions: HashMap<String, usize>,
}

impl<'a> Rows<'a> {
    pub fn read(doc: &'a Document, managed: bool) -> Option<Self> {
        if doc.error.is_some() {
            return None;
        }
        Self::index(&doc.source, doc.project.as_ref()?, managed)
    }

    pub fn index(source: &'a str, project: &Project, managed: bool) -> Option<Self> {
        let mut lines = Vec::<Row<'a>>::new();
        let mut positions = HashMap::new();
        let mut clips = HashMap::new();
        let mut sources = HashMap::new();
        if managed {
            let linked_notes = project.curves.instances.iter().any(|i| i.note_id.is_some());
            for track in &project.tracks {
                for clip in track.all_clips() {
                    clips.insert(clip.line, &clip.uid);
                    if linked_notes {
                        for note in &clip.notes {
                            sources.insert(note.id.as_str(), note.source_id.as_str());
                        }
                    }
                }
            }
        }
        let mut event_ids = HashMap::<usize, Vec<String>>::new();
        let mut track = None;
        let mut pattern = None;
        let mut vca = None;
        let mut trivia = HashMap::<String, usize>::new();
        let mut in_comment = false;
        let mut offset = 0;
        for (index, text) in source.split_inclusive('\n').enumerate() {
            let start = offset;
            offset += text.len();
            // Only unquoted leading tokens are used as identifiers. Retain the
            // entire line, including quoted slashes, comments and terminators.
            let mut words = text.split("//").next()?.split_whitespace();
            let kind = words.next().unwrap_or("");
            let continued = std::mem::replace(&mut in_comment, kind.is_empty());
            let mut notes = Vec::new();
            let key = match kind {
                "track" => {
                    let id = words.next()?;
                    track = Some(id);
                    if !managed {
                        continue;
                    }
                    format!("track:{id}:name")
                }
                "end" if vca.is_some() => format!("vca:{}:end", vca.take()?),
                "end" => {
                    let owner = track.take();
                    if !managed {
                        continue;
                    }
                    if let Some(id) = owner {
                        format!("track:{id}:end")
                    } else {
                        format!("pattern:{}:end", pattern.take()?)
                    }
                }
                "gain" | "pan" => format!("track:{}:{kind}", track?),
                _ if !managed => continue,
                "" => {
                    // A file can contain millions of blank lines. Keep a run
                    // of adjacent comments and whitespace as one exact slice.
                    if continued && let Some(last) = lines.last_mut() {
                        last.text = &source[last.offset..offset];
                        continue;
                    }
                    let scope = if let Some(id) = vca {
                        format!("vca:{id}")
                    } else {
                        match (track, pattern) {
                            (Some(id), _) => format!("track:{id}"),
                            (_, Some(id)) => format!("pattern:{id}"),
                            _ => "project".into(),
                        }
                    };
                    let n = trivia.entry(scope.clone()).or_default();
                    *n += 1;
                    format!("{scope}:comment:{n}")
                }
                "pattern" => {
                    let id = words.next()?;
                    pattern = Some(id);
                    // Use the parser for implicit IDs, repeats, chords and steps,
                    // including patterns without any current placement.
                    let (_, events) =
                        crate::format::pattern_data(&source[start..], project.meter.0).ok()?;
                    for (note, line) in events {
                        event_ids
                            .entry(index + line)
                            .or_default()
                            .push(format!("note:{id}:{}", note.id));
                    }
                    format!("pattern:{id}")
                }
                "note" | "step" => {
                    notes = event_ids.remove(&(index + 1)).unwrap_or_default();
                    // An empty step grid has no event ID.
                    if let Some(first) = notes.first() {
                        first.clone()
                    } else {
                        let scope = format!("pattern:{}:empty", pattern?);
                        let n = trivia.entry(scope.clone()).or_default();
                        *n += 1;
                        format!("{scope}:{n}")
                    }
                }
                "clip" | "media_clip" | "frozen_clip" | "frozen_media_clip" => {
                    // A move changes the parent even if the UID and bytes match.
                    format!("track:{}:clip:{}", track?, clips.get(&(index + 1))?)
                }
                "mix_uid" | "mute" | "solo" | "midi_channel" | "sound" | "color" | "output" => {
                    format!("track:{}:{kind}", track?)
                }
                "track_version" | "midi_processor" | "send" | "insert" | "key" => {
                    format!("track:{}:{kind}:{}", track?, words.next()?)
                }
                "modulation" => "modulation:patch".into(),
                "vca" => {
                    let id = words.next()?;
                    vca = Some(id);
                    format!("vca:{id}:header")
                }
                "member" => format!("vca:{}:member:{}", vca?, words.next()?),
                "point" if vca.is_some() => {
                    format!("vca:{}:point:{}:{}", vca?, words.next()?, words.next()?)
                }
                "point" => format!("track:{}:point:{}:{}", track?, words.next()?, words.next()?),
                "velto" | "title" | "tempo" | "meter" | "bars" | "finish" => {
                    format!("project:{kind}")
                }
                "curve_point" | "instrument_key" | "mix_track" => {
                    format!("{kind}:{}:{}", words.next()?, words.next()?)
                }
                "curve_instance" => {
                    let id = words.next()?;
                    if words.nth(1) == Some("note") {
                        notes.push(format!("note:{}", sources.get(words.next()?)?));
                    }
                    format!("curve_instance:{id}")
                }
                "curve_source" | "curve_preset" | "section" | "media" | "plugin_device"
                | "plugin_state" | "instrument_part" | "mix_snapshot" => {
                    format!("{kind}:{}", words.next()?)
                }
                "parameter_macro" => format!("macro:{}", words.next()?),
                "macro_target" => format!("macro_target:{}:{}", words.next()?, words.next()?),
                "track_group" => format!("track_group:{}", words.next()?),
                "tempo_point" | "meter_point" => format!("time_point:{}", words.next()?),
                _ => return None,
            };
            if positions.insert(key.clone(), lines.len()).is_some() {
                return None;
            }
            lines.push(Row {
                key,
                text,
                offset: start,
                notes,
            });
        }
        Some(Self { lines, positions })
    }

    pub fn get(&self, key: &str) -> Option<&Row<'a>> {
        self.positions.get(key).map(|&i| &self.lines[i])
    }
}
