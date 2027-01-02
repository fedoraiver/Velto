//! Narrow source edits keep comments, CRLF, property order and untouched blocks byte-for-byte.
pub(crate) mod ara;
pub(crate) mod chain_presets;
mod clips;
mod curves;
mod key_map;
mod media;
pub(crate) mod midi_chain;
pub(crate) mod mix_snapshots;
pub(crate) mod modulation;
mod notes;
pub(crate) mod parameter_macros;
pub mod parameters;
pub(crate) mod parts;
pub(crate) mod retrospective;
pub(crate) use key_map::set as key_map;
pub(crate) mod plugin_devices;
mod regions;
mod routing;
pub(crate) mod separation;
mod time_map;
pub(crate) mod track_groups;
pub(crate) mod track_versions;
pub(crate) mod vca;

pub use clips::{clip, place_pattern};
pub(crate) use curves::curve_block;
pub use curves::curves;
pub(crate) use curves::write_curves;
pub use media::media;
pub(crate) use media::{batch_relink, map_media};
pub use notes::note_batch;
mod network;
pub use network::edit_network;
pub(crate) use network::validate_networks;
pub use routing::routing;
pub use time_map::time_map;

use crate::{
    api::{TrackAction, TrackEdit},
    model::{Clip, Project, Track},
};
use std::{collections::HashSet, ops::Range};

pub struct Edit {
    pub source: String,
    pub select: Option<(String, Option<String>)>,
}

// All coordinates refer to the same immutable revision. Apply non-overlapping patches
// in source order so a batch of note edits copies the document only once.
struct Text<'a> {
    lines: Vec<&'a str>,
    patches: Vec<(Range<usize>, String)>,
    newline: &'static str,
    beats: u32,
    patterns: HashSet<String>,
    reserved: Option<&'a HashSet<String>>,
}

impl<'a> Text<'a> {
    fn new(source: &'a str, project: &Project) -> Self {
        // Source locations in the model are one-based.
        let lines = std::iter::once("")
            .chain(source.split_inclusive('\n'))
            .collect();
        Self {
            lines,
            patches: Vec::new(),
            newline: if source.contains("\r\n") {
                "\r\n"
            } else {
                "\n"
            },
            beats: project.meter.0,
            patterns: HashSet::new(),
            reserved: None,
        }
    }

    fn end(&self, line: usize) -> usize {
        (line + 1..self.lines.len())
            .find(|&i| code(self.lines[i]) == "end")
            .unwrap()
    }

    fn insert(&mut self, line: usize, text: String) {
        self.patches.push((line..line, text));
    }

    fn replace(&mut self, line: usize, body: &str) {
        self.patches
            .push((line..line + 1, replace_body(self.lines[line], body)));
    }

    fn finish(mut self, select: Option<(String, Option<String>)>) -> Edit {
        self.patches.sort_by_key(|(r, _)| (r.start, r.end));
        let mut source = String::new();
        let mut start = 1;
        for (range, patch) in self.patches {
            source.extend(self.lines[start..range.start].iter().copied());
            source.push_str(&patch);
            start = range.end;
        }
        source.extend(self.lines[start..].iter().copied());
        Edit { source, select }
    }

    fn position(&self, start: f64) -> String {
        let beats = f64::from(self.beats);
        format!(
            "{}:{}",
            (start / beats).floor() as u32 + 1,
            start % beats + 1.
        )
    }
}

// A quoted CLAP descriptor or file name can itself contain "//".
fn code(line: &str) -> &str {
    let mut quoted = false;
    let mut chars = line.char_indices();
    while let Some((i, c)) = chars.next() {
        match c {
            '\\' if quoted => {
                chars.next();
            }
            '"' => quoted = !quoted,
            '/' if !quoted && line[i..].starts_with("//") => return line[..i].trim(),
            _ => (),
        }
    }
    line.trim()
}

fn project_position(project: &Project, start: f64) -> String {
    let (bar, beat) = project.bar_position(start);
    format!("{bar}:{beat}")
}

pub(crate) fn replace_body(line: &str, body: &str) -> String {
    let start = line.len() - line.trim_start().len();
    let tail = &line[start + code(line).len()..];
    if body.is_empty() && !tail.contains("//") {
        return String::new();
    }
    format!("{}{body}{tail}", &line[..start])
}

fn new_id<'a>(prefix: &str, ids: impl Iterator<Item = &'a str>) -> String {
    let used = ids.collect::<HashSet<_>>();
    (1..)
        .map(|i| format!("{prefix}{i}"))
        .find(|id| !used.contains(id.as_str()))
        .unwrap()
}

fn find_track<'a>(project: &'a Project, id: &str) -> Result<&'a Track, String> {
    project
        .tracks
        .iter()
        .find(|t| t.id == id)
        .ok_or_else(|| "Unknown track.".into())
}

