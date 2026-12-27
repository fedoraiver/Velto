use super::{Edit, Text, code, find_clip, find_track, new_id, replace_body};
use crate::{
    api::{ClipAction, ClipEdit},
    model::{Clip, Project, Track},
};

fn clip_id(project: &Project, track: &Track) -> String {
    let origins = project
        .tracks
        .iter()
        .flat_map(|t| &t.clips)
        .filter_map(|c| {
            let (origin, id) = c.uid.split_once(':')?;
            (origin == track.id).then_some(id)
        });
    new_id(
        "clip",
        track.clips.iter().map(|c| c.id.as_str()).chain(origins),
    )
}

pub(super) fn without_uid(row: &str) -> String {
    let mut parts: Vec<_> = row.split_whitespace().collect();
    if let Some(i) = (4..parts.len()).step_by(2).find(|&i| parts[i] == "uid") {
        parts.drain(i..i + 2);
        parts.join(" ")
    } else {
        row.into()
    }
}

pub(super) fn uid_suffix(clip: &Clip, track: &Track, id: &str) -> String {
    if clip.uid == format!("{}:{id}", track.id) {
        String::new()
    } else {
        format!(" uid {}", clip.uid)
    }
}

fn split(
    mut text: Text,
    project: &Project,
    track: &Track,
    clip: &Clip,
    bars: u32,
) -> Result<Edit, String> {
    let cut = f64::from(bars * text.beats);
    if cut >= clip.length {
        return Err("Split must fall on a bar boundary inside the clip.".into());
    }
    let mut left = Vec::new();
    let mut right = Vec::new();
    for n in &clip.notes {
        let end = n.start + n.length;
        left.push((n.start < cut).then_some(crate::model::Note {
            length: n.length.min(cut - n.start),
            ..n.clone()
        }));
        if end > cut {
            right.push(crate::model::Note {
                start: (n.start - cut).max(0.),
                length: n.length.min(end - cut),
                ..n.clone()
            });
        }
    }
    let p_left = text.revise_pattern(project, clip, bars, &left, false)?;
    let p_right = text.new_pattern(clip.length as u32 / text.beats - bars, right.iter());
    let right_id = clip_id(project, track);
    text.replace(
        clip.line,
        &format!(
            "clip {} {} {p_left}{}",
            clip.id,
            text.position(clip.start),
            uid_suffix(clip, track, &clip.id)
        ),
    );
    let pos = text.position(clip.start + cut);
    text.insert(
        clip.line + 1,
        format!("  clip {right_id} {pos} {p_right}{}", text.newline),
    );
    Ok(text.finish(Some((track.id.clone(), Some(right_id)))))
}

pub fn clip(project: &Project, source: &str, edit: ClipEdit) -> Result<Edit, String> {
    use ClipAction::*;
    let track = find_track(project, &edit.track)?;
    let mut text = Text::new(source, project);
    if edit.bars.is_some_and(|n| !(1..=4096).contains(&n)) {
        return Err("Clip length must be 1 to 4096 bars.".into());
    }
    if let Some(start) = edit.start
        && !(0.0..project.beats()).contains(&start)
    {
        return Err("Clip start is outside the project.".into());
    }
    if !matches!(edit.action, Update | Duplicate)
        && (edit.target_track.is_some() || edit.transpose.is_some())
    {
        return Err("Only update and duplicate accept target_track or transpose.".into());
    }
    if edit.action == Add {
        if edit.clip.is_some() {
            return Err("Omit the clip ID for add.".into());
        }
        let id = clip_id(project, track);
        let start = text.position(edit.start.unwrap_or(0.));
        let pattern = text.new_pattern(edit.bars.unwrap_or(1), std::iter::empty());
        text.insert(
            text.end(track.line),
            format!("  clip {id} {start} {pattern}{}", text.newline),
        );
        return Ok(text.finish(Some((edit.track, Some(id)))));
    }
    let clip = find_clip(track, edit.clip.as_deref().ok_or("Specify a clip ID.")?)?;
    if edit.action == Delete {
        if edit.start.is_some() || edit.bars.is_some() {
            return Err("Delete only accepts track and clip IDs.".into());
        }
        text.replace(clip.line, "");
        return Ok(text.finish(None));
    }
    if edit.action == Split {
        if edit.start.is_some() {
            return Err("Use bars to specify the left part of a split.".into());
        }
        return split(
            text,
            project,
            track,
            clip,
            edit.bars.ok_or("Specify the left length in bars.")?,
        );
    }
    let duplicate = edit.action == Duplicate;
    let target = find_track(project, edit.target_track.as_deref().unwrap_or(&track.id))?;
    let moved = target.id != track.id;
    let id = if duplicate || (moved && target.clips.iter().any(|c| c.id == clip.id)) {
        clip_id(project, target)
    } else {
        clip.id.clone()
    };
    let start = edit.start.unwrap_or(if duplicate {
        clip.start + clip.length
    } else {
        clip.start
    });
    let bars = edit.bars.unwrap_or(clip.length as u32 / text.beats);
    let length = f64::from(bars * text.beats);
    if start + length > project.beats() {
        return Err("Clip extends beyond the end of the project.".into());
    }
    let shift = i32::from(edit.transpose.unwrap_or(0));
    let original = code(text.lines[clip.line]);
    let old = without_uid(original);
    let mut placement = if length != clip.length || shift != 0 {
        let mut notes = Vec::with_capacity(clip.notes.len());
        for mut n in clip.notes.iter().cloned() {
            if n.start >= length {
                notes.push(None);
                continue;
            }
            let pitch = i32::from(n.midi) + shift;
            if !(0..=127).contains(&pitch) {
                return Err("Transposition puts a note outside the MIDI range.".into());
            }
            n.midi = pitch as u8;
            n.length = n.length.min(length - n.start);
            notes.push(Some(n));
        }
        let pattern = text.revise_pattern(project, clip, bars, &notes, duplicate)?;
        format!("clip {id} {} {pattern}", text.position(start))
    } else if start == clip.start && id == clip.id {
        old.to_owned()
    } else {
        // Keep the original pattern reference, repeat/transpose options and their spacing.
        let mut parts = old.split_whitespace();
        let position = parts.nth(2).unwrap();
        let tail = &old[old.find(position).unwrap() + position.len()..];
        format!("clip {id} {}{tail}", text.position(start))
    };
    if !duplicate {
        placement.push_str(&uid_suffix(clip, target, &id));
    }
    if duplicate {
        text.insert(
            text.end(target.line),
            format!("  {placement}{}", text.newline),
        );
    } else if moved {
        let row = replace_body(text.lines[clip.line], &placement);
        text.insert(text.end(target.line), row);
        text.patches.push((clip.line..clip.line + 1, String::new()));
    } else if original != placement {
        text.replace(clip.line, &placement);
    }
    Ok(text.finish(Some((target.id.clone(), Some(id)))))
}
