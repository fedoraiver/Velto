use super::{Edit, Text, code, find_clip, find_track, new_id, project_position, replace_body};
use crate::model::media::Region;
use crate::{
    api::{ClipAction, ClipEdit},
    model::{BeatRange, Clip, Note, Project, Track},
};

use super::regions;

fn media_duration(
    project: &Project,
    start: f64,
    length: Option<f64>,
    seconds: Option<f64>,
    ratio: f64,
) -> Result<Option<f64>, String> {
    if let Some(length) = length {
        if start + length > project.beats() {
            return Err("Clip extends beyond the end of the project.".into());
        }
        return Ok(Some(
            (project.seconds_at(start + length) - project.seconds_at(start)) / ratio,
        ));
    }
    Ok(seconds)
}

pub(super) fn clip_id(project: &Project, track: &Track) -> String {
    let origins = project
        .tracks
        .iter()
        .flat_map(|t| t.all_clips())
        .filter_map(|c| {
            let (origin, id) = c.uid.split_once(':')?;
            (origin == track.id).then_some(id)
        });
    new_id(
        "clip",
        track.all_clips().map(|c| c.id.as_str()).chain(origins),
    )
}

pub(super) fn without_uid(row: &str) -> String {
    let mut parts: Vec<_> = row.split_whitespace().collect();
    let mut copy = if let Some(i) = (4..parts.len()).step_by(2).find(|&i| parts[i] == "uid") {
        parts.drain(i..i + 2);
        parts.join(" ")
    } else {
        row.into()
    };
    // Whole-track duplication copies validated rows directly, outside clip().
    if matches!(
        parts.first().copied(),
        Some("media_clip" | "frozen_media_clip")
    ) {
        super::ara::fork_row(&mut copy);
    }
    copy
}

pub(super) fn uid_suffix(clip: &Clip, track: &Track, id: &str) -> String {
    if clip.uid == format!("{}:{id}", track.id) {
        String::new()
    } else {
        format!(" uid {}", clip.uid)
    }
}

// The slot for a removed note stays in place so text edits still address its original row.
fn excerpt(clip: &Clip, start: f64, end: f64) -> Vec<Option<Note>> {
    let range = BeatRange { start, end };
    clip.notes
        .iter()
        .map(|n| {
            if !range.overlaps(n.start, n.length) {
                return None;
            }
            let onset = n.start.max(start);
            let mut note = n.clone();
            note.start = if BeatRange::same_beat(onset, start) {
                0.
            } else {
                onset - start
            };
            if onset != n.start || n.start + n.length > end {
                note.length = (n.start + n.length).min(end) - onset;
            }
            Some(note)
        })
        .collect()
}

fn split(
    mut text: Text,
    project: &Project,
    track: &Track,
    clip: &Clip,
    cut: f64,
) -> Result<Edit, String> {
    if !(cut > 0. && cut < clip.length)
        || BeatRange::same_beat(cut, 0.)
        || BeatRange::same_beat(cut, clip.length)
    {
        return Err("Split must fall strictly inside the clip.".into());
    }
    if clip.media.is_some() {
        let at = clip.start + cut;
        let right_id = clip_id(project, track);
        let mut left = regions::slice(project, clip, clip.start, at, &clip.id, true)?;
        left.push_str(&uid_suffix(clip, track, &clip.id));
        let right = regions::slice(project, clip, at, clip.start + clip.length, &right_id, true)?;
        text.replace(clip.line, &left);
        text.insert(clip.line + 1, format!("  {right}{}", text.newline));
        return Ok(text.finish(Some((track.id.clone(), Some(right_id)))));
    }
    let left = excerpt(clip, 0., cut);
    let right = excerpt(clip, cut, clip.length);
    let p_left = text.revise_pattern(project, clip, cut, &left, false)?;
    let p_right = text.new_pattern(clip.length - cut, right.iter().flatten());
    let right_id = clip_id(project, track);
    text.replace(
        clip.line,
        &format!(
            "clip {} {} {p_left}{}",
            clip.id,
            project_position(project, clip.start),
            uid_suffix(clip, track, &clip.id)
        ),
    );
    let pos = project_position(project, clip.start + cut);
    text.insert(
        clip.line + 1,
        format!("  clip {right_id} {pos} {p_right}{}", text.newline),
    );
    Ok(text.finish(Some((track.id.clone(), Some(right_id)))))
}