fn find_clip<'a>(track: &'a Track, id: &str) -> Result<&'a Clip, String> {
    track
        .clips
        .iter()
        .find(|c| c.id == id || c.uid == id)
        .ok_or_else(|| "Unknown clip.".into())
}

// Effective bypass hides the stored switch on a frozen track. Compare that
// switch separately, respecting quoted class IDs and trailing comments.
pub(crate) fn device_switches(source: &str) -> std::collections::BTreeMap<&str, &str> {
    source
        .lines()
        .filter_map(|line| {
            let mut words = code(line).split_whitespace();
            (words.next()? == "plugin_device").then_some(())?;
            Some((words.next()?, words.next_back()?))
        })
        .collect()
}

/// Only switch the placement keyword. Preserve explicit UIDs, pattern options,
/// indentation, comments and each line's original terminator.
pub(crate) fn freeze(
    project: &Project,
    source: &str,
    id: &str,
    media_id: &str,
) -> Result<Edit, String> {
    let track = find_track(project, id)?;
    let mut text = Text::new(source, project);
    let mut rendered = 0;
    for clip in &track.clips {
        if clip.media.as_ref().is_some_and(|m| m.source == media_id) {
            rendered += 1;
            continue;
        }
        let row = text.lines[clip.line];
        let keyword = if clip.media.is_some() {
            "media_clip"
        } else {
            "clip"
        };
        text.patches.push((
            clip.line..clip.line + 1,
            row.replacen(keyword, &format!("frozen_{keyword}"), 1),
        ));
    }
    if rendered != 1 || track.clips.len() < 2 || !track.frozen_clips.is_empty() {
        return Err("Expected the original track and one new freeze placement.".into());
    }
    Ok(text.finish(None))
}

pub(crate) fn thaw(project: &Project, source: &str, id: &str) -> Result<Edit, String> {
    let track = find_track(project, id)?;
    let first = track
        .frozen_clips
        .first()
        .ok_or("This track is not frozen.")?;
    let mut text = Text::new(source, project);
    for clip in &track.frozen_clips {
        let row = text.lines[clip.line];
        text.patches
            .push((clip.line..clip.line + 1, row.replacen("frozen_", "", 1)));
    }
    // A frozen track has exactly one media placement. Keep its source and file.
    text.replace(track.clips[0].line, "");
    Ok(text.finish(Some((id.into(), Some(first.id.clone())))))
}

pub(crate) fn quoted(name: &str) -> String {
    format!("\"{}\"", name.replace('\\', "\\\\").replace('"', "\\\""))
}

/// The pool only supplies checked source declarations. Follow the document's
/// line endings and keep existing rows, including trailing comments, intact.
pub(crate) fn restore_source(
    project: &Project,
    source: &str,
    block: Option<&str>,
) -> Result<Edit, String> {
    let mut text = Text::new(source, project);
    if let Some(block) = block {
        let finish = text
            .lines
            .iter()
            .position(|line| code(line) == "finish")
            .ok_or("Missing finish.")?;
        text.insert(finish, block.replace('\n', text.newline));
    }
    Ok(text.finish(None))
}

