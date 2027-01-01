//! Build ordinary transaction edits. All incoming note starts are absolute
//! project beats. The existing clip and its notes keep their identities.
use crate::model::{BeatRange, Clip, Note, Project, Track};
use serde_json::{Value, json};

pub(crate) fn placement(
    project: &Project,
    track: &Track,
    previous: Option<&Clip>,
    start: f64,
    end: f64,
    notes: &[Note],
) -> Result<(String, Vec<Value>), String> {
    if start < 0. {
        return Err("Move the recovered clip to the right to make room before it.".into());
    }
    if notes.is_empty() || !(BeatRange { start, end }).within(project.beats()) {
        return Err("The performance needs more room in the project.".into());
    }
    let mut edits = Vec::with_capacity(notes.len() + 2);
    let uid = if let Some(clip) = previous {
        let first = clip.notes.first().ok_or("The recovered clip is empty.")?;
        let shift = clip.start - start;
        if shift <= 0. || end > clip.start && !BeatRange::same_beat(end, clip.start) {
            return Err("The preceding performance no longer fits before this clip.".into());
        }
        let mut length = shift + clip.length;
        if start + length > project.beats() {
            length = length.next_down();
        }
        edits.push(json!({"op":"edit_clip","action":"update","track":track.id,
            "clip":clip.uid,"start":start,"length":length}));
        // The clip update moves its origin. Shift the original group once,
        // so every existing note stays at its old absolute beat.
        let ids: Vec<_> = clip.notes.iter().map(|n| &n.id).collect();
        edits.push(json!({"op":"edit_note","action":"update","track":track.id,
            "clip":clip.uid,"note_ids":ids,"start":first.start + shift}));
        clip.uid.clone()
    } else {
        let mut length = end - start;
        if start + length > project.beats() {
            length = length.next_down();
        }
        edits.push(json!({"op":"edit_clip","action":"add","track":track.id,
            "start":start,"length":length}));
        format!("{}:{}", track.id, super::clips::clip_id(project, track))
    };
    for note in notes {
        edits.push(json!({"op":"edit_note","action":"add","track":track.id,
            "clip":uid,"start":note.start-start,"length":note.length,
            "midi":note.midi,"velocity":note.velocity}));
    }
    Ok((uid, edits))
}