pub fn place_pattern(
    project: &Project,
    source: &str,
    track: &str,
    start: f64,
    name: &str,
    block: Option<(&str, u32)>,
) -> Result<Edit, String> {
    let track = find_track(project, track)?;
    if !(0.0..project.beats()).contains(&start) {
        return Err("Clip start is outside the project.".into());
    }
    let id = clip_id(project, track);
    let mut text = Text::new(source, project);
    let pos = project_position(project, start);
    text.insert(
        text.end(track.line),
        format!("  clip {id} {pos} {name}{}", text.newline),
    );
    if let Some((block, beats)) = block {
        let finish = text
            .lines
            .iter()
            .position(|line| code(line) == "finish")
            .ok_or("Missing finish.")?;
        text.insert(finish, text.rebar(block, beats)?);
    }
    Ok(text.finish(Some((track.id.clone(), Some(id)))))
}

pub fn clip(
    project: &Project,
    source: &str,
    mut edit: ClipEdit,
    reserved: &std::collections::HashSet<String>,
) -> Result<Edit, String> {
    use ClipAction::*;
    let track = find_track(project, &edit.track)?;
    let mut text = Text::new(source, project);
    text.reserved = Some(reserved);
    if edit.bars.is_some_and(|n| !(1..=4096).contains(&n)) {
        return Err("Clip length must be 1 to 4096 bars.".into());
    }
    if [
        edit.bars.is_some(),
        edit.length.is_some(),
        edit.duration_seconds.is_some(),
        edit.duration_frames.is_some(),
    ]
    .into_iter()
    .filter(|v| *v)
    .count()
        > 1
    {
        return Err("Specify one of bars, length, duration_frames or duration_seconds.".into());
    }
    if edit.media_id.is_some() && edit.action != Add {
        return Err("Only add accepts media_id.".into());
    }
    let seconds = edit.offset_seconds.is_some()
        || edit.duration_seconds.is_some()
        || edit.offset_frames.is_some()
        || edit.duration_frames.is_some();
    if seconds
        && (!matches!(edit.action, Add | Update | Duplicate | Slip)
            || edit.action == Add && edit.media_id.is_none())
    {
        return Err("Source positions require media add, update, duplicate or slip.".into());
    }
    let existing = if edit.action == Add {
        None
    } else {
        Some(find_clip(
            track,
            edit.clip.as_deref().ok_or("Specify a clip ID.")?,
        )?)
    };
    let media_id = edit
        .media_id
        .as_ref()
        .or_else(|| existing?.media.as_ref().map(|r| &r.source));
    regions::check(&edit, media_id.is_some())?;
    let media_source = media_id
        .map(|id| {
            project
                .media
                .iter()
                .find(|m| &m.id == id)
                .ok_or("Unknown media ID.")
        })
        .transpose()?;
    if let Some(source) = media_source {
        regions::frames(&mut edit, source)?;
    }
    let length_at = |beat: f64| {
        edit.length.or_else(|| {
            edit.bars.map(|bars| {
                let bar = project.bar_position(beat).0;
                project.bar_start(bar + bars) - project.bar_start(bar)
            })
        })
    };
    let length = edit.length;
    if length.is_some_and(|n| !(f64::EPSILON..=project.beats()).contains(&n)) {
        return Err("Clip length must be positive and fit in the project.".into());
    }
    if edit.at.is_some() && edit.action != Split || edit.end.is_some() && edit.action != Trim {
        return Err("Only split accepts at. Only trim accepts end.".into());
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
        let beat = edit.start.unwrap_or(0.);
        if let Some(source) = media_source {
            let offset_seconds = edit.offset_seconds.unwrap_or(0.);
            let ratio = edit.stretch_ratio.unwrap_or(1.);
            let duration_seconds =
                media_duration(project, beat, length_at(beat), edit.duration_seconds, ratio)?
                    .or_else(|| source.duration_seconds.map(|s| s - offset_seconds))
                    .unwrap_or_else(|| {
                        let end = (beat + f64::from(project.meter_at(beat).0)).min(project.beats());
                        (project.seconds_at(end) - project.seconds_at(beat)) / ratio
                    });
            let mut region = Region {
                edits: Default::default(),
                source: source.id.clone(),
                offset_seconds,
                duration_seconds,
            };
            regions::apply(project, beat, source, &edit, &mut region)?;
            let row = regions::row(project, &id, beat, &region);
            text.insert(text.end(track.line), format!("  {row}{}", text.newline));
            return Ok(text.finish(Some((edit.track, Some(id)))));
        }
        let start = project_position(project, beat);
        let length = length_at(beat).unwrap_or(f64::from(project.meter_at(beat).0));
        let pattern = text.new_pattern(length, std::iter::empty());
        text.insert(
            text.end(track.line),
            format!("  clip {id} {start} {pattern}{}", text.newline),
        );
        return Ok(text.finish(Some((edit.track, Some(id)))));
    }
    let clip = existing.unwrap();
    if edit.action == Crossfade {
        return regions::crossfade(text, project, track, clip, &edit);
    }
    if clip.media.is_some() && edit.transpose.is_some() || clip.media.is_none() && seconds {
        return Err("Transpose applies only to MIDI. Source seconds apply only to media.".into());
    }
    let length = length_at(clip.start);
    if edit.action == Delete {
        if edit.start.is_some() || length.is_some() {
            return Err("Delete only accepts track and clip IDs.".into());
        }
        text.replace(clip.line, "");
        return Ok(text.finish(None));
    }
    if edit.action == Split {
        let cut = match (edit.at, length, edit.start) {
            (Some(at), None, None) => at - clip.start,
            (None, Some(length), None) => length,
            _ => return Err("Specify exactly one of at, length or bars for split.".into()),
        };
        return split(text, project, track, clip, cut);
    }
    if edit.action == Trim {
        let mut start = edit.start.ok_or("Trim requires start and end.")?;
        let mut end = edit.end.ok_or("Trim requires start and end.")?;
        if BeatRange::same_beat(start, clip.start) {
            start = clip.start;
        }
        if BeatRange::same_beat(end, clip.start + clip.length) {
            end = clip.start + clip.length;
        }
        let range = BeatRange { start, end };
        let valid = if clip.media.is_some() {
            range.within(project.beats()) && range.overlaps(clip.start, clip.length)
        } else {
            start >= clip.start && range.within(clip.start + clip.length)
        };
        if length.is_some() || !valid {
            return Err(
                "Trim requires a nonempty overlapping [start,end) and no length. Only media can extend.".into(),
            );
        }
        if start != clip.start || end != clip.start + clip.length {
            if clip.media.is_some() {
                let mut row = regions::slice(project, clip, start, end, &clip.id, false)?;
                row.push_str(&uid_suffix(clip, track, &clip.id));
                text.replace(clip.line, &row);
                return Ok(text.finish(Some((track.id.clone(), Some(clip.id.clone())))));
            }
            let notes = excerpt(clip, start - clip.start, end - clip.start);
            let pattern = text.revise_pattern(project, clip, end - start, &notes, false)?;
            text.replace(
                clip.line,
                &format!(
                    "clip {} {} {pattern}{}",
                    clip.id,
                    project_position(project, start),
                    uid_suffix(clip, track, &clip.id)
                ),
            );
        }
        return Ok(text.finish(Some((track.id.clone(), Some(clip.id.clone())))));
    }
    let duplicate = edit.action == Duplicate;
    let target = find_track(project, edit.target_track.as_deref().unwrap_or(&track.id))?;
    let moved = target.id != track.id;
    let id = if duplicate || (moved && target.all_clips().any(|c| c.id == clip.id)) {
        clip_id(project, target)
    } else {
        clip.id.clone()
    };
    let start = edit.start.unwrap_or(if duplicate {
        clip.start + clip.length
    } else {
        clip.start
    });
    if start >= project.beats() {
        return Err("Clip start is outside the project.".into());
    }
    let length = length_at(start).unwrap_or(clip.length);
    if clip.media.is_none() && start + length > project.beats() {
        return Err("Clip extends beyond the end of the project.".into());
    }
    let shift = i32::from(edit.transpose.unwrap_or(0));
    let original = code(text.lines[clip.line]);
    let mut placement = if let Some(region) = &clip.media {
        let mut next = Region {
            edits: region.edits.clone(),
            source: region.source.clone(),
            offset_seconds: edit.offset_seconds.unwrap_or(region.offset_seconds),
            duration_seconds: media_duration(
                project,
                start,
                length_at(start),
                edit.duration_seconds,
                edit.stretch_ratio.unwrap_or(region.edits.stretch_ratio),
            )?
            .unwrap_or(region.duration_seconds),
        };
        if duplicate && let Some(binding) = &mut next.edits.ara {
            super::ara::fork(binding);
        }
        regions::apply(project, start, media_source.unwrap(), &edit, &mut next)?;
        if !duplicate && !moved && start == clip.start && next == *region {
            return Ok(text.finish(Some((track.id.clone(), Some(id)))));
        }
        regions::row(project, &id, start, &next)
    } else if length != clip.length || shift != 0 {
        let mut notes = excerpt(clip, 0., length);
        for n in notes.iter_mut().flatten() {
            let pitch = i32::from(n.midi) + shift;
            if !(0..=127).contains(&pitch) {
                return Err("Transposition puts a note outside the MIDI range.".into());
            }
            n.midi = pitch as u8;
        }
        let pattern = text.revise_pattern(project, clip, length, &notes, duplicate)?;
        format!("clip {id} {} {pattern}", project_position(project, start))
    } else if start == clip.start && id == clip.id {
        without_uid(original)
    } else {
        // Keep the original pattern reference, repeat/transpose options and their spacing.
        let old = without_uid(original);
        let mut parts = old.split_whitespace();
        let position = parts.nth(2).unwrap();
        let tail = &old[old.find(position).unwrap() + position.len()..];
        format!("clip {id} {}{tail}", project_position(project, start))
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