pub fn track(project: &Project, source: &str, edit: TrackEdit) -> Result<Edit, String> {
    use TrackAction::*;
    let changed = edit.name.is_some()
        || edit.color.is_some()
        || edit.sound.is_some()
        || edit.output.is_some()
        || edit.position.is_some();
    if edit.action == Group {
        if changed || edit.track.is_some() {
            return Err("Group edits only accept the group field.".into());
        }
        return track_groups::edit(project, source, edit.group.ok_or("Specify a group edit.")?);
    }
    if edit.group.is_some() {
        return Err("The group field requires the group action.".into());
    }
    let mut text = Text::new(source, project);
    let existing = match (edit.action == Add, edit.track.as_deref()) {
        (true, None) => None,
        (false, Some(id)) => Some(find_track(project, id)?),
        _ => return Err("Omit track for add. Other actions require a track ID.".into()),
    };
    if edit.action == Delete {
        if changed {
            return Err("Delete only accepts a track ID.".into());
        }
        if project.tracks.len() == 1 {
            return Err("Keep at least one track in the project.".into());
        }
        let track = existing.unwrap();
        if project.tracks.iter().any(|t| {
            t.output.as_ref() == Some(&track.id)
                || t.sends
                    .iter()
                    .any(|s| s.target.split(':').next() == Some(track.id.as_str()))
        }) {
            return Err("Reroute incoming tracks before deleting their destination.".into());
        }
        let line = track.line;
        let end = text.end(line);
        let mut comments = String::new();
        for row in &text.lines[line..=end] {
            let body = row.trim_start();
            // Network declarations are project-wide even inside a track block.
            if body.starts_with(crate::model::network::PREFIX) {
                comments.push_str(row);
                continue;
            }
            let tail = body[code(body).len()..].trim_start();
            if tail.starts_with("//") {
                comments.push_str(tail);
            }
        }
        text.patches.push((line..end + 1, comments));
        text.remove_track_devices(track)?;
        track_versions::remove_track_bindings(&mut text, project, track)?;
        track_groups::remove_member(&mut text, project, &track.id);
        vca::remove_member(&mut text, project, &track.id);
        return Ok(text.finish(None));
    }
    if edit.action == Update && !changed {
        return Err("Specify at least one track property.".into());
    }
    if edit
        .name
        .as_ref()
        .is_some_and(|s| s.trim().is_empty() || s.contains(['\n', '\r']))
    {
        return Err("A track name must be nonempty and fit on one line.".into());
    }
    if let Some(value) = &edit.sound
        && !matches!(
            value.as_str(),
            "sine" | "triangle" | "saw" | "square" | "noise"
        )
    {
        return Err("Choose sine, triangle, saw, square or noise for sound.".into());
    }
    if let Some(value) = &edit.color
        && !(value.len() == 7
            && value.starts_with('#')
            && value[1..].bytes().all(|c| c.is_ascii_hexdigit()))
    {
        return Err("Use #RRGGBB for the track color.".into());
    }
    let tracks = &project.tracks;
    if let Some(target) = &edit.output
        && target != "@master"
        && !tracks.iter().any(|t| t.id == *target)
    {
        return Err("Choose an existing destination track or @master.".into());
    }
    let id = if edit.action == Update {
        existing.unwrap().id.clone()
    } else {
        let origins = tracks
            .iter()
            .flat_map(|t| t.all_clips())
            .filter_map(|c| c.uid.split_once(':').map(|p| p.0));
        new_id("track", tracks.iter().map(|t| t.id.as_str()).chain(origins))
    };
    let mut block = if let Some(t) = existing {
        let mut block = text.lines[t.line..=text.end(t.line)].concat();
        let name = edit
            .name
            .or_else(|| (edit.action == Duplicate).then(|| format!("{} copy", t.name)));
        if let Some(name) = name {
            let start = block.find('"').unwrap();
            block.replace_range(start..start + quoted(&t.name).len(), &quoted(&name));
        }
        if edit.action == Duplicate {
            block = block
                .split_inclusive('\n')
                .map(|line| match code(line).split_whitespace().next() {
                    Some("mix_uid") => replace_body(line, ""),
                    Some("clip" | "frozen_clip" | "media_clip" | "frozen_media_clip") => {
                        replace_body(line, &clips::without_uid(code(line)))
                    }
                    _ => line.to_owned(),
                })
                .collect();
            let start = block.len() - block.trim_start()["track".len()..].trim_start().len();
            block.replace_range(start..start + t.id.len(), &id);
        }
        block
    } else {
        let name = edit
            .name
            .unwrap_or_else(|| format!("Track {}", tracks.len() + 1));
        let nl = text.newline;
        format!("track {id} {}{nl}end{nl}", quoted(&name))
    };
    if edit.action == Update
        && let Some(value) = &edit.color
    {
        track_groups::color(&mut text, project, existing.unwrap(), value);
    }
    for (key, value) in [
        ("sound", edit.sound),
        ("color", edit.color),
        ("output", edit.output),
    ] {
        if let Some(value) = value {
            property(&mut block, Some(1), key, &value);
        }
    }
    let current = existing.and_then(|t| tracks.iter().position(|x| x.id == t.id));
    let position = edit.position.unwrap_or_else(|| match edit.action {
        Add => tracks.len(),
        Duplicate => current.unwrap() + 1,
        _ => current.unwrap(),
    });
    let moving = edit.action == Update;
    if position >= tracks.len() + usize::from(!moving) {
        return Err("Track position is outside the track list.".into());
    }
    let at = if position == tracks.len() || (moving && position > current.unwrap()) {
        text.end(tracks[position.min(tracks.len() - 1)].line) + 1
    } else {
        tracks[position].line
    };
    if moving {
        let line = existing.unwrap().line;
        text.patches.push((line..text.end(line) + 1, String::new()));
    }
    text.insert(at, block);
    let selected = (!moving).then(|| {
        (
            id.clone(),
            existing.and_then(|t| t.clips.first().map(|c| c.id.clone())),
        )
    });
    let mut result = text.finish(selected);
    if edit.action == Duplicate {
        result.source =
            track_versions::duplicate_bindings(project, existing.unwrap(), &id, &result.source)?;
    }
    Ok(result)
}

// An empty range marks where a missing property would be inserted.
fn property_range(source: &str, track_line: Option<usize>, key: &str) -> Range<usize> {
    let mut offset = 0;
    let mut insert_at = 0;
    for (i, line) in source.split_inclusive('\n').enumerate() {
        if i < track_line.unwrap_or_default() {
            offset += line.len();
            insert_at = offset;
            continue;
        }
        let body = line.trim_start();
        let mut words = body.split("//").next().unwrap().split_whitespace();
        match words.next() {
            Some("end") if track_line.is_some() => break,
            Some(k) if k == key => {
                let old = body[k.len()..].trim_start();
                let start = offset + line.len() - old.len();
                let len = old
                    .split("//")
                    .next()
                    .unwrap()
                    .split_whitespace()
                    .next()
                    .unwrap()
                    .len();
                return start..start + len;
            }
            _ => offset += line.len(),
        }
    }
    insert_at..insert_at
}

pub fn property(source: &mut String, track_line: Option<usize>, key: &str, value: &str) {
    let range = property_range(source, track_line, key);
    if !range.is_empty() {
        source.replace_range(range, value);
        return;
    }
    let newline = if source.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    source.insert_str(range.start, &format!("  {key} {value}{newline}"));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deleting_track_matches_instance_ids_and_protects_external_curve_links() {
        let pin = "a".repeat(64);
        let header = "velto 1 id song\ntitle \"Song\"\ntempo 120\nmeter 4/4\nbars 1\n";
        let kept = r#"track b "B"
  insert slot 8
end
plugin_device fx2 b slot clap "Other // class" - on
curve_source shape 1
curve_point shape p 0 0 linear
curve_instance level shape 0 1 track:b:gain gain_map -6 0
finish"#;
        let source = format!(
            r#"{header}// velto-plugin my notes
// velto-plugin {{"instance":"fx","format":"clap","class_id":"A // B","fingerprint":"{pin}","name":"Test","vendor":"Example","role":"effect"}}
plugin_device fx a slot clap "A // B" {pin} bypass// device
track a "A"
  insert slot 0// slot
end
curve_instance mix shape 0 1 plugin:fx:clap_2 mix_map 0 1
{kept}"#
        )
        .replace('\n', "\r\n");
        let delete = |source: &str| {
            let project = crate::format::parse(source).unwrap();
            let request = serde_json::json!({"revision":1,"action":"delete","track":"a"});
            track(&project, source, serde_json::from_value(request).unwrap())
        };
        let linked = source.replace("gain_map -6 0", "gain_map -6 0 link value mix");
        assert!(delete(&linked).err().unwrap().contains("Unlink"));
        let expected = format!("{header}// velto-plugin my notes\n// device\n// slot\n{kept}");
        let result = delete(&source).unwrap();
        assert_eq!(result.source, expected.replace('\n', "\r\n"));
        crate::format::parse(&result.source).unwrap();
    }

    #[test]
    fn deleting_track_retains_only_unquoted_comments() {
        let header = "velto 1 id song\ntitle \"Song\"\ntempo 120\nmeter 4/4\nbars 1\n";
        let block = r#"track a "A//B"// header
  track_version main active "Take \"A//B\""// version
  key 60 name "C//D" comment "dry//wet"
  // keep
end// end
"#;
        let rest = "track b \"B//C\"\nend\nfinish";
        let source = format!("{header}{block}{rest}").replace('\n', "\r\n");
        let project = crate::format::parse(&source).unwrap();
        let request = serde_json::json!({"revision":1,"action":"delete","track":"a"});
        let result = track(&project, &source, serde_json::from_value(request).unwrap()).unwrap();
        let expected = format!("{header}// header\n// version\n// keep\n// end\n{rest}");
        assert_eq!(result.source, expected.replace('\n', "\r\n"));
        crate::format::parse(&result.source).unwrap();
    }

    #[test]
    fn adjacent_comments_preserved_at_values_and_block_boundaries() {
        let mut text = "tempo 110//test\ntrack a \"A\"\nend//A\ntrack b \"B\"\n  mute false\nend\n"
            .to_string();
        property(&mut text, None, "tempo", "122");
        property(&mut text, Some(2), "mute", "true");
        assert_eq!(
            text,
            "tempo 122//test\ntrack a \"A\"\n  mute true\nend//A\ntrack b \"B\"\n  mute false\nend\n"
        );
    }
    #[test]
    fn scoped_updates_preserve_source() {
        let mut text = "// tempo 50\r\ntempo \t120 // ok\r\ntrack x \"x\"\r\nend\r\ntrack y \"y\"\r\n  gain 7\r\nend\r\n".to_string();
        property(&mut text, None, "tempo", "108");
        property(&mut text, Some(3), "gain", "-6");
        property(&mut text, Some(3), "gain", "-7");
        assert_eq!(
            text,
            "// tempo 50\r\ntempo \t108 // ok\r\ntrack x \"x\"\r\n  gain -7\r\nend\r\ntrack y \"y\"\r\n  gain 7\r\nend\r\n"
        );
    }
}
